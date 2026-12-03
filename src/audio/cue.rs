//! Pré-écoute : écouter un essai (voix, création du Studio, fond musical…) sur
//! une autre carte son que celle de l'antenne. Comme le bouton « PFL » d'une
//! console : l'animateur entend, les auditeurs non.
//!
//! Rien de ce qui passe ici n'entre dans le mixage de l'antenne : la diffusion
//! Internet et l'écoute intégrée ne sont jamais concernées. Seule la carte son
//! choisie pour l'antenne pourrait l'être, si c'était la même que la pré-écoute.

use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Serialize, Clone, Default, Debug)]
pub struct CueState {
    pub playing: bool,
    pub path: String,
    pub pos: f64,
    pub duration: f64,
    pub device: String,
    pub error: String,
}

/// Une carte son, avec un nom lisible.
#[derive(Serialize, Clone, Debug)]
pub struct Device {
    /// Nom technique (celui qu'on enregistre dans les réglages)
    pub name: String,
    /// Nom pour l'animateur
    pub label: String,
    /// « default » (sortie du système), « card » (une carte précise), « other »
    pub kind: String,
}

/// Les sorties « par défaut » du système désignent toutes la même chose.
pub fn is_system_default(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.is_empty() || matches!(n.as_str(), "default" | "pipewire" | "pulse" | "sysdefault") || n.starts_with("default:")
}

/// Deux noms désignent-ils la même sortie ? (« default » et « pipewire » : oui ;
/// « plughw:CARD=HID,DEV=0 » et « hw:CARD=HID,DEV=0 » : oui, même carte)
pub fn same_output(a: &str, b: &str) -> bool {
    if is_system_default(a) && is_system_default(b) {
        return true;
    }
    match (card_of(a), card_of(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

fn card_of(name: &str) -> Option<String> {
    let i = name.find("CARD=")? + 5;
    let rest = &name[i..];
    Some(rest.split([',', ' ']).next().unwrap_or(rest).to_string())
}

/// Noms longs des cartes sous Linux (« USB Audio and HID »).
fn card_names() -> Vec<(String, String)> {
    let Ok(s) = std::fs::read_to_string("/proc/asound/cards") else { return vec![] };
    s.lines()
        .filter_map(|l| {
            let (a, b) = l.split_once("]:")?;
            let id = a.split('[').nth(1)?.trim().to_string();
            let long = b.split(" - ").nth(1).unwrap_or(b).trim().to_string();
            Some((id, long))
        })
        .collect()
}

/// Liste lisible : la sortie du système, puis une entrée par carte. Les variantes
/// techniques d'ALSA (dmix, hdmi, surround…) sont écartées.
pub fn devices() -> Vec<Device> {
    let raw = super::output::list_devices();
    let names = card_names();
    let alsa = raw.iter().any(|n| n.contains("CARD="));
    let mut out: Vec<Device> = vec![];
    for n in &raw {
        if !alsa {
            // Windows, macOS : les noms sont déjà lisibles
            out.push(Device { name: n.clone(), label: n.clone(), kind: "card".into() });
            continue;
        }
        if n == "default" {
            out.push(Device { name: n.clone(), label: "Sortie par défaut du système".into(), kind: "default".into() });
        } else if n.starts_with("plughw:") {
            let card = card_of(n).unwrap_or_default();
            let dev = n.rsplit("DEV=").next().unwrap_or("0");
            let long = names.iter().find(|(id, _)| *id == card).map(|(_, l)| l.clone()).unwrap_or(card.clone());
            let label = if dev == "0" { long } else { format!("{long} (sortie {dev})") };
            out.push(Device { name: n.clone(), label, kind: "card".into() });
        }
    }
    if out.is_empty() {
        out = raw.into_iter().map(|n| Device { label: n.clone(), name: n, kind: "other".into() }).collect();
    }
    out
}

pub struct Cue {
    state: Arc<parking_lot::Mutex<CueState>>,
    gen: Arc<AtomicU64>,
}

impl Default for Cue {
    fn default() -> Self {
        Self::new()
    }
}

impl Cue {
    pub fn new() -> Self {
        Self { state: Arc::new(parking_lot::Mutex::new(CueState::default())), gen: Arc::new(AtomicU64::new(0)) }
    }

    pub fn state(&self) -> CueState {
        self.state.lock().clone()
    }

    pub fn stop(&self) {
        self.gen.fetch_add(1, Ordering::SeqCst);
        let mut s = self.state.lock();
        s.playing = false;
    }

    /// Joue un fichier sur la carte de pré-écoute (le précédent s'arrête).
    pub fn play(&self, path: PathBuf, device: String) -> anyhow::Result<()> {
        let my = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut s = self.state.lock();
            *s = CueState { playing: true, path: path.to_string_lossy().into(), device: device.clone(), ..Default::default() };
            s.duration = super::decoder::read_tags(&path).map(|t| t.duration).unwrap_or(0.0);
        }
        let (state, gen) = (self.state.clone(), self.gen.clone());
        // La carte s'ouvre dans le fil de lecture : on attend son verdict pour prévenir tout de suite.
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        std::thread::Builder::new().name("ondaria-preecoute".into()).spawn(move || {
            let r = run(&path, &device, my, &gen, &state, &tx);
            if let Err(e) = r {
                let msg = format!("{e:#}");
                let _ = tx.send(Err(msg.clone()));
                let mut s = state.lock();
                if gen.load(Ordering::SeqCst) == my {
                    s.playing = false;
                    s.error = msg;
                }
            }
        })?;
        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Err(e)) => anyhow::bail!("{e}"),
            _ => Ok(()),
        }
    }
}

