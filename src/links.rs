//! Liens surveillés (chaîne YouTube, playlist, page Facebook…) : chercher les
//! nouvelles vidéos qui correspondent à des mots-clés et à une date, et ne
//! télécharger que celles-là.
//!
//! 1. liste rapide de la page (une seule requête : identifiants et titres) ;
//! 2. on écarte tout de suite ce qui est déjà téléchargé ou déjà refusé ;
//! 3. détails (date, description, tags) seulement pour ce qui reste ;
//! 4. filtres (mots-clés, âge), puis téléchargement, nommé avec la date locale.

use crate::models::Source;
use anyhow::{Context, Result};
use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

#[derive(Serialize, Clone, Debug)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub date: Option<String>,
    pub url: String,
    /// Sera téléchargée
    pub take: bool,
    pub reason: String,
}

pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

/// « journal, flash info » → ["journal", "flash info"]
pub fn keywords(s: &str) -> Vec<String> {
    s.split([',', '\n', ';']).map(|k| fold(k.trim())).filter(|k| !k.is_empty()).collect()
}

/// Vérifie les mots-clés. `None` = accepté, sinon la raison du refus.
pub fn keyword_check(s: &Source, title: &str, desc: &str, tags: &[String]) -> Option<String> {
    let mut hay = fold(title);
    match s.link_search_in.as_str() {
        "title_desc" => hay = format!("{hay}\n{}", fold(desc)),
        "all" => hay = format!("{hay}\n{}\n{}", fold(desc), fold(&tags.join(" "))),
        _ => {}
    }
    let inc = keywords(&s.link_include);
    if !inc.is_empty() && !inc.iter().any(|k| hay.contains(k.as_str())) {
        return Some(format!("ne contient pas « {} »", s.link_include.trim()));
    }
    if let Some(k) = keywords(&s.link_exclude).into_iter().find(|k| hay.contains(k.as_str())) {
        return Some(format!("contient « {k} » (exclu)"));
    }
    None
}

/// Signature des filtres : si on les change, les vidéos refusées sont réexaminées.
fn filter_key(s: &Source) -> String {
    format!("{}|{}|{}|{}", s.link_include, s.link_exclude, s.link_search_in, s.link_max_age_days)
}

#[derive(Serialize, Deserialize, Default)]
struct Rejected {
    key: String,
    ids: Vec<String>,
}

fn load_rejected(file: &Path, key: &str) -> Rejected {
    let r: Rejected = std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if r.key == key {
        r
    } else {
        Rejected { key: key.to_string(), ids: vec![] }
    }
}

fn archive_ids(dir: &Path) -> HashSet<String> {
    std::fs::read_to_string(dir.join(".deja-telecharges.txt"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_whitespace().nth(1).map(String::from))
        .collect()
}

/// Oublie qu'on a téléchargé ces vidéos (pour reparcourir une playlist).
fn forget_archived(dir: &Path, ids: &[String]) {
    let p = dir.join(".deja-telecharges.txt");
    let Ok(txt) = std::fs::read_to_string(&p) else { return };
    let ids: HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let keep: Vec<&str> = txt.lines().filter(|l| !l.split_whitespace().nth(1).is_some_and(|id| ids.contains(id))).collect();
    let _ = std::fs::write(&p, keep.join("\n") + if keep.is_empty() { "" } else { "\n" });
}

/// Une chaîne YouTube sans onglet → l'onglet « Vidéos » (sinon on obtient la liste des onglets).
pub fn normalize_url(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let is_channel = (u.contains("youtube.com/@") || u.contains("youtube.com/channel/") || u.contains("youtube.com/c/") || u.contains("youtube.com/user/"))
        && !["/videos", "/streams", "/shorts", "/playlists", "/live", "/podcasts"].iter().any(|t| u.ends_with(t))
        && !u.contains("watch?");
    if is_channel {
        format!("{u}/videos")
    } else {
        u.to_string()
    }
}

fn is_youtube(url: &str) -> bool {
    url.contains("youtube.com") || url.contains("youtu.be")
}

/// yt-dlp prêt à l'emploi (notre copie, et Deno pour YouTube).
pub(crate) fn ytdlp(data_dir: &Path, url: &str) -> Result<std::process::Command> {
    let (bin, ours) = crate::tools::ytdlp(data_dir, false)?;
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("--no-warnings");
    let deno = if is_youtube(url) { crate::tools::deno(data_dir, false).ok() } else { crate::tools::deno_path(data_dir) };
    if let (true, Some(d)) = (ours, deno) {
        cmd.args(["--js-runtimes", &format!("deno:{}", d.to_string_lossy())]);
    }
    crate::tools::quiet(&mut cmd);
    Ok(cmd)
}

pub(crate) fn ytdlp_error(stderr: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr);
    let line = err.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("échec de la lecture de la page").trim();
    let line = line.trim_start_matches("ERROR: ");
    if line.contains("Sign in") || line.contains("confirm you") {
        format!("{line} — YouTube bloque temporairement cet ordinateur, réessayez plus tard")
    } else {
        line.to_string()
    }
}

