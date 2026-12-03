//! Décodage de tous les formats courants (MP3, AAC/M4A, FLAC, OGG, Opus*, WAV, AIFF, ALAC…)
//! vers du PCM stéréo flottant à la fréquence du moteur, avec rééchantillonnage
//! (interpolation cubique d'Hermite) quand le fichier n'est pas à la même fréquence.

use anyhow::{anyhow, Result};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder as SymDecoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

pub const AUDIO_EXTENSIONS: &[&str] =
    &["mp3", "flac", "ogg", "oga", "wav", "wave", "aif", "aiff", "m4a", "mp4", "aac", "alac", "mka", "caf"];

pub fn is_audio_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn open_format(path: &Path) -> Result<(Box<dyn FormatReader>, Option<MetadataRevision>)> {
    let probe = |gapless: bool| -> Result<symphonia::core::probe::ProbeResult> {
        let file = std::fs::File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        symphonia::default::get_probe()
            .format(&hint, mss, &FormatOptions { enable_gapless: gapless, ..Default::default() }, &MetadataOptions::default())
            .map_err(|e| anyhow!("format non reconnu : {e}"))
    };
    // « Sans blanc » (gapless) : retire le délai et le remplissage de l'encodeur,
    // ET coupe le son à la durée annoncée par l'en-tête. Sans vraies données de
    // calage (ex. MP3 VBR sans en-tête Xing/LAME), cette durée n'est qu'une
    // estimation : le fichier serait coupé avant la fin (1 h 06 au lieu de 1 h 30).
    let mut probed = probe(true)?;
    let calibrated = probed
        .format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .map(|t| t.codec_params.delay.is_some() || t.codec_params.padding.is_some())
        .unwrap_or(true);
    if !calibrated {
        probed = probe(false)?;
    }
    let mut meta = probed.metadata.get().and_then(|m| m.current().cloned());
    if meta.is_none() {
        meta = probed.format.metadata().current().cloned();
    }
    Ok((probed.format, meta))
}

#[derive(Default, Debug, Clone)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<i32>,
    pub duration: f64,
}

/// Lecture rapide des étiquettes et de la durée (sans décoder l'audio).
pub fn read_tags(path: &Path) -> Result<Tags> {
    let (format, meta) = open_format(path)?;
    let mut t = Tags::default();
    if let Some(track) = format.tracks().iter().find(|t| t.codec_params.codec != CODEC_TYPE_NULL) {
        let p = &track.codec_params;
        if let (Some(n), Some(rate)) = (p.n_frames, p.sample_rate) {
            t.duration = n as f64 / rate as f64;
        } else if let (Some(n), Some(tb)) = (p.n_frames, p.time_base) {
            let tm = tb.calc_time(n);
            t.duration = tm.seconds as f64 + tm.frac;
        }
    }
    // Durée illisible ou absurde (en-tête abîmé) : inconnue, l'analyse la mesurera.
    // Moins de 8 kbit/s de moyenne n'existe pas pour un vrai fichier audio.
    let size = std::fs::metadata(path).map(|m| m.len() as f64).unwrap_or(0.0);
    if !t.duration.is_finite() || t.duration < 0.0 || (size > 0.0 && t.duration > size / 1000.0) {
        tracing::warn!("durée illisible dans {} ({}), mesurée à l'analyse", path.display(), t.duration);
        t.duration = 0.0;
    }
    if let Some(rev) = meta {
        for tag in rev.tags() {
            let v = tag.value.to_string().trim().to_string();
            match tag.std_key {
                Some(StandardTagKey::TrackTitle) => t.title = v,
                Some(StandardTagKey::Artist) => t.artist = v,
                Some(StandardTagKey::AlbumArtist) if t.artist.is_empty() => t.artist = v,
                Some(StandardTagKey::Album) => t.album = v,
                Some(StandardTagKey::Genre) => t.genre = v,
                Some(StandardTagKey::Date) | Some(StandardTagKey::ReleaseDate) | Some(StandardTagKey::OriginalDate) => {
                    t.year = v.get(0..4).and_then(|y| y.parse().ok())
                }
                _ => {}
            }
        }
    }
    if t.title.is_empty() {
        // « Artiste - Titre.mp3 » → on devine
        let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if let Some((a, b)) = stem.split_once(" - ") {
            if t.artist.is_empty() {
                t.artist = a.trim().to_string();
            }
            t.title = b.trim().to_string();
        } else {
            t.title = stem;
        }
    }
    Ok(t)
}

