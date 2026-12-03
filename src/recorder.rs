//! Enregistrement de l'antenne.
//!
//! - L'enregistreur (fonction optionnelle) garde tout ce qui passe à l'antenne,
//!   un fichier MP3 par heure (« 2026-12-03/14h00.mp3 »), pendant N jours :
//!   preuve de diffusion pour les annonceurs, réécoute, réclamations.
//! - L'action d'automatisation « Enregistrer l'antenne » capte un direct
//!   (« 2026-12-03 - Le grand direct.mp3 ») pour le rediffuser ensuite avec une
//!   source « Par date ».

use crate::app::App;
use crate::models::{Codec, StreamOutput};
use anyhow::{Context, Result};
use serde::Serialize;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub fn logger_dir(app: &App) -> PathBuf {
    let f = app.settings().features.logger.folder;
    if f.trim().is_empty() {
        app.data_dir.join("enregistrements")
    } else {
        PathBuf::from(f.trim())
    }
}

pub fn replay_dir(app: &App, name: &str) -> PathBuf {
    let slug: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
    let slug = slug.trim();
    app.data_dir.join("rediffusions").join(if slug.is_empty() { "enregistrement" } else { slug })
}

fn encoder(app: &App, kbps: u32) -> Result<Box<dyn crate::stream::encoder::Encoder>> {
    let rate = app.engine.sample_rate;
    let cfg = StreamOutput { codec: Codec::Mp3, bitrate: kbps, sample_rate: rate, channels: 2, quality: 5, ..Default::default() };
    crate::stream::encoder::make(&cfg, rate, &Default::default())
}

/// Enregistreur d'antenne : tourne tant que la fonction est activée.
pub fn spawn_logger(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-enregistreur".into())
        .spawn(move || {
            let mut last_prune = String::new();
            loop {
                let cfg = app.settings().features.logger;
                if !cfg.enabled {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
                let today = chrono::Local::now().format("%Y-%m-%d").to_string();
                if last_prune != today {
                    last_prune = today;
                    prune(&logger_dir(&app), cfg.keep_days.max(1));
                }
                if let Err(e) = run_logger(&app) {
                    tracing::warn!("enregistreur d'antenne : {e:#}");
                    std::thread::sleep(Duration::from_secs(10));
                }
            }
        })
        .ok();
}

fn run_logger(app: &Arc<App>) -> Result<()> {
    let rx = app.engine.subscribe(512);
    let mut key = String::new();
    let mut file: Option<std::io::BufWriter<std::fs::File>> = None;
    let mut enc: Option<Box<dyn crate::stream::encoder::Encoder>> = None;
    let mut out = Vec::with_capacity(64 * 1024);
    let mut since_flush = 0usize;
    loop {
        let chunk = match rx.recv_timeout(Duration::from_secs(3)) {
            Ok(c) => c,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if !app.settings().features.logger.enabled {
                    break;
                }
                continue;
            }
            Err(_) => break,
        };
        let cfg = app.settings().features.logger;
        if !cfg.enabled {
            break;
        }
        let now = chrono::Local::now();
        let k = now.format("%Y-%m-%d/%Hh00").to_string();
        if k != key || file.is_none() {
            // Nouvelle heure : on termine le fichier précédent et on ouvre le suivant
            if let (Some(mut e), Some(mut f)) = (enc.take(), file.take()) {
                let _ = e.finish(&mut out);
                let _ = f.write_all(&out);
                out.clear();
                let _ = f.flush();
            }
            let p = logger_dir(app).join(format!("{k}.mp3"));
            std::fs::create_dir_all(p.parent().unwrap_or(Path::new(".")))?;
            // (même heure après un redémarrage : on continue le fichier, les trames MP3 s'enchaînent)
            let f = std::fs::OpenOptions::new().create(true).append(true).open(&p).with_context(|| format!("écriture de {}", p.display()))?;
            file = Some(std::io::BufWriter::with_capacity(256 * 1024, f));
            enc = Some(encoder(app, cfg.bitrate)?);
            key = k;
        }
        if let (Some(e), Some(f)) = (enc.as_mut(), file.as_mut()) {
            e.encode(&chunk, &mut out)?;
            f.write_all(&out)?;
            since_flush += out.len();
            out.clear();
            if since_flush > 512 * 1024 {
                f.flush()?;
                since_flush = 0;
            }
        }
    }
    if let (Some(mut e), Some(mut f)) = (enc, file) {
        let _ = e.finish(&mut out);
        let _ = f.write_all(&out);
        let _ = f.flush();
    }
    Ok(())
}

