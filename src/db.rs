//! Persistance : tout est dans SQLite (mode WAL, résistant aux coupures).
//!
//! Les objets de configuration (sources, horloges, grille, émissions, campagnes,
//! flux, réglages…) sont des « documents » JSON versionnés : chaque modification
//! est enregistrée immédiatement ET archivée dans l'historique. Rien ne se perd,
//! tout se restaure.

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS docs (
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    data TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (kind, id)
);
CREATE TABLE IF NOT EXISTS docs_history (
    rev INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    data TEXT,
    action TEXT NOT NULL,
    author TEXT,
    at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS docs_history_idx ON docs_history(kind, id);

CREATE TABLE IF NOT EXISTS tracks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    folder_id TEXT,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT NOT NULL DEFAULT '',
    genre TEXT NOT NULL DEFAULT '',
    year INTEGER,
    duration REAL NOT NULL DEFAULT 0,
    category TEXT NOT NULL DEFAULT '',
    cue_in REAL NOT NULL DEFAULT 0,
    cue_out REAL NOT NULL DEFAULT 0,
    mix_point REAL NOT NULL DEFAULT 0,
    loudness REAL,
    peaks TEXT,
    analyzed INTEGER NOT NULL DEFAULT 0,
    missing INTEGER NOT NULL DEFAULT 0,
    enabled INTEGER NOT NULL DEFAULT 1,
    mtime INTEGER NOT NULL DEFAULT 0,
    size INTEGER NOT NULL DEFAULT 0,
    added_at TEXT NOT NULL,
    last_played TEXT,
    play_count INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS tracks_cat ON tracks(category);
CREATE INDEX IF NOT EXISTS tracks_folder ON tracks(folder_id);

CREATE TABLE IF NOT EXISTS play_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    started_at TEXT NOT NULL,
    ended_at TEXT,
    track_id INTEGER,
    path TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    kind TEXT NOT NULL,
    origin TEXT NOT NULL DEFAULT '',
    campaign_id TEXT
);
CREATE INDEX IF NOT EXISTS play_log_date ON play_log(started_at);
CREATE INDEX IF NOT EXISTS play_log_campaign ON play_log(campaign_id);

