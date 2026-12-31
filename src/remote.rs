//! Hors ligne d'abord : tout ce qui vient d'Internet (fichiers par lien,
//! podcasts RSS) est téléchargé À L'AVANCE dans le cache local. L'antenne ne
//! lit jamais rien en direct depuis le réseau : une coupure ne change rien.

use crate::app::App;
use crate::models::{Source, SourceOrigin, K_SOURCES};
use crate::rules::{cache_dir, source_dir};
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

/// La publication du jour est-elle déjà dans le cache ?
pub fn has_today(app: &App, s: &Source) -> bool {
    has_today_in(&cache_dir(&app.data_dir, s), s)
}

fn arrived_on(p: &Path) -> Option<chrono::NaiveDate> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().map(|t| chrono::DateTime::<Local>::from(t).date_naive())
}

/// Datée d'aujourd'hui ; ou, pour une playlist parcourue (ses vidéos ont
/// souvent des années), arrivée aujourd'hui.
fn has_today_in(dir: &Path, s: &Source) -> bool {
    let today = Local::now().date_naive();
    let walked = s.origin == SourceOrigin::Urls && s.urls.iter().any(|u| !u.trim().is_empty() && !is_direct_audio(u) && crate::links::order_for(s, u) != "recent");
    crate::rules::list_files(dir, false)
        .iter()
        .any(|p| crate::rules::detect_dates(&crate::rules::file_name(p), &[]).contains(&today) || (walked && arrived_on(p) == Some(today)))
}

/// Celle du lien prioritaire est-elle arrivée ? (Celle d'un lien de secours ne
/// suffit pas : on continue de regarder si le premier publie à son tour.)
fn has_today_first(app: &App, s: &Source) -> bool {
    if !s.ordered_links() {
        return has_today(app, s);
    }
    let first = s.urls.iter().map(|u| u.trim()).find(|u| !u.is_empty()).unwrap_or("");
    provided(&cache_dir(&app.data_dir, s), s, first)
}

/// Ce lien a-t-il déjà donné quelque chose pour maintenant ?
/// - page ou chaîne : une publication assez récente (« Date de publication »
///   de la source, sinon aujourd'hui) ;
/// - playlist parcourue : un fichier arrivé aujourd'hui.
fn provided(dir: &Path, s: &Source, url: &str) -> bool {
    let today = Local::now().date_naive();
    let from = crate::rules::link_origins(dir);
    let recent = crate::links::order_for(s, url) == "recent";
    let oldest = today - chrono::Duration::days(backup_age(s) as i64 - 1);
    crate::rules::list_files(dir, false).iter().filter(|p| from.get(&crate::rules::file_name(p)).is_some_and(|u| u == url)).any(|p| {
        if is_direct_audio(url) {
            return true;
        }
        let arrived = || arrived_on(p);
        let date = if recent { crate::rules::detect_dates(&crate::rules::file_name(p), &[]).into_iter().next().or_else(arrived) } else { arrived() };
        date.is_some_and(|d| d >= if recent { oldest } else { today })
    })
}

/// Âge accepté pour dire qu'un lien « a quelque chose » (jours).
fn backup_age(s: &Source) -> u32 {
    s.link_max_age_days.max(1)
}

/// Rythme « automatique » : d'après l'écart habituel entre deux publications
/// (dates dans les noms des fichiers du cache). Une émission quotidienne est
/// vérifiée toutes les 3 h, une hebdomadaire toutes les 12 h ; sans historique,
/// toutes les 3 h. Jamais plus d'une fois par heure.
pub fn auto_every_min(app: &App, s: &Source) -> u32 {
    let dir = cache_dir(&app.data_dir, s);
    let mut days: Vec<chrono::NaiveDate> = crate::rules::list_files(&dir, false)
        .iter()
        .filter_map(|p| crate::rules::detect_dates(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), &[]).into_iter().next())
        .collect();
    days.sort();
    days.dedup();
    if days.len() < 2 {
        return 180;
    }
    let mut gaps: Vec<i64> = days.windows(2).map(|w| (w[1] - w[0]).num_days()).filter(|g| *g > 0).collect();
    if gaps.is_empty() {
        return 180;
    }
    gaps.sort();
    let median = gaps[gaps.len() / 2];
    ((median * 1440 / 8) as u32).clamp(60, 720)
}

