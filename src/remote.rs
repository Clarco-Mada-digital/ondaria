//! Hors ligne d'abord : tout ce qui vient d'Internet (fichiers par lien,
//! podcasts RSS) est téléchargé À L'AVANCE dans le cache local. L'antenne ne
//! lit jamais rien en direct depuis le réseau : une coupure ne change rien.

use crate::app::App;
use crate::models::{Source, SourceOrigin, K_SOURCES};
use crate::rules::source_dir;
use anyhow::{Context, Result};
use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[derive(Serialize, Default, Clone)]
pub struct RemoteStatus {
    pub at: String,
    pub ok: bool,
    pub message: String,
    pub files: usize,
}

pub fn spawn(app: Arc<App>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || refresh_all(&a)).await;
            let mins = app.settings().remote_refresh_min.max(5) as u64;
            tokio::time::sleep(Duration::from_secs(mins * 60)).await;
        }
    });
}

pub fn refresh_all(app: &App) {
    let sources: Vec<Source> = app.db.doc_list_typed(K_SOURCES);
    for s in sources.iter().filter(|s| s.origin != SourceOrigin::Folder) {
        let st = match refresh(app, s) {
            Ok(n) => RemoteStatus { at: crate::db::now_str(), ok: true, message: format!("{n} nouveau(x) fichier(s)"), files: count(app, s) },
            Err(e) => RemoteStatus {
                at: crate::db::now_str(),
                ok: false,
                message: format!("{e:#} — le cache local reste utilisé"),
                files: count(app, s),
            },
        };
        app.db.kv_set(&format!("remote:{}", s.id), &serde_json::to_string(&st).unwrap_or_default());
    }
}

fn count(app: &App, s: &Source) -> usize {
    crate::rules::list_files(&source_dir(&app.data_dir, s), false).len()
}

pub fn refresh(app: &App, s: &Source) -> Result<usize> {
    let dir = source_dir(&app.data_dir, s);
    std::fs::create_dir_all(&dir)?;
    let mut new = 0;
    match s.origin {
        SourceOrigin::Folder => {}
        SourceOrigin::Urls => {
            let mut errors = vec![];
            for url in s.urls.iter().map(|u| u.trim()).filter(|u| !u.is_empty()) {
                let r = if is_direct_audio(url) {
                    let dest = dir.join(file_name_from_url(url));
                    if dest.exists() {
                        Ok(0)
                    } else {
                        download(url, &dest).map(|_| 1)
                    }
                } else {
                    // YouTube, Facebook, SoundCloud, Vimeo… via yt-dlp
                    ytdlp_fetch(&app.data_dir, url, &dir, s.rss_keep.max(1))
                };
                match r {
                    Ok(n) => new += n,
                    Err(e) => errors.push(format!("{url} : {e:#}")),
                }
            }
            if !errors.is_empty() {
                anyhow::bail!("{}", errors.join(" ; "));
            }
        }
        SourceOrigin::Rss => {
            let xml = ureq::get(s.rss_url.trim())
                .timeout(Duration::from_secs(30))
                .call()
                .context("flux RSS injoignable")?
                .into_string()?;
            let items = parse_rss(&xml);
            let keep = s.rss_keep.max(1) as usize;
            let mut wanted = vec![];
            for it in items.into_iter().take(keep) {
                let ext = ext_from_url(&it.url);
                let date = it.date.clone().unwrap_or_default();
                let base = sanitize(&if date.is_empty() { it.title.clone() } else { format!("{date} - {}", it.title) });
                let name = format!("{}.{ext}", base.chars().take(120).collect::<String>());
                let dest = dir.join(&name);
                wanted.push(name);
                if !dest.exists() {
                    download(&it.url, &dest)?;
                    new += 1;
                }
            }
            // Ménage : on garde les épisodes attendus + quelques anciens
            let mut files = crate::rules::list_files(&dir, false);
            files.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
            let extra = files.len().saturating_sub(keep * 2);
            for p in files.into_iter().take(extra) {
                let n = p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
                if !wanted.contains(&n) {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }
    if new > 0 {
        app.wake_analyzer();
    }
    Ok(new)
}

/// Lien direct vers un fichier audio (sinon : page d'un site comme YouTube).
pub fn is_direct_audio(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    crate::audio::decoder::AUDIO_EXTENSIONS.contains(&ext.as_str()) || ext == "m3u"
}

fn which(cmd: &str) -> Option<std::path::PathBuf> {
    let exe = if cfg!(windows) { format!("{cmd}.exe") } else { cmd.to_string() };
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(&exe)).find(|p| p.is_file()))
}

/// yt-dlp : celui du système, sinon notre copie (téléchargée au premier besoin,
/// mise à jour une fois par jour car les sites changent souvent).
pub fn ytdlp_path(data_dir: &Path) -> Result<std::path::PathBuf> {
    if let Some(p) = which("yt-dlp") {
        return Ok(p);
    }
    let dir = data_dir.join("outils");
    std::fs::create_dir_all(&dir)?;
    let local = dir.join(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" });
    let asset = if cfg!(windows) {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    let stamp = dir.join("yt-dlp.maj");
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let fresh = std::fs::read_to_string(&stamp).map(|d| d.trim() == today).unwrap_or(false);
    if !local.exists() || !fresh {
        let url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
        let tmp = dir.join(format!("{asset}.nouveau"));
        match download(&url, &tmp) {
            Ok(()) => {
                std::fs::rename(&tmp, &local)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&local, std::fs::Permissions::from_mode(0o755))?;
                }
                let _ = std::fs::write(&stamp, &today);
            }
            Err(e) if !local.exists() => return Err(e.context("installation de yt-dlp impossible")),
            Err(_) => {} // hors ligne : on garde l'ancienne version
        }
    }
    Ok(local)
}

/// Récupère le son d'une page (vidéo, playlist, post…). Retourne le nombre de nouveaux fichiers.
pub fn ytdlp_fetch(data_dir: &Path, url: &str, dir: &Path, max_items: u32) -> Result<usize> {
    let bin = ytdlp_path(data_dir)?;
    let before = crate::rules::list_files(dir, false).len();
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--no-progress")
        .arg("--no-warnings")
        .args(["--download-archive", &dir.join(".deja-telecharges.txt").to_string_lossy()])
        .args(["--playlist-end", &max_items.to_string()])
        .args(["-o", &dir.join("%(upload_date>%Y-%m-%d)s - %(title).90B.%(ext)s").to_string_lossy()])
        .arg("--restrict-filenames");
    if which("ffmpeg").is_some() {
        // conversion en MP3 : lisible partout
        cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "2"]);
    } else {
        cmd.args(["-f", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]"]);
    }
    cmd.arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // pas de fenêtre de console
    }
    let out = cmd.output().context("lancement de yt-dlp")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("échec du téléchargement").trim();
        anyhow::bail!("{}", line.trim_start_matches("ERROR: "));
    }
    Ok(crate::rules::list_files(dir, false).len().saturating_sub(before))
}

