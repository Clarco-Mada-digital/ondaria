//! Encodeurs : MP3 (LAME) et Ogg Vorbis. Débit, fréquence et mono/stéréo réglables.

use super::NowMeta;
use crate::models::{Codec, StreamOutput};
use anyhow::{anyhow, Result};
use std::cell::RefCell;
use std::io::Write;
use std::num::{NonZeroU32, NonZeroU8};
use std::rc::Rc;

pub trait Encoder {
    /// `pcm` : stéréo entrelacé à la fréquence du moteur.
    fn encode(&mut self, pcm: &[f32], out: &mut Vec<u8>) -> Result<()>;
    fn finish(&mut self, out: &mut Vec<u8>) -> Result<()>;
}

pub fn make(cfg: &StreamOutput, in_rate: u32, meta: &NowMeta) -> Result<Box<dyn Encoder>> {
    match cfg.codec {
        Codec::Mp3 => Ok(Box::new(Mp3::new(cfg, in_rate)?)),
        Codec::Vorbis => Ok(Box::new(Vorbis::new(cfg, in_rate, meta)?)),
    }
}

pub const MP3_BITRATES: &[u32] = &[32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
pub const SAMPLE_RATES: &[u32] = &[22050, 32000, 44100, 48000];

// ------------------------------------------------------------------ MP3

struct Mp3 {
    enc: mp3lame_encoder::Encoder,
    mono: bool,
    tmp: Vec<f32>,
}

fn mp3_bitrate(kbps: u32) -> mp3lame_encoder::Bitrate {
    use mp3lame_encoder::Bitrate::*;
    match kbps {
        0..=35 => Kbps32,
        36..=44 => Kbps40,
        45..=52 => Kbps48,
        53..=72 => Kbps64,
        73..=88 => Kbps80,
        89..=104 => Kbps96,
        105..=120 => Kbps112,
        121..=144 => Kbps128,
        145..=176 => Kbps160,
        177..=208 => Kbps192,
        209..=240 => Kbps224,
        241..=288 => Kbps256,
        _ => Kbps320,
    }
}

fn mp3_quality(q: u8) -> mp3lame_encoder::Quality {
    use mp3lame_encoder::Quality::*;
    match q {
        0 => Best,
        1 => SecondBest,
        2 => NearBest,
        3 => VeryNice,
        4 => Nice,
        5 => Good,
        6 => Decent,
        7 => Ok,
        8 => SecondWorst,
        _ => Worst,
    }
}

impl Mp3 {
    fn new(cfg: &StreamOutput, in_rate: u32) -> Result<Self> {
        let mono = cfg.channels == 1;
        let mut b = mp3lame_encoder::Builder::new().ok_or_else(|| anyhow!("LAME indisponible"))?;
        b.set_num_channels(if mono { 1 } else { 2 }).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        b.set_sample_rate(in_rate).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        if cfg.sample_rate != in_rate && cfg.sample_rate > 0 {
            b.set_output_sample_rate(NonZeroU32::new(cfg.sample_rate)).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        }
        b.set_brate(mp3_bitrate(cfg.bitrate)).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        b.set_mode(if mono { mp3lame_encoder::Mode::Mono } else { mp3lame_encoder::Mode::JointStereo })
            .map_err(|e| anyhow!("MP3 : {e:?}"))?;
        b.set_quality(mp3_quality(cfg.quality)).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        let enc = b.build().map_err(|e| anyhow!("MP3 : {e:?}"))?;
        Ok(Self { enc, mono, tmp: Vec::new() })
    }
}

impl Encoder for Mp3 {
    fn encode(&mut self, pcm: &[f32], out: &mut Vec<u8>) -> Result<()> {
        let frames = pcm.len() / 2;
        out.reserve(mp3lame_encoder::max_required_buffer_size(frames));
        if self.mono {
            self.tmp.clear();
            self.tmp.extend(pcm.chunks_exact(2).map(|f| (f[0] + f[1]) * 0.5));
            self.enc
                .encode_to_vec(mp3lame_encoder::MonoPcm(&self.tmp[..]), out)
                .map_err(|e| anyhow!("MP3 : {e:?}"))?;
        } else {
            self.enc.encode_to_vec(mp3lame_encoder::InterleavedPcm(pcm), out).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        }
        Ok(())
    }
    fn finish(&mut self, out: &mut Vec<u8>) -> Result<()> {
        out.reserve(7200);
        self.enc.flush_to_vec::<mp3lame_encoder::FlushNoGap>(out).map_err(|e| anyhow!("MP3 : {e:?}"))?;
        Ok(())
    }
}

// ------------------------------------------------------------------ Ogg Vorbis

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Vorbis {
    enc: Option<vorbis_rs::VorbisEncoder<Shared>>,
    sink: Shared,
    channels: usize,
    resampler: Option<Linear>,
    l: Vec<f32>,
    r: Vec<f32>,
}

impl Vorbis {
    fn new(cfg: &StreamOutput, in_rate: u32, meta: &NowMeta) -> Result<Self> {
        let out_rate = if cfg.sample_rate == 0 { in_rate } else { cfg.sample_rate };
        let channels = if cfg.channels == 1 { 1 } else { 2 };
        let sink = Shared::default();
        // libvorbis n'accepte pas toutes les combinaisons débit/fréquence/canaux :
        // on essaie le débit demandé, puis des débits voisins, puis le mode qualité.
        let wanted = cfg.bitrate.max(32);
        let mut strategies: Vec<vorbis_rs::VorbisBitrateManagementStrategy> = vec![];
        let mut br = wanted;
        loop {
            strategies.push(vorbis_rs::VorbisBitrateManagementStrategy::Vbr { target_bitrate: NonZeroU32::new(br * 1000).unwrap() });
            if br <= 32 {
                break;
            }
            br = (br * 3 / 4).max(32);
        }
        strategies.push(vorbis_rs::VorbisBitrateManagementStrategy::QualityVbr { target_quality: 0.3 });
        let mut last_err = String::new();
        let mut enc = None;
        for st in strategies {
            sink.0.borrow_mut().clear(); // restes d'une tentative refusée
            let mut serial = [0u8; 4];
            getrandom::getrandom(&mut serial).ok();
            let mut b = vorbis_rs::VorbisEncoderBuilder::new_with_serial(
                NonZeroU32::new(out_rate).unwrap(),
                NonZeroU8::new(channels as u8).unwrap(),
                sink.clone(),
                i32::from_le_bytes(serial),
            );
            b.bitrate_management_strategy(st);
            if !meta.title.is_empty() {
                b.comment_tag("TITLE", meta.title.as_str()).map_err(|e| anyhow!("Vorbis : {e}"))?;
            }
            if !meta.artist.is_empty() {
                b.comment_tag("ARTIST", meta.artist.as_str()).map_err(|e| anyhow!("Vorbis : {e}"))?;
            }
            match b.build() {
                Ok(e) => {
                    enc = Some(e);
                    break;
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        let enc = enc.ok_or_else(|| anyhow!("Vorbis : réglages refusés par l'encodeur ({last_err})"))?;
        let resampler = (out_rate != in_rate).then(|| Linear::new(in_rate, out_rate));
        Ok(Self { enc: Some(enc), sink, channels, resampler, l: vec![], r: vec![] })
    }
    fn drain(&self, out: &mut Vec<u8>) {
        out.extend(self.sink.0.borrow_mut().drain(..));
    }
}

impl Encoder for Vorbis {
    fn encode(&mut self, pcm: &[f32], out: &mut Vec<u8>) -> Result<()> {
        let pcm = match self.resampler.as_mut() {
            Some(r) => r.process(pcm),
            None => pcm.to_vec(),
        };
        self.l.clear();
        self.r.clear();
        for f in pcm.chunks_exact(2) {
            if self.channels == 1 {
                self.l.push((f[0] + f[1]) * 0.5);
            } else {
                self.l.push(f[0]);
                self.r.push(f[1]);
            }
        }
        if let Some(enc) = self.enc.as_mut() {
            if self.channels == 1 {
                enc.encode_audio_block([&self.l[..]]).map_err(|e| anyhow!("Vorbis : {e}"))?;
            } else {
                enc.encode_audio_block([&self.l[..], &self.r[..]]).map_err(|e| anyhow!("Vorbis : {e}"))?;
            }
        }
        self.drain(out);
        Ok(())
    }
    fn finish(&mut self, out: &mut Vec<u8>) -> Result<()> {
        if let Some(enc) = self.enc.take() {
            enc.finish().map_err(|e| anyhow!("Vorbis : {e}"))?;
        }
        self.drain(out);
        Ok(())
    }
}

/// Rééchantillonneur linéaire en continu (stéréo entrelacé).
struct Linear {
    step: f64,
    pos: f64,
    prev: [f32; 2],
}

impl Linear {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self { step: in_rate as f64 / out_rate as f64, pos: 0.0, prev: [0.0; 2] }
    }
    fn process(&mut self, pcm: &[f32]) -> Vec<f32> {
        let n = pcm.len() / 2;
        let mut out = Vec::with_capacity((n as f64 / self.step) as usize * 2 + 4);
        let get = |i: isize, c: usize, prev: &[f32; 2]| if i < 0 { prev[c] } else { pcm[i as usize * 2 + c] };
        while self.pos < n as f64 - 1.0 {
            let i = self.pos.floor() as isize;
            let t = (self.pos - i as f64) as f32;
            for c in 0..2 {
                let a = get(i, c, &self.prev);
                let b = get(i + 1, c, &self.prev);
                out.push(a + (b - a) * t);
            }
            self.pos += self.step;
        }
        self.pos -= n as f64;
        if n > 0 {
            self.prev = [pcm[(n - 1) * 2], pcm[(n - 1) * 2 + 1]];
        }
        out
    }
}
