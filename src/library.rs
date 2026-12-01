//! Bibliothèque : indexation des dossiers, étiquettes, analyse en tâche de fond
//! (volume perçu, silences, forme d'onde), recherche.

use crate::audio::decoder::{self, is_audio_file};
use crate::db::{now_str, Db};
use crate::models::{Folder, Settings, K_FOLDERS, K_SETTINGS};
use anyhow::Result;
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Serialize, Clone, Debug, Default)]
pub struct Track {
    pub id: i64,
    pub path: String,
    pub folder_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub duration: f64,
    pub category: String,
    pub cue_in: f64,
    pub cue_out: f64,
    pub mix_point: f64,
    pub loudness: Option<f64>,
    pub analyzed: bool,
    pub missing: bool,
    pub enabled: bool,
    pub last_played: Option<String>,
    pub play_count: i64,
}

pub const TRACK_COLS: &str = "id,path,folder_id,title,artist,album,genre,year,duration,category,cue_in,cue_out,mix_point,loudness,analyzed,missing,enabled,last_played,play_count";

pub fn row_track(r: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: r.get(0)?,
        path: r.get(1)?,
        folder_id: r.get(2)?,
        title: r.get(3)?,
        artist: r.get(4)?,
        album: r.get(5)?,
        genre: r.get(6)?,
        year: r.get(7)?,
        duration: r.get(8)?,
        category: r.get(9)?,
        cue_in: r.get(10)?,
        cue_out: r.get(11)?,
        mix_point: r.get(12)?,
        loudness: r.get(13)?,
        analyzed: r.get::<_, i64>(14)? != 0,
        missing: r.get::<_, i64>(15)? != 0,
        enabled: r.get::<_, i64>(16)? != 0,
        last_played: r.get(17)?,
        play_count: r.get(18)?,
    })
}

pub fn get_track(db: &Db, id: i64) -> Option<Track> {
    db.with(|c| c.query_row(&format!("SELECT {TRACK_COLS} FROM tracks WHERE id=?1"), [id], row_track).optional())
        .ok()
        .flatten()
}

pub fn get_track_by_path(db: &Db, path: &str) -> Option<Track> {
    db.with(|c| c.query_row(&format!("SELECT {TRACK_COLS} FROM tracks WHERE path=?1"), [path], row_track).optional())
        .ok()
        .flatten()
}

pub fn walk(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            if recursive {
                walk(&p, true, out);
            }
        } else if is_audio_file(&p) {
            out.push(p);
        }
    }
}

fn file_sig(p: &Path) -> (i64, i64) {
    std::fs::metadata(p)
        .map(|m| {
            let mt = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            (mt, m.len() as i64)
        })
        .unwrap_or((0, 0))
}

/// Ajoute (ou met à jour) un fichier isolé dans la bibliothèque. Retourne son id.
pub fn ensure_file(db: &Db, path: &Path, folder: Option<&Folder>) -> Result<i64> {
    ensure_file_ex(db, path, folder).map(|r| r.0)
}

/// Rattache un titre déjà indexé à son dossier et aligne la catégorie héritée.
/// Une catégorie choisie à la main sur le titre (différente de celle du
/// dossier d'origine) est conservée.
fn adopt_existing(db: &Db, id: i64, current_folder: Option<&str>, current_cat: &str, folder: Option<&Folder>) -> Result<()> {
    let Some(f) = folder else { return Ok(()) };
    let old_cat = current_folder
        .and_then(|fid| db.doc_get_typed::<Folder>(K_FOLDERS, fid))
        .map(|x| x.category)
        .unwrap_or_default();
    let inherited = current_cat.is_empty() || current_cat == old_cat;
    let new_cat = if inherited { f.category.as_str() } else { current_cat };
    if current_folder == Some(f.id.as_str()) && new_cat == current_cat {
        return Ok(());
    }
    db.with(|c| {
        c.execute("UPDATE tracks SET folder_id=?2, category=?3 WHERE id=?1", params![id, f.id, new_cat])
    })?;
    Ok(())
}

