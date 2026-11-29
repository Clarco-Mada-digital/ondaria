//! Écoute intégrée : Ondaria diffuse lui-même un flux MP3 sur /ecoute.mp3.
//! Pratique pour écouter l'antenne depuis un téléphone, et en dépannage
//! quand le serveur Icecast est en panne. L'encodeur ne tourne que s'il y a
//! au moins un auditeur.

use super::encoder;
use crate::audio::engine::EngineHandle;
use crate::models::{Codec, StreamOutput};
use bytes::Bytes;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::broadcast;

pub struct LocalListen {
    engine: EngineHandle,
    tx: broadcast::Sender<Bytes>,
    running: Arc<AtomicBool>,
    lock: Mutex<()>,
    pub bitrate: u32,
}

impl LocalListen {
    pub fn new(engine: EngineHandle) -> Arc<Self> {
        let (tx, _) = broadcast::channel(256);
        Arc::new(Self { engine, tx, running: Arc::new(AtomicBool::new(false)), lock: Mutex::new(()), bitrate: 128 })
    }

    pub fn listeners(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Un nouvel auditeur : on (re)démarre l'encodeur si besoin.
    pub fn subscribe(&self) -> broadcast::Receiver<Bytes> {
        let rx = self.tx.subscribe();
        let _g = self.lock.lock();
        if !self.running.swap(true, Ordering::SeqCst) {
            let pcm = self.engine.subscribe(64);
            let tx = self.tx.clone();
            let running = self.running.clone();
            let rate = self.engine.sample_rate;
            let cfg = StreamOutput { codec: Codec::Mp3, bitrate: self.bitrate, sample_rate: rate, channels: 2, quality: 5, ..Default::default() };
            std::thread::Builder::new()
                .name("ondaria-ecoute".into())
                .spawn(move || {
                    let mut enc = match encoder::make(&cfg, rate, &Default::default()) {
                        Ok(e) => e,
                        Err(e) => {
                            tracing::warn!("écoute intégrée : {e}");
                            running.store(false, Ordering::SeqCst);
                            return;
                        }
                    };
                    let mut out = Vec::with_capacity(16 * 1024);
                    let mut idle_since: Option<Instant> = None;
                    while let Ok(chunk) = pcm.recv() {
                        // Plus personne n'écoute depuis 20 s : on libère le processeur
                        if tx.receiver_count() == 0 {
                            let t = *idle_since.get_or_insert_with(Instant::now);
                            if t.elapsed() > Duration::from_secs(20) {
                                break;
                            }
                            continue;
                        }
                        idle_since = None;
                        if enc.encode(&chunk, &mut out).is_err() {
                            break;
                        }
                        if !out.is_empty() {
                            let _ = tx.send(Bytes::from(std::mem::take(&mut out)));
                        }
                    }
                    running.store(false, Ordering::SeqCst);
                })
                .ok();
        }
        rx
    }
}
