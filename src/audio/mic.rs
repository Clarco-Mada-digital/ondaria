//! Capture du micro de l'animateur. Le micro n'est ouvert QUE lorsqu'on
//! l'active : le reste du temps, aucun son n'est capté.

use super::engine::MicShared;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[cfg(feature = "sortie-locale")]
pub fn list_inputs() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host().input_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default()
}

#[cfg(not(feature = "sortie-locale"))]
pub fn list_inputs() -> Vec<String> {
    vec![]
}

#[cfg(not(feature = "sortie-locale"))]
pub fn start(mic: Arc<MicShared>, _rate: u32) {
    std::thread::spawn(move || loop {
        if mic.open.load(Ordering::Relaxed) {
            *mic.error.write() = "micro non disponible dans cette version".into();
            mic.open.store(false, Ordering::Relaxed);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    });
}

#[cfg(feature = "sortie-locale")]
pub fn start(mic: Arc<MicShared>, rate: u32) {
    std::thread::Builder::new()
        .name("ondaria-micro".into())
        .spawn(move || loop {
            if mic.open.load(Ordering::Relaxed) {
                match capture(&mic, rate) {
                    Ok(()) => *mic.error.write() = String::new(),
                    Err(e) => {
                        tracing::warn!("micro : {e}");
                        *mic.error.write() = e.to_string();
                        mic.open.store(false, Ordering::Relaxed);
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        })
        .ok();
}

/// Capture tant que le micro est ouvert (on la prolonge un peu pour le fondu de fermeture).
#[cfg(feature = "sortie-locale")]
fn capture(mic: &Arc<MicShared>, rate: u32) -> anyhow::Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let wanted = mic.device.read().clone();
    let device = match wanted.as_deref() {
        Some(n) if !n.is_empty() => host
            .input_devices()?
            .find(|d| d.name().map(|x| x == n).unwrap_or(false))
            .or_else(|| host.default_input_device()),
        _ => host.default_input_device(),
    }
    .ok_or_else(|| anyhow::anyhow!("aucun micro détecté"))?;
    let cfg = device.default_input_config()?;
    let format = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let ch = config.channels as usize;
    let step = config.sample_rate.0 as f64 / rate as f64;
    let max = (rate as usize / 5) * 2; // 200 ms au plus : latence minimale

    let shared = mic.clone();
    let mut acc = 0f64;
    let mut push = move |frames: &mut dyn Iterator<Item = f32>| {
        let mut ring = shared.ring.lock();
        // une valeur mono par trame d'entrée → stéréo, au rythme du moteur
        for x in frames {
            acc += 1.0;
            while acc >= step {
                ring.push_back(x);
                ring.push_back(x);
                acc -= step;
            }
        }
        let len = ring.len();
        if len > max {
            ring.drain(..len - max);
        }
    };
    let err = |e: cpal::StreamError| tracing::warn!("micro : {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config,
            move |d: &[f32], _| push(&mut d.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32)),
            err,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |d: &[i16], _| push(&mut d.chunks(ch).map(|f| f.iter().map(|&x| x as f32 / 32768.0).sum::<f32>() / ch as f32)),
            err,
            None,
        )?,
        cpal::SampleFormat::U16 => device.build_input_stream(
            &config,
            move |d: &[u16], _| {
                push(&mut d.chunks(ch).map(|f| f.iter().map(|&x| (x as f32 - 32768.0) / 32768.0).sum::<f32>() / ch as f32))
            },
            err,
            None,
        )?,
        f => anyhow::bail!("format de micro non géré : {f:?}"),
    };
    stream.play()?;
    tracing::info!("micro ouvert : {}", device.name().unwrap_or_default());
    while mic.open.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    // laisser le fondu de fermeture se faire avec le vrai son
    let fade = f32::from_bits(mic.fade.load(Ordering::Relaxed)).clamp(0.0, 3.0);
    std::thread::sleep(std::time::Duration::from_secs_f32(fade + 0.1));
    drop(stream);
    mic.ring.lock().clear();
    tracing::info!("micro fermé");
    Ok(())
}