/// Lecteur d'un fichier : délivre des trames stéréo entrelacées à `out_rate`.
pub struct Decoder {
    format: Box<dyn FormatReader>,
    dec: Box<dyn SymDecoder>,
    track_id: u32,
    buf: Vec<f32>,
    pos: f64,
    step: f64,
    eof: bool,
    out_rate: u32,
    /// Trames de sortie produites depuis le début (ou le dernier saut).
    produced: u64,
    start_offset: f64,
    sbuf: Option<SampleBuffer<f32>>,
}

impl Decoder {
    pub fn open(path: &Path, out_rate: u32) -> Result<Self> {
        let (format, _) = open_format(path)?;
        Self::from_format(format, out_rate)
    }

    /// Un flux Internet (relais d'un direct) : lu au fil de l'eau.
    pub fn open_network(url: &str, out_rate: u32) -> Result<Self> {
        // (pas de délai global : un direct dure ; seulement connexion et silence réseau)
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(10))
            .timeout_read(std::time::Duration::from_secs(20))
            .build();
        let resp = agent
            .get(url)
            .set("User-Agent", "Ondaria (relais)")
            .call()
            .map_err(|e| anyhow!("flux injoignable : {e}"))?;
        let ctype = resp.content_type().to_ascii_lowercase();
        let source = symphonia::core::io::ReadOnlySource::new(resp.into_reader());
        let mss = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        if ctype.contains("mpeg") || ctype.contains("mp3") {
            hint.with_extension("mp3");
        } else if ctype.contains("aac") {
            hint.with_extension("aac");
        } else if ctype.contains("ogg") {
            hint.with_extension("ogg");
        } else if let Some(ext) = url.split(['?', '#']).next().and_then(|u| u.rsplit('.').next()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| anyhow!("format du flux non reconnu : {e}"))?;
        Self::from_format(probed.format, out_rate)
    }

    fn from_format(format: Box<dyn FormatReader>, out_rate: u32) -> Result<Self> {
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| anyhow!("aucune piste audio"))?;
        let track_id = track.id;
        let src_rate = track.codec_params.sample_rate.unwrap_or(out_rate);
        let dec = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| anyhow!("codec non pris en charge : {e}"))?;
        Ok(Self {
            format,
            dec,
            track_id,
            buf: Vec::with_capacity(16384),
            pos: 0.0,
            step: src_rate as f64 / out_rate as f64,
            eof: false,
            out_rate,
            produced: 0,
            start_offset: 0.0,
            sbuf: None,
        })
    }

    pub fn position(&self) -> f64 {
        self.start_offset + self.produced as f64 / self.out_rate as f64
    }

    pub fn seek(&mut self, secs: f64) -> Result<()> {
        if secs <= 0.01 {
            return Ok(());
        }
        self.format
            .seek(SeekMode::Accurate, SeekTo::Time { time: Time::from(secs), track_id: Some(self.track_id) })
            .map_err(|e| anyhow!("saut impossible : {e}"))?;
        self.dec.reset();
        self.buf.clear();
        self.pos = 0.0;
        self.produced = 0;
        self.start_offset = secs;
        Ok(())
    }

    /// Décode un paquet et l'ajoute au tampon. Faux en fin de fichier.
    fn fill(&mut self) -> bool {
        if self.eof {
            return false;
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymError::ResetRequired) => {
                    self.dec.reset();
                    continue;
                }
                Err(_) => {
                    self.eof = true;
                    return false;
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            match self.dec.decode(&packet) {
                Ok(decoded) => {
                    let spec = *decoded.spec();
                    let ch = spec.channels.count().max(1);
                    let cap = decoded.capacity() as u64;
                    let need_new = self.sbuf.as_ref().map(|b| b.capacity() < cap as usize * ch).unwrap_or(true);
                    if need_new {
                        self.sbuf = Some(SampleBuffer::<f32>::new(cap, spec));
                    }
                    let sb = self.sbuf.as_mut().unwrap();
                    sb.copy_interleaved_ref(decoded);
                    let s = sb.samples();
                    if ch == 1 {
                        for &x in s {
                            self.buf.push(x);
                            self.buf.push(x);
                        }
                    } else {
                        for f in s.chunks_exact(ch) {
                            self.buf.push(f[0]);
                            self.buf.push(f[1]);
                        }
                    }
                    return true;
                }
                Err(SymError::DecodeError(_)) => continue, // trame abîmée : on saute
                Err(_) => {
                    self.eof = true;
                    return false;
                }
            }
        }
    }

    /// Remplit `out` (stéréo entrelacé). Retourne le nombre de trames écrites
    /// (inférieur à la demande uniquement en fin de fichier).
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let want = out.len() / 2;
        let mut n = 0;
        if self.step == 1.0 {
            while n < want {
                let i = self.pos as usize;
                let avail = self.buf.len() / 2 - i.min(self.buf.len() / 2);
                if avail == 0 {
                    self.compact();
                    if !self.fill() {
                        break;
                    }
                    continue;
                }
                let k = avail.min(want - n);
                out[n * 2..(n + k) * 2].copy_from_slice(&self.buf[i * 2..(i + k) * 2]);
                self.pos += k as f64;
                n += k;
            }
        } else {
            while n < want {
                let i = self.pos as usize;
                let frames = self.buf.len() / 2;
                if i + 2 >= frames {
                    self.compact();
                    if self.fill() {
                        continue;
                    }
                    if self.pos as usize >= self.buf.len() / 2 {
                        break;
                    }
                }
                let frames = self.buf.len() / 2;
                let i = self.pos as usize;
                let t = (self.pos - i as f64) as f32;
                for c in 0..2 {
                    let g = |k: isize| -> f32 {
                        let idx = (i as isize + k).clamp(0, frames as isize - 1) as usize;
                        self.buf[idx * 2 + c]
                    };
                    let (y0, y1, y2, y3) = (g(-1), g(0), g(1), g(2));
                    let c0 = y1;
                    let c1 = 0.5 * (y2 - y0);
                    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
                    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
                    out[n * 2 + c] = ((c3 * t + c2) * t + c1) * t + c0;
                }
                self.pos += self.step;
                n += 1;
            }
        }
        self.produced += n as u64;
        n
    }

    fn compact(&mut self) {
        let keep_from = (self.pos as usize).saturating_sub(1);
        if keep_from > 0 {
            self.buf.drain(..keep_from * 2);
            self.pos -= keep_from as f64;
        }
    }
}

