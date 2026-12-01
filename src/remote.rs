//! Hors ligne d'abord : tout ce qui vient d'Internet (fichiers par lien,
//! podcasts RSS) est téléchargé À L'AVANCE dans le cache local. L'antenne ne
//! lit jamais rien en direct depuis le réseau : une coupure ne change rien.

use crate::app::App;
use crate::models::{Source, SourceOrigin, K_SOURCES};
use crate::rules::source_dir;
use anyhow::{Context, Result};
use chrono::{Local, NaiveDateTime, NaiveTime};
use serde::Serialize;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[derive(Serialize, serde::Deserialize, Default, Clone)]
#[serde(default)]
pub struct RemoteStatus {
    pub at: String,
    pub ok: bool,
    pub message: String,
    pub files: usize,
}

pub fn spawn(app: Arc<App>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || {
                tag_sources(&a);
                crate::studio::tag_all(&a);
            })
            .await;
        }
        loop {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || refresh_all(&a)).await;
            // chaque source a son propre rythme : on regarde chaque minute qui est due
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

fn status_of(app: &App, s: &Source) -> Option<RemoteStatus> {
    app.db.kv_get(&format!("remote:{}", s.id)).and_then(|v| serde_json::from_str(&v).ok())
}

fn hm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M").ok()
}

/// Une publication datée d'aujourd'hui est-elle déjà dans le cache ?
pub fn has_today(app: &App, s: &Source) -> bool {
    let today = Local::now().date_naive();
    let dir = source_dir(&app.data_dir, s);
    crate::rules::list_files(&dir, false)
        .iter()
        .any(|p| crate::rules::detect_dates(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), &[]).contains(&today))
}

/// Faut-il vérifier cette source maintenant ? Sinon : pourquoi, et quand.
pub fn plan(app: &App, s: &Source, now: NaiveDateTime) -> (bool, String) {
    let st = status_of(app, s);
    let Some(st) = st else { return (true, "première vérification".into()) };
    let (from, until) = (hm(&s.check_from), hm(&s.check_until));
    let t = now.time();
    let every = if s.check_every_min > 0 { s.check_every_min } else { app.settings().remote_refresh_min.max(5) };
    let tomorrow = from.map(|f| format!("demain à {}", f.format("%H:%M"))).unwrap_or_else(|| "demain".into());
    if s.one_per_day && has_today(app, s) {
        return (false, format!("publication du jour reçue ✓ — prochaine vérification {tomorrow}"));
    }
    if let Some(f) = from {
        if t < f {
            return (false, format!("prochaine vérification à {}", f.format("%H:%M")));
        }
    }
    if let Some(u) = until {
        if t > u {
            return (false, format!("plage horaire terminée — prochaine vérification {tomorrow}"));
        }
    }
    let last = NaiveDateTime::parse_from_str(&st.at, "%Y-%m-%dT%H:%M:%S").ok();
    match last {
        Some(l) if now < l + chrono::Duration::minutes(every as i64) => {
            let next = l + chrono::Duration::minutes(every as i64);
            (false, format!("prochaine vérification à {}", next.format("%H:%M")))
        }
        _ => (true, "à vérifier".into()),
    }
}

/// Vérifie les sources distantes qui sont dues (chacune à son rythme).
pub fn refresh_all(app: &App) {
    prune_orphans(app);
    let now = Local::now().naive_local();
    let sources: Vec<Source> = app.db.doc_list_typed(K_SOURCES);
    for s in sources.iter().filter(|s| s.origin != SourceOrigin::Folder) {
        let (due, _) = plan(app, s, now);
        if due {
            let _ = refresh_now(app, s);
        }
        // Plage horaire terminée sans la publication du jour : on prévient une fois
        if s.one_per_day {
            if let Some(u) = hm(&s.check_until) {
                let key = format!("remote:{}:alerte", s.id);
                let today = now.date().to_string();
                if now.time() > u && !has_today(app, s) && app.db.kv_get(&key).as_deref() != Some(today.as_str()) {
                    app.db.kv_set(&key, &today);
                    app.alert(format!("⚠️ « {} » : pas de nouvelle publication aujourd'hui (vérifié jusqu'à {})", s.name, s.check_until), app.settings().alerts.on_missing_show);
                }
            }
        }
    }
}

/// Range les fichiers de chaque source dans sa catégorie (indexés au besoin).
pub fn tag_sources(app: &App) {
    let sources: Vec<Source> = app.db.doc_list_typed(K_SOURCES);
    for s in &sources {
        tag_source(app, s, None);
    }
}