/// Date locale de publication (la date UTC de YouTube peut tomber la veille).
fn local_date(v: &Value) -> Option<NaiveDate> {
    for k in ["release_timestamp", "timestamp"] {
        if let Some(t) = v[k].as_i64() {
            if let Some(d) = Local.timestamp_opt(t, 0).single() {
                return Some(d.date_naive());
            }
        }
    }
    v["upload_date"].as_str().and_then(|d| NaiveDate::parse_from_str(d, "%Y%m%d").ok())
}

/// Seuls les liens web sont acceptés : un « lien » commençant par « - » serait
/// pris par yt-dlp pour une option (certaines lancent des commandes).
pub fn check_url(url: &str) -> Result<()> {
    let u = url.trim();
    anyhow::ensure!((u.starts_with("https://") || u.starts_with("http://")) && !u.contains(char::is_whitespace), "lien invalide : {u} (il doit commencer par https://)");
    Ok(())
}

/// Une playlist (et pas une chaîne) : son contenu ne change pas, ou peu.
pub fn is_playlist(url: &str) -> bool {
    url.contains("list=") || url.contains("/playlist") || url.contains("/sets/")
}

/// Ordre de recherche effectif pour ce lien (voir `Source::link_order`).
pub fn order_for(s: &Source, url: &str) -> &'static str {
    match s.link_order.as_str() {
        "recent" => "recent",
        "walk" => "walk",
        "random" => "random",
        "oldest" => "oldest",
        _ if is_playlist(url) => "walk",
        _ => "recent",
    }
}

/// Liste complète au-delà de laquelle on ne lit pas (une seule requête rapide).
const FULL_LIST_MAX: u32 = 3000;