#[cfg(not(feature = "sortie-locale"))]
fn run(
    _path: &std::path::Path,
    _device: &str,
    _my: u64,
    _gen: &AtomicU64,
    _state: &parking_lot::Mutex<CueState>,
    _tx: &std::sync::mpsc::Sender<Result<(), String>>,
) -> anyhow::Result<()> {
    anyhow::bail!("la sortie carte son n'est pas incluse dans cette version d'Ondaria")
}

#[cfg(feature = "sortie-locale")]
fn run(
    path: &std::path::Path,
    wanted: &str,
    my: u64,
    gen: &AtomicU64,
    state: &parking_lot::Mutex<CueState>,
    tx: &std::sync::mpsc::Sender<Result<(), String>>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use parking_lot::Mutex;
    use std::collections::VecDeque;

    let host = cpal::default_host();
    let device = host
        .output_devices()?
        .find(|d| d.name().map(|n| n == wanted).unwrap_or(false))
        .with_context(|| format!("carte son « {wanted} » introuvable (débranchée ?)"))?;
    let supported = device.default_output_config().context("carte son inutilisable")?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    let mut dec = super::decoder::Decoder::open(path, rate)?;

    let ring: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::with_capacity(rate as usize * 4)));
    let played = Arc::new(AtomicU64::new(0));
    let failed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ring_c, played_c) = (ring.clone(), played.clone());
    let fill = move |out: &mut [f32]| {
        let mut r = ring_c.lock();
        let mut n = 0u64;
        for frame in out.chunks_mut(channels) {
            let (l, rr) = if r.len() >= 2 { n += 1; (r.pop_front().unwrap(), r.pop_front().unwrap()) } else { (0.0, 0.0) };
            for (i, s) in frame.iter_mut().enumerate() {
                *s = match (channels, i) {
                    (1, _) => (l + rr) * 0.5,
                    (_, 0) => l,
                    (_, 1) => rr,
                    _ => 0.0,
                };
            }
        }
        played_c.fetch_add(n, Ordering::Relaxed);
    };
    let failed_e = failed.clone();
    let err = move |e: cpal::StreamError| {
        tracing::warn!("pré-écoute : {e}");
        failed_e.store(true, Ordering::Relaxed);
    };
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_output_stream(&config, move |d: &mut [f32], _| fill(d), err, None).map_err(anyhow::Error::from),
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
            ).map_err(anyhow::Error::from)
        }
        f => Err(anyhow::anyhow!("format de carte son non géré : {f:?}")),
    }
    .with_context(|| format!("carte son « {wanted} » occupée ou indisponible"))?;
    stream.play()?;
    let _ = tx.send(Ok(()));

    let cap = rate as usize * 2 * 2; // ~2 s stéréo d'avance
    let mut buf = vec![0f32; 4096 * 2];
    let mut eof = false;
    while gen.load(Ordering::SeqCst) == my && !failed.load(Ordering::Relaxed) {
        if !eof && ring.lock().len() < cap {
            let n = dec.read(&mut buf);
            if n == 0 {
                eof = true;
            } else {
                ring.lock().extend(buf[..n * 2].iter().copied());
            }
            continue;
        }
        if eof && ring.lock().is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(150)); // laisser sortir la fin
            break;
        }
        state.lock().pos = played.load(Ordering::Relaxed) as f64 / rate as f64;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    drop(stream);
    if gen.load(Ordering::SeqCst) == my {
        let mut s = state.lock();
        s.playing = false;
        s.pos = s.duration;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorties() {
        assert!(same_output("default", "pipewire"));
        assert!(same_output("", "default"));
        assert!(same_output("plughw:CARD=HID,DEV=0", "hw:CARD=HID,DEV=0"));
        assert!(!same_output("plughw:CARD=HID,DEV=0", "plughw:CARD=PCH,DEV=3"));
        assert!(!same_output("default", "plughw:CARD=HID,DEV=0"));
        assert_eq!(card_of("sysdefault:CARD=HID").as_deref(), Some("HID"));
    }
}