/// Résultat de l'analyse complète d'un fichier.
#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub duration: f64,
    pub cue_in: f64,
    pub cue_out: f64,
    /// Point où démarrer le titre suivant (fin « utile », avant le fondu naturel).
    pub mix_point: f64,
    pub loudness: Option<f64>,
    /// Forme d'onde compacte (0-255), 1 valeur par ~0,25 s.
    pub peaks: Vec<u8>,
}

/// Décode tout le fichier : volume perçu (EBU R128), silences de début/fin, forme d'onde.
pub fn analyze(path: &Path, silence_db: f32) -> Result<Analysis> {
    let rate = 22050u32; // suffisant pour l'analyse, deux fois plus rapide
    let mut d = Decoder::open(path, rate)?;
    let mut ebu = ebur128::EbuR128::new(2, rate, ebur128::Mode::I).ok();
    let thr = 10f32.powf(silence_db / 20.0);
    let win = (rate as f64 * 0.25) as usize; // 250 ms
    let mut buf = vec![0f32; win * 2];
    let mut peaks = Vec::new();
    let mut idx = 0usize;
    let mut first_loud: Option<usize> = None;
    let mut last_loud = 0usize;
    // Le « mix point » : dernière fenêtre au-dessus de -20 dB sous le niveau moyen
    let mut levels: Vec<f32> = Vec::new();
    loop {
        let n = d.read(&mut buf);
        if n == 0 {
            break;
        }
        let s = &buf[..n * 2];
        if let Some(e) = ebu.as_mut() {
            let _ = e.add_frames_f32(s);
        }
        let mut peak = 0f32;
        let mut sum = 0f32;
        for x in s {
            let a = x.abs();
            if a > peak {
                peak = a;
            }
            sum += x * x;
        }
        let rms = (sum / s.len() as f32).sqrt();
        levels.push(rms);
        peaks.push((peak.min(1.0) * 255.0) as u8);
        if peak > thr {
            if first_loud.is_none() {
                first_loud = Some(idx);
            }
            last_loud = idx;
        }
        idx += 1;
        if n < win {
            break;
        }
    }
    let wsec = 0.25;
    let duration = idx as f64 * wsec;
    let cue_in = first_loud.map(|i| (i as f64 * wsec - 0.05).max(0.0)).unwrap_or(0.0);
    let cue_out = ((last_loud + 1) as f64 * wsec).min(duration).max(cue_in);
    // Mix point : là où le niveau descend nettement sous la moyenne en fin de titre
    let avg = if levels.is_empty() { 0.0 } else { levels.iter().sum::<f32>() / levels.len() as f32 };
    let mut mix = cue_out;
    let floor = avg * 0.25; // ≈ -12 dB sous la moyenne
    let mut i = (cue_out / wsec) as usize;
    let limit = ((cue_out - 12.0).max(cue_in) / wsec) as usize; // on ne remonte pas plus de 12 s
    while i > limit && i > 0 {
        i -= 1;
        if levels.get(i).copied().unwrap_or(0.0) > floor {
            mix = ((i + 1) as f64 * wsec).min(cue_out);
            break;
        }
    }
    let loudness = ebu.and_then(|e| e.loudness_global().ok()).filter(|l| l.is_finite());
    // Forme d'onde réduite à 600 points maximum
    let peaks = if peaks.len() > 600 {
        let ratio = peaks.len() as f64 / 600.0;
        (0..600)
            .map(|k| {
                let a = (k as f64 * ratio) as usize;
                let b = (((k + 1) as f64 * ratio) as usize).min(peaks.len()).max(a + 1);
                *peaks[a..b].iter().max().unwrap_or(&0)
            })
            .collect()
    } else {
        peaks
    };
    Ok(Analysis { duration, cue_in, cue_out, mix_point: mix, loudness, peaks })
}


