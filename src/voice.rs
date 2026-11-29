//! Voix de synthèse (Piper, hors ligne) et annonce de l'heure.
//!
//! Pour chaque horaire, le fichier diffusé est choisi dans cet ordre :
//!   1. le fichier attribué à cet horaire précis ;
//!   2. un fichier du dossier personnel (14h.mp3, 14h30.mp3, 1430.mp3, 14-30.mp3…) ;
//!   3. l'annonce générée par la voix de synthèse.

use crate::app::App;
use crate::models::{TimeAnnounce, K_SETTINGS};
use anyhow::{Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const VOICE: &str = "fr_FR-siwis-medium";
const VOICE_URL: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/fr/fr_FR/siwis/medium/";

/// « 14 heures », « 14 heures 30 », « midi », « minuit et quart »…
pub fn heure_fr(h: u8, m: u8) -> String {
    let base = match h {
        0 => "minuit".to_string(),
        12 => "midi".to_string(),
        1 => "1 heure".to_string(),
        _ => format!("{h} heures"),
    };
    match m {
        0 => base,
        15 if h == 0 || h == 12 => format!("{base} et quart"),
        30 if h == 0 || h == 12 => format!("{base} et demie"),
        _ => format!("{base} {m}"),
    }
}

pub fn render_text(tpl: &str, station: &str, h: u8, m: u8) -> String {
    let tpl = if tpl.trim().is_empty() { "{station}, il est {heure}." } else { tpl };
    tpl.replace("{station}", station)
        .replace("{heure}", &heure_fr(h, m))
        .replace("{h}", &h.to_string())
        .replace("{m}", &format!("{m:02}"))
}

/// Tous les horaires d'annonce configurés (HH, MM).
pub fn slots(t: &TimeAnnounce) -> Vec<(u8, u8)> {
    let hours: Vec<u8> = if t.hours.is_empty() { (0..24).collect() } else { t.hours.clone() };
    let mut mins = t.minutes.clone();
    if mins.is_empty() {
        mins.push(0);
    }
    mins.sort();
    mins.dedup();
    let mut v = vec![];
    for h in hours {
        for &m in &mins {
            if m < 60 {
                v.push((h, m));
            }
        }
    }
    v.sort();
    v
}

pub fn generated_dir(app: &App) -> PathBuf {
    app.data_dir.join("annonces-heure")
}

fn generated_file(app: &App, h: u8, m: u8) -> PathBuf {
    generated_dir(app).join(format!("{h:02}h{m:02}.wav"))
}

/// Noms acceptés dans le dossier personnel pour 14:30 (et 14:00).
fn folder_candidates(h: u8, m: u8) -> Vec<String> {
    let mut v = vec![
        format!("{h:02}h{m:02}"),
        format!("{h}h{m:02}"),
        format!("{h:02}{m:02}"),
        format!("{h:02}-{m:02}"),
        format!("{h:02}_{m:02}"),
        format!("{h:02}.{m:02}"),
        format!("{h:02}:{m:02}"),
    ];
    if m == 0 {
        v.extend([format!("{h:02}h"), format!("{h}h"), format!("{h:02}"), format!("{h}")]);
    }
    v
}

#[derive(Serialize, Clone, Debug)]
pub struct SlotInfo {
    pub time: String,
    pub file: Option<String>,
    /// « personnalisé », « dossier », « voix », ou absent
    pub origin: String,
    pub text: String,
}

pub fn resolve_slot(app: &App, t: &TimeAnnounce, station: &str, h: u8, m: u8) -> SlotInfo {
    let key = format!("{h:02}:{m:02}");
    let text = render_text(&t.voice_text, station, h, m);
    if let Some(p) = t.custom.get(&key).filter(|p| Path::new(p).exists()) {
        return SlotInfo { time: key, file: Some(p.clone()), origin: "personnalisé".into(), text };
    }
    if !t.folder.is_empty() {
        let files = crate::rules::list_files(Path::new(&t.folder), false);
        let cands = folder_candidates(h, m);
        if let Some(f) = files.iter().find(|f| {
            let stem = f.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            cands.iter().any(|c| stem == *c || stem.ends_with(&format!(" {c}")) || stem.ends_with(&format!("_{c}")))
        }) {
            return SlotInfo { time: key, file: Some(f.to_string_lossy().to_string()), origin: "dossier".into(), text };
        }
    }
    let g = generated_file(app, h, m);
    if t.use_voice && g.exists() {
        return SlotInfo { time: key, file: Some(g.to_string_lossy().to_string()), origin: "voix".into(), text };
    }
    SlotInfo { time: key, file: None, origin: "aucun".into(), text }
}

// ------------------------------------------------------------------ Piper

fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths).find_map(|d| {
            [cmd.to_string(), format!("{cmd}.exe")].into_iter().map(|n| d.join(n)).find(|p| p.is_file())
        })
    })
}

