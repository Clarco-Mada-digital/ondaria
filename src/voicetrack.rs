//! Interventions préparées (fonction optionnelle, « voice tracking ») :
//! l'animateur enregistre ses interventions à l'avance, SANS passer à
//! l'antenne (capture séparée du micro). Elles sont rangées par série,
//! numérotées dans l'ordre (« 001 - Ouverture.wav »), et une source « Par
//! numéro » les diffuse ensuite comme une émission en direct.

use crate::app::App;
use anyhow::Result;
use parking_lot::Mutex;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Serialize, Clone, Default, Debug)]
pub struct RecState {
    pub recording: bool,
    pub seconds: f64,
    pub level: f32,
    pub error: String,
    pub last: String,
}

#[derive(Default)]
pub struct VoiceRecorder {
    pub state: Arc<Mutex<RecState>>,
    stop: Arc<AtomicBool>,
}

pub fn root(app: &App) -> PathBuf {
    app.data_dir.join("interventions")
}

fn clean(s: &str) -> String {
    let c: String = s.chars().map(|c| if c.is_alphanumeric() || " -_'".contains(c) { c } else { ' ' }).collect();
    c.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect()
}

pub fn series_dir(app: &App, series: &str) -> PathBuf {
    let s = clean(series);
    root(app).join(if s.is_empty() { "Interventions".to_string() } else { s })
}

#[derive(Serialize)]
pub struct Take {
    pub path: String,
    pub name: String,
    pub seconds: f64,
}

#[derive(Serialize)]
pub struct Series {
    pub name: String,
    pub dir: String,
    pub takes: Vec<Take>,
}