/// Examine un lien. `test` : on montre tout (y compris ce qui a déjà été refusé).
/// `backup` : lien de secours (voir `Source::link_first`).
pub fn scan(data_dir: &Path, s: &Source, url: &str, dir: &Path, test: bool, backup: bool) -> Result<Vec<Candidate>> {
    check_url(url)?;
    let url = normalize_url(url);
    let order = order_for(s, &url);
    // « Les plus récentes » : on examine les N premières de la page.
    // Autres modes : toute la liste, et on prend N vidéos pas encore récupérées
    // (pas plus que ce que le cache garde : sinon elles seraient aussitôt effacées).
    let full = order != "recent";
    let n = if full { s.link_scan.clamp(1, 200).min(s.rss_keep.max(1)) } else { s.link_scan.clamp(1, 200) };
    let today = Local::now().date_naive();
    // 1. liste rapide
    let end = if full { FULL_LIST_MAX } else { n };
    let out = ytdlp(data_dir, &url)?
        .args(["--flat-playlist", "-J", "--playlist-end", &end.to_string(), "--"])
        .arg(&url)
        .output()
        .context("lancement de yt-dlp")?;
    if !out.status.success() && out.stdout.is_empty() {
        anyhow::bail!("{}", ytdlp_error(&out.stderr));
    }
    let v: Value = serde_json::from_slice(&out.stdout).context("réponse illisible de yt-dlp")?;
    let mut entries: Vec<Value> = match v["entries"].as_array() {
        Some(e) => e.clone(),
        None => vec![v.clone()], // une seule vidéo
    };
    match order {
        "oldest" => entries.reverse(),
        "random" => {
            for i in (1..entries.len()).rev() {
                entries.swap(i, (crate::rules::rand_u64() % (i as u64 + 1)) as usize);
            }
        }
        _ => {}
    }
    let mut archived = archive_ids(dir);
    // Toute la liste a déjà été prise : on recommence au début (si demandé).
    if full && !test && s.link_loop {
        let ids: Vec<String> = entries.iter().filter_map(|e| e["id"].as_str().map(String::from)).collect();
        if !ids.is_empty() && ids.iter().all(|id| archived.contains(id)) {
            tracing::info!("liens : toute la liste {url} a été prise, on recommence");
            forget_archived(dir, &ids);
            archived = archive_ids(dir);
        }
    }
    let key = filter_key(s);
    // (un lien de secours a sa propre limite d'âge, donc sa propre liste)
    let rejected_file = dir.join(if backup { ".ecartees-secours.json" } else { ".ecartees.json" });
    let mut rejected = load_rejected(&rejected_file, &key);
    let title_only = !matches!(s.link_search_in.as_str(), "title_desc" | "all");
    let mut list: Vec<Candidate> = vec![];
    let mut to_detail: Vec<String> = vec![];
    let mut already = 0usize;
    for e in entries.iter().take(if full { usize::MAX } else { n as usize }) {
        if full && to_detail.len() >= n as usize {
            break;
        }
        let id = e["id"].as_str().unwrap_or("").to_string();
        if id.is_empty() {
            continue;
        }
        let title = e["title"].as_str().unwrap_or("").to_string();
        let link = e["webpage_url"].as_str().or(e["url"].as_str()).map(String::from).unwrap_or_else(|| {
            if is_youtube(&url) { format!("https://www.youtube.com/watch?v={id}") } else { url.clone() }
        });
        let mut c = Candidate { id: id.clone(), title: title.clone(), date: None, url: link.clone(), take: false, reason: String::new() };
        if archived.contains(&id) {
            if full {
                already += 1; // (une longue playlist : on ne liste pas tout ce qui est déjà pris)
                continue;
            }
            if test {
                c.reason = "déjà téléchargée".into();
                list.push(c);
            }
            continue;
        }
        if !test && rejected.ids.contains(&id) {
            continue;
        }
        // Les titres suffisent pour un premier tri
        if title_only && !title.is_empty() {
            if let Some(why) = keyword_check(s, &title, "", &[]) {
                if !rejected.ids.contains(&id) {
                    rejected.ids.push(id.clone());
                }
                c.reason = why;
                list.push(c);
                continue;
            }
        }
        if check_url(&link).is_ok() {
            to_detail.push(link);
        }
        list.push(c);
    }
    // 2. détails de ce qui reste
    if !to_detail.is_empty() {
        let out = ytdlp(data_dir, &url)?.args(["-j", "--skip-download", "--ignore-errors", "--"]).args(&to_detail).output().context("lancement de yt-dlp")?;
        let mut seen = HashSet::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let Ok(d) = serde_json::from_str::<Value>(line) else { continue };
            let id = d["id"].as_str().unwrap_or("").to_string();
            let Some(c) = list.iter_mut().find(|c| c.id == id) else { continue };
            seen.insert(id.clone());
            let date = local_date(&d);
            c.date = date.map(|x| x.to_string());
            if let Some(t) = d["title"].as_str() {
                c.title = t.to_string();
            }
            if let Some(u) = d["webpage_url"].as_str() {
                c.url = u.to_string();
            }
            let live = d["live_status"].as_str().unwrap_or("");
            if live == "is_upcoming" || live == "is_live" {
                c.reason = "pas encore disponible (direct ou première à venir)".into();
                continue; // réessayée à la prochaine vérification
            }
            let too_old = s.link_max_age_days > 0
                && date.map(|x| x < today - chrono::Duration::days(s.link_max_age_days as i64 - 1)).unwrap_or(false);
            let tags: Vec<String> = d["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(String::from)).collect()).unwrap_or_default();
            let why = if too_old {
                Some(match s.link_max_age_days {
                    1 => "pas d'aujourd'hui".to_string(),
                    n => format!("plus vieille que {n} jours"),
                })
            } else {
                keyword_check(s, &c.title, d["description"].as_str().unwrap_or(""), &tags)
            };
            match why {
                Some(w) => {
                    c.reason = w;
                    if !rejected.ids.contains(&id) {
                        rejected.ids.push(id);
                    }
                }
                None => {
                    c.take = true;
                    c.reason = "nouvelle : sera téléchargée".into();
                }
            }
        }
        for c in list.iter_mut().filter(|c| c.reason.is_empty() && !seen.contains(&c.id)) {
            c.reason = "inaccessible (privée, réservée aux membres…)".into();
        }
    }
    if full && test && already > 0 {
        let left = entries.len().saturating_sub(already);
        let what = if left == 0 {
            if s.link_loop { "toute la liste a déjà été prise : on recommencera au début".to_string() } else { "toute la liste a déjà été prise : plus rien de nouveau".to_string() }
        } else {
            format!("{already} déjà prise(s) sur {}, il en reste {left}", entries.len())
        };
        list.insert(0, Candidate { id: String::new(), title: what, date: None, url: url.clone(), take: false, reason: String::new() });
    }
    if !test {
        rejected.ids.truncate(2000);
        let _ = std::fs::write(&rejected_file, serde_json::to_string(&rejected).unwrap_or_default());
    }
    Ok(list)
}

