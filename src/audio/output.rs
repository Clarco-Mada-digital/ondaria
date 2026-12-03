//! Sortie sur la carte son (écoute de contrôle, émetteur FM, console…).
//! Si la carte disparaît (débranchée), on réessaie en boucle sans jamais
//! interrompre le moteur ni les flux Internet.

use super::engine::EngineHandle;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Volume d'écoute sur la carte son de cet ordinateur (haut-parleurs, casque).
/// N'agit PAS sur la diffusion Internet ni sur l'écoute intégrée.
pub struct Monitor {
    volume: AtomicU32,
    muted: AtomicBool,
}

impl Monitor {
    pub fn new(volume: f32, muted: bool) -> Self {
        Self { volume: AtomicU32::new(volume.clamp(0.0, 1.0).to_bits()), muted: AtomicBool::new(muted) }
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
    }
    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }
    pub fn set_volume(&self, v: f32) {
        self.volume.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
    pub fn set_muted(&self, m: bool) {
        self.muted.store(m, Ordering::Relaxed);
    }
    #[cfg_attr(not(feature = "sortie-locale"), allow(dead_code))]
    /// Gain linéaire à appliquer (courbe douce : la moitié du curseur ≈ -12 dB).
    pub fn gain(&self) -> f32 {
        if self.muted() {
            0.0
        } else {
            let v = self.volume();
            v * v
        }
    }
}

#[cfg(feature = "sortie-locale")]
pub fn list_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    host.output_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

#[cfg(not(feature = "sortie-locale"))]
pub fn list_devices() -> Vec<String> {
    vec![]
}

#[cfg(not(feature = "sortie-locale"))]
pub fn start(_engine: EngineHandle, _device: Option<String>, _enabled: std::sync::Arc<std::sync::atomic::AtomicBool>, _monitor: std::sync::Arc<Monitor>) {
    tracing::info!("sortie carte son non incluse dans cette compilation (fonction « sortie-locale »)");
}

