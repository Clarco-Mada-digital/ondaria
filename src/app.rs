//! État partagé de l'application et tâches de fond (journal de diffusion,
//! reprise après coupure, alertes, sauvegardes, indexation).

use crate::audio::engine::{Cmd, EngineEvent, EngineHandle, QueueItem};
use crate::db::{now_str, Db};
use crate::models::*;
use crate::stream::StreamManager;
use parking_lot::RwLock;
use rusqlite::params;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Serialize, Clone, Debug)]
pub struct Notice {
    pub id: i64,
    pub at: String,
    pub text: String,
    /// « info », « warn » (à vérifier), « critical » (urgent : reste affiché jusqu'à confirmation)
    pub level: String,
    /// Page concernée (« programmation?t=verification »…)
    pub link: String,
    pub read: bool,
}

/// Importance et page concernée d'une alerte, d'après son texte.
pub fn classify(text: &str) -> (&'static str, &'static str) {
    let t = text.trim_start();
    if t.starts_with('🔇') {
        ("critical", "antenne")
    } else if t.contains("hors ligne") && t.contains("Flux") {
        ("critical", "diffusion")
    } else if t.starts_with("✅") {
        ("info", "diffusion")
    } else if t.starts_with("📅") {
        ("warn", "programmation?t=verification")
    } else if t.starts_with("Lecture impossible") {
        ("warn", "bibliotheque")
    } else if t.contains("pas de nouvelle publication") {
        ("warn", "programmation?t=sources")
    } else if t.starts_with("⚠️ Studio") {
        ("warn", "studio")
    } else if t.starts_with("⚠️ « ") {
        // émission qui devait passer maintenant et n'a rien trouvé
        ("critical", "programmation?t=emissions")
    } else if t.starts_with('📨') {
        ("warn", "messages")
    } else if t.starts_with('🔋') {
        ("warn", "antenne")
    } else if t.starts_with('💾') {
        (if t.contains("presque plein") { "critical" } else { "warn" }, "journal")
    } else if t.starts_with("⬆️") {
        ("info", "reglages?t=majs")
    } else if t.starts_with("⚠️") {
        ("warn", "")
    } else {
        ("info", "")
    }
}

pub struct App {
    pub db: Db,
    pub data_dir: PathBuf,
    pub engine: EngineHandle,
    pub streams: Arc<StreamManager>,
    pub listen: Arc<crate::stream::listen::LocalListen>,
    settings: RwLock<Settings>,
    analyzer_wake: Arc<AtomicBool>,
    pub notices: tokio::sync::broadcast::Sender<Notice>,
    pub local_output: Arc<AtomicBool>,
    /// Volume des haut-parleurs de cet ordinateur (pas de la diffusion).
    pub monitor: Arc<crate::audio::output::Monitor>,
    /// Pré-écoute sur une autre carte son (les auditeurs ne l'entendent pas)
    pub cue: crate::audio::cue::Cue,
    /// Enregistrement des interventions préparées (hors antenne)
    pub voice_rec: crate::voicetrack::VoiceRecorder,
    pub scanning: AtomicBool,
    pub started_at: i64,
    /// Extinction programmée (horodatage en ms, 0 = aucune) et jeton
    /// d'annulation : incrémenter `shutdown_gen` annule le compte à rebours.
    pub shutdown_at: AtomicI64,
    pub shutdown_gen: AtomicU64,
}

impl App {
    pub fn new(db: Db, data_dir: PathBuf, engine: EngineHandle, streams: Arc<StreamManager>, s: Settings) -> Arc<Self> {
        let (notices, _) = tokio::sync::broadcast::channel(64);
        let monitor = {
            let vol = db.kv_get("monitor:volume").and_then(|v| v.parse().ok()).unwrap_or(1.0);
            let muted = db.kv_get("monitor:muted").as_deref() == Some("1");
            Arc::new(crate::audio::output::Monitor::new(vol, muted))
        };
        Arc::new(Self {
            listen: crate::stream::listen::LocalListen::new(engine.clone()),
            db,
            data_dir,
            engine,
            streams,
            local_output: Arc::new(AtomicBool::new(s.local_output)),
            monitor,
            cue: crate::audio::cue::Cue::new(),
            voice_rec: Default::default(),
            settings: RwLock::new(s),
            analyzer_wake: Arc::new(AtomicBool::new(false)),
            notices,
            scanning: AtomicBool::new(false),
            started_at: chrono::Utc::now().timestamp_millis(),
            shutdown_at: AtomicI64::new(0),
            shutdown_gen: AtomicU64::new(0),
        })
    }

    pub fn analyzer_flag(&self) -> Arc<AtomicBool> {
        self.analyzer_wake.clone()
    }
    pub fn wake_analyzer(&self) {
        self.analyzer_wake.store(true, Ordering::Relaxed);
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().clone()
    }

