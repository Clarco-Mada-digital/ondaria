//! Studio : jingles, annonces, promos et messages fabriqués à partir d'un
//! texte. La voix de synthèse est posée sur un fond musical (généré par le
//! synthé intégré ou pris dans vos fichiers), qui baisse automatiquement
//! pendant qu'elle parle, avec un effet au début et/ou à la fin.

use crate::app::App;
use crate::audio::synth;
use crate::models::{ItemKind, K_CREATIONS};
use crate::voice::VoiceOpts;
use anyhow::{Context, Result};
use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

const RATE: u32 = synth::RATE;

/// Habillage sonore d'un texte.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct MixOpts {
    /// « » = aucun, « synth:douce » = fond généré, sinon chemin d'un fichier.
    pub bed: String,
    pub bed_variation: u32,
    /// Niveau du fond quand personne ne parle (dB).
    pub bed_db: f32,
    /// Niveau du fond sous la voix (dB).
    pub duck_db: f32,
    /// Musique seule avant la voix, et après (s).
    pub pre_s: f32,
    pub post_s: f32,
    /// Effet au début / à la fin (« whoosh », « ding »… vide = aucun).
    pub fx_start: String,
    pub fx_end: String,
    /// Volume de la voix (dB).
    pub voice_db: f32,
}

impl Default for MixOpts {
    fn default() -> Self {
        Self {
            bed: String::new(),
            bed_variation: 0,
            bed_db: -3.0,
            duck_db: -15.0,
            pre_s: 1.5,
            post_s: 2.0,
            fx_start: String::new(),
            fx_end: String::new(),
            voice_db: 0.0,
        }
    }
}

/// Une création du Studio (enregistrée et versionnée comme le reste).
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Creation {
    pub id: String,
    pub name: String,
    pub color: String,
    pub text: String,
    pub voice: VoiceOpts,
    pub mix: MixOpts,
    /// Type de l'élément à l'antenne, et catégorie dans la bibliothèque.
    pub kind: ItemKind,
    pub category: String,
    /// Refaire chaque jour (textes avec {date}, {jour}…).
    pub daily: bool,
    /// Résultat du dernier rendu.
    pub file: String,
    pub rendered_at: String,
    pub duration: f32,
    pub spoken: String,
}

impl Default for Creation {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Nouvelle création".into(),
            color: "#7c6cf0".into(),
            text: String::new(),
            voice: VoiceOpts::default(),
            mix: MixOpts { bed: "synth:pop".into(), fx_start: "whoosh".into(), ..Default::default() },
            kind: ItemKind::Jingle,
            category: String::new(),
            daily: false,
            file: String::new(),
            rendered_at: String::new(),
            duration: 0.0,
            spoken: String::new(),
        }
    }
}

// ------------------------------------------------------------------ Textes

const JOURS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
const MOIS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// « mardi 1er décembre 2026 »
pub fn date_fr(d: NaiveDate) -> String {
    let day = if d.day() == 1 { "1er".to_string() } else { d.day().to_string() };
    format!("{} {day} {} {}", JOURS[d.weekday().num_days_from_monday() as usize], MOIS[d.month0() as usize], d.year())
}

/// {date}, {jour}, {demain}, {mois}, {annee}
pub fn expand_dates(t: &str, voice: &str, d: NaiveDate) -> String {
    let tomorrow = d.succ_opt().unwrap_or(d);
    if crate::voices::is_malagasy(voice) {
        use crate::malagasy as mg;
        return t
            .replace("{date}", &mg::date(d))
            .replace("{jour}", mg::day_name(d))
            .replace("{demain}", mg::day_name(tomorrow))
            .replace("{mois}", mg::month_name(d))
            .replace("{annee}", &d.year().to_string());
    }
    t.replace("{date}", &date_fr(d))
        .replace("{jour}", JOURS[d.weekday().num_days_from_monday() as usize])
        .replace("{demain}", JOURS[tomorrow.weekday().num_days_from_monday() as usize])
        .replace("{mois}", MOIS[d.month0() as usize])
        .replace("{annee}", &d.year().to_string())
}

