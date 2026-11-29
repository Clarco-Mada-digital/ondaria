//! Sources à règles : comment choisir LE fichier à diffuser dans un dossier.
//! Par date dans le nom, par numéro d'épisode, au hasard sans répétition,
//! le plus récent, le plus ancien, par ordre alphabétique.

use crate::audio::decoder::is_audio_file;
use crate::db::Db;
use crate::models::{Advance, MissingPolicy, PickMode, Source, SourceOrigin};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).ok();
    u64::from_le_bytes(b)
}

pub fn pick_index(n: usize) -> usize {
    if n == 0 {
        0
    } else {
        (rand_u64() % n as u64) as usize
    }
}

/// Formats essayés quand aucun n'est précisé.
pub const AUTO_PATTERNS: &[&str] = &[
    "AAAA-MM-JJ", "AAAA_MM_JJ", "AAAA.MM.JJ", "AAAAMMJJ", "JJ-MM-AAAA", "JJ_MM_AAAA", "JJ.MM.AAAA", "JJMMAAAA",
    "JJ-MM-AA", "JJMMAA", "AAMMJJ",
];

/// « AAAA-MM-JJ » (ou « YYYY-MM-DD ») → « 2026-12-01 »
pub fn render_pattern(p: &str, d: NaiveDate) -> String {
    let p = p.replace("YYYY", "AAAA").replace("DD", "JJ").replace("YY", "AA");
    p.replace("AAAA", &format!("{:04}", d.year()))
        .replace("AA", &format!("{:02}", d.year() % 100))
        .replace("MM", &format!("{:02}", d.month()))
        .replace("JJ", &format!("{:02}", d.day()))
}

pub fn source_dir(data_dir: &Path, s: &Source) -> PathBuf {
    match s.origin {
        SourceOrigin::Folder => PathBuf::from(&s.folder),
        _ => data_dir.join("cache").join(format!("source-{}", s.id)),
    }
}

pub fn list_files(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut v = vec![];
    crate::library::walk(dir, recursive, &mut v);
    v
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Clé de tri « naturelle » : premier nombre trouvé dans le nom, puis le nom.
fn natural_key(p: &Path) -> (u64, String) {
    let n = name_of(p);
    let mut num: Option<u64> = None;
    let mut cur = String::new();
    for ch in n.chars() {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            break;
        }
    }
    if !cur.is_empty() {
        num = cur.get(..cur.len().min(18)).and_then(|c| c.parse().ok());
    }
    (num.unwrap_or(u64::MAX), n.to_lowercase())
}

fn mtime(p: &Path) -> std::time::SystemTime {
    std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH)
}

#[derive(Serialize, Debug, Clone)]
pub struct Resolution {
    pub files: Vec<String>,
    /// Explication lisible du choix (affichée dans l'interface).
    pub reason: String,
    pub ok: bool,
}

/// Détermine le(s) fichier(s) à diffuser. Si `commit`, la position (épisode,
/// tirage aléatoire) est mémorisée : à n'utiliser qu'au moment de la diffusion.
pub fn resolve(db: &Db, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    let mut r = resolve_hold(db, data_dir, s, date, commit);
    // Répéter chaque fichier N fois d'affilée
    let n = s.repeat_each.clamp(1, 20) as usize;
    if n > 1 && !r.files.is_empty() {
        r.files = r.files.iter().flat_map(|f| std::iter::repeat(f.clone()).take(n)).collect();
        r.reason = format!("{} — chaque fichier {n} fois", r.reason);
    }
    r
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Hold {
    files: Vec<String>,
    date: String,
    plays: u32,
}

/// Garde le même choix pendant la journée ou pendant N diffusions, si demandé.
fn resolve_hold(db: &Db, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    let holdable = !matches!(s.mode, PickMode::Date | PickMode::Fixed) && s.advance != Advance::EachPlay;
    if !holdable {
        return resolve_inner(db, data_dir, s, date, commit);
    }
    let key = format!("source:{}:hold", s.id);
    let ds = date.to_string();
    let hold: Option<Hold> = db.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok());
    if let Some(h) = hold {
        let still = match s.advance {
            Advance::Daily => h.date == ds,
            Advance::EveryN => h.plays < s.advance_every.max(1),
            Advance::EachPlay => false,
        };
        if still && !h.files.is_empty() && h.files.iter().all(|f| Path::new(f).exists()) {
            if commit {
                let nh = Hold { files: h.files.clone(), date: h.date.clone(), plays: h.plays + 1 };
                db.kv_set(&key, &serde_json::to_string(&nh).unwrap_or_default());
            }
            let why = match s.advance {
                Advance::Daily => "même fichier toute la journée".to_string(),
                _ => format!("même fichier ({}/{} diffusions)", h.plays + 1, s.advance_every.max(1)),
            };
            return Resolution { files: h.files, reason: why, ok: true };
        }
    }
    let r = resolve_inner(db, data_dir, s, date, commit);
    if commit && r.ok && !r.files.is_empty() {
        let nh = Hold { files: r.files.clone(), date: ds, plays: 1 };
        db.kv_set(&key, &serde_json::to_string(&nh).unwrap_or_default());
    }
    r
}