CREATE TABLE IF NOT EXISTS kv (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    level TEXT NOT NULL,
    text TEXT NOT NULL,
    link TEXT NOT NULL DEFAULT '',
    read INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS tokens (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    last_used TEXT,
    revoked INTEGER NOT NULL DEFAULT 0
);
"#;

pub fn now_str() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("ouverture de {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        // Titres retirés de la bibliothèque à la main : cachés partout, jamais
        // réindexés ni diffusés par l'automate (le fichier reste sur le disque).
        if !conn.prepare("SELECT 1 FROM pragma_table_info('tracks') WHERE name='removed'")?.exists([])? {
            conn.execute_batch("ALTER TABLE tracks ADD COLUMN removed INTEGER NOT NULL DEFAULT 0")?;
        }
        Ok(Self { conn: Arc::new(Mutex::new(conn)) })
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let c = self.conn.lock();
        Ok(f(&c)?)
    }

    // ---------- Documents versionnés ----------

    pub fn doc_list(&self, kind: &str) -> Result<Vec<Value>> {
        self.with(|c| {
            let mut st = c.prepare("SELECT data FROM docs WHERE kind=?1 AND deleted=0 ORDER BY rowid")?;
            let rows = st.query_map([kind], |r| r.get::<_, String>(0))?;
            Ok(rows.filter_map(|r| r.ok()).filter_map(|s| serde_json::from_str(&s).ok()).collect())
        })
    }

    pub fn doc_list_typed<T: DeserializeOwned>(&self, kind: &str) -> Vec<T> {
        self.doc_list(kind)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| match serde_json::from_value(v) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!("document {kind} illisible : {e}");
                    None
                }
            })
            .collect()
    }

    pub fn doc_get(&self, kind: &str, id: &str) -> Result<Option<Value>> {
        self.with(|c| {
            c.query_row("SELECT data FROM docs WHERE kind=?1 AND id=?2 AND deleted=0", params![kind, id], |r| {
                r.get::<_, String>(0)
            })
            .optional()
        })
        .map(|o| o.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub fn doc_get_typed<T: DeserializeOwned>(&self, kind: &str, id: &str) -> Option<T> {
        self.doc_get(kind, id).ok().flatten().and_then(|v| serde_json::from_value(v).ok())
    }

    /// Crée ou remplace un document. L'ancien contenu est archivé.
    pub fn doc_put(&self, kind: &str, id: &str, data: &Value, author: &str) -> Result<()> {
        let s = serde_json::to_string(data)?;
        let now = now_str();
        self.with(|c| {
            let prev: Option<String> = c
                .query_row("SELECT data FROM docs WHERE kind=?1 AND id=?2 AND deleted=0", params![kind, id], |r| r.get(0))
                .optional()?;
            if prev.as_deref() == Some(s.as_str()) {
                return Ok(()); // rien n'a changé
            }
            c.execute(
                "INSERT INTO docs(kind,id,data,updated_at,deleted) VALUES(?1,?2,?3,?4,0)
                 ON CONFLICT(kind,id) DO UPDATE SET data=excluded.data, updated_at=excluded.updated_at, deleted=0",
                params![kind, id, s, now],
            )?;
            c.execute(
                "INSERT INTO docs_history(kind,id,data,action,author,at) VALUES(?1,?2,?3,?4,?5,?6)",
                params![kind, id, s, if prev.is_some() { "modification" } else { "création" }, author, now],
            )?;
            Ok(())
        })
    }

    pub fn doc_put_typed<T: Serialize>(&self, kind: &str, id: &str, data: &T, author: &str) -> Result<()> {
        self.doc_put(kind, id, &serde_json::to_value(data)?, author)
    }

    /// Suppression « douce » : le document part à la corbeille, restaurable.
    pub fn doc_delete(&self, kind: &str, id: &str, author: &str) -> Result<()> {
        let now = now_str();
        self.with(|c| {
            c.execute("UPDATE docs SET deleted=1, updated_at=?3 WHERE kind=?1 AND id=?2", params![kind, id, now])?;
            c.execute(
                "INSERT INTO docs_history(kind,id,data,action,author,at) VALUES(?1,?2,NULL,'suppression',?3,?4)",
                params![kind, id, author, now],
            )?;
            Ok(())
        })
    }

    pub fn doc_history(&self, kind: Option<&str>, id: Option<&str>, limit: i64) -> Result<Vec<Value>> {
        self.with(|c| {
            let mut st = c.prepare(
                "SELECT rev,kind,id,data,action,author,at FROM docs_history
                 WHERE (?1 IS NULL OR kind=?1) AND (?2 IS NULL OR id=?2) ORDER BY rev DESC LIMIT ?3",
            )?;
            let rows = st.query_map(params![kind, id, limit], |r| {
                let data: Option<String> = r.get(3)?;
                Ok(serde_json::json!({
                    "rev": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "id": r.get::<_, String>(2)?,
                    "data": data.and_then(|d| serde_json::from_str::<Value>(&d).ok()),
                    "action": r.get::<_, String>(4)?, "author": r.get::<_, Option<String>>(5)?, "at": r.get::<_, String>(6)?,
                }))
            })?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })
    }

    /// Restaure une révision précise de l'historique.
    pub fn doc_restore(&self, rev: i64, author: &str) -> Result<(String, String)> {
        let (kind, id, data): (String, String, Option<String>) = self.with(|c| {
            c.query_row("SELECT kind,id,data FROM docs_history WHERE rev=?1", [rev], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
        })?;
        let data = data.context("cette révision est une suppression ; choisissez la version précédente")?;
        let v: Value = serde_json::from_str(&data)?;
        self.doc_put(&kind, &id, &v, author)?;
        Ok((kind, id))
    }

    // ---------- Petites valeurs d'état (non versionnées) ----------

    pub fn kv_get(&self, key: &str) -> Option<String> {
        self.with(|c| c.query_row("SELECT value FROM kv WHERE key=?1", [key], |r| r.get(0)).optional())
            .ok()
            .flatten()
    }

    pub fn kv_set(&self, key: &str, value: &str) {
        let _ = self.with(|c| {
            c.execute(
                "INSERT INTO kv(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![key, value],
            )
        });
    }

    // ---------- Sauvegardes ----------

    /// Copie cohérente de la base (même pendant la diffusion).
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if dest.exists() {
            std::fs::remove_file(dest)?;
        }
        let d = dest.to_string_lossy().to_string();
        self.with(|c| c.execute("VACUUM INTO ?1", [d]))?;
        Ok(())
    }
}

/// Identifiant court, lisible et unique.
pub fn new_id() -> String {
    let mut b = [0u8; 6];
    getrandom::getrandom(&mut b).ok();
    b.iter().map(|x| format!("{x:02x}")).collect()
}