/// Toutes les variables : station, slogan, site, heure, dates.
pub fn expand(app: &App, t: &str, voice: &str) -> String {
    use chrono::Timelike;
    let s = app.settings();
    let now = chrono::Local::now();
    let t = expand_dates(t, voice, now.date_naive());
    t.replace("{station}", &s.station_name)
        .replace("{slogan}", &s.station_slogan)
        .replace("{site}", &s.station_url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').replace('/', " "))
        .replace("{heure}", &crate::voice::heure(voice, now.hour() as u8, now.minute() as u8))
}

pub fn uses_date(t: &str) -> bool {
    ["{date}", "{jour}", "{demain}", "{mois}", "{annee}", "{heure}"].iter().any(|v| t.contains(v))
}

// ------------------------------------------------------------------ Audio

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// Lit un fichier audio (n'importe quel format) en stéréo 44,1 kHz, au plus `max_s` secondes.
pub fn read_audio(p: &Path, max_s: f32) -> Result<Vec<f32>> {
    let mut d = crate::audio::decoder::Decoder::open(p, RATE).with_context(|| format!("lecture de {}", p.display()))?;
    let max = (max_s * RATE as f32) as usize * 2;
    let mut out = Vec::new();
    let mut buf = vec![0.0f32; 8192];
    while out.len() < max {
        let n = d.read(&mut buf);
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n * 2]);
    }
    out.truncate(max);
    Ok(out)
}