/// Téléchargement sûr : fichier temporaire puis renommage (jamais de fichier à moitié écrit).
pub fn download(url: &str, dest: &Path) -> Result<()> {
    tracing::info!("téléchargement {url}");
    let resp = ureq::get(url).timeout(Duration::from_secs(600)).call().with_context(|| format!("téléchargement de {url}"))?;
    let tmp = dest.with_extension("part");
    let mut f = std::fs::File::create(&tmp)?;
    let mut r = resp.into_reader().take(4 * 1024 * 1024 * 1024);
    std::io::copy(&mut r, &mut f)?;
    f.sync_all()?;
    std::fs::rename(&tmp, dest)?;
    Ok(())
}

fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || " -_.()'".contains(c) { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_string()
}

fn ext_from_url(u: &str) -> String {
    let path = u.split(['?', '#']).next().unwrap_or(u);
    let ext = path.rsplit('.').next().unwrap_or("mp3").to_ascii_lowercase();
    if crate::audio::decoder::AUDIO_EXTENSIONS.contains(&ext.as_str()) { ext } else { "mp3".into() }
}

pub fn file_name_from_url(u: &str) -> String {
    let path = u.split(['?', '#']).next().unwrap_or(u);
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("fichier");
    let last = percent_decode(last);
    let mut n = sanitize(&last);
    if n.is_empty() {
        n = "fichier".into();
    }
    if !crate::audio::decoder::is_audio_file(Path::new(&n)) {
        n.push_str(".mp3");
    }
    n
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub struct RssItem {
    pub title: String,
    pub url: String,
    pub date: Option<String>,
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let i = s.find(a)? + a.len();
    let j = s[i..].find(b)? + i;
    Some(&s[i..j])
}

fn unescape(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("<![CDATA[").and_then(|x| x.strip_suffix("]]>")).unwrap_or(s);
    s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'")
}

/// Lecture minimale d'un flux RSS de podcast (titre, date, fichier joint).
pub fn parse_rss(xml: &str) -> Vec<RssItem> {
    let mut out = vec![];
    for chunk in xml.split("<item").skip(1) {
        let chunk = chunk.split("</item>").next().unwrap_or(chunk);
        let Some(enc) = between(chunk, "<enclosure", ">") else { continue };
        let Some(url) = between(enc, "url=\"", "\"").or_else(|| between(enc, "url='", "'")) else { continue };
        let title = between(chunk, "<title>", "</title>").map(unescape).unwrap_or_else(|| "Episode".into());
        let date = between(chunk, "<pubDate>", "</pubDate>")
            .and_then(|d| chrono::DateTime::parse_from_rfc2822(d.trim()).ok())
            .map(|d| d.format("%Y-%m-%d").to_string());
        out.push(RssItem { title, url: unescape(url), date });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rss() {
        let x = r#"<rss><channel><item><title><![CDATA[Ep 1 & co]]></title><pubDate>Tue, 01 Dec 2026 06:00:00 +0000</pubDate>
        <enclosure url="https://ex.com/a%20b.mp3?x=1" type="audio/mpeg"/></item></channel></rss>"#;
        let v = parse_rss(x);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].date.as_deref(), Some("2026-12-01"));
        assert_eq!(v[0].title, "Ep 1 & co");
        assert_eq!(file_name_from_url(&v[0].url), "a b.mp3");
    }
}
