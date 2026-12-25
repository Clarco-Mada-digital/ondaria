//! Voix de synthèse (hors ligne : Piper, et les autres dans voices.rs) et annonce de l'heure.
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

/// L'heure dans la langue de la voix (malgache, sinon français).
pub fn heure(voice: &str, h: u8, m: u8) -> String {
    if crate::voices::is_malagasy(voice) { crate::malagasy::heure(h, m) } else { heure_fr(h, m) }
}

const DEFAULT_TEXT: &str = "{station}, il est {heure}.";

pub fn render_text(tpl: &str, voice: &str, station: &str, h: u8, m: u8) -> String {
    let tpl = match tpl.trim() {
        // texte jamais changé et voix malgache : la phrase aussi est en malgache
        "" | DEFAULT_TEXT if crate::voices::is_malagasy(voice) => "{station}, {heure} izao.",
        "" => DEFAULT_TEXT,
        t => t,
    };
    let tpl = crate::studio::expand_dates(tpl, voice, chrono::Local::now().date_naive());
    tpl.replace("{station}", station)
        .replace("{heure}", &heure(voice, h, m))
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
    let text = render_text(&t.voice_text, &t.voice, station, h, m);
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

/// Réglages d'une voix : laquelle, quel locuteur, quelle vitesse.
#[derive(Serialize, serde::Deserialize, Clone, Debug)]
#[serde(default)]
pub struct VoiceOpts {
    /// Clé de la voix, Piper ou autre (vide = voix française par défaut).
    pub voice: String,
    /// Locuteur, pour les voix à plusieurs personnes.
    pub speaker: Option<u32>,
    /// 1 = normal, 1.2 = plus rapide, 0.8 = plus lent.
    pub speed: f32,
    /// Silence entre les phrases (s).
    pub pause: f32,
}

impl Default for VoiceOpts {
    fn default() -> Self {
        Self { voice: String::new(), speaker: None, speed: 1.0, pause: 0.3 }
    }
}

fn venv_python(data_dir: &Path) -> PathBuf {
    let env = data_dir.join("outils").join("piper-venv");
    if cfg!(windows) {
        env.join("Scripts").join("python.exe")
    } else {
        env.join("bin").join("python")
    }
}

/// Synthétise plusieurs phrases d'un coup (la voix n'est chargée qu'une fois).
/// Utilise Piper autonome (téléchargé au premier besoin, sans Python) ; un
/// ancien environnement Python déjà installé sert de secours.
pub fn synthesize(data_dir: &Path, jobs: &[(PathBuf, String)], opts: &VoiceOpts, status: &dyn Fn(&str)) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    let voice_key = if opts.voice.trim().is_empty() { crate::tools::DEFAULT_VOICE } else { opts.voice.trim() };
    if crate::voices::handles(voice_key) {
        return crate::voices::synthesize(data_dir, voice_key, jobs, opts, status);
    }
    if !crate::tools::voice_installed(data_dir, voice_key) {
        status(&format!("téléchargement de la voix {voice_key}…"));
    }
    let model = crate::tools::voice_model(data_dir, voice_key)?;
    let bin = match crate::tools::piper_path(data_dir) {
        Some(b) => Ok(b),
        None => {
            status("installation de la voix de synthèse (une seule fois)…");
            crate::tools::piper(data_dir, false)
        }
    };
    let bin = match bin {
        Ok(b) => b,
        Err(e) if venv_python(data_dir).exists() => {
            tracing::warn!("Piper autonome indisponible ({e:#}) : ancienne installation Python utilisée");
            return synthesize_python(data_dir, jobs, &model, opts, status);
        }
        Err(e) => return Err(e),
    };
    status(&format!("synthèse de {} texte(s)…", jobs.len()));
    let pdir = bin.parent().map(Path::to_path_buf).unwrap_or_default();
    let tmp = data_dir.join("outils").join("piper-sortie");
    std::fs::create_dir_all(&tmp)?;
    let mut cmd = std::process::Command::new(&bin);
    let config = crate::tools::voice_config(data_dir, voice_key)?;
    cmd.arg("--model")
        .arg(&model)
        .arg("--config")
        .arg(&config)
        .arg("--json-input")
        .arg("--output_dir")
        .arg(&tmp)
        .args(["--length_scale", &format!("{:.3}", 1.0 / opts.speed.clamp(0.5, 2.0))])
        .args(["--sentence_silence", &format!("{:.2}", opts.pause.clamp(0.0, 3.0))])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    if let Some(sp) = opts.speaker {
        cmd.args(["--speaker", &sp.to_string()]);
    }
    let espeak = pdir.join("espeak-ng-data");
    if espeak.exists() {
        cmd.arg("--espeak_data").arg(&espeak);
    }
    if cfg!(target_os = "linux") {
        cmd.env("LD_LIBRARY_PATH", &pdir);
    } else if cfg!(target_os = "macos") {
        cmd.env("DYLD_LIBRARY_PATH", &pdir);
    }
    let mut child = crate::tools::quiet(&mut cmd).spawn().context("lancement de Piper")?;
    {
        use std::io::Write;
        let mut stdin = child.stdin.take().context("Piper")?;
        for (out, text) in jobs {
            let _ = std::fs::remove_file(out);
            let line = serde_json::json!({ "text": text.replace('\n', " "), "output_file": out });
            writeln!(stdin, "{line}")?;
        }
    }
    let out = child.wait_with_output()?;
    let missing = jobs.iter().filter(|(p, _)| !p.exists()).count();
    if !out.status.success() || missing > 0 {
        let err = String::from_utf8_lossy(&out.stderr);
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("erreur inconnue");
        anyhow::bail!("synthèse vocale : {missing} fichier(s) non créé(s) — {last}");
    }
    Ok(())
}