/// WAV 16 bits stéréo 44,1 kHz (écriture dans un fichier temporaire puis renommage).
pub fn write_wav(p: &Path, x: &[f32]) -> Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension("wav.part");
    let mut f = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
    let data_len = (x.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&RATE.to_le_bytes())?;
    f.write_all(&(RATE * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for v in x {
        f.write_all(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    f.flush()?;
    drop(f);
    std::fs::rename(tmp, p)?;
    Ok(())
}

fn fx_audio(id: &str) -> Vec<f32> {
    if id.is_empty() {
        vec![]
    } else if Path::new(id).is_file() {
        read_audio(Path::new(id), 15.0).unwrap_or_default()
    } else {
        synth::effect(id)
    }
}

fn bed_audio(bed: &str, variation: u32, dur: f32) -> Result<Vec<f32>> {
    let need = (dur * RATE as f32) as usize * 2;
    if let Some(style) = bed.strip_prefix("synth:") {
        let mut b = synth::bed(style, dur, variation);
        b.resize(need, 0.0);
        return Ok(b);
    }
    let src = read_audio(Path::new(bed), dur + 1.0)?;
    anyhow::ensure!(!src.is_empty(), "fond musical vide");
    // trop court : on le fait tourner en boucle
    Ok(src.iter().cycle().take(need).copied().collect())
}

/// Le mixage : [effet de début] [fond seul] voix (fond baissé) [fond seul, fondu] [effet de fin].
pub fn produce(voice: &[f32], m: &MixOpts) -> Result<Vec<f32>> {
    let sr = RATE as f32;
    let has_bed = !m.bed.is_empty();
    let fx1 = fx_audio(&m.fx_start);
    let fx2 = fx_audio(&m.fx_end);
    let voice_len = voice.len() as f32 / 2.0 / sr;
    let fx1_len = fx1.len() as f32 / 2.0 / sr;
    let fx2_len = fx2.len() as f32 / 2.0 / sr;
    let has_voice = voice_len > 0.05;
    let v_start = if has_bed { m.pre_s.max(0.0) } else { 0.0 }.max(if fx1.is_empty() { 0.0 } else { fx1_len * 0.55 });
    let v_end = v_start + voice_len;
    let fx2_at = if fx2.is_empty() { v_end } else { v_end + 0.05 };
    let mut total = v_end.max(fx1_len);
    if has_bed {
        total = total.max(v_end + m.post_s.max(0.3));
    }
    total = total.max(fx2_at + fx2_len);
    let n = (total * sr) as usize;
    let mut out = vec![0.0f32; n * 2];
    if has_bed {
        let bed = bed_audio(&m.bed, m.bed_variation, total)?;
        let (full, low) = (db(m.bed_db), db(m.duck_db));
        let ramp = 0.35;
        let fade_out = m.post_s.clamp(0.3, 2.5);
        for i in 0..n {
            let t = i as f32 / sr;
            // le fond baisse un peu avant que la voix commence et remonte après
            let duck = if !has_voice || t < v_start - ramp {
                0.0
            } else if t < v_start {
                (t - (v_start - ramp)) / ramp
            } else if t < v_end + 0.15 {
                1.0
            } else if t < v_end + 0.15 + ramp * 2.0 {
                1.0 - (t - v_end - 0.15) / (ramp * 2.0)
            } else {
                0.0
            };
            let mut g = full + (low - full) * duck;
            if t < 0.05 {
                g *= t / 0.05;
            }
            if t > total - fade_out {
                g *= ((total - t) / fade_out).max(0.0).powf(1.5);
            }
            out[i * 2] += bed[i * 2] * g;
            out[i * 2 + 1] += bed[i * 2 + 1] * g;
        }
    }
    let add = |out: &mut Vec<f32>, x: &[f32], at: f32, g: f32| {
        let o = (at * sr) as usize * 2;
        for (k, v) in x.iter().enumerate() {
            if let Some(s) = out.get_mut(o + k) {
                *s += v * g;
            }
        }
    };
    add(&mut out, &fx1, 0.0, 0.8);
    add(&mut out, voice, v_start, db(m.voice_db));
    add(&mut out, &fx2, fx2_at, 0.8);
    // crête à -1 dBFS
    let peak = out.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if peak > 1e-6 {
        let g = 0.89 / peak;
        out.iter_mut().for_each(|v| *v *= g);
    }
    Ok(out)
}

/// Habille un fichier existant (annonce de l'heure) : effet avant, fond dessous.
pub fn dress_file(p: &Path, chime: &str, bed: &str, variation: u32) -> Result<()> {
    let voice = read_audio(p, 120.0)?;
    let m = MixOpts { bed: bed.to_string(), bed_variation: variation, fx_start: chime.to_string(), pre_s: 0.8, post_s: 1.2, duck_db: -18.0, ..Default::default() };
    let out = produce(&voice, &m)?;
    write_wav(p, &out)
}

fn synth_text(app: &App, text: &str, v: &VoiceOpts, tag: &str) -> Result<Vec<f32>> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let tmp = app.data_dir.join("studio").join(".voix").join(format!("{tag}-{}.wav", crate::rules::rand_u64() % 1_000_000));
    std::fs::create_dir_all(tmp.parent().unwrap())?;
    crate::voice::synthesize(&app.data_dir, &[(tmp.clone(), text.to_string())], v, &|_| {})?;
    let x = read_audio(&tmp, 600.0);
    let _ = std::fs::remove_file(&tmp);
    x
}

fn slug(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let s = s.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
    if s.is_empty() { "creation".into() } else { s.chars().take(40).collect() }
}

pub fn studio_dir(app: &App) -> PathBuf {
    app.data_dir.join("studio")
}

/// Fabrique (ou refait) une création : fichier WAV ajouté à la bibliothèque.
pub fn render(app: &App, c: &Creation) -> Result<Creation> {
    anyhow::ensure!(!c.text.trim().is_empty() || !c.mix.bed.is_empty() || !c.mix.fx_start.is_empty(), "rien à fabriquer : écrivez un texte ou choisissez un fond");
    let spoken = expand(app, &c.text, &c.voice.voice);
    let voice = synth_text(app, &spoken, &c.voice, &c.id)?;
    let out = produce(&voice, &c.mix)?;
    let path = studio_dir(app).join(format!("{}-{}.wav", slug(&c.name), c.id));
    // ancien fichier (renommé) : on le retire
    if !c.file.is_empty() && Path::new(&c.file) != path && Path::new(&c.file).starts_with(studio_dir(app)) {
        let _ = std::fs::remove_file(&c.file);
    }
    write_wav(&path, &out)?;
    let ps = path.to_string_lossy().to_string();
    let id = crate::library::ensure_file(&app.db, &path, None)?;
    let cat = crate::library::category_for(&app.db, &c.category, &c.kind);
    let _ = app.db.with(|db| {
        db.execute(
            "UPDATE tracks SET category=?1, title=?2, artist=?3 WHERE id=?4",
            rusqlite::params![cat, c.name, app.settings().station_name, id],
        )
    });
    app.wake_analyzer();
    let mut n = c.clone();
    n.file = ps;
    n.rendered_at = crate::db::now_str();
    n.duration = out.len() as f32 / 2.0 / RATE as f32;
    n.spoken = spoken;
    Ok(n)
}

/// Rend une création et l'enregistre.
pub fn render_and_save(app: &App, id: &str, author: &str) -> Result<Creation> {
    let c: Creation = app.db.doc_get_typed(K_CREATIONS, id).context("création introuvable")?;
    let n = render(app, &c)?;
    app.db.doc_put_typed(K_CREATIONS, id, &n, author)?;
    Ok(n)
}

/// Chaque jour, refait les créations « du jour » (textes avec la date…).
pub fn daily(app: &App) {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let list: Vec<Creation> = app.db.doc_list_typed(K_CREATIONS);
    for c in list.into_iter().filter(|c| c.daily && !c.rendered_at.starts_with(&today)) {
        match render_and_save(app, &c.id, "automate") {
            Ok(_) => tracing::info!("studio : « {} » refait pour aujourd'hui", c.name),
            Err(e) => app.alert(format!("⚠️ Studio : « {} » n'a pas pu être refait : {e:#}", c.name), false),
        }
    }
    // L'annonce de l'heure qui cite la date est refaite elle aussi
    let t = app.settings().time_announce;
    if t.enabled && t.use_voice && uses_date(&t.voice_text.replace("{heure}", "")) && app.db.kv_get("annonces.jour").as_deref() != Some(today.as_str()) {
        app.db.kv_set("annonces.jour", &today);
        if let Err(e) = crate::voice::generate_all(app) {
            tracing::warn!("annonces de l'heure : {e:#}");
        }
    }
}

/// Annonce express : un texte, dit tout de suite (ou après le titre en cours).
pub fn express(app: &App, text: &str, v: &VoiceOpts, m: &MixOpts) -> Result<PathBuf> {
    let dir = studio_dir(app).join("express");
    std::fs::create_dir_all(&dir)?;
    // ménage : on ne garde pas les annonces express plus d'un jour (ni dans la bibliothèque)
    for p in files_in(&dir) {
        if std::fs::metadata(&p).and_then(|m| m.modified()).map(|t| t.elapsed().map(|d| d.as_secs() > 86400).unwrap_or(false)).unwrap_or(false) {
            delete_file(app, &p);
        }
    }
    let spoken = expand(app, text, &v.voice);
    let voice = synth_text(app, &spoken, v, "express")?;
    let out = produce(&voice, m)?;
    let p = dir.join(format!("express-{}.wav", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    write_wav(&p, &out)?;
    let cat = crate::library::category_for(&app.db, "", &ItemKind::Voice);
    let _ = crate::library::set_file_category(&app.db, &p, &cat);
    Ok(p)
}

/// Fait dire un texte à l'antenne : « overlay » (par-dessus, musique baissée),
/// « now » (maintenant) ou « next » (après le titre en cours).
pub fn say_on_air(app: &App, text: &str, v: &VoiceOpts, m: &MixOpts, mode: &str, duck_db: f32) -> Result<PathBuf> {
    use crate::audio::engine::Cmd;
    let p = express(app, text, v, m)?;
    let s = app.settings();
    let mut it = crate::planner::item_from_path(app, &p.to_string_lossy(), ItemKind::Voice, "Annonce express", &s).context("annonce introuvable")?;
    it.title = text.chars().take(60).collect();
    it.no_crossfade = true;
    match mode {
        "now" => app.engine.send(Cmd::PlayNow { items: vec![it], fade: 1.0 }),
        "next" => app.engine.send(Cmd::InsertNext(vec![it])),
        _ => app.engine.send(Cmd::Overlay { item: it, duck_db }),
    }
    Ok(p)
}

/// Écoute d'un fond, d'un effet ou d'une voix seule, avant de fabriquer.
pub fn preview(app: &App, what: &str, variation: u32, text: &str, v: &VoiceOpts) -> Result<PathBuf> {
    let dir = studio_dir(app).join(".apercus");
    std::fs::create_dir_all(&dir)?;
    // les essais d'écoute ne servent qu'un moment : effacés au bout d'un jour
    remove_older_than(&dir, 86400);
    remove_older_than(&studio_dir(app).join(".voix"), 3600);
    let (name, audio) = if let Some(style) = what.strip_prefix("synth:") {
        (format!("fond-{}-{variation}.wav", slug(style)), synth::bed(style, 20.0, variation))
    } else if let Some(fx) = what.strip_prefix("fx:") {
        (format!("effet-{}.wav", slug(fx)), synth::effect(fx))
    } else {
        let t = match text.trim() {
            "" if crate::voices::is_malagasy(&v.voice) => "Miarahaba anao, mihaino ny {station} ianao.",
            "" => "Bonjour, vous écoutez {station}. Bonne écoute !",
            _ => text,
        };
        let key = format!("voix-{}-{}-{}.wav", slug(&v.voice), v.speaker.unwrap_or(0), crate::rules::rand_u64() % 100000);
        let x = synth_text(app, &expand(app, t, &v.voice), v, "apercu")?;
        (key, x)
    };
    let p = dir.join(name);
    if !p.exists() || what.is_empty() || !(what.starts_with("synth:") || what.starts_with("fx:")) {
        write_wav(&p, &audio)?;
    }
    Ok(p)
}

// ------------------------------------------------------------------ Ménage

fn remove_older_than(dir: &Path, secs: u64) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let old = e.metadata().and_then(|m| m.modified()).map(|t| t.elapsed().map(|d| d.as_secs() > secs).unwrap_or(false)).unwrap_or(false);
            if old && e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect()).unwrap_or_default()
}

fn size_of(files: &[PathBuf]) -> u64 {
    files.iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum()
}

/// Retire un fichier de la bibliothèque (il n'existe plus).
fn forget(app: &App, p: &Path) {
    let ps = p.to_string_lossy().to_string();
    let _ = app.db.with(|c| c.execute("DELETE FROM tracks WHERE path=?1", [&ps]));
}

fn delete_file(app: &App, p: &Path) -> u64 {
    let n = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    if std::fs::remove_file(p).is_ok() {
        forget(app, p);
        n
    } else {
        0
    }
}

/// Fichiers des créations qui n'appartiennent plus à aucune création.
fn orphans(app: &App) -> Vec<PathBuf> {
    let used: Vec<String> = app.db.doc_list_typed::<Creation>(K_CREATIONS).into_iter().map(|c| c.file).collect();
    files_in(&studio_dir(app)).into_iter().filter(|p| !used.iter().any(|u| Path::new(u) == p.as_path())).collect()
}

#[derive(Serialize)]
pub struct Usage {
    pub id: &'static str,
    pub label: &'static str,
    pub desc: &'static str,
    pub count: usize,
    pub bytes: u64,
    /// Peut être vidé d'un clic
    pub clean: bool,
}

/// Place occupée par le Studio, par type de fichier.
pub fn usage(app: &App) -> Vec<Usage> {
    let all = files_in(&studio_dir(app));
    let orph = orphans(app);
    let used: Vec<PathBuf> = all.iter().filter(|p| !orph.contains(p)).cloned().collect();
    let mut previews = files_in(&studio_dir(app).join(".apercus"));
    previews.extend(files_in(&studio_dir(app).join(".voix")));
    let express = files_in(&studio_dir(app).join("express"));
    let hours = files_in(&crate::voice::generated_dir(app));
    let u = |id, label, desc, f: &[PathBuf], clean| Usage { id, label, desc, count: f.len(), bytes: size_of(f), clean };
    vec![
        u("creations", "Créations", "les fichiers de vos créations (un par création ; les créations « du jour » remplacent leur fichier chaque jour)", &used, false),
        u("orphelins", "Fichiers sans création", "créations supprimées dont le fichier a été gardé", &orph, true),
        u("apercus", "Essais d'écoute", "voix et fonds écoutés avant de fabriquer (effacés tout seuls au bout d'un jour)", &previews, true),
        u("express", "Annonces express", "déjà dites à l'antenne (effacées toutes seules au bout d'un jour)", &express, true),
        u("heure", "Annonces de l'heure", "refaites à chaque génération", &hours, false),
    ]
}

/// Vide une catégorie de fichiers. Retourne (nombre, octets libérés).
pub fn clean(app: &App, what: &str) -> Result<(usize, u64)> {
    let files = match what {
        "orphelins" => orphans(app),
        "apercus" => {
            let mut v = files_in(&studio_dir(app).join(".apercus"));
            v.extend(files_in(&studio_dir(app).join(".voix")));
            v
        }
        "express" => files_in(&studio_dir(app).join("express")),
        _ => anyhow::bail!("rien à vider ici"),
    };
    let mut freed = 0;
    for p in &files {
        freed += delete_file(app, p);
    }
    Ok((files.len(), freed))
}

/// Où un fichier est encore utilisé (cartwall, automatisations, horloges…).
pub fn references(app: &App, file: &str) -> Vec<String> {
    if file.is_empty() {
        return vec![];
    }
    let needle = serde_json::to_string(file).unwrap_or_default();
    let names = [
        (crate::models::K_CARTWALL, "Cartwall"),
        (crate::models::K_EVENTS, "Automatisation"),
        (crate::models::K_CLOCKS, "Horloge"),
        (crate::models::K_CAMPAIGNS, "Campagne pub"),
        (crate::models::K_SOURCES, "Source"),
    ];
    let mut out = vec![];
    for (kind, label) in names {
        for d in app.db.doc_list(kind).unwrap_or_default() {
            if d.to_string().contains(&needle) {
                out.push(format!("{label} « {} »", d["name"].as_str().unwrap_or("?")));
            }
        }
    }
    if serde_json::to_string(&app.settings().time_announce).unwrap_or_default().contains(&needle) {
        out.push("Annonce de l'heure".into());
    }
    out
}

/// Rattrapage : range dans leur catégorie les fichiers fabriqués par Ondaria
/// qui n'en ont pas encore (créations, annonces de l'heure, annonces express).
pub fn tag_all(app: &App) {
    for c in app.db.doc_list_typed::<Creation>(K_CREATIONS) {
        let p = Path::new(&c.file);
        if !c.file.is_empty() && p.exists() {
            let cat = crate::library::category_for(&app.db, &c.category, &c.kind);
            let ps = c.file.clone();
            let _ = app.db.with(|db| db.execute("UPDATE tracks SET category=?1 WHERE path=?2 AND category=''", rusqlite::params![cat, ps]));
        }
    }
    let t = app.settings().time_announce;
    let voice = crate::library::category_for(&app.db, &t.category, &ItemKind::Voice);
    let _ = crate::library::tag_dir(&app.db, &crate::voice::generated_dir(app), false, &voice, None);
    let express = crate::library::category_for(&app.db, "", &ItemKind::Voice);
    let _ = crate::library::tag_dir(&app.db, &studio_dir(app).join("express"), false, &express, None);
}

/// Supprime une création, et son fichier si demandé (retiré aussi de la bibliothèque).
pub fn delete_creation(app: &App, id: &str, with_file: bool, author: &str) -> Result<u64> {
    let c: Creation = app.db.doc_get_typed(K_CREATIONS, id).context("création introuvable")?;
    app.db.doc_delete(K_CREATIONS, id, author)?;
    let p = Path::new(&c.file);
    if with_file && !c.file.is_empty() && p.starts_with(studio_dir(app)) {
        return Ok(delete_file(app, p));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(date_fr(d), "mardi 1er décembre 2026");
        assert_eq!(expand_dates("{jour}, demain {demain}", "", d), "mardi, demain mercredi");
    }
    #[test]
    fn fichier_refait_plus_long_joue_en_entier() {
        // Une annonce de 2 s, analysée (fin calée à 1,8 s), puis refaite avec bips + musique
        let dir = std::env::temp_dir().join(format!("ondaria-refait-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = crate::db::Db::open(&dir.join("t.db")).unwrap();
        let p = dir.join("14h00.wav");
        let tone = |secs: f32| -> Vec<f32> { (0..(secs * RATE as f32) as usize).flat_map(|i| { let v = (i as f32 * 0.05).sin() * 0.4; [v, v] }).collect() };
        write_wav(&p, &tone(2.0)).unwrap();
        let id = crate::library::ensure_file(&db, &p, None).unwrap();
        db.with(|c| c.execute("UPDATE tracks SET analyzed=1, cue_out=1.8, mix_point=1.5 WHERE id=?1", [id])).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100)); // date de modification différente
        let voice = tone(2.0);
        let m = MixOpts { bed: "synth:douce".into(), fx_start: "bip".into(), pre_s: 0.8, post_s: 1.2, ..Default::default() };
        write_wav(&p, &produce(&voice, &m).unwrap()).unwrap();
        crate::library::ensure_file(&db, &p, None).unwrap();
        let t = crate::library::get_track(&db, id).unwrap();
        assert!(t.duration > 5.0, "durée {}", t.duration);
        assert!((t.cue_out - t.duration).abs() < 0.01 && t.mix_point == 0.0, "calage gardé : fin {} sur {}", t.cue_out, t.duration);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mixage() {
        // 2 s de « voix » sur un fond généré, avec effets
        let voice: Vec<f32> = (0..RATE as usize * 2).flat_map(|i| { let v = (i as f32 * 0.05).sin() * 0.5; [v, v] }).collect();
        let m = MixOpts { bed: "synth:pop".into(), fx_start: "whoosh".into(), fx_end: "ding".into(), ..Default::default() };
        let out = produce(&voice, &m).unwrap();
        let secs = out.len() as f32 / 2.0 / RATE as f32;
        assert!(secs > 5.0 && secs < 9.0, "{secs}");
        assert!(out.iter().all(|v| v.abs() <= 0.9));
        let p = std::env::temp_dir().join(format!("ondaria-mix-{}.wav", crate::rules::rand_u64()));
        write_wav(&p, &out).unwrap();
        let back = read_audio(&p, 60.0).unwrap();
        assert!((back.len() as i64 - out.len() as i64).abs() < 4096);
        let _ = std::fs::remove_file(p);
    }
}