// ------------------------------------------------------------------ Direct (relais)

/// Fichier ou flux Internet : ce que lit une platine du moteur.
pub enum AnyDecoder {
    File(Decoder),
    Live(LiveDecoder),
}

impl AnyDecoder {
    pub fn open(path: &str, out_rate: u32) -> Result<Self> {
        if path.starts_with("http://") || path.starts_with("https://") {
            Ok(AnyDecoder::Live(LiveDecoder::start(path.to_string(), out_rate)))
        } else {
            Ok(AnyDecoder::File(Decoder::open(Path::new(path), out_rate)?))
        }
    }
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        match self {
            AnyDecoder::File(d) => d.read(out),
            AnyDecoder::Live(d) => d.read(out),
        }
    }
    pub fn position(&self) -> f64 {
        match self {
            AnyDecoder::File(d) => d.position(),
            AnyDecoder::Live(d) => d.produced as f64 / d.rate as f64,
        }
    }
    pub fn seek(&mut self, secs: f64) -> Result<()> {
        match self {
            AnyDecoder::File(d) => d.seek(secs),
            AnyDecoder::Live(_) => Ok(()), // un direct ne se rembobine pas
        }
    }
}

/// Un direct : décodé dans un fil à part, dans une réserve de quelques secondes.
/// Le moteur ne fait qu'y puiser : une lenteur du réseau ne le bloque jamais
/// (au pire quelques instants de silence). Coupure : jusqu'à 5 reconnexions,
/// puis le relais se termine et la programmation reprend.
pub struct LiveDecoder {
    ring: std::sync::Arc<parking_lot::Mutex<std::collections::VecDeque<f32>>>,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    produced: u64,
    rate: u32,
}

impl LiveDecoder {
    fn start(url: String, rate: u32) -> Self {
        use std::sync::atomic::Ordering;
        let ring = std::sync::Arc::new(parking_lot::Mutex::new(std::collections::VecDeque::with_capacity(rate as usize * 2 * 6)));
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (r, d, st) = (ring.clone(), done.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("ondaria-relais".into()).spawn(move || {
            let cap = rate as usize * 2 * 8; // 8 s d'avance au plus
            let mut failures = 0;
            let mut buf = vec![0f32; 4096 * 2];
            while !st.load(Ordering::Relaxed) && failures < 5 {
                match Decoder::open_network(&url, rate) {
                    Ok(mut dec) => {
                        tracing::info!("relais : connecté à {url}");
                        failures = 0;
                        loop {
                            if st.load(Ordering::Relaxed) {
                                break;
                            }
                            if r.lock().len() > cap {
                                std::thread::sleep(std::time::Duration::from_millis(50));
                                continue;
                            }
                            let n = dec.read(&mut buf);
                            if n == 0 {
                                break; // flux coupé : on se reconnecte
                            }
                            r.lock().extend(buf[..n * 2].iter().copied());
                        }
                    }
                    Err(e) => tracing::warn!("relais {url} : {e}"),
                }
                failures += 1;
                if !st.load(Ordering::Relaxed) {
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
            if failures >= 5 {
                tracing::warn!("relais {url} : abandon après plusieurs essais, la programmation reprend");
            }
            d.store(true, Ordering::Relaxed);
        });
        Self { ring, done, stop, produced: 0, rate }
    }

    fn read(&mut self, out: &mut [f32]) -> usize {
        let want = out.len() / 2;
        let mut r = self.ring.lock();
        let have = (r.len() / 2).min(want);
        for (i, s) in r.drain(..have * 2).enumerate() {
            out[i] = s;
        }
        if have < want {
            if self.done.load(std::sync::atomic::Ordering::Relaxed) && r.is_empty() {
                self.produced += have as u64;
                return have; // fin du relais
            }
            out[have * 2..want * 2].fill(0.0); // réseau lent : un instant de silence
        }
        self.produced += want as u64;
        want
    }
}

impl Drop for LiveDecoder {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