fn venv_python(data_dir: &Path) -> PathBuf {
    let env = data_dir.join("outils").join("piper-venv");
    if cfg!(windows) {
        env.join("Scripts").join("python.exe")
    } else {
        env.join("bin").join("python")
    }
}

fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// Installe Piper et la voix française (une seule fois). Nécessite Python 3.
pub fn ensure_piper(data_dir: &Path, status: &dyn Fn(&str)) -> Result<(PathBuf, PathBuf)> {
    let py = venv_python(data_dir);
    if !py.exists() {
        let sys_py = which("python3")
            .or_else(|| which("python"))
            .or_else(|| which("py"))
            .context("Python 3 est nécessaire pour la voix de synthèse (python.org) — vous pouvez aussi utiliser vos propres fichiers")?;
        status("installation de la voix de synthèse (une seule fois)…");
        let env = data_dir.join("outils").join("piper-venv");
        let ok = quiet(std::process::Command::new(&sys_py).args(["-m", "venv"]).arg(&env)).status()?;
        anyhow::ensure!(ok.success(), "création de l'environnement Python impossible");
        let ok = quiet(
            std::process::Command::new(&py).args(["-m", "pip", "install", "-q", "--disable-pip-version-check", "piper-tts"]),
        )
        .status()?;
        anyhow::ensure!(ok.success(), "installation de Piper impossible (connexion Internet ?)");
    }
    let vdir = data_dir.join("outils").join("voix");
    std::fs::create_dir_all(&vdir)?;
    let model = vdir.join(format!("{VOICE}.onnx"));
    for ext in [".onnx", ".onnx.json"] {
        let dest = vdir.join(format!("{VOICE}{ext}"));
        if !dest.exists() {
            status("téléchargement de la voix française…");
            crate::remote::download(&format!("{VOICE_URL}{VOICE}{ext}"), &dest)?;
        }
    }
    Ok((py, model))
}

/// Synthétise plusieurs phrases d'un coup (la voix n'est chargée qu'une fois).
pub fn synthesize(data_dir: &Path, jobs: &[(PathBuf, String)], status: &dyn Fn(&str)) -> Result<()> {
    let (py, model) = ensure_piper(data_dir, status)?;
    let list = data_dir.join("outils").join("piper-taches.json");
    let js: Vec<(String, String)> = jobs.iter().map(|(p, t)| (p.to_string_lossy().to_string(), t.clone())).collect();
    std::fs::write(&list, serde_json::to_string(&js)?)?;
    let script = r#"
import json, sys, wave, os
from piper import PiperVoice
voice = PiperVoice.load(sys.argv[1])
jobs = json.load(open(sys.argv[2], encoding="utf-8"))
for i, (out, text) in enumerate(jobs):
    tmp = out + ".part"
    with wave.open(tmp, "wb") as w:
        voice.synthesize_wav(text, w)
    os.replace(tmp, out)
    print(f"{i + 1}/{len(jobs)}", flush=True)
"#;
    status(&format!("synthèse de {} annonce(s)…", jobs.len()));
    let out = quiet(std::process::Command::new(&py).arg("-c").arg(script).arg(&model).arg(&list)).output()?;
    let _ = std::fs::remove_file(&list);
    if !out.status.success() {
        anyhow::bail!("synthèse vocale : {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("erreur"));
    }
    Ok(())
}

/// (Re)génère les annonces vocales de tous les horaires configurés.
pub fn generate_all(app: &App) -> Result<usize> {
    let s = app.settings();
    let t = s.time_announce.clone();
    let dir = generated_dir(app);
    std::fs::create_dir_all(&dir)?;
    // on repart de zéro : texte ou nom de station ont pu changer
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let jobs: Vec<(PathBuf, String)> = slots(&t)
        .into_iter()
        .map(|(h, m)| (generated_file(app, h, m), render_text(&t.voice_text, &s.station_name, h, m)))
        .collect();
    let db = app.db.clone();
    let st = move |msg: &str| db.kv_set("annonces.etat", msg);
    st("préparation…");
    synthesize(&app.data_dir, &jobs, &st)?;
    for (p, _) in &jobs {
        let _ = crate::library::ensure_file(&app.db, p, None);
    }
    app.wake_analyzer();
    st(&format!("✓ {} annonces générées le {}", jobs.len(), chrono::Local::now().format("%d/%m à %H:%M")));
    let _ = K_SETTINGS;
    Ok(jobs.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn heures() {
        assert_eq!(heure_fr(14, 0), "14 heures");
        assert_eq!(heure_fr(14, 30), "14 heures 30");
        assert_eq!(heure_fr(12, 0), "midi");
        assert_eq!(heure_fr(0, 15), "minuit et quart");
        assert_eq!(render_text("{station}, il est {heure}.", "Ma Radio", 9, 5), "Ma Radio, il est 9 heures 5.");
    }
}