    /// Enregistre de nouveaux réglages (versionnés) et les applique à chaud.
    pub fn save_settings(&self, s: Settings, author: &str) -> anyhow::Result<()> {
        self.db.doc_put_typed(K_SETTINGS, "main", &s, author)?;
        self.apply_settings(&s);
        *self.settings.write() = s;
        Ok(())
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = self.settings();
        f(&mut s);
        let _ = self.save_settings(s, "automate");
    }

    /// Met l'antenne en marche ou l'arrête (avec fondu), et le mémorise.
    pub fn set_on_air(&self, on: bool, author: &str) {
        let mut s = self.settings();
        if s.on_air == on {
            return;
        }
        s.on_air = on;
        if !on {
            self.engine.send(Cmd::StopOverlays);
            self.engine.send(Cmd::Clear);
            self.engine.send(Cmd::Stop);
            self.engine.send(Cmd::Pause(false));
            self.streams.set_meta(&s.station_slogan, &s.station_name);
        }
        let _ = self.save_settings(s, author);
        tracing::info!("antenne {}", if on { "en marche" } else { "arrêtée" });
    }

    pub fn apply_settings(&self, s: &Settings) {
        self.engine.send(Cmd::SetCrossfade(s.crossfade));
        self.engine.send(Cmd::SetMasterGain(s.master_gain_db));
        self.local_output.store(s.local_output, Ordering::Relaxed);
        self.engine.mic.set_params(s.mic.gain_db, s.mic.duck_db, s.mic.fade_s);
        *self.engine.mic.device.write() = s.mic.device.clone();
        self.streams.set_station(&s.station_name, &s.station_genre, &s.station_url);
    }

    pub fn apply_streams(&self) {
        let outs: Vec<StreamOutput> = self.db.doc_list_typed(K_STREAMS);
        self.streams.apply(outs);
    }

    /// Notification dans l'interface, et à l'extérieur (Telegram, webhook) si demandé.
    pub fn alert(&self, text: String, external: bool) {
        tracing::info!("alerte : {text}");
        let (level, link) = classify(&text);
        let at = now_str();
        // Gardée dans l'historique (les 500 dernières) : rien ne se perd si personne ne regardait
        let id = self
            .db
            .with(|c| {
                c.execute("INSERT INTO notices(at,level,text,link) VALUES(?1,?2,?3,?4)", rusqlite::params![at, level, text, link])?;
                let id = c.last_insert_rowid();
                c.execute("DELETE FROM notices WHERE id <= ?1 - 500", [id])?;
                Ok(id)
            })
            .unwrap_or(0);
        let _ = self.notices.send(Notice { id, at, text: text.clone(), level: level.into(), link: link.into(), read: false });
        if !external {
            return;
        }
        let a = self.settings().alerts;
        let station = self.settings().station_name;
        std::thread::spawn(move || {
            let msg = format!("[{station}] {text}");
            if !a.telegram_bot_token.is_empty() && !a.telegram_chat_id.is_empty() {
                let url = format!("https://api.telegram.org/bot{}/sendMessage", a.telegram_bot_token);
                if let Err(e) = ureq::post(&url)
                    .timeout(std::time::Duration::from_secs(15))
                    .set("Content-Type", "application/json")
                    .send_string(&serde_json::json!({ "chat_id": a.telegram_chat_id, "text": msg }).to_string())
                {
                    // (l'erreur contient l'adresse, donc le jeton du bot : on le masque)
                    tracing::warn!("Telegram : {}", e.to_string().replace(&a.telegram_bot_token, "•••"));
                }
            }
            if !a.webhook_url.is_empty() {
                let _ = ureq::post(&a.webhook_url)
                    .timeout(std::time::Duration::from_secs(15))
                    .set("Content-Type", "application/json")
                    .send_string(&serde_json::json!({ "station": station, "text": text }).to_string());
            }
        });
    }