/// Comme `ensure_file`, et indique si le fichier est nouveau.
pub fn ensure_file_ex(db: &Db, path: &Path, folder: Option<&Folder>) -> Result<(i64, bool)> {
    let ps = path.to_string_lossy().to_string();
    let (mtime, size) = file_sig(path);
    let existing: Option<(i64, i64, i64, i64, Option<String>, String)> = db.with(|c| {
        c.query_row("SELECT id,mtime,size,missing,folder_id,category FROM tracks WHERE path=?1", [&ps], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
        })
        .optional()
    })?;
    if let Some((id, mt, sz, missing, fid, cat)) = existing {
        adopt_existing(db, id, fid.as_deref(), &cat, folder)?;
        if mt == mtime && sz == size {
            if missing != 0 {
                db.with(|c| c.execute("UPDATE tracks SET missing=0 WHERE id=?1", [id]))?;
            }
            return Ok((id, false));
        }
        // Fichier modifié : on relit les étiquettes et on relance l'analyse. Les
        // anciens points de calage ne valent plus (ex. annonce refaite plus longue,
        // avec bips et musique) : on joue le fichier entier en attendant l'analyse,
        // sinon la lecture s'arrêterait à l'ancienne fin.
        let t = decoder::read_tags(path).unwrap_or_default();
        db.with(|c| {
            c.execute(
                "UPDATE tracks SET title=?2,artist=?3,album=?4,genre=?5,year=?6,duration=?7,mtime=?8,size=?9,analyzed=0,missing=0,
                 cue_in=0,cue_out=?7,mix_point=0 WHERE id=?1",
                params![id, t.title, t.artist, t.album, t.genre, t.year, t.duration, mtime, size],
            )
        })?;
        return Ok((id, false));
    }
    let t = decoder::read_tags(path).unwrap_or_default();
    let (fid, cat) = folder.map(|f| (Some(f.id.clone()), f.category.clone())).unwrap_or((None, String::new()));
    db.with(|c| {
        c.execute(
            "INSERT INTO tracks(path,folder_id,title,artist,album,genre,year,duration,category,cue_out,mtime,size,added_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?8,?10,?11,?12)",
            params![ps, fid, t.title, t.artist, t.album, t.genre, t.year, t.duration, cat, mtime, size, now_str()],
        )?;
        Ok((c.last_insert_rowid(), true))
    })
}

/// Change la catégorie d'un dossier et la propage immédiatement aux titres qui
/// l'héritent encore (catégorie vide ou égale à l'ancienne).
pub fn reassign_folder_category(db: &Db, folder_id: &str, old_cat: &str, new_cat: &str) -> Result<usize> {
    if old_cat == new_cat {
        return Ok(0);
    }
    db.with(|c| {
        c.execute(
            "UPDATE tracks SET category=?3 WHERE folder_id=?1 AND (category='' OR category=?2)",
            params![folder_id, old_cat, new_cat],
        )
    })
}

/// Un dossier retiré : ses titres sont détachés et marqués manquants, mais
/// conservés (réglages, historique) pour le jour où le dossier revient.
pub fn detach_folder(db: &Db, folder_id: &str) -> Result<usize> {
    db.with(|c| c.execute("UPDATE tracks SET folder_id=NULL, missing=1 WHERE folder_id=?1", [folder_id]))
}

#[derive(Serialize, Default, Clone, Debug)]
pub struct ScanReport {
    pub added: usize,
    pub missing: usize,
    pub total: usize,
}

