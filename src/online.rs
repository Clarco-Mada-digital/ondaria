//! Recherche en ligne depuis l'antenne : on cherche un titre sur YouTube,
//! SoundCloud… (via yt-dlp), on le télécharge, puis il passe depuis le disque.
//!
//! Les fichiers vont dans un cache temporaire (`cache/en-ligne`), effacé au
//! bout de quelques jours, sauf si l'on choisit d'en garder une copie.
//! Ils sont exclus de la rotation : l'automate ne les diffuse pas de lui-même.

use crate::app::App;
use anyhow::{Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub id: String,
    pub title: String,
    pub uploader: String,
    pub duration: Option<f64>,
    pub url: String,
    pub thumbnail: String,
    /// En direct : se relaie (voir live.rs), ne se télécharge pas.
    pub live: bool,
}

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("en-ligne")
}

/// Sites interrogeables : préfixe de recherche de yt-dlp.
fn prefix(site: &str) -> &'static str {
    match site {
        "soundcloud" => "scsearch",
        "youtube_music" => "ytsearch", // même moteur, filtre par mots-clés côté utilisateur
        _ => "ytsearch",
    }
}

pub fn search(data_dir: &Path, q: &str, site: &str, n: u32) -> Result<Vec<Hit>> {
    let q = q.trim();
    anyhow::ensure!(!q.is_empty(), "tapez ce que vous cherchez");
    // Un lien collé tel quel : on l'examine directement
    let target = if q.starts_with("https://") || q.starts_with("http://") {
        crate::links::check_url(q)?;
        q.to_string()
    } else {
        format!("{}{}:{}", prefix(site), n.clamp(1, 30), q.replace(['\n', '\r'], " "))
    };
    let out = crate::links::ytdlp(data_dir, &target)?
        .args(["--flat-playlist", "-J", "--playlist-end", "30", "--"])
        .arg(&target)
        .output()
        .context("lancement de yt-dlp")?;
    if !out.status.success() && out.stdout.is_empty() {
        anyhow::bail!("{}", crate::links::ytdlp_error(&out.stderr));
    }
    let v: Value = serde_json::from_slice(&out.stdout).context("réponse illisible de yt-dlp")?;
    let entries = match v["entries"].as_array() {
        Some(e) => e.clone(),
        None => vec![v],
    };
    let mut hits = vec![];
    for e in entries {
        let id = e["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        let url = e["webpage_url"].as_str().or(e["url"].as_str()).map(String::from).unwrap_or_default();
        let url = if url.starts_with("http") { url } else if site == "soundcloud" { continue } else { format!("https://www.youtube.com/watch?v={id}") };
        let thumbnail = e["thumbnail"]
            .as_str()
            .map(String::from)
            .or_else(|| e["thumbnails"].as_array().and_then(|t| t.iter().rev().find_map(|x| x["url"].as_str().map(String::from))))
            .unwrap_or_default();
        // pas de premières à venir : rien à télécharger
        if e["live_status"] == "is_upcoming" {
            continue;
        }
        hits.push(Hit {
            id,
            title: e["title"].as_str().unwrap_or("").to_string(),
            uploader: e["uploader"].as_str().or(e["channel"].as_str()).unwrap_or("").to_string(),
            duration: e["duration"].as_f64(),
            url,
            thumbnail,
            live: e["live_status"] == "is_live" || e["is_live"] == true,
        });
    }
    Ok(hits)
}

// ------------------------------------------------------------------ Téléchargements

#[derive(Serialize, Clone, Debug)]
pub struct Job {
    pub id: String,
    pub url: String,
    pub title: String,
    /// « downloading », « done », « error »
    pub state: String,
    pub message: String,
    pub path: String,
    /// Que faire une fois prêt : « queue », « next », « now », « none »
    pub mode: String,
    pub at: String,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

pub fn jobs() -> Vec<Job> {
    JOBS.lock().clone()
}

fn update(id: &str, f: impl FnOnce(&mut Job)) {
    if let Some(j) = JOBS.lock().iter_mut().find(|j| j.id == id) {
        f(j);
    }
}

/// Lance le téléchargement en arrière-plan. `ready` reçoit le chemin du fichier.
pub fn start(app: std::sync::Arc<App>, url: String, title: String, mode: String, ready: impl FnOnce(&App, &str, &str) + Send + 'static) -> Result<Job> {
    crate::links::check_url(&url)?;
    let mut jobs = JOBS.lock();
    if let Some(j) = jobs.iter().find(|j| j.url == url && j.state == "downloading") {
        return Ok(j.clone());
    }
    let job = Job { id: crate::db::new_id(), url: url.clone(), title, state: "downloading".into(), message: "téléchargement…".into(), path: String::new(), mode, at: crate::db::now_str() };
    jobs.insert(0, job.clone());
    jobs.truncate(30);
    drop(jobs);
    let id = job.id.clone();
    let mode = job.mode.clone();
    std::thread::Builder::new().name("ondaria-en-ligne".into()).spawn(move || match download(&app, &url) {
        Ok(p) => {
            let ps = p.to_string_lossy().to_string();
            update(&id, |j| {
                j.state = "done".into();
                j.message = "prêt".into();
                j.path = ps.clone();
            });
            ready(&app, &ps, &mode);
        }
        Err(e) => {
            tracing::warn!("recherche en ligne : {url} : {e:#}");
            update(&id, |j| {
                j.state = "error".into();
                j.message = format!("{e:#}");
            });
        }
    })?;
    Ok(job)
}

fn download(app: &App, url: &str) -> Result<PathBuf> {
    let d = dir(&app.data_dir);
    std::fs::create_dir_all(&d)?;
    let before: std::collections::HashSet<PathBuf> = crate::rules::list_files(&d, false).into_iter().collect();
    let mut cmd = crate::links::ytdlp(&app.data_dir, url)?;
    // L'identifiant d'abord (pour retrouver un fichier déjà téléchargé), puis le chemin final
    cmd.args(["--no-progress", "--no-playlist", "--no-simulate", "--print", "before_dl:%(id)s", "--print", "after_move:filepath"])
        .args(["-o", &d.join("%(title).90B [%(id)s].%(ext)s").to_string_lossy()]);
    if crate::tools::which("ffmpeg").is_some() {
        cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "2"]);
    } else {
        cmd.args(["-f", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/bestaudio"]);
    }
    let out = cmd.arg("--").arg(url).output().context("lancement de yt-dlp")?;
    if !out.status.success() {
        anyhow::bail!("{}", crate::links::ytdlp_error(&out.stderr));
    }
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let lines: Vec<&str> = stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let vid = lines.first().filter(|l| !l.contains(['/', '\\'])).map(|s| format!("[{s}]"));
    let files = crate::rules::list_files(&d, false);
    let path = lines
        .iter()
        .rev()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .or_else(|| files.iter().find(|p| !before.contains(*p)).cloned())
        // déjà téléchargé auparavant : on le retrouve par son identifiant
        .or_else(|| vid.as_ref().and_then(|v| files.iter().find(|p| p.to_string_lossy().contains(v.as_str())).cloned()))
        .context("fichier téléchargé introuvable")?;
    // la date d'arrivée sert au ménage : on la remet à maintenant (avant
    // l'indexation, qui retient la date du fichier)
    let _ = std::fs::File::options().append(true).open(&path).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    // dans la bibliothèque (pour l'analyse et les fondus), mais hors rotation
    let id = crate::library::ensure_file(&app.db, &path, None)?;
    let _ = app.db.with(|c| c.execute("UPDATE tracks SET enabled=0 WHERE id=?1", [id]));
    app.wake_analyzer();
    Ok(path)
}

// ------------------------------------------------------------------ Fichiers et ménage

#[derive(Serialize, Clone, Debug)]
pub struct CachedFile {
    pub path: String,
    pub name: String,
    pub title: String,
    pub size: u64,
    pub duration: f64,
    pub arrived: String,
    /// Date d'effacement automatique « AAAA-MM-JJ HH:MM »
    pub expires: String,
}

fn arrived(p: &Path) -> std::time::SystemTime {
    std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH)
}

pub fn files(app: &App) -> Vec<CachedFile> {
    let keep = app.settings().online_keep_days.max(1) as i64;
    let mut v: Vec<CachedFile> = crate::rules::list_files(&dir(&app.data_dir), false)
        .into_iter()
        .map(|p| {
            let at = chrono::DateTime::<chrono::Local>::from(arrived(&p));
            let ps = p.to_string_lossy().to_string();
            let t = crate::library::get_track_by_path(&app.db, &ps);
            CachedFile {
                name: p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                title: t.as_ref().map(|t| t.title.clone()).filter(|x| !x.is_empty()).unwrap_or_default(),
                duration: t.map(|t| t.duration).unwrap_or(0.0),
                size: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
                arrived: at.format("%Y-%m-%d %H:%M").to_string(),
                expires: (at + chrono::Duration::days(keep)).format("%Y-%m-%d %H:%M").to_string(),
                path: ps,
            }
        })
        .collect();
    v.sort_by(|a, b| b.arrived.cmp(&a.arrived));
    v
}

pub fn remove(app: &App, path: &Path) -> Result<()> {
    std::fs::remove_file(path)?;
    let ps = path.to_string_lossy().to_string();
    app.db.with(|c| c.execute("DELETE FROM tracks WHERE path=?1", [&ps]))?;
    Ok(())
}

/// Efface les fichiers plus vieux que le délai choisi (sauf ceux à l'antenne
/// ou dans la file d'attente).
pub fn prune(app: &App) {
    let keep = std::time::Duration::from_secs(app.settings().online_keep_days.max(1) as u64 * 86400);
    let in_use: Vec<String> = {
        let snap = app.engine.snapshot.read();
        snap.current.iter().map(|c| c.item.path.clone()).chain(snap.queue.iter().map(|q| q.path.clone())).collect()
    };
    for p in crate::rules::list_files(&dir(&app.data_dir), false) {
        let old = arrived(&p).elapsed().map(|e| e > keep).unwrap_or(false);
        if old && !in_use.contains(&p.to_string_lossy().to_string()) {
            tracing::info!("recherche en ligne : effacement de {}", p.display());
            let _ = remove(app, &p);
        }
    }
}