fn resolve_inner(db: &Db, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    let dir = source_dir(data_dir, s);
    if !dir.is_dir() {
        return fallback(s, &[], format!("dossier introuvable : {}", dir.display()));
    }
    let files = list_files(&dir, s.recursive);
    if files.is_empty() {
        return fallback(s, &files, "le dossier est vide".into());
    }
    let count = s.count.max(1) as usize;
    match s.mode {
        PickMode::Date => {
            let target = date + chrono::Duration::days(s.date_offset as i64);
            let patterns: Vec<String> = if s.date_patterns.iter().any(|p| !p.trim().is_empty()) {
                s.date_patterns.iter().filter(|p| !p.trim().is_empty()).cloned().collect()
            } else {
                AUTO_PATTERNS.iter().map(|s| s.to_string()).collect()
            };
            let mut found: Vec<&PathBuf> = vec![];
            for pat in &patterns {
                let needle = render_pattern(pat, target);
                found = files.iter().filter(|p| name_of(p).contains(&needle)).collect();
                if !found.is_empty() {
                    break;
                }
            }
            found.sort_by_key(|p| natural_key(p));
            if found.is_empty() {
                return fallback(s, &files, format!("aucun fichier daté du {}", target.format("%d/%m/%Y")));
            }
            ok(found.into_iter().take(count).cloned().collect(), format!("fichier daté du {}", target.format("%d/%m/%Y")))
        }
        PickMode::Sequence => {
            let mut sorted = files.clone();
            sorted.sort_by_key(|p| natural_key(p));
            let key = format!("source:{}:last", s.id);
            let last = db.kv_get(&key);
            let mut start = match &last {
                Some(l) => {
                    let lk = natural_key(Path::new(l));
                    sorted.iter().position(|p| natural_key(p) > lk).unwrap_or(sorted.len())
                }
                None => 0,
            };
            if start >= sorted.len() {
                if s.sequence_loop {
                    start = 0;
                } else {
                    return fallback(s, &files, "tous les épisodes ont été diffusés".into());
                }
            }
            let chosen: Vec<PathBuf> = sorted.iter().cycle().skip(start).take(count.min(sorted.len())).cloned().collect();
            if commit {
                if let Some(l) = chosen.last() {
                    db.kv_set(&key, &name_of(l));
                }
            }
            let label = chosen.first().map(|p| name_of(p)).unwrap_or_default();
            ok(chosen, format!("épisode suivant : {label}"))
        }
        PickMode::Random if s.random_no_repeat => {
            let key = format!("source:{}:played", s.id);
            let mut played: Vec<String> =
                db.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
            let mut chosen = vec![];
            for _ in 0..count.min(files.len()) {
                let mut pool: Vec<&PathBuf> =
                    files.iter().filter(|p| !played.contains(&name_of(p)) && !chosen.contains(*p)).collect();
                if pool.is_empty() {
                    // tout a été joué : on recommence, sauf le dernier pour éviter une répétition immédiate
                    let keep = played.last().cloned();
                    played.clear();
                    played.extend(keep);
                    pool = files.iter().filter(|p| !played.contains(&name_of(p)) && !chosen.contains(*p)).collect();
                    if pool.is_empty() {
                        pool = files.iter().collect();
                    }
                }
                let p = pool[pick_index(pool.len())].clone();
                played.push(name_of(&p));
                chosen.push(p);
            }
            if commit {
                db.kv_set(&key, &serde_json::to_string(&played).unwrap_or_default());
            }
            ok(chosen, "tirage aléatoire sans répétition".into())
        }
        PickMode::Fixed => {
            let f = if !s.fixed_file.is_empty() && Path::new(&s.fixed_file).exists() {
                PathBuf::from(&s.fixed_file)
            } else {
                let mut sorted = files.clone();
                sorted.sort_by_key(|p| natural_key(p));
                sorted[0].clone()
            };
            let label = name_of(&f);
            ok(vec![f], format!("toujours le même : {label}"))
        }
        PickMode::Random => {
            let last = db.kv_get(&format!("source:{}:lastrand", s.id));
            let mut chosen = vec![];
            for _ in 0..count.min(files.len()) {
                let pool: Vec<&PathBuf> = files.iter().filter(|p| Some(name_of(p)) != last || files.len() == 1).collect();
                chosen.push(pool[pick_index(pool.len())].clone());
            }
            if commit {
                if let Some(l) = chosen.last() {
                    db.kv_set(&format!("source:{}:lastrand", s.id), &name_of(l));
                }
            }
            ok(chosen, "hasard total (répétitions possibles)".into())
        }
        PickMode::Newest | PickMode::Oldest | PickMode::Alphabetical => {
            let mut sorted = files.clone();
            match s.mode {
                PickMode::Newest => sorted.sort_by_key(|p| std::cmp::Reverse(mtime(p))),
                PickMode::Oldest => sorted.sort_by_key(|p| mtime(p)),
                _ => sorted.sort_by_key(|p| name_of(p).to_lowercase()),
            }
            let label = match s.mode {
                PickMode::Newest => "le plus récent",
                PickMode::Oldest => "le plus ancien",
                _ => "ordre alphabétique",
            };
            ok(sorted.into_iter().take(count).collect(), label.into())
        }
    }
}