/// Intervalle réel entre deux vérifications (minutes) et d'où il vient.
pub fn every_min(app: &App, s: &Source) -> (u32, bool) {
    if s.check_every_min > 0 {
        return (s.check_every_min.max(5), false);
    }
    match app.settings().remote_refresh_min {
        0 => (auto_every_min(app, s), true),
        n => (n.max(5), false),
    }
}

const WEEKDAYS: [&str; 7] = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];

/// Faut-il vérifier cette source maintenant ? Sinon : pourquoi, et quand.
pub fn plan(app: &App, s: &Source, now: NaiveDateTime) -> (bool, String) {
    use chrono::Datelike;
    let (from, until) = (hm(&s.check_from), hm(&s.check_until));
    let at = |d: &str| from.map(|f| format!("{d} à {}", f.format("%H:%M"))).unwrap_or_else(|| d.to_string());
    // Jours choisis : on attend le prochain
    let wd = now.weekday().number_from_monday() as u8;
    if !s.check_days.is_empty() && !s.check_days.contains(&wd) {
        let next = (1..=7u8).map(|k| (wd - 1 + k) % 7 + 1).find(|d| s.check_days.contains(d)).unwrap_or(wd);
        let when = if next == wd % 7 + 1 { "demain".to_string() } else { WEEKDAYS[next as usize - 1].to_string() };
        return (false, format!("pas de vérification aujourd'hui — prochaine {}", at(&when)));
    }
    let st = status_of(app, s);
    let Some(st) = st else { return (true, "première vérification".into()) };
    let t = now.time();
    let (every, auto) = every_min(app, s);
    let tomorrow = at("demain");
    if s.one_per_day && has_today_first(app, s) {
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
    // Dossier avec liens de secours : le contenu utile change avec la date
    if s.folder_backup() && last.is_some_and(|l| l.date() < now.date()) {
        return (true, "nouvelle journée".into());
    }
    let rhythm = if auto { format!(" (automatique : toutes les {})", fmt_every(every)) } else { String::new() };
    match last {
        Some(l) if now < l + chrono::Duration::minutes(every as i64) => {
            let next = l + chrono::Duration::minutes(every as i64);
            let when = if next.date() == now.date() {
                format!("à {}", next.format("%H:%M"))
            } else if next.date() == now.date().succ_opt().unwrap_or(now.date()) {
                format!("demain à {}", next.format("%H:%M"))
            } else {
                format!("le {}", next.format("%d/%m à %H:%M"))
            };
            (false, format!("prochaine vérification {when}{rhythm}"))
        }
        _ => (true, "à vérifier".into()),
    }
}

/// « 90 » → « 1 h 30 », « 10080 » → « 7 jours »
pub fn fmt_every(min: u32) -> String {
    match min {
        m if m < 60 => format!("{m} min"),
        m if m < 1440 => match m % 60 {
            0 => format!("{} h", m / 60),
            r => format!("{} h {r:02}", m / 60),
        },
        m if m % 1440 == 0 => format!("{} jour{}", m / 1440, if m / 1440 > 1 { "s" } else { "" }),
        m => format!("{} h", m / 60),
    }
}

/// Vérifie les sources distantes qui sont dues (chacune à son rythme).
pub fn refresh_all(app: &App) {
    prune_orphans(app);
    crate::online::prune(app);
    let now = Local::now().naive_local();
    let sources: Vec<Source> = app.db.doc_list_typed(K_SOURCES);
    for s in sources.iter().filter(|s| s.is_remote()) {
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
    let mut dirs = vec![(source_dir(&app.data_dir, s), s.recursive)];
    if s.folder_backup() {
        dirs.push((cache_dir(&app.data_dir, s), false));
    }
    for (dir, recursive) in dirs {
        match crate::library::tag_dir(&app.db, &dir, recursive, &cat, old) {
            Ok(n) if n > 0 => {
                tracing::info!("source « {} » : {n} titre(s) rangé(s) dans « {cat} »", s.name);
                app.wake_analyzer();
            }
            Err(e) => tracing::warn!("source « {} » : catégorie : {e:#}", s.name),
            _ => {}
        }
    }
}

/// Copie des fichiers dans un dossier de l'ordinateur. Rien n'est écrasé :
/// un fichier déjà présent (même nom, même taille) est laissé tel quel, un
/// homonyme différent devient « nom (2).mp3 ». Retourne le nombre de copies.
pub fn copy_files(files: &[std::path::PathBuf], dest: &Path) -> Result<usize> {
    std::fs::create_dir_all(dest).with_context(|| format!("création du dossier {}", dest.display()))?;
    let mut n = 0;
    for f in files.iter().filter(|f| f.is_file()) {
        let Some(name) = f.file_name() else { continue };
        let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
        let mut target = dest.join(name);
        let (stem, ext) = (
            f.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
            f.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default(),
        );
        let mut k = 2;
        let mut same = false;
        while target.exists() {
            if std::fs::metadata(&target).map(|m| m.len()).unwrap_or(u64::MAX) == size {
                same = true;
                break;
            }
            target = dest.join(format!("{stem} ({k}){ext}"));
            k += 1;
        }
        if same {
            continue;
        }
        let tmp = target.with_extension("part");
        std::fs::copy(f, &tmp).with_context(|| format!("copie de {}", f.display()))?;
        std::fs::rename(&tmp, &target)?;
        n += 1;
    }
    Ok(n)
}

/// Garde une copie de chaque fichier de la source dans son dossier d'archives
/// (le cache, lui, est nettoyé automatiquement).
pub fn archive(app: &App, s: &Source) {
    let dest = s.archive_dir.trim();
    if dest.is_empty() || !s.is_remote() {
        return;
    }
    let files = crate::rules::list_files(&cache_dir(&app.data_dir, s), false);
    match copy_files(&files, Path::new(dest)) {
        Ok(n) if n > 0 => tracing::info!("source « {} » : {n} fichier(s) copié(s) dans {dest}", s.name),
        Err(e) => tracing::warn!("source « {} » : copie dans {dest} : {e:#}", s.name),
        _ => {}
    }
}

/// Sources en cours de vérification : l'horloge et « Vérifier maintenant » ne
/// doivent pas télécharger la même chose en même temps.
static BUSY: parking_lot::Mutex<Vec<String>> = parking_lot::Mutex::new(Vec::new());

struct Busy(String);
impl Busy {
    fn new(id: &str) -> Option<Self> {
        let mut b = BUSY.lock();
        if b.iter().any(|x| x == id) {
            return None;
        }
        b.push(id.to_string());
        Some(Self(id.to_string()))
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.lock().retain(|x| *x != self.0);
    }
}

/// Vérifie une source tout de suite et enregistre le résultat.
pub fn refresh_now(app: &App, s: &Source) -> Result<usize, String> {
    let Some(_busy) = Busy::new(&s.id) else {
        return Err("vérification déjà en cours pour cette source".into());
    };
    let r = refresh(app, s);
    if matches!(r, Ok((n, _)) if n > 0) {
        tag_source(app, s, None);
    }
    archive(app, s);
    if let Err(e) = &r {
        warn_if_blocked(app, s, &format!("{e:#}"));
    }
    let st = match &r {
        Ok((n, note)) => {
            let message = if note.is_empty() { format!("{n} nouveau(x) fichier(s)") } else { format!("{n} nouveau(x) fichier(s) — {note}") };
            RemoteStatus { at: crate::db::now_str(), ok: true, message, files: count(app, s) }
        }
        Err(e) => RemoteStatus { at: crate::db::now_str(), ok: false, message: format!("{e:#} — le cache local reste utilisé"), files: count(app, s) },
    };
    app.db.kv_set(&format!("remote:{}", s.id), &serde_json::to_string(&st).unwrap_or_default());
    r.map(|(n, _)| n).map_err(|e| format!("{e:#}"))
}

/// YouTube refuse parfois temporairement les téléchargements (« Sign in to
/// confirm you're not a bot ») : on prévient l'équipe, au plus une fois toutes
/// les 6 heures, pour qu'elle sache pourquoi une émission risque de manquer.
fn warn_if_blocked(app: &App, s: &Source, err: &str) {
    if !(err.contains("Sign in") || err.contains("confirm you") || err.contains("bloque temporairement")) {
        return;
    }
    let key = "alerte:youtube-bloque";
    let now = Local::now().naive_local();
    let recent = app
        .db
        .kv_get(key)
        .and_then(|v| NaiveDateTime::parse_from_str(&v, "%Y-%m-%dT%H:%M:%S").ok())
        .map(|t| now < t + chrono::Duration::hours(6))
        .unwrap_or(false);
    if recent {
        return;
    }
    app.db.kv_set(key, &crate::db::now_str());
    app.alert(
        format!("⚠️ YouTube bloque temporairement les téléchargements de cet ordinateur (source « {} »). Ondaria réessaiera tout seul ; en attendant, les fichiers déjà reçus restent diffusés. Si cela dure, espacez les vérifications de vos sources.", s.name),
        app.settings().alerts.on_missing_show,
    );
}

fn count(app: &App, s: &Source) -> usize {
    crate::rules::list_files(&cache_dir(&app.data_dir, s), false).len()
}

/// Un lien : récupère ce qu'il a de nouveau. Retourne le nombre de fichiers ajoutés.
fn fetch_link(app: &App, s: &Source, url: &str, dir: &Path, backup: bool) -> Result<usize> {
    if is_direct_audio(url) {
        let dest = dir.join(file_name_from_url(url));
        return if dest.exists() { Ok(0) } else { download(url, &dest).map(|_| 1) };
    }
    // YouTube, Facebook, SoundCloud, Vimeo… via yt-dlp, avec les filtres de la source
    crate::links::fetch(&app.data_dir, s, url, dir, backup)
}

/// Les liens dans l'ordre : on s'arrête au premier qui a quelque chose.
/// Retourne (nouveaux fichiers, explication).
fn fetch_in_order(s: &Source, dir: &Path, mut fetch: impl FnMut(&Source, &str, bool) -> Result<usize>) -> Result<(usize, String)> {
    let mut origins = crate::rules::link_origins(dir);
    let mut errors = vec![];
    let mut new = 0;
    for (i, url) in s.urls.iter().map(|u| u.trim()).filter(|u| !u.is_empty()).enumerate() {
        // Lien de secours : seulement ce qui est assez récent, pas ses vieilles
        // publications (une playlist, elle, est là pour ça).
        let backup = i > 0;
        let mut filtered = s.clone();
        if backup && crate::links::order_for(s, url) == "recent" {
            filtered.link_max_age_days = backup_age(s);
        }
        let before = crate::rules::list_files(dir, false);
        if !(backup && provided(dir, s, url)) {
            match fetch(&filtered, url, backup) {
                Ok(n) => new += n,
                Err(e) => {
                    tracing::warn!("source « {} » : lien {} : {e:#}", s.name, i + 1);
                    errors.push(format!("{url} : {e:#}"));
                }
            }
        }
        let after = crate::rules::list_files(dir, false);
        let names: Vec<String> = after.iter().map(|p| crate::rules::file_name(p)).collect();
        for p in after.iter().filter(|p| !before.contains(p)) {
            origins.insert(crate::rules::file_name(p), url.to_string());
        }
        if is_direct_audio(url) {
            let n = file_name_from_url(url);
            if names.contains(&n) {
                origins.insert(n, url.to_string());
            }
        }
        origins.retain(|n, _| names.contains(n));
        std::fs::write(dir.join(".liens.json"), serde_json::to_string(&origins)?)?;
        if provided(dir, s, url) {
            let note = if backup { format!("pris dans le lien {} (rien dans les précédents)", i + 1) } else { "premier lien".into() };
            return Ok((new, note));
        }
    }
    if !errors.is_empty() {
        anyhow::bail!("{}", errors.join(" ; "));
    }
    Ok((new, "rien de récent dans les liens".into()))
}

/// Retourne le nombre de nouveaux fichiers, et une explication s'il y a lieu.
pub fn refresh(app: &App, s: &Source) -> Result<(usize, String)> {
    let dir = cache_dir(&app.data_dir, s);
    let mut new = 0;
    let mut note = String::new();
    if s.folder_backup() {
        // Les liens ne servent que si le dossier n'a rien : aujourd'hui, ou
        // demain quand l'émission passe un fichier de la veille.
        let today = Local::now().date_naive();
        let sim = crate::rules::Sim::new(&app.db);
        let days = if s.date_offset < 0 { 2 } else { 1 };
        if (0..days).all(|k| crate::rules::folder_has(&sim, s, today + chrono::Duration::days(k))) {
            return Ok((0, "le dossier a ce qu'il faut, liens non utilisés".into()));
        }
    }
    std::fs::create_dir_all(&dir)?;
    match s.origin {
        SourceOrigin::Folder if !s.folder_backup() => {}
        SourceOrigin::Folder | SourceOrigin::Urls => {
            let mut errors = vec![];
            if s.ordered_links() {
                match fetch_in_order(s, &dir, |s, url, backup| fetch_link(app, s, url, &dir, backup)) {
                    Ok((n, why)) => (new, note) = (n, why),
                    Err(e) => errors.push(format!("{e:#}")),
                }
            } else {
                for url in s.urls.iter().map(|u| u.trim()).filter(|u| !u.is_empty()) {
                    match fetch_link(app, s, url, &dir, false) {
                        Ok(n) => new += n,
                        Err(e) => errors.push(format!("{url} : {e:#}")),
                    }
                }
            }
            // Ménage : on garde les N plus récents par lien (les plus anciens,
            // déjà passés, sont effacés ; yt-dlp se souvient qu'ils ont été
            // récupérés et ne les retélécharge pas).
            let links = s.urls.iter().filter(|u| !u.trim().is_empty()).count().max(1);
            // Playlist parcourue ou tirée au hasard : une vieille chanson juste
            // téléchargée est la plus « neuve » du cache (on trie par arrivée).
            let by_arrival = s.urls.iter().any(|u| crate::links::order_for(s, u) != "recent");
            prune(app, &dir, s.rss_keep.max(1) as usize * links, &[], by_arrival);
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
            prune(app, &dir, keep * 2, &wanted, false);
        }
    }
    if new > 0 {
        app.wake_analyzer();
    }
    Ok((new, note))
}

/// Garde au plus `max` fichiers dans un dossier de cache : les plus anciens
/// (date en tête du nom, sinon date d'arrivée) sont effacés, sauf `protect`.
fn prune(app: &App, dir: &Path, max: usize, protect: &[String], by_arrival: bool) {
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
    if by_arrival {
        files.sort_by_key(arrived);
    } else {
        files.sort_by_key(|p| (day(p), arrived(p)));
    }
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
    let resp = crate::tools::long_get(url)?;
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

#[cfg(test)]
mod tests_du_jour {
    use super::*;
    #[test]
    fn une_par_jour() {
        let dir = std::env::temp_dir().join(format!("ondaria-jour-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("2019-05-02 - Vieux titre.mp3"), "x").unwrap();
        let s = |u: &str| Source { origin: SourceOrigin::Urls, urls: vec![u.into()], one_per_day: true, ..Default::default() };
        // une playlist parcourue : arrivé aujourd'hui = celui du jour
        assert!(has_today_in(&dir, &s("https://www.youtube.com/playlist?list=PL1")));
        // une chaîne : un vieil épisode n'est pas celui du jour
        assert!(!has_today_in(&dir, &s("https://www.youtube.com/@MaChaine")));
        std::fs::write(dir.join(format!("{} - Journal.mp3", Local::now().date_naive())), "x").unwrap();
        assert!(has_today_in(&dir, &s("https://www.youtube.com/@MaChaine")));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn une_verification_a_la_fois() {
        let a = Busy::new("s1");
        assert!(a.is_some() && Busy::new("s1").is_none() && Busy::new("s2").is_some());
        drop(a);
        assert!(Busy::new("s1").is_some());
    }
}

#[cfg(test)]
mod tests_every {
    #[test]
    fn rythme_lisible() {
        assert_eq!(super::fmt_every(45), "45 min");
        assert_eq!(super::fmt_every(180), "3 h");
        assert_eq!(super::fmt_every(90), "1 h 30");
        assert_eq!(super::fmt_every(10080), "7 jours");
    }
}

#[cfg(test)]
mod tests_priorite {
    use super::*;

    #[test]
    fn liens_par_priorite() {
        let dir = std::env::temp_dir().join(format!("ondaria-prio-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        let today = Local::now().date_naive();
        let (a, b) = ("https://www.youtube.com/@Un", "https://www.youtube.com/@Deux");
        let s = Source { origin: SourceOrigin::Urls, urls: vec![a.into(), b.into()], link_first: true, ..Default::default() };
        let run = |first: bool| {
            let mut asked = vec![];
            let r = fetch_in_order(&s, &dir, |src, url, backup| {
                asked.push(url.to_string());
                assert_eq!(src.link_max_age_days, if backup { 1 } else { 0 }, "secours : du jour seulement");
                let name = dir.join(format!("{today} - {}.mp3", if url == a { "un" } else { "deux" }));
                if (url == a && !first) || name.exists() {
                    return Ok(0);
                }
                std::fs::write(name, "x")?;
                Ok(1)
            })
            .unwrap();
            (r.0, asked)
        };
        let pick = || {
            let sim = Mem::default();
            crate::rules::resolve_in(&sim, &dir, &s, today).files.iter().map(|f| crate::rules::file_name(Path::new(f))).collect::<Vec<_>>()
        };
        // le premier n'a rien : on va au deuxième, une seule fois
        assert_eq!(run(false), (1, vec![a.to_string(), b.to_string()]));
        assert_eq!(pick(), [format!("{today} - deux.mp3")]);
        assert_eq!(run(false), (0, vec![a.to_string()]), "le secours a déjà donné : pas redemandé");
        // le premier publie enfin : c'est lui qui passe
        assert_eq!(run(true), (1, vec![a.to_string()]));
        assert_eq!(pick(), [format!("{today} - un.mp3")]);
        assert!(provided(&dir, &s, a));
        // premier lien en panne : le deuxième suffit, sans erreur
        let _ = std::fs::remove_file(dir.join(format!("{today} - un.mp3")));
        assert!(fetch_in_order(&s, &dir, |_, u, _| if u == a { anyhow::bail!("coupé") } else { Ok(0) }).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[derive(Default)]
    struct Mem(std::cell::RefCell<std::collections::HashMap<String, String>>);
    impl crate::rules::Store for Mem {
        fn get(&self, k: &str) -> Option<String> {
            self.0.borrow().get(k).cloned()
        }
        fn set(&self, k: &str, v: &str) {
            self.0.borrow_mut().insert(k.into(), v.into());
        }
    }
}