pub fn list(app: &App) -> Vec<Series> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(root(app)) else { return out };
    for e in rd.flatten().filter(|e| e.path().is_dir()) {
        let mut takes: Vec<Take> = crate::rules::list_files(&e.path(), false)
            .into_iter()
            .map(|p| Take {
                name: p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                seconds: crate::audio::decoder::read_tags(&p).map(|t| t.duration).unwrap_or(0.0),
                path: p.to_string_lossy().to_string(),
            })
            .collect();
        takes.sort_by(|a, b| a.name.cmp(&b.name));
        out.push(Series { name: e.file_name().to_string_lossy().to_string(), dir: e.path().to_string_lossy().to_string(), takes });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Prochain numéro de la série (« 004 »).
fn next_number(dir: &Path) -> u32 {
    crate::rules::list_files(dir, false)
        .iter()
        .filter_map(|p| p.file_name()?.to_str()?.split(' ').next()?.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1
}

impl VoiceRecorder {
    pub fn start(&self, app: &Arc<App>, series: &str, name: &str) -> Result<()> {
        anyhow::ensure!(!self.state.lock().recording, "un enregistrement est déjà en cours");
        anyhow::ensure!(!app.engine.mic.open.load(Ordering::Relaxed), "fermez d'abord le micro de l'antenne");
        let dir = series_dir(app, series);
        std::fs::create_dir_all(&dir)?;
        let label = clean(name);
        let path = dir.join(format!("{:03} - {}.wav", next_number(&dir), if label.is_empty() { "Intervention" } else { &label }));
        self.stop.store(false, Ordering::SeqCst);
        *self.state.lock() = RecState { recording: true, ..Default::default() };
        let (state, stop, a) = (self.state.clone(), self.stop.clone(), app.clone());
        let device = app.settings().mic.device.clone();
        std::thread::Builder::new().name("ondaria-intervention".into()).spawn(move || {
            let r = record(device, &path, &stop, &state);
            let mut s = state.lock();
            s.recording = false;
            match r {
                Ok(secs) if secs > 0.3 => {
                    s.last = path.to_string_lossy().to_string();
                    let cat = crate::library::category_for(&a.db, "", &crate::models::ItemKind::Voice);
                    let _ = crate::library::set_file_category(&a.db, &path, &cat);
                    a.wake_analyzer();
                }
                Ok(_) => {
                    let _ = std::fs::remove_file(&path);
                    s.error = "enregistrement trop court".into();
                }
                Err(e) => s.error = format!("{e:#}"),
            }
        })?;
        Ok(())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[cfg(not(feature = "sortie-locale"))]
fn record(_device: Option<String>, _path: &Path, _stop: &AtomicBool, _state: &Mutex<RecState>) -> Result<f64> {
    anyhow::bail!("l'enregistrement du micro n'est pas inclus dans cette version d'Ondaria")
}

#[cfg(feature = "sortie-locale")]
fn record(device: Option<String>, path: &Path, stop: &AtomicBool, state: &Mutex<RecState>) -> Result<f64> {
    use anyhow::Context;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = match device.as_deref() {
        Some(n) if !n.is_empty() => host.input_devices()?.find(|d| d.name().map(|x| x == n).unwrap_or(false)).or_else(|| host.default_input_device()),
        _ => host.default_input_device(),
    }
    .context("aucun micro détecté (Réglages → Son)")?;
    let cfg = dev.default_input_config()?;
    let format = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let ch = config.channels as usize;
    let rate = config.sample_rate.0;
    let buf: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 60)));
    let b = buf.clone();
    let push = move |x: &mut dyn Iterator<Item = f32>| b.lock().extend(x);
    let err = |e: cpal::StreamError| tracing::warn!("enregistrement du micro : {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => {
            let p = push;
            dev.build_input_stream(&config, move |d: &[f32], _| p(&mut d.chunks(ch).map(|f| f.iter().sum::<f32>() / ch as f32)), err, None)?
        }
        cpal::SampleFormat::I16 => {
            let p = push;
            dev.build_input_stream(&config, move |d: &[i16], _| p(&mut d.chunks(ch).map(|f| f.iter().map(|&x| x as f32 / 32768.0).sum::<f32>() / ch as f32)), err, None)?
        }
        f => anyhow::bail!("format de micro non géré : {f:?}"),
    };
    stream.play()?;
    let started = std::time::Instant::now();
    let max = std::time::Duration::from_secs(30 * 60); // 30 min au plus par intervention
    while !stop.load(Ordering::SeqCst) && started.elapsed() < max {
        std::thread::sleep(std::time::Duration::from_millis(80));
        let b = buf.lock();
        let tail = &b[b.len().saturating_sub(rate as usize / 10)..];
        let peak = tail.iter().fold(0f32, |m, v| m.max(v.abs()));
        let mut s = state.lock();
        s.level = peak;
        s.seconds = b.len() as f64 / rate as f64;
    }
    drop(stream);
    let samples = std::mem::take(&mut *buf.lock());
    let secs = samples.len() as f64 / rate as f64;
    if secs > 0.3 {
        write_mono_wav(path, &samples, rate)?;
    }
    Ok(secs)
}

/// WAV mono 16 bits, avec une crête ramenée à -1 dB (voix bien audible).
#[cfg_attr(not(feature = "sortie-locale"), allow(dead_code))]
fn write_mono_wav(p: &Path, x: &[f32], rate: u32) -> Result<()> {
    use std::io::Write;
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-4);
    let gain = (0.89 / peak).min(8.0);
    let mut f = std::io::BufWriter::new(std::fs::File::create(p)?);
    let len = (x.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&len.to_le_bytes())?;
    for v in x {
        f.write_all(&((((v * gain).clamp(-1.0, 1.0)) * 32767.0) as i16).to_le_bytes())?;
    }
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeros() {
        let d = std::env::temp_dir().join(format!("ondaria-vt-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(next_number(&d), 1);
        std::fs::write(d.join("001 - Ouverture.wav"), b"x").unwrap();
        std::fs::write(d.join("007 - Fin.wav"), b"x").unwrap();
        assert_eq!(next_number(&d), 8);
        assert_eq!(clean("Matinale / lundi !"), "Matinale lundi");
        let p = d.join("t.wav");
        write_mono_wav(&p, &[0.0, 0.5, -0.5, 0.25], 22050).unwrap();
        let back = crate::studio::read_audio(&p, 5.0).unwrap();
        assert!(!back.is_empty());
        let _ = std::fs::remove_dir_all(d);
    }
}