/// Efface les journées plus anciennes que `keep_days`.
fn prune(dir: &Path, keep_days: u32) {
    let limit = chrono::Local::now().date_naive() - chrono::Duration::days(keep_days as i64);
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&n, "%Y-%m-%d") {
            if d < limit && e.path().is_dir() {
                tracing::info!("enregistreur : suppression de la journée {n}");
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
}

#[derive(Serialize)]
pub struct Hour {
    pub hour: String,
    pub path: String,
    pub size: u64,
}

#[derive(Serialize)]
pub struct Day {
    pub day: String,
    pub hours: Vec<Hour>,
    pub size: u64,
}

/// Les journées enregistrées, de la plus récente à la plus ancienne.
pub fn days(app: &App) -> Vec<Day> {
    let dir = logger_dir(app);
    let mut out: Vec<Day> = vec![];
    let Ok(rd) = std::fs::read_dir(&dir) else { return out };
    for e in rd.flatten() {
        let day = e.file_name().to_string_lossy().to_string();
        if chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").is_err() {
            continue;
        }
        let mut hours: Vec<Hour> = std::fs::read_dir(e.path())
            .map(|r| {
                r.flatten()
                    .filter(|f| f.path().extension().map(|x| x == "mp3").unwrap_or(false))
                    .map(|f| Hour {
                        hour: f.path().file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
                        path: f.path().to_string_lossy().to_string(),
                        size: f.metadata().map(|m| m.len()).unwrap_or(0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        hours.sort_by(|a, b| a.hour.cmp(&b.hour));
        let size = hours.iter().map(|h| h.size).sum();
        out.push(Day { day, hours, size });
    }
    out.sort_by(|a, b| b.day.cmp(&a.day));
    out
}

/// Ce fichier fait-il partie des enregistrements (réécoute autorisée) ?
pub fn is_recording(app: &App, p: &Path) -> bool {
    let Ok(p) = std::fs::canonicalize(p) else { return false };
    [logger_dir(app), app.data_dir.join("rediffusions")]
        .iter()
        .filter_map(|d| std::fs::canonicalize(d).ok())
        .any(|d| p.starts_with(d))
}

/// Enregistre l'antenne pendant `minutes` (action d'automatisation « Enregistrer »).
pub fn record(app: &Arc<App>, name: &str, minutes: u32, folder: &str) -> Result<PathBuf> {
    let dir = if folder.trim().is_empty() { replay_dir(app, name) } else { PathBuf::from(folder.trim()) };
    std::fs::create_dir_all(&dir)?;
    let day = chrono::Local::now().format("%Y-%m-%d");
    let base = format!("{day} - {}", name.replace(['/', '\\'], "-"));
    let mut path = dir.join(format!("{base}.mp3"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} ({n}).mp3"));
        n += 1;
    }
    let rx = app.engine.subscribe(512);
    let (a, p, label) = (app.clone(), path.clone(), name.to_string());
    std::thread::Builder::new().name("ondaria-enregistrement".into()).spawn(move || {
        let end = std::time::Instant::now() + Duration::from_secs(minutes.max(1) as u64 * 60);
        let tmp = p.with_extension("mp3.part");
        let r = (|| -> Result<()> {
            // (l'encodeur reste dans ce fil : il ne peut pas en changer)
            let mut enc = encoder(&a, 128)?;
            let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
            let mut out = Vec::with_capacity(64 * 1024);
            while std::time::Instant::now() < end {
                let Ok(chunk) = rx.recv_timeout(Duration::from_secs(3)) else { continue };
                enc.encode(&chunk, &mut out)?;
                f.write_all(&out)?;
                out.clear();
            }
            enc.finish(&mut out)?;
            f.write_all(&out)?;
            f.flush()?;
            drop(f);
            std::fs::rename(&tmp, &p)?;
            Ok(())
        })();
        match r {
            Ok(()) => {
                let cat = crate::library::category_for(&a.db, "", &crate::models::ItemKind::Show);
                let _ = crate::library::set_file_category(&a.db, &p, &cat);
                a.wake_analyzer();
                a.alert(format!("🎙 Enregistrement « {label} » terminé ({minutes} min) : prêt pour la rediffusion"), false);
                let t = a.settings().features.transcription;
                if t.enabled && t.auto_replay {
                    crate::transcribe::enqueue(p.clone());
                }
            }
            Err(e) => a.alert(format!("⚠️ Enregistrement « {label} » interrompu : {e:#}"), false),
        }
    })?;
    tracing::info!("enregistrement « {name} » : {minutes} min dans {}", path.display());
    Ok(path)
}
