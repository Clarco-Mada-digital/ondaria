//! Le moteur d'antenne : file d'attente, platines, fondus enchaînés, cartwall,
//! limiteur, vumètres, détection de blanc. Il tourne dans son propre fil
//! d'exécution, cadencé par l'horloge système : il fonctionne avec ou sans
//! carte son, avec ou sans connexion Internet.

use super::decoder::AnyDecoder;
use crate::models::ItemKind;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub const CHUNK: usize = 1024;

static NEXT_UID: AtomicU64 = AtomicU64::new(1);
pub fn next_uid() -> u64 {
    NEXT_UID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct QueueItem {
    pub uid: u64,
    pub track_id: Option<i64>,
    pub path: String,
    pub title: String,
    pub artist: String,
    pub kind: ItemKind,
    pub duration: f64,
    pub cue_in: f64,
    pub cue_out: f64,
    pub mix_point: f64,
    pub gain_db: f32,
    /// D'où vient l'élément (horloge, émission, manuel…)
    pub origin: String,
    pub campaign_id: Option<String>,
    pub color: String,
    /// Pas de fondu : enchaînement sec (émissions, spots…)
    pub no_crossfade: bool,
    /// Heure de début prévue (horodatage ms), calculée pour l'affichage.
    pub eta: i64,
    /// Durée encore estimée (fichier pas encore analysé) : on joue jusqu'à la
    /// vraie fin du fichier, sans couper à la durée annoncée.
    pub estimated: bool,
}

impl QueueItem {
    pub fn end(&self) -> f64 {
        if self.cue_out > self.cue_in + 0.5 {
            self.cue_out
        } else {
            self.duration
        }
    }
    pub fn mix_at(&self) -> f64 {
        let e = self.end();
        if self.mix_point > self.cue_in + 1.0 && self.mix_point < e {
            self.mix_point
        } else {
            e
        }
    }
    pub fn length(&self) -> f64 {
        (self.mix_at() - self.cue_in).max(0.0)
    }
}

pub enum Cmd {
    Enqueue(Vec<QueueItem>),
    InsertNext(Vec<QueueItem>),
    PlayNow { items: Vec<QueueItem>, fade: f32 },
    Skip,
    Stop,
    Pause(bool),
    Remove(u64),
    Move { uid: u64, to: usize },
    Clear,
    Overlay { item: QueueItem, duck_db: f32 },
    StopOverlays,
    /// Fond d'antenne : un son en boucle pendant que l'animateur parle.
    /// `pause_program` : le programme baisse en fondu puis se met en pause ;
    /// sinon il continue, baissé de `duck_db`.
    Bed { item: QueueItem, fade_in: f32, pause_program: bool, duck_db: f32 },
    /// Arrête le fond (fondu) et, si demandé, reprend le programme là où il était.
    StopBed { fade_out: f32, resume: bool },
    SetMasterGain(f32),
    SetCrossfade(f32),
    Resume { item: QueueItem, pos: f64 },
    /// L'analyse d'un titre est terminée : vraies durée et points de calage.
    Refresh { track_id: i64, duration: f64, cue_in: f64, cue_out: f64, mix_point: f64 },
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineEvent {
    Started { item: QueueItem, at: i64 },
    Ended { item: QueueItem, at: i64, played: f64 },
    Error { path: String, message: String },
    DeadAir { seconds: f32 },
    AirRestored,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct NowPlaying {
    pub item: QueueItem,
    pub pos: f64,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Snapshot {
    pub current: Option<NowPlaying>,
    pub fading: Vec<NowPlaying>,
    pub overlays: Vec<NowPlaying>,
    /// Fond d'antenne en cours (Cartwall)
    pub bed: Option<NowPlaying>,
    pub queue: Vec<QueueItem>,
    pub level: [f32; 2],
    pub paused: bool,
    pub silent_for: f32,
    pub crossfade: f32,
    pub master_gain_db: f32,
    pub sample_rate: u32,
    pub mic_open: bool,
    pub mic_level: f32,
    pub mic_error: String,
    /// Horodatage (ms) de la mesure, pour l'animation fluide côté interface.
    pub at: i64,
}

pub type Pcm = Arc<Vec<f32>>;

/// Micro de l'animateur, partagé entre la capture (carte son) et le moteur.
#[derive(Default)]
pub struct MicShared {
    pub open: std::sync::atomic::AtomicBool,
    /// Échantillons stéréo à la fréquence du moteur
    pub ring: Mutex<VecDeque<f32>>,
    /// gain (linéaire), baisse musique (linéaire), fondu (s) — stockés en bits f32
    pub gain: std::sync::atomic::AtomicU32,
    pub duck: std::sync::atomic::AtomicU32,
    pub fade: std::sync::atomic::AtomicU32,
    pub level: std::sync::atomic::AtomicU32,
    pub error: RwLock<String>,
    pub device: RwLock<Option<String>>,
}

impl MicShared {
    pub fn set_params(&self, gain_db: f32, duck_db: f32, fade_s: f32) {
        self.gain.store(10f32.powf(gain_db / 20.0).to_bits(), Ordering::Relaxed);
        self.duck.store(10f32.powf(duck_db.min(0.0) / 20.0).to_bits(), Ordering::Relaxed);
        self.fade.store(fade_s.clamp(0.02, 3.0).to_bits(), Ordering::Relaxed);
    }
    fn get(a: &std::sync::atomic::AtomicU32, default: f32) -> f32 {
        let v = f32::from_bits(a.load(Ordering::Relaxed));
        if v == 0.0 { default } else { v }
    }
}

#[derive(Clone)]
pub struct EngineHandle {
    pub tx: Sender<Cmd>,
    pub snapshot: Arc<RwLock<Snapshot>>,
    pub events: broadcast::Sender<EngineEvent>,
    subscribers: Arc<Mutex<Vec<SyncSender<Pcm>>>>,
    pub sample_rate: u32,
    pub mic: Arc<MicShared>,
}

impl EngineHandle {
    pub fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }
    /// Abonnement au signal d'antenne (pour les encodeurs et la sortie locale).
    pub fn subscribe(&self, depth: usize) -> Receiver<Pcm> {
        let (tx, rx) = std::sync::mpsc::sync_channel(depth);
        self.subscribers.lock().push(tx);
        rx
    }
    pub fn queue_len(&self) -> usize {
        self.snapshot.read().queue.len()
    }
    /// Durée (s) de ce qui reste à jouer : fin du titre en cours + file.
    pub fn remaining_secs(&self) -> f64 {
        let s = self.snapshot.read();
        let cur = s.current.as_ref().map(|c| (c.item.mix_at() - c.pos).max(0.0)).unwrap_or(0.0);
        cur + s.queue.iter().map(|q| q.length()).sum::<f64>()
    }
}

struct Deck {
    item: QueueItem,
    dec: AnyDecoder,
    gain: f32,
    /// Enveloppe : valeur courante, cible, pas par trame.
    env: f32,
    env_target: f32,
    env_step: f32,
    started: bool,
    duck: f32,
    finished: bool,
    /// Rejoue depuis le début à la fin (fonds d'antenne).
    looping: bool,
}

impl Deck {
    fn open(item: QueueItem, rate: u32) -> anyhow::Result<Self> {
        let mut dec = AnyDecoder::open(item.uid, &item.path, rate)?;
        if item.cue_in > 0.05 {
            let _ = dec.seek(item.cue_in);
        }
        let gain = 10f32.powf(item.gain_db / 20.0);
        Ok(Self { item, dec, gain, env: 1.0, env_target: 1.0, env_step: 0.0, started: false, duck: 0.0, finished: false, looping: false })
    }
    fn fade_to(&mut self, target: f32, secs: f32, rate: u32) {
        let frames = (secs.max(0.01) * rate as f32).max(1.0);
        self.env_target = target;
        self.env_step = (target - self.env) / frames;
    }
    fn pos(&self) -> f64 {
        self.dec.position()
    }
    /// Lit et mixe (additionne) dans `out`. Retourne faux quand le deck est terminé.
    fn mix_into(&mut self, out: &mut [f32], tmp: &mut [f32], extra_gain: f32) -> bool {
        if self.finished {
            return false;
        }
        let frames = out.len() / 2;
        let end = self.item.end();
        if self.looping && end > 0.5 && self.pos() >= end {
            let _ = self.dec.seek(self.item.cue_in);
        }
        let mut n = self.dec.read(&mut tmp[..frames * 2]);
        if self.looping && n < frames {
            // fin du fichier : on reprend au début, sans trou
            let _ = self.dec.seek(self.item.cue_in);
            n += self.dec.read(&mut tmp[n * 2..frames * 2]);
        }
        let mut alive = n == frames || (self.looping && n > 0);
        let mut env = self.env;
        let g = self.gain * extra_gain;
        for i in 0..n {
            if self.env_step != 0.0 {
                env += self.env_step;
                if (self.env_step > 0.0 && env >= self.env_target) || (self.env_step < 0.0 && env <= self.env_target) {
                    env = self.env_target;
                    self.env_step = 0.0;
                }
            }
            let k = env * g;
            out[i * 2] += tmp[i * 2] * k;
            out[i * 2 + 1] += tmp[i * 2 + 1] * k;
        }
        self.env = env;
        if self.env_target <= 0.0 && env <= 0.0001 {
            alive = false;
        }
        if end > 0.5 && self.pos() >= end && !self.looping && !self.item.estimated {
            alive = false;
        }
        if !alive {
            self.finished = true;
        }
        alive
    }
}

pub struct Engine {
    rate: u32,
    rx: Receiver<Cmd>,
    snapshot: Arc<RwLock<Snapshot>>,
    events: broadcast::Sender<EngineEvent>,
    subscribers: Arc<Mutex<Vec<SyncSender<Pcm>>>>,
    queue: VecDeque<QueueItem>,
    current: Option<Deck>,
    preload: Option<Deck>,
    fading: Vec<Deck>,
    overlays: Vec<Deck>,
    bed: Option<Deck>,
    /// Volume du programme (0…1) : baissé en fondu avant une pause pour un fond d'antenne.
    hold: f32,
    hold_target: f32,
    /// La pause en cours a été demandée par le fond d'antenne.
    bed_paused: bool,
    paused: bool,
    crossfade: f32,
    master: f32,
    master_db: f32,
    level: [f32; 2],
    silent_frames: u64,
    dead_air_signaled: bool,
    duck: f32,
    mic: Arc<MicShared>,
    mic_env: f32,
    mic_buf: Vec<f32>,
    /// Élément de la file en cours d'ouverture (pré-chargement) : s'il fait
    /// planter le décodeur, il est retiré de la file.
    opening: Option<QueueItem>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn start(rate: u32, crossfade: f32, master_db: f32) -> EngineHandle {
    let (tx, rx) = std::sync::mpsc::channel();
    let snapshot = Arc::new(RwLock::new(Snapshot { sample_rate: rate, crossfade, ..Default::default() }));
    let (events, _) = broadcast::channel(256);
    let subscribers = Arc::new(Mutex::new(Vec::new()));
    let mic = Arc::new(MicShared::default());
    mic.set_params(0.0, -15.0, 0.4);
    let mut eng = Engine {
        rate,
        rx,
        snapshot: snapshot.clone(),
        events: events.clone(),
        subscribers: subscribers.clone(),
        queue: VecDeque::new(),
        current: None,
        preload: None,
        fading: vec![],
        overlays: vec![],
        bed: None,
        hold: 1.0,
        hold_target: 1.0,
        bed_paused: false,
        paused: false,
        crossfade,
        master: 10f32.powf(master_db / 20.0),
        master_db,
        level: [0.0; 2],
        silent_frames: 0,
        dead_air_signaled: false,
        duck: 1.0,
        mic: mic.clone(),
        mic_env: 0.0,
        mic_buf: vec![0.0; CHUNK * 2],
        opening: None,
    };
    std::thread::Builder::new()
        .name("ondaria-moteur".into())
        .spawn(move || eng.run())
        .expect("démarrage du moteur audio");
    EngineHandle { tx, snapshot, events, subscribers, sample_rate: rate, mic }
}

impl Engine {
    fn run(&mut self) {
        let mut t0 = Instant::now();
        let mut frames: u64 = 0;
        let mut mix = vec![0f32; CHUNK * 2];
        let mut tmp = vec![0f32; CHUNK * 2];
        let mut last_snap = Instant::now();
        loop {
            while let Ok(c) = self.rx.try_recv() {
                if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.handle(c))).is_err() {
                    self.recover();
                }
            }
            let ahead = frames as f64 / self.rate as f64 - t0.elapsed().as_secs_f64();
            if ahead > 0.12 {
                std::thread::sleep(Duration::from_secs_f64((ahead - 0.08).min(0.02)));
                continue;
            }
            if ahead < -2.0 {
                // l'ordinateur a été suspendu ou surchargé : on se recale
                t0 = Instant::now();
                frames = 0;
            }
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.produce(&mut mix, &mut tmp))).is_err() {
                mix.fill(0.0);
                self.recover();
            }
            frames += CHUNK as u64;
            self.broadcast(&mix);
            if last_snap.elapsed() >= Duration::from_millis(100) {
                self.update_snapshot();
                last_snap = Instant::now();
            }
        }
    }

    /// Après une erreur fatale pendant la lecture (fichier abîmé qui fait planter
    /// le décodeur…) : on écarte les platines en cours et l'antenne repart sur la
    /// suite de la file, au lieu de rester figée jusqu'au redémarrage.
    /// Ouvre un fichier en retenant lequel : s'il fait planter le décodeur, on sait qui écarter.
    fn open_deck(&mut self, item: &QueueItem) -> anyhow::Result<Deck> {
        self.opening = Some(item.clone());
        let d = Deck::open(item.clone(), self.rate);
        self.opening = None;
        d
    }

    fn recover(&mut self) {
        // Plantage à l'ouverture d'un fichier : on l'écarte (et le retire de la
        // file s'il y est encore), ce qui joue déjà continue.
        if let Some(it) = self.opening.take() {
            tracing::error!("moteur audio : {} fait planter le décodeur, fichier écarté", it.path);
            self.emit(EngineEvent::Error { path: it.path.clone(), message: "fichier illisible, écarté".into() });
            self.queue.retain(|q| q.uid != it.uid);
            self.preload = None;
            return;
        }
        // Plantage pendant la lecture : on écarte les platines, la file continue.
        let culprit = self.current.as_ref().map(|d| d.item.clone());
        tracing::error!("moteur audio : erreur pendant la lecture de {} — passage à la suite", culprit.as_ref().map(|i| i.path.as_str()).unwrap_or("?"));
        if let Some(it) = culprit {
            self.emit(EngineEvent::Error { path: it.path.clone(), message: "erreur pendant la lecture, fichier écarté".into() });
            self.emit(EngineEvent::Ended { item: it, at: now_ms(), played: 0.0 });
        }
        self.current = None;
        self.preload = None;
        self.fading.clear();
        self.overlays.clear();
        self.bed = None;
        self.hold = 1.0;
        self.hold_target = 1.0;
        self.bed_paused = false;
    }

    fn emit(&self, e: EngineEvent) {
        let _ = self.events.send(e);
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Enqueue(items) => self.queue.extend(items),
            Cmd::InsertNext(items) => {
                for it in items.into_iter().rev() {
                    self.queue.push_front(it);
                }
                self.preload = None;
            }
            Cmd::PlayNow { items, fade } => {
                for it in items.into_iter().rev() {
                    self.queue.push_front(it);
                }
                self.preload = None;
                if let Some(mut d) = self.current.take() {
                    d.fade_to(0.0, fade, self.rate);
                    self.finish_deck(&d);
                    self.fading.push(d);
                }
                self.start_next();
            }
            Cmd::Skip => {
                if let Some(mut d) = self.current.take() {
                    d.fade_to(0.0, 0.6, self.rate);
                    self.finish_deck(&d);
                    self.fading.push(d);
                }
                self.start_next();
            }
            Cmd::Stop => {
                if let Some(mut d) = self.current.take() {
                    d.fade_to(0.0, 1.5, self.rate);
                    self.finish_deck(&d);
                    self.fading.push(d);
                }
                self.paused = false;
            }
            Cmd::Pause(p) => {
                self.paused = p;
                if !p {
                    // reprise : le programme revient en fondu s'il avait été baissé
                    self.hold_target = 1.0;
                    self.bed_paused = false;
                }
            }
            Cmd::Bed { item, fade_in, pause_program, duck_db } => match self.open_deck(&item) {
                Ok(mut d) => {
                    if let Some(mut old) = self.bed.take() {
                        old.looping = false;
                        old.fade_to(0.0, 0.6, self.rate);
                        self.overlays.push(old);
                    }
                    d.looping = true;
                    d.started = true;
                    d.env = 0.0;
                    d.fade_to(1.0, fade_in.max(0.05), self.rate);
                    d.duck = if pause_program { 0.0 } else { duck_db.min(0.0) };
                    if pause_program && !self.paused {
                        self.hold_target = 0.0;
                        self.bed_paused = true;
                    }
                    self.emit(EngineEvent::Started { item, at: now_ms() });
                    self.bed = Some(d);
                }
                Err(e) => self.emit(EngineEvent::Error { path: item.path, message: e.to_string() }),
            },
            Cmd::StopBed { fade_out, resume } => {
                if let Some(mut d) = self.bed.take() {
                    d.looping = false;
                    d.duck = 0.0;
                    d.fade_to(0.0, fade_out.max(0.05), self.rate);
                    self.overlays.push(d);
                }
                if resume && (self.bed_paused || self.hold_target < 1.0) {
                    if self.paused && self.bed_paused {
                        self.paused = false;
                        self.hold = 0.0;
                    }
                    self.hold_target = 1.0;
                    self.bed_paused = false;
                }
            }
            Cmd::Remove(uid) => {
                self.queue.retain(|q| q.uid != uid);
                if self.preload.as_ref().map(|p| p.item.uid) == Some(uid) {
                    self.preload = None;
                }
            }
            Cmd::Move { uid, to } => {
                if let Some(i) = self.queue.iter().position(|q| q.uid == uid) {
                    let it = self.queue.remove(i).unwrap();
                    let to = to.min(self.queue.len());
                    self.queue.insert(to, it);
                    self.preload = None;
                }
            }
            Cmd::Clear => {
                self.queue.clear();
                self.preload = None;
            }
            Cmd::Overlay { item, duck_db } => match self.open_deck(&item) {
                Ok(mut d) => {
                    d.duck = duck_db;
                    d.started = true;
                    self.emit(EngineEvent::Started { item, at: now_ms() });
                    self.overlays.push(d);
                }
                Err(e) => self.emit(EngineEvent::Error { path: item.path, message: e.to_string() }),
            },
            Cmd::StopOverlays => {
                for d in &mut self.overlays {
                    d.fade_to(0.0, 0.3, self.rate);
                }
            }
            Cmd::SetMasterGain(db) => {
                self.master_db = db;
                self.master = 10f32.powf(db / 20.0);
            }
            Cmd::SetCrossfade(s) => self.crossfade = s.clamp(0.0, 20.0),
            Cmd::Refresh { track_id, duration, cue_in, cue_out, mix_point } => {
                let fix = |it: &mut QueueItem, started: bool| {
                    if it.track_id == Some(track_id) {
                        it.duration = duration;
                        it.cue_out = cue_out;
                        it.mix_point = mix_point;
                        // déjà commencé : on ne revient pas en arrière
                        if !started {
                            it.cue_in = cue_in;
                        }
                        it.estimated = false;
                    }
                };
                for q in self.queue.iter_mut() {
                    fix(q, false);
                }
                if let Some(d) = self.current.as_mut() {
                    fix(&mut d.item, true);
                }
                // (le pré-chargé a déjà sauté au début : on le rouvrira)
                if self.preload.as_ref().is_some_and(|p| p.item.track_id == Some(track_id)) {
                    self.preload = None;
                }
            }
            Cmd::Resume { item, pos } => {
                if self.current.is_none() {
                    if let Ok(mut d) = self.open_deck(&item) {
                        let _ = d.dec.seek(pos);
                        d.env = 0.0;
                        d.fade_to(1.0, 1.0, self.rate);
                        d.started = true;
                        self.emit(EngineEvent::Started { item, at: now_ms() });
                        self.current = Some(d);
                    }
                }
            }
        }
    }

    fn finish_deck(&self, d: &Deck) {
        self.emit(EngineEvent::Ended { item: d.item.clone(), at: now_ms(), played: d.pos() - d.item.cue_in });
    }

    fn open_next(&mut self) -> Option<Deck> {
        if let Some(p) = self.preload.take() {
            if self.queue.front().map(|q| q.uid) == Some(p.item.uid) {
                self.queue.pop_front();
                return Some(p);
            }
        }
        while let Some(item) = self.queue.pop_front() {
            match self.open_deck(&item) {
                Ok(d) => return Some(d),
                Err(e) => {
                    tracing::warn!("lecture impossible de {} : {e}", item.path);
                    self.emit(EngineEvent::Error { path: item.path, message: e.to_string() });
                }
            }
        }
        None
    }

    fn start_next(&mut self) {
        if let Some(mut d) = self.open_next() {
            d.started = true;
            self.emit(EngineEvent::Started { item: d.item.clone(), at: now_ms() });
            self.current = Some(d);
        }
    }

    fn produce(&mut self, mix: &mut [f32], tmp: &mut [f32]) {
        mix.fill(0.0);
        // Micro : fondu d'ouverture/fermeture
        let mic_target = if self.mic.open.load(Ordering::Relaxed) { 1.0 } else { 0.0 };
        let fade_chunks = (MicShared::get(&self.mic.fade, 0.4) * self.rate as f32 / CHUNK as f32).max(1.0);
        if self.mic_env < mic_target {
            self.mic_env = (self.mic_env + 1.0 / fade_chunks).min(1.0);
        } else if self.mic_env > mic_target {
            self.mic_env = (self.mic_env - 1.0 / fade_chunks).max(0.0);
        }
        let mic_duck = 1.0 + (MicShared::get(&self.mic.duck, 0.18) - 1.0) * self.mic_env;
        let duck_target = self
            .overlays
            .iter()
            .filter(|d| !d.finished && d.duck < 0.0)
            .chain(self.bed.iter().filter(|d| d.duck < 0.0))
            .map(|d| 10f32.powf(d.duck / 20.0))
            .fold(mic_duck, f32::min);
        self.duck += (duck_target - self.duck) * 0.15;
        // Programme baissé / remonté en fondu (≈ 0,7 s) autour d'un fond d'antenne
        let step = CHUNK as f32 / (0.7 * self.rate as f32);
        if self.hold < self.hold_target {
            self.hold = (self.hold + step).min(self.hold_target);
        } else if self.hold > self.hold_target {
            self.hold = (self.hold - step).max(self.hold_target);
        }
        if self.bed_paused && self.hold_target == 0.0 && self.hold <= 0.0 && !self.paused {
            self.paused = true;
        }

        // En pause, les platines sont figées (le micro reste utilisable)
        if !self.paused {
            if self.current.is_none() && !self.queue.is_empty() {
                self.start_next();
            }

            // Déclenchement du fondu enchaîné / enchaînement
            let mut trigger = false;
            if let Some(cur) = &self.current {
                let pos = cur.pos();
                let next_no_xf = self.queue.front().map(|q| q.no_crossfade).unwrap_or(false);
                let overlap = if cur.item.no_crossfade || next_no_xf {
                    0.0
                } else {
                    match cur.item.kind {
                        ItemKind::Jingle | ItemKind::Spot => self.crossfade.min(0.8) as f64,
                        _ => self.crossfade as f64,
                    }
                };
                let at = cur.item.mix_at() - overlap;
                // (durée encore estimée : on attend la vraie fin du fichier)
                if !self.queue.is_empty() && pos >= at && cur.item.mix_at() > 0.5 && !cur.item.estimated {
                    trigger = true;
                }
                // Pré-chargement du suivant 8 s avant
                if self.preload.is_none() && pos >= at - 8.0 {
                    if let Some(next) = self.queue.front().cloned() {
                        match self.open_deck(&next) {
                            Ok(d) => self.preload = Some(d),
                            Err(e) => {
                                self.queue.pop_front();
                                self.emit(EngineEvent::Error { path: next.path, message: e.to_string() });
                            }
                        }
                    }
                }
            }
            if trigger {
                let mut old = self.current.take().unwrap();
                let remain = (old.item.end() - old.pos()).max(0.05) as f32;
                let xf = if old.item.no_crossfade { 0.05 } else { remain.min(self.crossfade.max(0.05)) };
                old.fade_to(0.0, xf, self.rate);
                self.finish_deck(&old);
                self.fading.push(old);
                self.start_next();
            }

            let duck = self.duck * self.hold.powf(1.5);
            if let Some(cur) = &mut self.current {
                if !cur.mix_into(mix, tmp, duck) {
                    let d = self.current.take().unwrap();
                    self.finish_deck(&d);
                    // Titre fini sans fondu : on enchaîne immédiatement
                    self.start_next();
                }
            }
            for d in &mut self.fading {
                d.mix_into(mix, tmp, duck);
            }
            self.fading.retain(|d| !d.finished);
        }
        // Cartwall et fond d'antenne : jouent aussi quand le programme est en pause
        let mut ended = vec![];
        for d in &mut self.overlays {
            if !d.mix_into(mix, tmp, 1.0) {
                ended.push(d.item.clone());
            }
        }
        self.overlays.retain(|d| !d.finished);
        if let Some(b) = &mut self.bed {
            if !b.mix_into(mix, tmp, 1.0) {
                ended.push(b.item.clone());
                self.bed = None;
            }
        }
        for it in ended {
            self.emit(EngineEvent::Ended { item: it, at: now_ms(), played: 0.0 });
        }

        // Voix du micro
        {
            let mut ring = self.mic.ring.lock();
            let n = (CHUNK * 2).min(ring.len());
            self.mic_buf.fill(0.0);
            for (i, x) in ring.drain(..n).enumerate() {
                self.mic_buf[i] = x;
            }
        }
        let mut mic_peak = 0f32;
        if self.mic_env > 0.0 {
            let g = MicShared::get(&self.mic.gain, 1.0) * self.mic_env;
            for (o, x) in mix.iter_mut().zip(self.mic_buf.iter()) {
                *o += x * g;
                mic_peak = mic_peak.max((x * g).abs());
            }
        }
        let prev = f32::from_bits(self.mic.level.load(Ordering::Relaxed));
        let lv = if mic_peak > prev { mic_peak } else { prev * 0.85 };
        self.mic.level.store(lv.to_bits(), Ordering::Relaxed);

        // Gain général + limiteur doux (jamais de saturation à l'antenne)
        let m = self.master;
        let mut peak = [0f32; 2];
        for (i, s) in mix.iter_mut().enumerate() {
            let mut x = *s * m;
            let a = x.abs();
            if a > 0.89 {
                let over = a - 0.89;
                x = x.signum() * (0.89 + 0.1 * (over * 10.0).tanh() / 1.0).min(0.99);
            }
            *s = x;
            let c = i & 1;
            if x.abs() > peak[c] {
                peak[c] = x.abs();
            }
        }
        for c in 0..2 {
            self.level[c] = if peak[c] > self.level[c] { peak[c] } else { self.level[c] * 0.85 + peak[c] * 0.15 };
        }
        // Détection de blanc
        if peak[0].max(peak[1]) < 0.003 && self.mic_env == 0.0 {
            self.silent_frames += CHUNK as u64;
        } else {
            if self.dead_air_signaled {
                self.emit(EngineEvent::AirRestored);
            }
            self.silent_frames = 0;
            self.dead_air_signaled = false;
        }
        let silent = self.silent_frames as f32 / self.rate as f32;
        if silent > 5.0 && !self.dead_air_signaled {
            self.dead_air_signaled = true;
            self.emit(EngineEvent::DeadAir { seconds: silent });
        }
    }

    fn broadcast(&self, mix: &[f32]) {
        let mut subs = self.subscribers.lock();
        if subs.is_empty() {
            return;
        }
        let pcm: Pcm = Arc::new(mix.to_vec());
        subs.retain(|s| match s.try_send(pcm.clone()) {
            Ok(_) => true,
            Err(TrySendError::Full(_)) => true, // abonné en retard : on saute ce bloc
            Err(TrySendError::Disconnected(_)) => false,
        });
    }

    fn update_snapshot(&self) {
        let now = now_ms();
        let mut s = self.snapshot.write();
        s.current = self.current.as_ref().map(|d| NowPlaying { item: d.item.clone(), pos: d.pos() });
        s.fading = self.fading.iter().map(|d| NowPlaying { item: d.item.clone(), pos: d.pos() }).collect();
        s.overlays = self.overlays.iter().map(|d| NowPlaying { item: d.item.clone(), pos: d.pos() }).collect();
        s.bed = self.bed.as_ref().map(|d| NowPlaying { item: d.item.clone(), pos: d.pos() });
        // Heures de passage estimées
        let mut t = now as f64
            + self
                .current
                .as_ref()
                .map(|d| {
                    let ov = if d.item.no_crossfade { 0.0 } else { self.crossfade as f64 };
                    ((d.item.mix_at() - ov - d.pos()).max(0.0)) * 1000.0
                })
                .unwrap_or(0.0);
        s.queue = self
            .queue
            .iter()
            .map(|q| {
                let mut q = q.clone();
                q.eta = t as i64;
                let ov = if q.no_crossfade { 0.0 } else { self.crossfade as f64 };
                t += (q.length() - ov).max(0.5) * 1000.0;
                q
            })
            .collect();
        s.level = self.level;
        s.paused = self.paused;
        s.silent_for = self.silent_frames as f32 / self.rate as f32;
        s.crossfade = self.crossfade;
        s.master_gain_db = self.master_db;
        s.mic_open = self.mic.open.load(Ordering::Relaxed);
        s.mic_level = f32::from_bits(self.mic.level.load(Ordering::Relaxed));
        s.mic_error = self.mic.error.read().clone();
        s.at = now;
    }
}