fn ok(files: Vec<PathBuf>, reason: String) -> Resolution {
    Resolution { files: files.iter().map(|p| p.to_string_lossy().to_string()).collect(), reason, ok: true }
}

fn fallback(s: &Source, files: &[PathBuf], why: String) -> Resolution {
    let audio: Vec<&PathBuf> = files.iter().filter(|p| is_audio_file(p)).collect();
    match s.missing {
        MissingPolicy::Skip => Resolution { files: vec![], reason: format!("{why} — rien ne sera diffusé"), ok: false },
        MissingPolicy::Newest if !audio.is_empty() => {
            let p = audio.iter().max_by_key(|p| mtime(p)).unwrap();
            Resolution { files: vec![p.to_string_lossy().to_string()], reason: format!("{why} — remplacé par le plus récent"), ok: false }
        }
        MissingPolicy::Random if !audio.is_empty() => {
            let p = audio[pick_index(audio.len())];
            Resolution { files: vec![p.to_string_lossy().to_string()], reason: format!("{why} — remplacé au hasard"), ok: false }
        }
        MissingPolicy::Fallback if !s.fallback_path.is_empty() && Path::new(&s.fallback_path).exists() => Resolution {
            files: vec![s.fallback_path.clone()],
            reason: format!("{why} — fichier de remplacement"),
            ok: false,
        },
        _ => Resolution { files: vec![], reason: format!("{why} — aucun remplacement possible"), ok: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn patterns() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(render_pattern("AAAA-MM-JJ", d), "2026-12-01");
        assert_eq!(render_pattern("JJMMAAAA", d), "01122026");
        assert_eq!(render_pattern("YYYYMMDD", d), "20261201");
        assert_eq!(render_pattern("JJ.MM.AA", d), "01.12.26");
    }
    fn setup(name: &str) -> (Db, PathBuf, Source) {
        let dir = std::env::temp_dir().join(format!("ondaria-test-{name}-{}", rand_u64()));
        std::fs::create_dir_all(dir.join("eps")).unwrap();
        for n in 1..=3 {
            std::fs::write(dir.join("eps").join(format!("Episode {n}.mp3")), b"x").unwrap();
        }
        let db = Db::open(&dir.join("t.db")).unwrap();
        let mut s = Source::default();
        s.id = "s".into();
        s.folder = dir.join("eps").to_string_lossy().to_string();
        s.mode = PickMode::Sequence;
        (db, dir, s)
    }
    fn pick(db: &Db, dir: &Path, s: &Source, d: NaiveDate) -> Vec<String> {
        resolve(db, dir, s, d, true).files.iter().map(|f| name_of(Path::new(f))).collect()
    }

    #[test]
    fn repetitions() {
        let d1 = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let d2 = d1.succ_opt().unwrap();
        // à chaque diffusion : 1, 2, 3, 1
        let (db, dir, s) = setup("each");
        let v: Vec<_> = (0..4).map(|_| pick(&db, &dir, &s, d1)[0].clone()).collect();
        assert_eq!(v, ["Episode 1.mp3", "Episode 2.mp3", "Episode 3.mp3", "Episode 1.mp3"]);
        // une fois par jour : le même toute la journée, le suivant demain
        let (db, dir, mut s) = setup("daily");
        s.advance = Advance::Daily;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d2), ["Episode 2.mp3"]);
        // toutes les 2 diffusions
        let (db, dir, mut s) = setup("every");
        s.advance = Advance::EveryN;
        s.advance_every = 2;
        let v: Vec<_> = (0..5).map(|_| pick(&db, &dir, &s, d1)[0].clone()).collect();
        assert_eq!(v, ["Episode 1.mp3", "Episode 1.mp3", "Episode 2.mp3", "Episode 2.mp3", "Episode 3.mp3"]);
        // chaque fichier 3 fois d'affilée
        let (db, dir, mut s) = setup("repeat");
        s.repeat_each = 3;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3", "Episode 1.mp3", "Episode 1.mp3"]);
        // toujours le même
        let (db, dir, mut s) = setup("fixed");
        s.mode = PickMode::Fixed;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d2), ["Episode 1.mp3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn natural() {
        assert!(natural_key(Path::new("Episode 2.mp3")) < natural_key(Path::new("Episode 10.mp3")));
    }
}