/// Cherche et télécharge les nouvelles vidéos d'un lien. Retourne le nombre de fichiers ajoutés.
pub fn fetch(data_dir: &Path, s: &Source, url: &str, dir: &Path, backup: bool) -> Result<usize> {
    let list = scan(data_dir, s, url, dir, false, backup)?;
    let mut new = 0;
    let mut errors = vec![];
    for c in list.iter().filter(|c| c.take) {
        let date = c.date.clone().unwrap_or_else(|| Local::now().date_naive().to_string());
        let before = crate::rules::list_files(dir, false).len();
        let mut cmd = ytdlp(data_dir, &c.url)?;
        // (--no-mtime : la date du fichier = son arrivée, pour le ménage du cache)
        cmd.arg("--no-progress")
            .arg("--no-mtime")
            .args(["--download-archive", &dir.join(".deja-telecharges.txt").to_string_lossy()])
            .args(["-o", &dir.join(format!("{date} - %(title).90B.%(ext)s")).to_string_lossy()]);
        if crate::tools::which("ffmpeg").is_some() {
            cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "2"]);
        } else {
            cmd.args(["-f", "bestaudio[ext=m4a]/bestaudio[acodec^=mp4a]/bestaudio[ext=mp3]/bestaudio"]);
        }
        if check_url(&c.url).is_err() {
            continue;
        }
        let out = cmd.arg("--").arg(&c.url).output().context("lancement de yt-dlp")?;
        if out.status.success() {
            new += crate::rules::list_files(dir, false).len().saturating_sub(before);
        } else {
            errors.push(format!("« {} » : {}", c.title, ytdlp_error(&out.stderr)));
        }
    }
    if !errors.is_empty() && new == 0 {
        anyhow::bail!("{}", errors.join(" ; "));
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlists_parcourues() {
        let s = Source::default();
        assert_eq!(order_for(&s, "https://www.youtube.com/playlist?list=PL123"), "walk");
        assert_eq!(order_for(&s, "https://www.youtube.com/@MaChaine"), "recent");
        let s = Source { link_order: "random".into(), ..Default::default() };
        assert_eq!(order_for(&s, "https://www.youtube.com/@MaChaine"), "random");
        assert!(Source::default().link_loop, "recommencer par défaut");
        // recommencer : on oublie les vidéos de cette liste, pas celles des autres liens
        let dir = std::env::temp_dir().join(format!("ondaria-liens-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".deja-telecharges.txt"), "youtube a1\nyoutube a2\nyoutube b1\n").unwrap();
        forget_archived(&dir, &["a1".into(), "a2".into()]);
        assert_eq!(archive_ids(&dir), HashSet::from(["b1".to_string()]));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn filtres() {
        let mut s = Source { link_include: "Journal, flash".into(), link_exclude: "bande-annonce".into(), ..Default::default() };
        assert!(keyword_check(&s, "Le JOURNAL du 1er décembre", "", &[]).is_none());
        assert!(keyword_check(&s, "Flash info", "", &[]).is_none());
        assert!(keyword_check(&s, "Musique", "le journal", &[]).is_some());
        s.link_search_in = "title_desc".into();
        assert!(keyword_check(&s, "Musique", "le journal", &[]).is_none());
        assert!(keyword_check(&s, "Journal — bande-annonce", "", &[]).is_some());
        s.link_search_in = "all".into();
        s.link_include = "lesona".into();
        assert!(keyword_check(&s, "x", "", &["Lesona SESA".into()]).is_none());
        assert_eq!(normalize_url("https://www.youtube.com/@MaChaine"), "https://www.youtube.com/@MaChaine/videos");
        assert_eq!(normalize_url("https://www.youtube.com/@MaChaine/streams"), "https://www.youtube.com/@MaChaine/streams");
        assert_eq!(normalize_url("https://www.youtube.com/watch?v=abc"), "https://www.youtube.com/watch?v=abc");
        assert!(check_url("--exec=rm -rf ~").is_err());
        assert!(check_url("file:///etc/passwd").is_err());
        assert!(check_url("https://youtu.be/x").is_ok());
    }
}