pub fn tag_source(app: &App, s: &Source, old: Option<&str>) {
    let cat = crate::library::category_for(&app.db, &s.category, &s.kind);
    let dir = source_dir(&app.data_dir, s);
    match crate::library::tag_dir(&app.db, &dir, s.recursive, &cat, old) {
        Ok(n) if n > 0 => {
            tracing::info!("source « {} » : {n} titre(s) rangé(s) dans « {cat} »", s.name);
            app.wake_analyzer();
        }
        Err(e) => tracing::warn!("source « {} » : catégorie : {e:#}", s.name),
        _ => {}
    }
}

/// Vérifie une source tout de suite et enregistre le résultat.
pub fn refresh_now(app: &App, s: &Source) -> Result<usize, String> {
    let r = refresh(app, s);
    if matches!(r, Ok(n) if n > 0) {
        tag_source(app, s, None);
    }
    let st = match &r {
        Ok(n) => RemoteStatus { at: crate::db::now_str(), ok: true, message: format!("{n} nouveau(x) fichier(s)"), files: count(app, s) },
        Err(e) => RemoteStatus { at: crate::db::now_str(), ok: false, message: format!("{e:#} — le cache local reste utilisé"), files: count(app, s) },
    };
    app.db.kv_set(&format!("remote:{}", s.id), &serde_json::to_string(&st).unwrap_or_default());
    r.map_err(|e| format!("{e:#}"))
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
                    // YouTube, Facebook, SoundCloud, Vimeo… via yt-dlp, avec les filtres de la source
                    crate::links::fetch(&app.data_dir, s, url, &dir)
                };
                match r {
                    Ok(n) => new += n,
                    Err(e) => errors.push(format!("{url} : {e:#}")),
                }
            }
            // Ménage : on garde les N plus récents par lien (les plus anciens,
            // déjà passés, sont effacés ; yt-dlp se souvient qu'ils ont été
            // récupérés et ne les retélécharge pas).
            let links = s.urls.iter().filter(|u| !u.trim().is_empty()).count().max(1);
            prune(app, &dir, s.rss_keep.max(1) as usize * links, &[]);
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
            // Ménage : on garde les épisodes du flux + quelques anciens
            prune(app, &dir, keep * 2, &wanted);
        }
    }
    if new > 0 {
        app.wake_analyzer();
    }
    Ok(new)
}

/// Garde au plus `max` fichiers dans un dossier de cache : les plus anciens
/// (date en tête du nom, sinon date d'arrivée) sont effacés, sauf `protect`.
fn prune(app: &App, dir: &Path, max: usize, protect: &[String]) {
    let mut files = crate::rules::list_files(dir, false);
    if files.len() <= max {
        return;
    }
    let arrived = |p: &std::path::PathBuf| {
        std::fs::metadata(p).and_then(|m| m.created().or_else(|_| m.modified())).unwrap_or(std::time::UNIX_EPOCH)
    };
    let name = |p: &std::path::PathBuf| p.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let date = |p: &std::path::PathBuf| crate::rules::detect_dates(&name(p), &[]).into_iter().next();
    // sans date dans le nom : on se fie au jour d'arrivée dans le cache
    let day = |p: &std::path::PathBuf| {
        date(p).unwrap_or_else(|| chrono::DateTime::<chrono::Local>::from(arrived(p)).date_naive())
    };
    files.sort_by_key(|p| (day(p), arrived(p)));
    let extra = files.len() - max;
    for p in files.into_iter().filter(|p| !protect.contains(&name(p))).take(extra) {
        tracing::info!("cache : suppression de {}", p.display());
        if std::fs::remove_file(&p).is_ok() {
            // retiré aussi de la bibliothèque
            let ps = p.to_string_lossy().to_string();
            let _ = app.db.with(|c| c.execute("DELETE FROM tracks WHERE path=?1", [&ps]));
        }
    }
}

/// Efface le cache des sources supprimées.
fn prune_orphans(app: &App) {
    let Ok(docs) = app.db.doc_list(K_SOURCES) else { return };
    let ids: Vec<String> = docs.iter().filter_map(|d| d.get("id").and_then(|x| x.as_str()).map(String::from)).collect();
    let Ok(rd) = std::fs::read_dir(app.data_dir.join("cache")) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if let Some(id) = n.strip_prefix("source-") {
            if !id.is_empty() && !ids.iter().any(|x| x == id) && e.path().is_dir() {
                tracing::info!("cache : suppression du dossier de la source supprimée {n}");
                let prefix = format!("{}{}", e.path().to_string_lossy(), std::path::MAIN_SEPARATOR);
                if std::fs::remove_dir_all(e.path()).is_ok() {
                    let _ = app.db.with(|c| c.execute("DELETE FROM tracks WHERE substr(path,1,length(?1))=?1", [&prefix]));
                }
            }
        }
    }
}

/// Lien direct vers un fichier audio (sinon : page d'un site comme YouTube).
pub fn is_direct_audio(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    crate::audio::decoder::AUDIO_EXTENSIONS.contains(&ext.as_str()) || ext == "m3u"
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
