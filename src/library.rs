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

/// Comme `ensure_file`, et indique si le fichier est nouveau.
pub fn ensure_file_ex(db: &Db, path: &Path, folder: Option<&Folder>) -> Result<(i64, bool)> {
    let ps = path.to_string_lossy().to_string();
    let (mtime, size) = file_sig(path);
    let existing: Option<(i64, i64, i64, i64)> = db.with(|c| {
        c.query_row("SELECT id,mtime,size,missing FROM tracks WHERE path=?1", [&ps], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()
    })?;
    if let Some((id, mt, sz, missing)) = existing {
        if mt == mtime && sz == size {
            if missing != 0 {
                db.with(|c| c.execute("UPDATE tracks SET missing=0 WHERE id=?1", [id]))?;
            }
            return Ok((id, false));
        }
        // Fichier modifié : on relit les étiquettes et on relance l'analyse
        let t = decoder::read_tags(path).unwrap_or_default();
        db.with(|c| {
            c.execute(
                "UPDATE tracks SET title=?2,artist=?3,album=?4,genre=?5,year=?6,duration=?7,mtime=?8,size=?9,analyzed=0,missing=0 WHERE id=?1",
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
