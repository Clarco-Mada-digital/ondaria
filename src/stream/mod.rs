//! Diffusion Internet. Chaque serveur a son propre fil d'exécution :
//! encodage → envoi. Si la connexion tombe, on se reconnecte indéfiniment,
//! sans jamais toucher aux paramètres ni interrompre l'antenne locale.

pub mod encoder;
pub mod listen;
pub mod protocol;

use crate::audio::engine::{EngineHandle, Pcm};
use crate::models::{Codec, StreamOutput};
use parking_lot::RwLock;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Serialize, Clone, Debug, Default)]
pub struct StreamStatus {
    pub id: String,
    pub name: String,
    pub state: String, // "connecté", "connexion", "attente", "erreur", "désactivé"
    pub message: String,
    pub since: i64,
    pub bytes_sent: u64,
    pub reconnects: u32,
    pub listeners: Option<u32>,
}

#[derive(Clone, Default)]
pub struct NowMeta {
    pub title: String,
    pub artist: String,
}

struct Worker {
    stop: Arc<AtomicBool>,
    cfg: StreamOutput,
}

pub struct StreamManager {
    engine: EngineHandle,
    workers: parking_lot::Mutex<HashMap<String, Worker>>,
    pub status: Arc<RwLock<HashMap<String, StreamStatus>>>,
    meta: Arc<RwLock<(u64, NowMeta)>>,
    meta_version: Arc<AtomicU64>,
    station: Arc<RwLock<(String, String, String)>>, // nom, genre, url
    pub alerts: tokio::sync::broadcast::Sender<String>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl StreamManager {
    pub fn new(engine: EngineHandle) -> Arc<Self> {
        let (alerts, _) = tokio::sync::broadcast::channel(32);
        Arc::new(Self {
            engine,
            workers: Default::default(),
            status: Default::default(),
            meta: Arc::new(RwLock::new((0, NowMeta::default()))),
            meta_version: Arc::new(AtomicU64::new(0)),
            station: Default::default(),
            alerts,
        })
    }

    pub fn set_station(&self, name: &str, genre: &str, url: &str) {
        *self.station.write() = (name.into(), genre.into(), url.into());
    }

    pub fn set_meta(&self, title: &str, artist: &str) {
        let v = self.meta_version.fetch_add(1, Ordering::SeqCst) + 1;
        *self.meta.write() = (v, NowMeta { title: title.into(), artist: artist.into() });
    }

    /// Applique une nouvelle configuration : seuls les flux modifiés redémarrent.
    pub fn apply(&self, outputs: Vec<StreamOutput>) {
        let mut workers = self.workers.lock();
        let wanted: HashMap<String, StreamOutput> = outputs.into_iter().map(|o| (o.id.clone(), o)).collect();
        workers.retain(|id, w| {
            let keep = wanted.get(id).map(|c| same(c, &w.cfg)).unwrap_or(false);
            if !keep {
                w.stop.store(true, Ordering::SeqCst);
            }
            keep
        });
        // Les flux arrêtés ou modifiés repartent d'un état vierge (nouveau nom, compteurs…)
        self.status.write().retain(|id, _| workers.contains_key(id));
        for (id, cfg) in wanted {
            if workers.contains_key(&id) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            if !cfg.enabled {
                self.status.write().insert(
                    id.clone(),
                    StreamStatus { id: id.clone(), name: cfg.name.clone(), state: "désactivé".into(), ..Default::default() },
                );
                workers.insert(id, Worker { stop, cfg });
                continue;
            }
            let ctx = WorkerCtx {
                cfg: cfg.clone(),
                stop: stop.clone(),
                rx: self.engine.subscribe(64),
                status: self.status.clone(),
                meta: self.meta.clone(),
                station: self.station.clone(),
                alerts: self.alerts.clone(),
                rate: self.engine.sample_rate,
            };
            std::thread::Builder::new().name(format!("flux-{}", cfg.name)).spawn(move || ctx.run()).ok();
            workers.insert(id, Worker { stop, cfg });
        }
    }

    /// Demande à chaque serveur en ligne combien d'auditeurs il a.
    pub fn poll_listeners(&self) {
        // (jamais les deux verrous à la fois : `apply` les prend dans l'autre ordre)
        let up: Vec<String> = self.statuses().into_iter().filter(|s| s.state == "connecté").map(|s| s.id).collect();
        let online: Vec<StreamOutput> = self.workers.lock().iter().filter(|(id, _)| up.contains(id)).map(|(_, w)| w.cfg.clone()).collect();
        for cfg in online {
            let n = protocol::listeners(&cfg).unwrap_or_else(|e| {
                tracing::debug!("auditeurs « {} » : {e:#}", cfg.name);
                None
            });
            if let Some(s) = self.status.write().get_mut(&cfg.id).filter(|s| s.state == "connecté") {
                s.listeners = n;
            }
        }
    }

    pub fn statuses(&self) -> Vec<StreamStatus> {
        let mut v: Vec<_> = self.status.read().values().cloned().collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
}

fn same(a: &StreamOutput, b: &StreamOutput) -> bool {
    serde_json::to_string(a).ok() == serde_json::to_string(b).ok()
}

struct WorkerCtx {
    cfg: StreamOutput,
    stop: Arc<AtomicBool>,
    rx: std::sync::mpsc::Receiver<Pcm>,
    status: Arc<RwLock<HashMap<String, StreamStatus>>>,
    meta: Arc<RwLock<(u64, NowMeta)>>,
    station: Arc<RwLock<(String, String, String)>>,
    alerts: tokio::sync::broadcast::Sender<String>,
    rate: u32,
}

impl WorkerCtx {
    fn set(&self, state: &str, message: impl Into<String>) {
        if self.stop.load(Ordering::Relaxed) {
            return; // remplacé par une nouvelle configuration : ne plus rien écrire
        }
        let mut st = self.status.write();
        let e = st.entry(self.cfg.id.clone()).or_insert_with(|| StreamStatus {
            id: self.cfg.id.clone(),
            name: self.cfg.name.clone(),
            ..Default::default()
        });
        if e.state != state {
            e.since = now_ms();
        }
        if state != "connecté" {
            e.listeners = None;
        }
        e.state = state.into();
        e.message = message.into();
    }

    fn add_bytes(&self, n: u64) {
        if let Some(e) = self.status.write().get_mut(&self.cfg.id) {
            e.bytes_sent += n;
        }
    }

    fn bump_reconnect(&self) {
        if let Some(e) = self.status.write().get_mut(&self.cfg.id) {
            e.reconnects += 1;
        }
    }

    fn drain_for(&self, d: Duration) {
        // On consomme le signal pendant l'attente pour ne pas accumuler de retard
        let end = Instant::now() + d;
        while Instant::now() < end && !self.stop.load(Ordering::Relaxed) {
            let _ = self.rx.recv_timeout(Duration::from_millis(100));
        }
    }

    fn run(self) {
        let mut attempt: u32 = 0;
        let mut down_since: Option<Instant> = None;
        let mut alerted = false;
        while !self.stop.load(Ordering::Relaxed) {
            self.set("connexion", format!("connexion à {}:{}…", self.cfg.host, self.cfg.port));
            match self.session() {
                Ok(()) => {}
                Err(e) => {
                    let msg = e.to_string();
                    tracing::warn!("flux « {} » : {msg}", self.cfg.name);
                    if self.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if down_since.is_none() {
                        down_since = Some(Instant::now());
                    }
                    // La session avait abouti puis la connexion est tombée
                    let was_up = self.status.read().get(&self.cfg.id).map(|e| e.state == "connecté").unwrap_or(false);
                    if was_up {
                        self.bump_reconnect();
                    }
                    let base = self.cfg.reconnect_delay.max(1) as u64;
                    let wait = (base * (1 << attempt.min(4))).min(30);
                    self.set("attente", format!("{msg} — nouvel essai dans {wait} s"));
                    if was_up {
                        attempt = 0;
                    }
                    if !alerted && down_since.map(|t| t.elapsed() > Duration::from_secs(60)).unwrap_or(false) {
                        alerted = true;
                        let _ = self.alerts.send(format!("⚠️ Flux « {} » hors ligne : {msg}", self.cfg.name));
                    }
                    attempt += 1;
                    self.drain_for(Duration::from_secs(wait));
                    continue;
                }
            }
            if alerted {
                let _ = self.alerts.send(format!("✅ Flux « {} » rétabli", self.cfg.name));
            }
            attempt = 0;
            down_since = None;
            alerted = false;
        }
    }

    /// Une session de diffusion complète. Retourne Err dès que la connexion tombe.
    fn session(&self) -> anyhow::Result<()> {
        let (name, genre, url) = self.station.read().clone();
        let info = protocol::StationInfo {
            name: if self.cfg.name_override.is_empty() { name } else { self.cfg.name_override.clone() },
            description: self.cfg.description.clone(),
            genre: if self.cfg.genre.is_empty() { genre } else { self.cfg.genre.clone() },
            url: if self.cfg.url.is_empty() { url } else { self.cfg.url.clone() },
        };
        let sock = protocol::connect(&self.cfg, &info)?;
        sock.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut w = std::io::BufWriter::with_capacity(16 * 1024, sock);
        // Vider le retard accumulé pendant la connexion
        while self.rx.try_recv().is_ok() {}
        let engine_rate = self.rate;
        let mut enc = encoder::make(&self.cfg, engine_rate, &self.meta.read().1)?;
        self.set("connecté", format!("{} {} kb/s", codec_label(&self.cfg.codec), self.cfg.bitrate));
        let mut meta_seen = 0u64;
        let mut out = Vec::with_capacity(32 * 1024);
        let mut last_flush = Instant::now();
        let mut last_data = Instant::now();
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let pcm = match self.rx.recv_timeout(Duration::from_secs(2)) {
                Ok(p) => p,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if last_data.elapsed() > Duration::from_secs(10) {
                        anyhow::bail!("le moteur ne fournit plus de signal");
                    }
                    continue;
                }
                Err(_) => anyhow::bail!("moteur arrêté"),
            };
            last_data = Instant::now();
            // Métadonnées (titre en cours)
            let (v, m) = { let g = self.meta.read(); (g.0, g.1.clone()) };
            if v != meta_seen {
                meta_seen = v;
                if self.cfg.send_metadata {
                    let text = render_meta(&self.cfg.metadata_template, &m);
                    match self.cfg.codec {
                        Codec::Mp3 => {
                            let cfg = self.cfg.clone();
                            std::thread::spawn(move || {
                                if let Err(e) = protocol::send_metadata(&cfg, &text) {
                                    tracing::debug!("métadonnées « {} » : {e}", cfg.name);
                                }
                            });
                        }
                        // En Ogg, les métadonnées voyagent dans le flux : on chaîne un nouveau flux logique
                        Codec::Vorbis => {
                            enc.finish(&mut out)?;
                            enc = encoder::make(&self.cfg, engine_rate, &m)?;
                        }
                    }
                }
            }
            enc.encode(&pcm, &mut out)?;
            if !out.is_empty() {
                w.write_all(&out)?;
                self.add_bytes(out.len() as u64);
                out.clear();
            }
            if last_flush.elapsed() > Duration::from_millis(250) {
                w.flush()?;
                last_flush = Instant::now();
            }
        }
    }
}

pub fn codec_label(c: &Codec) -> &'static str {
    match c {
        Codec::Mp3 => "MP3",
        Codec::Vorbis => "Ogg Vorbis",
    }
}

pub fn render_meta(tpl: &str, m: &NowMeta) -> String {
    let tpl = if tpl.trim().is_empty() { "{artist} - {title}" } else { tpl };
    let s = tpl.replace("{artist}", &m.artist).replace("{title}", &m.title);
    let s = s.trim().trim_start_matches("- ").trim_end_matches(" -").trim().to_string();
    if s.is_empty() { m.title.clone() } else { s }
}