#[cfg(feature = "sortie-locale")]
pub fn start(engine: EngineHandle, device: Option<String>, enabled: std::sync::Arc<std::sync::atomic::AtomicBool>, monitor: std::sync::Arc<Monitor>) {
    std::thread::Builder::new()
        .name("ondaria-sortie".into())
        .spawn(move || loop {
            if enabled.load(std::sync::atomic::Ordering::Relaxed) {
                if let Err(e) = run(&engine, device.as_deref(), &enabled, &monitor) {
                    tracing::warn!("sortie carte son : {e} — nouvel essai dans 5 s");
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(5));
        })
        .ok();
}

#[cfg(feature = "sortie-locale")]
fn run(
    engine: &EngineHandle,
    wanted: Option<&str>,
    enabled: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    monitor: &std::sync::Arc<Monitor>,
) -> anyhow::Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use parking_lot::Mutex;
    use std::collections::VecDeque;
    use std::sync::Arc;

    let host = cpal::default_host();
    let device = match wanted {
        Some(name) if !name.is_empty() => host
            .output_devices()?
            .find(|d| d.name().map(|n| n == name).unwrap_or(false))
            .or_else(|| host.default_output_device()),
        _ => host.default_output_device(),
    }
    .ok_or_else(|| anyhow::anyhow!("aucune carte son"))?;

    let rate = engine.sample_rate;
    // On choisit le meilleur format géré : flottant 32 bits, puis 16 bits ; stéréo de préférence,
    // à la fréquence du moteur si possible.
    let rank = |f: cpal::SampleFormat| match f {
        cpal::SampleFormat::F32 => Some(0),
        cpal::SampleFormat::I16 => Some(1),
        cpal::SampleFormat::U16 => Some(2),
        _ => None,
    };
    let mut ranges: Vec<_> = device.supported_output_configs()?.filter(|c| rank(c.sample_format()).is_some()).collect();
    ranges.sort_by_key(|c| (rank(c.sample_format()).unwrap(), if c.channels() == 2 { 0 } else { 1 }));
    let supported = ranges
        .iter()
        .find(|c| c.channels() >= 2 && c.min_sample_rate().0 <= rate && c.max_sample_rate().0 >= rate)
        .map(|c| c.clone().with_sample_rate(cpal::SampleRate(rate)))
        .or_else(|| {
            ranges.iter().find(|c| c.channels() >= 2).map(|c| {
                let r = rate.clamp(c.min_sample_rate().0, c.max_sample_rate().0);
                c.clone().with_sample_rate(cpal::SampleRate(r))
            })
        });
    let supported = match supported {
        Some(s) => s,
        None => device.default_output_config()?,
    };
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let dev_rate = config.sample_rate.0;
    let step = rate as f64 / dev_rate as f64;

    let ring: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize)));
    let failed = Arc::new(AtomicBool::new(false));
    let max_fill = (rate as usize * 2) / 2; // ~0,5 s stéréo

    // Producteur : recopie le signal d'antenne dans l'anneau
    let rx = engine.subscribe(32);
    let ring_p = ring.clone();
    let failed_p = failed.clone();
    let producer = std::thread::spawn(move || {
        while let Ok(pcm) = rx.recv() {
            if failed_p.load(Ordering::Relaxed) {
                break;
            }
            let mut r = ring_p.lock();
            r.extend(pcm.iter().copied());
            while r.len() > max_fill * 2 {
                let n = CHUNK_DROP.min(r.len());
                r.drain(..n);
            }
        }
    });

    let mut frac = 0f64;
    let mut last = [0f32; 2];
    let mon = monitor.clone();
    let mut gain = mon.gain();
    // ~20 ms pour rejoindre le volume demandé : pas de clic quand on bouge le curseur
    let glide = 1.0 - (-1.0 / (0.02 * dev_rate as f32)).exp();
    let mut fill = move |out: &mut [f32]| {
        let target = mon.gain();
        let mut r = ring.lock();
        for frame in out.chunks_mut(channels) {
            gain += (target - gain) * glide;
            // rééchantillonnage simple si la carte impose une autre fréquence
            frac += step;
            while frac >= 1.0 {
                if r.len() >= 2 {
                    last[0] = r.pop_front().unwrap();
                    last[1] = r.pop_front().unwrap();
                } else {
                    last = [0.0, 0.0];
                }
                frac -= 1.0;
            }
            for (i, s) in frame.iter_mut().enumerate() {
                *s = if i < 2 { last[i] * gain } else { 0.0 };
            }
        }
    };

    let failed_e = failed.clone();
    let err = move |e: cpal::StreamError| {
        tracing::warn!("carte son : {e}");
        failed_e.store(true, Ordering::Relaxed);
    };

    let stream = match format {
        cpal::SampleFormat::F32 => device.build_output_stream(&config, move |d: &mut [f32], _| fill(d), err, None)?,
        cpal::SampleFormat::I16 => {
            let mut buf = Vec::new();
            device.build_output_stream(
                &config,
                move |d: &mut [i16], _| {
                    buf.resize(d.len(), 0.0);
                    fill(&mut buf);
                    for (o, s) in d.iter_mut().zip(buf.iter()) {
                        *o = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                },
                err,
                None,
            )?
        }
        cpal::SampleFormat::U16 => {
            let mut buf = Vec::new();
            device.build_output_stream(
                &config,
                move |d: &mut [u16], _| {
                    buf.resize(d.len(), 0.0);
                    fill(&mut buf);
                    for (o, s) in d.iter_mut().zip(buf.iter()) {
                        *o = ((s.clamp(-1.0, 1.0) * 32767.0) + 32768.0) as u16;
                    }
                },
                err,
                None,
            )?
        }
        f => anyhow::bail!("format d'échantillon non géré : {f:?}"),
    };
    stream.play()?;
    tracing::info!("sortie carte son : {} ({} Hz)", device.name().unwrap_or_default(), dev_rate);
    while !failed.load(Ordering::Relaxed) && enabled.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    failed.store(true, Ordering::Relaxed);
    drop(stream);
    let _ = producer.join();
    Ok(())
}

#[cfg(feature = "sortie-locale")]
const CHUNK_DROP: usize = super::engine::CHUNK * 2;