fn synthesize_python(data_dir: &Path, jobs: &[(PathBuf, String)], model: &Path, opts: &VoiceOpts, status: &dyn Fn(&str)) -> Result<()> {
    let py = venv_python(data_dir);
    let list = data_dir.join("outils").join("piper-taches.json");
    let js: Vec<(String, String)> = jobs.iter().map(|(p, t)| (p.to_string_lossy().to_string(), t.clone())).collect();
    std::fs::write(&list, serde_json::to_string(&js)?)?;
    let script = r#"
import json, sys, wave, os
from piper import PiperVoice
voice = PiperVoice.load(sys.argv[1])
cfg = None
try:
    from piper import SynthesisConfig
    cfg = SynthesisConfig(length_scale=float(sys.argv[3]), speaker_id=(int(sys.argv[4]) if sys.argv[4] else None))
except Exception:
    pass
jobs = json.load(open(sys.argv[2], encoding="utf-8"))
for out, text in jobs:
    tmp = out + ".part"
    with wave.open(tmp, "wb") as w:
        if cfg is not None:
            voice.synthesize_wav(text, w, syn_config=cfg)
        else:
            voice.synthesize_wav(text, w)
    os.replace(tmp, out)
"#;
    status(&format!("synthèse de {} texte(s)…", jobs.len()));
    let mut cmd = std::process::Command::new(&py);
    cmd.arg("-c")
        .arg(script)
        .arg(model)
        .arg(&list)
        .arg(format!("{:.3}", 1.0 / opts.speed.clamp(0.5, 2.0)))
        .arg(opts.speaker.map(|s| s.to_string()).unwrap_or_default());
    let out = crate::tools::quiet(&mut cmd).output()?;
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
        .map(|(h, m)| (generated_file(app, h, m), render_text(&t.voice_text, &t.voice, &s.station_name, h, m)))
        .collect();
    let db = app.db.clone();
    let st = move |msg: &str| db.kv_set("annonces.etat", msg);
    st("préparation…");
    let opts = VoiceOpts { voice: t.voice.clone(), speaker: t.speaker, speed: t.speed, pause: 0.25 };
    synthesize(&app.data_dir, &jobs, &opts, &st)?;
    // Habillage : effet avant la voix (bips, carillon…) et/ou fond musical
    if !t.chime.is_empty() || !t.bed.is_empty() {
        st("habillage des annonces…");
        for (p, _) in &jobs {
            crate::studio::dress_file(p, &t.chime, &t.bed, t.bed_variation)?;
        }
    }
    let cat = crate::library::category_for(&app.db, &t.category, &crate::models::ItemKind::Voice);
    // (les fichiers viennent d'être refaits : ils prennent la catégorie actuelle)
    for (p, _) in &jobs {
        let _ = crate::library::set_file_category(&app.db, p, &cat);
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
        assert_eq!(render_text("{station}, il est {heure}.", "", "Ma Radio", 9, 5), "Ma Radio, il est 9 heures 5.");
        assert_eq!(render_text("{station}, il est {heure}.", "mgvoca", "Ma Radio", 9, 30), "Ma Radio, sivy ora sy sasany maraina izao.");
    }
}