    /// Une sauvegarde par jour, conservée N jours.
    pub fn daily_backup(&self, keep_days: u32) {
        let dir = self.data_dir.join("sauvegardes");
        let _ = std::fs::create_dir_all(&dir);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let dest = dir.join(format!("ondaria-{today}.db"));
        if !dest.exists() {
            match self.db.backup_to(&dest) {
                Ok(_) => tracing::info!("sauvegarde : {}", dest.display()),
                Err(e) => tracing::warn!("sauvegarde impossible : {e}"),
            }
        }
        let limit = (chrono::Local::now() - chrono::Duration::days(keep_days.max(1) as i64)).format("%Y-%m-%d").to_string();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(d) = n.strip_prefix("ondaria-").and_then(|x| x.strip_suffix(".db")) {
                    if d < limit.as_str() {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
    }
}

/// Journal de diffusion + titre envoyé aux serveurs + statistiques de rotation.
pub fn spawn_logger(app: Arc<App>) {
    let mut rx = app.engine.events.subscribe();
    tokio::spawn(async move {
        loop {
            let ev = match rx.recv().await {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            };
            let app = app.clone();
            tokio::task::spawn_blocking(move || handle_event(&app, ev));
        }
    });
}

fn handle_event(app: &App, ev: EngineEvent) {
    match ev {
        EngineEvent::Started { item, .. } => {
            let now = now_str();
            let _ = app.db.with(|c| {
                c.execute(
                    "INSERT INTO play_log(started_at,track_id,path,title,artist,kind,origin,campaign_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                    params![now, item.track_id, item.path, item.title, item.artist, item.kind.as_str(), item.origin, item.campaign_id],
                )?;
                if let Some(id) = item.track_id {
                    c.execute("UPDATE tracks SET last_played=?2, play_count=play_count+1 WHERE id=?1", params![id, now])?;
                }
                Ok(())
            });
            // Titre envoyé aux auditeurs : la musique et les émissions ; l'habillage affiche la station
            let s = app.settings();
            match item.kind {
                ItemKind::Music | ItemKind::Show | ItemKind::Other => app.streams.set_meta(&item.title, &item.artist),
                _ => {
                    if !app.engine.snapshot.read().overlays.iter().any(|o| o.item.uid == item.uid) {
                        app.streams.set_meta(&s.station_slogan, &s.station_name)
                    }
                }
            }
        }
        EngineEvent::Ended { item, .. } => {
            let _ = app.db.with(|c| {
                c.execute(
                    "UPDATE play_log SET ended_at=?2 WHERE id=(SELECT id FROM play_log WHERE path=?1 AND ended_at IS NULL ORDER BY id DESC LIMIT 1)",
                    params![item.path, now_str()],
                )
            });
        }
        EngineEvent::Error { path, message } => {
            app.alert(format!("Lecture impossible : {path} ({message})"), false);
        }
        EngineEvent::DeadAir { .. } | EngineEvent::AirRestored => {}
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ResumeState {
    item: Option<QueueItem>,
    pos: f64,
    queue: Vec<QueueItem>,
    saved_at: i64,
}

/// Chaque seconde, l'état de l'antenne est enregistré : après une coupure de
/// courant ou un plantage, on reprend exactement là où on en était.
pub fn spawn_resume_saver(app: Arc<App>) {
    tokio::spawn(async move {
        let mut t = tokio::time::interval(std::time::Duration::from_secs(1));
        loop {
            t.tick().await;
            let st = {
                let s = app.engine.snapshot.read();
                ResumeState {
                    item: s.current.as_ref().map(|c| c.item.clone()),
                    pos: s.current.as_ref().map(|c| c.pos).unwrap_or(0.0),
                    queue: s.queue.iter().filter(|q| q.origin.starts_with("Manuel")).cloned().collect(),
                    saved_at: chrono::Utc::now().timestamp_millis(),
                }
            };
            if let Ok(js) = serde_json::to_string(&st) {
                app.db.kv_set("engine.resume", &js);
            }
        }
    });
}

pub fn resume(app: &App) {
    if !app.settings().on_air {
        tracing::info!("antenne arrêtée (dernier état mémorisé) : rien ne démarre");
        return;
    }
    let Some(js) = app.db.kv_get("engine.resume") else { return };
    let Ok(st) = serde_json::from_str::<ResumeState>(&js) else { return };
    let age = chrono::Utc::now().timestamp_millis() - st.saved_at;
    if age > 20 * 60 * 1000 {
        return; // trop ancien : on laisse la grille reprendre la main
    }
    if let Some(it) = st.item {
        if it.end() - st.pos > 5.0 && std::path::Path::new(&it.path).exists() {
            tracing::info!("reprise de « {} » à {:.0} s", it.title, st.pos);
            app.engine.send(Cmd::Resume { item: it, pos: st.pos });
        }
    }
    if !st.queue.is_empty() {
        app.engine.send(Cmd::Enqueue(st.queue));
    }
}

/// Indexation périodique des dossiers.
pub fn spawn_scanner(app: Arc<App>) {
    tokio::spawn(async move {
        loop {
            let a = app.clone();
            let _ = tokio::task::spawn_blocking(move || run_scan(&a)).await;
            let mins = app.settings().scan_interval_min.max(1) as u64;
            tokio::time::sleep(std::time::Duration::from_secs(mins * 60)).await;
        }
    });
}

pub fn run_scan(app: &App) -> Option<crate::library::ScanReport> {
    if app.scanning.swap(true, Ordering::SeqCst) {
        return None;
    }
    let r = crate::library::scan_all(&app.db);
    app.scanning.store(false, Ordering::SeqCst);
    app.wake_analyzer();
    match r {
        Ok(rep) => {
            if rep.added > 0 || rep.missing > 0 {
                tracing::info!("bibliothèque : +{} nouveaux, {} manquants", rep.added, rep.missing);
            }
            Some(rep)
        }
        Err(e) => {
            tracing::warn!("indexation : {e}");
            None
        }
    }
}

/// Relais des alertes des flux vers les notifications.
pub fn spawn_stream_alerts(app: Arc<App>) {
    let mut rx = app.streams.alerts.subscribe();
    tokio::spawn(async move {
        while let Ok(msg) = rx.recv().await {
            let ext = app.settings().alerts.on_stream_down;
            app.alert(msg, ext);
        }
    });
}