/// Indexe tous les dossiers déclarés. Les fichiers disparus sont marqués
/// « manquants » (jamais supprimés : leurs réglages sont conservés).
pub fn scan_all(db: &Db) -> Result<ScanReport> {
    let folders: Vec<Folder> = db.doc_list_typed(K_FOLDERS);
    let mut rep = ScanReport::default();
    for f in folders.iter().filter(|f| f.enabled) {
        let root = PathBuf::from(&f.path);
        if !root.is_dir() {
            tracing::warn!("dossier inaccessible : {}", f.path);
            continue; // disque débranché : on ne marque rien comme manquant
        }
        let mut files = vec![];
        walk(&root, f.recursive, &mut files);
        let seen: HashSet<String> = files.iter().map(|p| p.to_string_lossy().to_string()).collect();
        for p in &files {
            match ensure_file_ex(db, p, Some(f)) {
                Ok((_, true)) => rep.added += 1,
                Ok(_) => {}
                Err(e) => tracing::warn!("indexation {} : {e}", p.display()),
            }
        }
        // Fichiers disparus de ce dossier
        let known: Vec<(i64, String)> = db.with(|c| {
            let mut st = c.prepare("SELECT id,path FROM tracks WHERE folder_id=?1 AND missing=0")?;
            let v = st.query_map([&f.id], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
            Ok(v)
        })?;
        for (id, p) in known {
            if !seen.contains(&p) && !Path::new(&p).exists() {
                db.with(|c| c.execute("UPDATE tracks SET missing=1 WHERE id=?1", [id]))?;
                rep.missing += 1;
            }
        }
        rep.total += files.len();
    }
    Ok(rep)
}

/// Analyse en tâche de fond, un fichier à la fois, à faible priorité.
pub fn start_analyzer(db: Db, wake: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("ondaria-analyse".into())
        .spawn(move || loop {
            let next: Option<(i64, String)> = db
                .with(|c| {
                    c.query_row("SELECT id,path FROM tracks WHERE analyzed=0 AND missing=0 LIMIT 1", [], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()
                })
                .ok()
                .flatten();
            let Some((id, path)) = next else {
                for _ in 0..30 {
                    if wake.swap(false, Ordering::Relaxed) {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
                continue;
            };
            let thr = db.doc_get_typed::<Settings>(K_SETTINGS, "main").unwrap_or_default().silence_threshold_db;
            match decoder::analyze(Path::new(&path), thr) {
                Ok(a) => {
                    let peaks = serde_json::to_string(&a.peaks).unwrap_or_default();
                    let _ = db.with(|c| {
                        c.execute(
                            "UPDATE tracks SET analyzed=1, duration=?2, cue_in=?3, cue_out=?4, mix_point=?5, loudness=?6, peaks=?7 WHERE id=?1",
                            params![id, a.duration, a.cue_in, a.cue_out, a.mix_point, a.loudness, peaks],
                        )
                    });
                }
                Err(e) => {
                    tracing::warn!("analyse impossible {path} : {e}");
                    let _ = db.with(|c| c.execute("UPDATE tracks SET analyzed=2 WHERE id=?1", [id]));
                }
            }
            // On laisse respirer la machine : la diffusion reste prioritaire
            std::thread::sleep(std::time::Duration::from_millis(150));
        })
        .ok();
}

pub fn peaks(db: &Db, id: i64) -> Vec<u8> {
    db.with(|c| c.query_row("SELECT peaks FROM tracks WHERE id=?1", [id], |r| r.get::<_, Option<String>>(0)).optional())
        .ok()
        .flatten()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn gain_for(loudness: Option<f64>, s: &Settings) -> f32 {
    match (loudness, s.loudness_target) {
        (Some(l), Some(t)) if l.is_finite() && l > -70.0 => ((t as f64 - l) as f32).clamp(-18.0, s.max_gain_db),
        _ => 0.0,
    }
}

// ------------------------------------------------------------------ Catégories automatiques

/// La catégorie à donner aux fichiers fabriqués ou récupérés par Ondaria :
/// celle choisie, sinon la première catégorie du bon type (créée au besoin).
pub fn category_for(db: &Db, explicit: &str, kind: &crate::models::ItemKind) -> String {
    use crate::models::{Category, ItemKind, K_CATEGORIES};
    if !explicit.trim().is_empty() {
        return explicit.trim().to_string();
    }
    let cats: Vec<Category> = db.doc_list_typed(K_CATEGORIES);
    if let Some(c) = cats.iter().find(|c| &c.kind == kind) {
        return c.name.clone();
    }
    let (name, color) = match kind {
        ItemKind::Music => ("Musique", "#e8a33d"),
        ItemKind::Jingle => ("Jingles", "#5fb7a5"),
        ItemKind::Spot => ("Pubs", "#d0574f"),
        ItemKind::Show => ("Émissions", "#8f7ad8"),
        ItemKind::Voice => ("Voix & annonces", "#5c9ee8"),
        ItemKind::Other => ("Divers", "#c9a96e"),
    };
    if !cats.iter().any(|c| c.name == name) {
        let id = crate::db::new_id();
        let _ = db.doc_put_typed(K_CATEGORIES, &id, &Category { id: id.clone(), name: name.into(), color: color.into(), kind: kind.clone() }, "automate");
    }
    name.into()
}

/// Donne une catégorie à un fichier (indexé au besoin).
pub fn set_file_category(db: &Db, path: &Path, cat: &str) -> Result<()> {
    let id = ensure_file(db, path, None)?;
    db.with(|c| c.execute("UPDATE tracks SET category=?2 WHERE id=?1", params![id, cat]))?;
    Ok(())
}

/// Indexe les fichiers d'un dossier et donne `cat` à ceux qui n'en ont pas encore,
/// ou qui avaient `old` (changement de catégorie de la source). Retourne le nombre de titres mis à jour.
pub fn tag_dir(db: &Db, dir: &Path, recursive: bool, cat: &str, old: Option<&str>) -> Result<usize> {
    if cat.is_empty() || !dir.is_dir() {
        return Ok(0);
    }
    let mut files = vec![];
    walk(dir, recursive, &mut files);
    let mut n = 0;
    for p in &files {
        let id = ensure_file(db, p, None)?;
        n += db.with(|c| {
            c.execute(
                "UPDATE tracks SET category=?2 WHERE id=?1 AND (category='' OR category=?3) AND category<>?2",
                params![id, cat, old.unwrap_or("")],
            )
        })?;
    }
    Ok(n)
}
