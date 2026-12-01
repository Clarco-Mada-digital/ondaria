//! Synthétiseur intégré : fonds musicaux et effets sonores générés à la volée.
//! Tout est calculé ici, sans échantillon ni fichier externe : c'est donc libre
//! de droits, et chaque « variante » donne une autre tonalité et d'autres motifs.

use std::f32::consts::PI;
use std::sync::OnceLock;

pub const RATE: u32 = 44100;
const SR: f32 = RATE as f32;

/// (identifiant, nom, description)
pub const STYLES: &[(&str, &str, &str)] = &[
    ("douce", "Douce", "nappes calmes et clochettes — messages posés, dédicaces"),
    ("pop", "Pop", "rythmée et joyeuse — jingles de station, promos"),
    ("info", "Info", "pulsation tendue — journal, flash, titres de l'actualité"),
    ("matin", "Matin", "arpèges lumineux — matinale, bonne humeur"),
    ("chill", "Chill", "lo-fi détendu, piano électrique — soirée, ambiance"),
    ("epique", "Épique", "grands accords et timbales — bandes-annonces, événements"),
    ("afro", "Afro", "percussions chaloupées et guitare — fête, dédicaces, musique"),
    ("gospel", "Gospel", "orgue et chœur doux — émissions religieuses, louange"),
];

pub const EFFECTS: &[(&str, &str)] = &[
    ("signature", "Signature de station"),
    ("ding", "Ding-dong"),
    ("carillon", "Carillon info"),
    ("whoosh", "Whoosh"),
    ("montee", "Montée"),
    ("descente", "Descente"),
    ("impact", "Impact"),
    ("bip", "Bips horaires"),
];

// ------------------------------------------------------------------ Outils

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next_u(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// [0, 1)
    fn unit(&mut self) -> f32 {
        (self.next_u() >> 40) as f32 / (1u64 << 24) as f32
    }
    /// [-1, 1)
    fn bi(&mut self) -> f32 {
        self.unit() * 2.0 - 1.0
    }
    fn chance(&mut self, p: f32) -> bool {
        self.unit() < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[(self.next_u() % v.len() as u64) as usize]
    }
}

fn midi(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}

fn secs(n: f32) -> usize {
    (n.max(0.0) * SR) as usize
}

/// Tampon stéréo.
pub struct Buf {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
}

impl Buf {
    pub fn new(n: usize) -> Self {
        Buf { l: vec![0.0; n], r: vec![0.0; n] }
    }
    pub fn len(&self) -> usize {
        self.l.len()
    }
    /// Ajoute un son mono à l'instant `at` (en échantillons), panoramique -1…1.
    fn add(&mut self, at: usize, x: &[f32], gain: f32, pan: f32) {
        let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        let (gl, gr) = (a.cos() * gain, a.sin() * gain);
        for (i, v) in x.iter().enumerate() {
            let k = at + i;
            if k >= self.l.len() {
                break;
            }
            self.l[k] += v * gl;
            self.r[k] += v * gr;
        }
    }
    fn mix(&mut self, o: &Buf, gain: f32) {
        for i in 0..self.len().min(o.len()) {
            self.l[i] += o.l[i] * gain;
            self.r[i] += o.r[i] * gain;
        }
    }
    fn peak(&self) -> f32 {
        self.l.iter().chain(self.r.iter()).fold(0.0f32, |m, v| m.max(v.abs()))
    }
    fn normalize(&mut self, target: f32) {
        let p = self.peak();
        if p > 1e-6 {
            let g = target / p;
            self.l.iter_mut().chain(self.r.iter_mut()).for_each(|v| *v *= g);
        }
    }
    fn fade(&mut self, fade_in: f32, fade_out: f32) {
        let n = self.len();
        let (fi, fo) = (secs(fade_in).min(n), secs(fade_out).min(n));
        for i in 0..fi {
            let g = i as f32 / fi as f32;
            self.l[i] *= g;
            self.r[i] *= g;
        }
        for i in 0..fo {
            let g = (i as f32 / fo as f32).powf(1.5);
            self.l[n - 1 - i] *= g;
            self.r[n - 1 - i] *= g;
        }
    }
    /// Stéréo entrelacé.
    pub fn interleaved(&self) -> Vec<f32> {
        let mut v = Vec::with_capacity(self.len() * 2);
        for i in 0..self.len() {
            v.push(self.l[i]);
            v.push(self.r[i]);
        }
        v
    }
}

// ------------------------------------------------------------------ Oscillateurs et filtres

/// Table d'onde « dent de scie » à bande limitée (pas de crissement dans les aigus).
fn saw_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        let n = 4096;
        (0..n)
            .map(|i| {
                let x = i as f32 / n as f32;
                (1..=14).map(|k| (2.0 * PI * k as f32 * x).sin() / k as f32).sum::<f32>() * 0.55
            })
            .collect()
    })
}

fn saw(freq: f32, n: usize, phase: f32) -> Vec<f32> {
    let t = saw_table();
    let len = t.len() as f32;
    let step = freq / SR * len;
    let mut p = phase * len;
    (0..n)
        .map(|_| {
            let i = p as usize % t.len();
            let j = (i + 1) % t.len();
            let f = p.fract();
            p += step;
            if p >= len {
                p -= len;
            }
            t[i] * (1.0 - f) + t[j] * f
        })
        .collect()
}

fn sine(freq: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| (2.0 * PI * freq * i as f32 / SR).sin()).collect()
}

/// Enveloppe attaque / déclin exponentiel / relâchement, appliquée sur place.
fn env(x: &mut [f32], attack: f32, decay: f32, sustain: f32, release: f32) {
    let n = x.len();
    let (a, r) = (secs(attack).max(1), secs(release).max(1));
    let rel_start = n.saturating_sub(r);
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / SR;
        let mut g = if i < a { i as f32 / a as f32 } else { sustain + (1.0 - sustain) * (-(t - attack) / decay.max(1e-3)).exp() };
        if i >= rel_start {
            g *= 1.0 - (i - rel_start) as f32 / r as f32;
        }
        *v *= g;
    }
}

fn lowpass(x: &mut [f32], cutoff: f32) {
    let a = 1.0 - (-2.0 * PI * cutoff / SR).exp();
    let mut y = 0.0;
    for v in x.iter_mut() {
        y += a * (*v - y);
        *v = y;
    }
}

fn highpass(x: &mut [f32], cutoff: f32) {
    let a = 1.0 - (-2.0 * PI * cutoff / SR).exp();
    let mut y = 0.0;
    for v in x.iter_mut() {
        y += a * (*v - y);
        *v -= y;
    }
}

/// Filtre à variable d'état (passe-bande), fréquence variable dans le temps.
fn bandpass_sweep(x: &mut [f32], f0: f32, f1: f32, q: f32) {
    let n = x.len().max(1);
    let (mut low, mut band) = (0.0f32, 0.0f32);
    for (i, v) in x.iter_mut().enumerate() {
        let t = i as f32 / n as f32;
        let fc = f0 * (f1 / f0).powf(t);
        let f = 2.0 * (PI * fc.min(SR / 6.0) / SR).sin();
        let high = *v - low - q * band;
        band += f * high;
        low += f * band;
        *v = band;
    }
}

fn noise(rng: &mut Rng, n: usize) -> Vec<f32> {
    (0..n).map(|_| rng.bi()).collect()
}

// ------------------------------------------------------------------ Instruments

fn pad(freq: f32, dur: f32, bright: f32) -> Vec<f32> {
    let n = secs(dur + 1.2);
    let mut x = vec![0.0; n];
    for (d, ph) in [(-0.07f32, 0.0f32), (0.0, 0.33), (0.08, 0.71)] {
        let s = saw(freq * 2f32.powf(d / 12.0), n, ph);
        x.iter_mut().zip(s).for_each(|(a, b)| *a += b / 3.0);
    }
    lowpass(&mut x, 500.0 + 2500.0 * bright);
    lowpass(&mut x, 900.0 + 3000.0 * bright);
    env(&mut x, 0.6, 10.0, 1.0, 1.2);
    x
}

/// Corde pincée (Karplus-Strong).
fn pluck(rng: &mut Rng, freq: f32, dur: f32, bright: f32) -> Vec<f32> {
    let n = secs(dur);
    let p = (SR / freq).max(2.0) as usize;
    let mut buf: Vec<f32> = noise(rng, p);
    lowpass(&mut buf, 1500.0 + 8000.0 * bright);
    let decay = 0.996;
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    for _ in 0..n {
        let j = (i + 1) % p;
        let v = buf[i];
        buf[i] = (buf[i] + buf[j]) * 0.5 * decay;
        out.push(v);
        i = j;
    }
    env(&mut out, 0.002, 10.0, 1.0, 0.05);
    out
}

/// Cloche / piano électrique en synthèse FM.
fn fm(freq: f32, dur: f32, ratio: f32, index: f32, decay: f32) -> Vec<f32> {
    let n = secs(dur);
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let idx = index * (-t / (decay * 0.6)).exp();
            (2.0 * PI * freq * t + idx * (2.0 * PI * freq * ratio * t).sin()).sin()
        })
        .collect();
    env(&mut x, 0.003, decay, 0.0, 0.08);
    x
}

fn organ(freq: f32, dur: f32) -> Vec<f32> {
    let n = secs(dur + 0.3);
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let vib = 1.0 + 0.003 * (2.0 * PI * 5.5 * t).sin();
            [(1.0, 1.0), (2.0, 0.5), (3.0, 0.3), (4.0, 0.2), (0.5, 0.4)]
                .iter()
                .map(|(h, a)| a * (2.0 * PI * freq * h * vib * t).sin())
                .sum::<f32>()
                * 0.35
        })
        .collect();
    env(&mut x, 0.08, 10.0, 1.0, 0.3);
    x
}

/// Chœur doux : voyelle « ah » (formants sur une dent de scie).
fn choir(rng: &mut Rng, freq: f32, dur: f32) -> Vec<f32> {
    let n = secs(dur + 1.0);
    let mut x = vec![0.0; n];
    for d in [-0.1f32, 0.0, 0.12] {
        let s = saw(freq * 2f32.powf(d / 12.0), n, rng.unit());
        x.iter_mut().zip(s).for_each(|(a, b)| *a += b);
    }
    let mut a = x.clone();
    let mut b = x;
    bandpass_sweep(&mut a, 750.0, 760.0, 0.25);
    bandpass_sweep(&mut b, 1150.0, 1160.0, 0.3);
    let mut out: Vec<f32> = a.iter().zip(&b).map(|(p, q)| p * 0.7 + q * 0.4).collect();
    env(&mut out, 0.7, 10.0, 1.0, 1.0);
    out
}

fn bass(freq: f32, dur: f32) -> Vec<f32> {
    let n = secs(dur);
    let s = saw(freq, n, 0.0);
    let mut x: Vec<f32> = sine(freq, n).iter().zip(s).map(|(a, b)| a * 0.8 + b * 0.35).collect();
    lowpass(&mut x, 420.0);
    env(&mut x, 0.006, dur * 0.7, 0.35, 0.05);
    x
}

fn kick(f_hi: f32, f_lo: f32, decay: f32) -> Vec<f32> {
    let n = secs(decay * 2.5);
    let mut ph = 0.0f32;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let f = f_lo + (f_hi - f_lo) * (-t / 0.04).exp();
            ph += 2.0 * PI * f / SR;
            ph.sin()
        })
        .collect();
    env(&mut x, 0.001, decay, 0.0, 0.02);
    x
}

fn snare(rng: &mut Rng, tone: f32) -> Vec<f32> {
    let n = secs(0.25);
    let mut x = noise(rng, n);
    bandpass_sweep(&mut x, 1800.0 * tone, 1800.0 * tone, 0.6);
    let body = sine(190.0, n);
    x.iter_mut().zip(body).for_each(|(a, b)| *a = *a * 1.4 + b * 0.5);
    env(&mut x, 0.001, 0.07, 0.0, 0.02);
    x
}

fn hat(rng: &mut Rng, open: bool) -> Vec<f32> {
    let n = secs(if open { 0.3 } else { 0.06 });
    let mut x = noise(rng, n);
    highpass(&mut x, 7000.0);
    highpass(&mut x, 7000.0);
    env(&mut x, 0.001, if open { 0.12 } else { 0.02 }, 0.0, 0.01);
    x
}

fn conga(freq: f32) -> Vec<f32> {
    let mut x = kick(freq * 1.5, freq, 0.12);
    x.truncate(secs(0.35));
    x
}

fn shaker(rng: &mut Rng) -> Vec<f32> {
    let n = secs(0.09);
    let mut x = noise(rng, n);
    highpass(&mut x, 5000.0);
    env(&mut x, 0.015, 0.03, 0.0, 0.02);
    x
}

// ------------------------------------------------------------------ Réverbération

fn reverb(input: &Buf, size: f32) -> Buf {
    fn channel(x: &[f32], spread: usize, size: f32) -> Vec<f32> {
        let combs = [1557usize, 1617, 1491, 1422, 1277, 1356];
        let mut out = vec![0.0f32; x.len()];
        for &c in &combs {
            let d = ((c + spread) as f32 * size) as usize;
            let mut buf = vec![0.0f32; d.max(1)];
            let (mut i, mut lp) = (0usize, 0.0f32);
            for (k, v) in x.iter().enumerate() {
                let y = buf[i];
                lp = y * 0.75 + lp * 0.25;
                buf[i] = v + lp * 0.80;
                out[k] += y / combs.len() as f32;
                i = (i + 1) % buf.len();
            }
        }
        for &a in &[225usize, 556, 441] {
            let mut buf = vec![0.0f32; a + spread / 4];
            let mut i = 0;
            for v in out.iter_mut() {
                let b = buf[i];
                let y = -*v * 0.5 + b;
                buf[i] = *v + b * 0.5;
                *v = y;
                i = (i + 1) % buf.len();
            }
        }
        out
    }
    Buf { l: channel(&input.l, 0, size), r: channel(&input.r, 23, size) }
}

// ------------------------------------------------------------------ Fonds musicaux

const MAJ: &[i32] = &[0, 4, 7];
const MIN: &[i32] = &[0, 3, 7];
const MAJ7: &[i32] = &[0, 4, 7, 11];
const MIN7: &[i32] = &[0, 3, 7, 10];
const DOM7: &[i32] = &[0, 4, 7, 10];
const SUS: &[i32] = &[0, 5, 7];
const ADD9: &[i32] = &[0, 4, 7, 14];

struct Plan {
    bpm: f32,
    key: i32,
    beats: usize,
    prog: &'static [(i32, &'static [i32])],
}

fn plan(style: &str) -> Plan {
    match style {
        "pop" => Plan { bpm: 112.0, key: 60, beats: 4, prog: &[(0, MAJ), (7, MAJ), (9, MIN), (5, MAJ)] },
        "info" => Plan { bpm: 120.0, key: 57, beats: 8, prog: &[(0, MIN), (8, MAJ), (3, MAJ), (10, MAJ)] },
        "matin" => Plan { bpm: 100.0, key: 62, beats: 4, prog: &[(0, ADD9), (5, MAJ7), (9, MIN7), (7, SUS)] },
        "chill" => Plan { bpm: 78.0, key: 58, beats: 4, prog: &[(2, MIN7), (7, DOM7), (0, MAJ7), (9, MIN7)] },
        "epique" => Plan { bpm: 72.0, key: 50, beats: 4, prog: &[(0, MIN), (8, MAJ), (3, MAJ), (10, MAJ)] },
        "afro" => Plan { bpm: 108.0, key: 60, beats: 4, prog: &[(0, MAJ), (5, MAJ), (7, MAJ), (5, MAJ)] },
        "gospel" => Plan { bpm: 70.0, key: 55, beats: 4, prog: &[(0, MAJ), (5, MAJ7), (9, MIN7), (7, SUS)] },
        _ => Plan { bpm: 76.0, key: 60, beats: 4, prog: &[(0, MAJ7), (9, MIN7), (5, MAJ7), (7, SUS)] },
    }
}

/// Fond musical de `dur` secondes (stéréo entrelacé, 44,1 kHz).
/// `variation` change la tonalité et les motifs.
pub fn bed(style: &str, dur: f32, variation: u32) -> Vec<f32> {
    let mut p = plan(style);
    p.key += [0, 2, -3, 5, -2, 3, -5, 1][variation as usize % 8];
    let mut rng = Rng::new(variation as u64 * 7919 + style.len() as u64 * 31 + 1);
    let beat = 60.0 / p.bpm;
    let chord_s = beat * p.beats as f32;
    let total = secs(dur);
    let mut dry = Buf::new(total);
    let mut wet = Buf::new(total);
    let at = |t: f32| secs(t);
    let mut t0 = 0.0f32;
    let mut ci = 0usize;
    // motif rythmique propre à la variante
    let arp_order: Vec<usize> = match rng.next_u() % 3 {
        0 => vec![0, 1, 2, 1, 0, 2, 1, 2],
        1 => vec![0, 2, 1, 2, 0, 1, 2, 1],
        _ => vec![0, 1, 2, 3, 2, 1, 0, 2],
    };
    while t0 < dur {
        let (off, q) = p.prog[ci % p.prog.len()];
        let root = (p.key + off) as f32;
        let notes: Vec<f32> = q.iter().map(|i| root + *i as f32).collect();
        let tone = |k: usize, oct: f32| notes[k % notes.len()] + 12.0 * (oct + (k / notes.len()) as f32);
        let steps = p.beats * 2; // croches
        match style {
            "pop" => {
                for n in &notes {
                    wet.add(at(t0), &pad(midi(n - 12.0), chord_s, 0.4), 0.05, rng.bi() * 0.5);
                }
                for s in 0..steps {
                    let t = t0 + s as f32 * beat / 2.0;
                    if s % 4 == 0 {
                        dry.add(at(t), &kick(150.0, 48.0, 0.18), 0.55, 0.0);
                    }
                    if s % 4 == 2 {
                        let sn = snare(&mut rng, 1.0);
                        dry.add(at(t), &sn, 0.22, 0.05);
                        wet.add(at(t), &sn, 0.1, 0.0);
                    }
                    let open = s % 2 == 1 && rng.chance(0.2);
                    dry.add(at(t), &hat(&mut rng, open), 0.07, 0.3);
                    dry.add(at(t), &bass(midi(root - 24.0 + if s % 4 == 3 { 12.0 } else { 0.0 }), beat * 0.45), 0.28, 0.0);
                    let pl = pluck(&mut rng, midi(tone(arp_order[s % arp_order.len()], 1.0)), beat, 0.6);
                    dry.add(at(t), &pl, 0.16, if s % 2 == 0 { -0.4 } else { 0.4 });
                    wet.add(at(t), &pl, 0.06, 0.0);
                }
            }
            "info" => {
                for n in &notes {
                    wet.add(at(t0), &pad(midi(n - 12.0), chord_s, 0.2), 0.06, rng.bi() * 0.6);
                }
                for s in 0..steps * 2 {
                    let t = t0 + s as f32 * beat / 4.0;
                    let mut pulse = saw(midi(root - 12.0), secs(beat * 0.2), 0.0);
                    lowpass(&mut pulse, 900.0 + 600.0 * (s % 4 == 0) as i32 as f32);
                    env(&mut pulse, 0.002, 0.06, 0.0, 0.02);
                    dry.add(at(t), &pulse, 0.18, if s % 2 == 0 { -0.3 } else { 0.3 });
                    dry.add(at(t), &hat(&mut rng, false), 0.05, 0.5);
                    if s % 4 == 0 {
                        dry.add(at(t), &kick(120.0, 45.0, 0.15), 0.45, 0.0);
                    }
                }
                let b = fm(midi(tone(2, 2.0)), beat * 2.0, 3.5, 2.0, 0.8);
                wet.add(at(t0), &b, 0.08, 0.4);
            }
            "matin" => {
                for n in &notes {
                    wet.add(at(t0), &pad(midi(*n), chord_s, 0.6), 0.035, rng.bi() * 0.6);
                }
                for s in 0..steps {
                    let t = t0 + s as f32 * beat / 2.0;
                    let up = s < steps / 2;
                    let k = if up { s % 8 } else { 7 - s % 8 };
                    let pl = pluck(&mut rng, midi(tone(k, 0.0)), beat * 1.5, 0.8);
                    dry.add(at(t), &pl, 0.17, (k as f32 / 4.0) - 0.9);
                    wet.add(at(t), &pl, 0.07, 0.0);
                    if s % 4 == 0 {
                        dry.add(at(t), &kick(110.0, 50.0, 0.12), 0.3, 0.0);
                        dry.add(at(t), &bass(midi(root - 24.0), beat * 1.8), 0.25, 0.0);
                    }
                    dry.add(at(t), &shaker(&mut rng), 0.06, 0.4);
                    if rng.chance(0.15) {
                        let k = rng.pick(&[0usize, 1, 2]);
                        let pan = rng.bi();
                        wet.add(at(t), &fm(midi(tone(k, 2.0)), 1.5, 3.5, 1.5, 0.7), 0.06, pan);
                    }
                }
            }
            "chill" => {
                for (hit, len) in [(0.0f32, 1.4f32), (2.5, 1.2)] {
                    for (k, n) in notes.iter().enumerate() {
                        let e = fm(midi(*n), beat * len + 0.8, 1.0, 1.8, 0.9);
                        dry.add(at(t0 + hit * beat + k as f32 * 0.012), &e, 0.09, (k as f32 - 1.5) * 0.3);
                        wet.add(at(t0 + hit * beat), &e, 0.05, 0.0);
                    }
                }
                for b in 0..p.beats {
                    let t = t0 + b as f32 * beat;
                    if b % 2 == 0 {
                        dry.add(at(t), &kick(90.0, 45.0, 0.2), 0.42, 0.0);
                    } else {
                        let mut sn = snare(&mut rng, 0.7);
                        lowpass(&mut sn, 3500.0);
                        dry.add(at(t), &sn, 0.13, 0.1);
                    }
                    dry.add(at(t + beat / 2.0), &hat(&mut rng, false), 0.05, -0.3);
                    if b == 0 || b == 2 {
                        dry.add(at(t), &bass(midi(root - 24.0), beat * 1.6), 0.3, 0.0);
                    }
                }
                // craquement de vinyle
                let mut v = vec![0.0; secs(chord_s)];
                for x in v.iter_mut() {
                    if rng.chance(0.0006) {
                        *x = rng.bi();
                    }
                }
                dry.add(at(t0), &v, 0.12, rng.bi() * 0.4);
            }
            "epique" => {
                for n in notes.iter().chain(std::iter::once(&(root - 12.0))) {
                    let pd = pad(midi(*n - 12.0), chord_s, 0.5);
                    wet.add(at(t0), &pd, 0.07, rng.bi() * 0.7);
                    dry.add(at(t0), &pd, 0.04, 0.0);
                }
                let timp = kick(90.0, 40.0, 0.6);
                dry.add(at(t0), &timp, 0.55, 0.0);
                wet.add(at(t0), &timp, 0.3, 0.0);
                for b in [2.0f32, 2.5, 3.0, 3.5] {
                    if rng.chance(0.5) {
                        dry.add(at(t0 + b * beat), &kick(140.0, 70.0, 0.15), 0.2, rng.bi() * 0.5);
                    }
                }
                for k in 0..3 {
                    let s = fm(midi(tone(k, 1.0)), beat * 1.2, 1.0, 0.6, 1.2);
                    wet.add(at(t0 + (k as f32 + 1.0) * beat), &s, 0.05, rng.bi());
                }
            }
            "afro" => {
                for b in 0..p.beats {
                    let t = t0 + b as f32 * beat;
                    dry.add(at(t), &kick(120.0, 50.0, 0.14), 0.45, 0.0);
                    for (k, s) in [0.0f32, 0.25, 0.5, 0.75].iter().enumerate() {
                        dry.add(at(t + s * beat), &shaker(&mut rng), if k == 2 { 0.09 } else { 0.05 }, 0.5);
                    }
                    let c = if b % 2 == 0 { [(0.5f32, 330.0f32), (0.75, 220.0)] } else { [(0.0, 220.0), (0.5, 330.0)] };
                    for (s, f) in c {
                        dry.add(at(t + s * beat), &conga(f), 0.22, -0.4);
                    }
                    // guitare façon highlife : notes alternées, syncopées
                    for (s, k) in [(0.0f32, 0usize), (0.5, 2), (0.75, 1)] {
                        let pl = pluck(&mut rng, midi(tone(k + b % 2, 1.0)), beat, 0.9);
                        dry.add(at(t + s * beat), &pl, 0.13, 0.35);
                        wet.add(at(t + s * beat), &pl, 0.04, 0.0);
                    }
                    dry.add(at(t + 0.5 * beat), &bass(midi(root - 24.0 + if b == 3 { 7.0 } else { 0.0 }), beat * 0.4), 0.3, 0.0);
                }
            }
            "gospel" => {
                for n in &notes {
                    let o = organ(midi(*n - 12.0), chord_s);
                    dry.add(at(t0), &o, 0.07, rng.bi() * 0.4);
                    wet.add(at(t0), &o, 0.05, 0.0);
                    wet.add(at(t0), &choir(&mut rng, midi(*n), chord_s), 0.05, rng.bi() * 0.6);
                }
                dry.add(at(t0), &bass(midi(root - 24.0), chord_s * 0.9), 0.25, 0.0);
                for b in 0..p.beats {
                    let t = t0 + b as f32 * beat;
                    if b % 2 == 1 {
                        dry.add(at(t), &snare(&mut rng, 0.8), 0.07, 0.0);
                    }
                    dry.add(at(t), &kick(100.0, 50.0, 0.15), 0.25, 0.0);
                }
            }
            _ => {
                // douce
                for n in &notes {
                    wet.add(at(t0), &pad(midi(*n), chord_s, 0.25), 0.07, rng.bi() * 0.7);
                }
                dry.add(at(t0), &bass(midi(root - 24.0), chord_s), 0.15, 0.0);
                for s in 0..steps {
                    if rng.chance(0.35) {
                        let k = rng.pick(&[0usize, 1, 2, 3]);
                        let b = fm(midi(tone(k, 1.0)), 2.0, 3.5, 1.2, 1.0);
                        wet.add(at(t0 + s as f32 * beat / 2.0), &b, 0.07, rng.bi());
                    }
                }
            }
        }
        t0 += chord_s;
        ci += 1;
    }
    let rv = reverb(&wet, if style == "epique" || style == "gospel" { 1.3 } else { 1.0 });
    dry.mix(&wet, 0.6);
    dry.mix(&rv, 0.9);
    dry.normalize(0.7);
    dry.fade(0.02, 0.6_f32.min(dur / 4.0));
    dry.interleaved()
}

// ------------------------------------------------------------------ Effets

pub fn effect(id: &str) -> Vec<f32> {
    let mut rng = Rng::new(42);
    let mut out;
    match id {
        "ding" => {
            out = Buf::new(secs(2.4));
            for (t, n) in [(0.0f32, 76.0f32), (0.45, 72.0)] {
                let b = fm(midi(n), 1.9, 3.5, 2.5, 0.9);
                out.add(secs(t), &b, 0.5, 0.0);
            }
        }
        "carillon" => {
            out = Buf::new(secs(2.8));
            for (i, n) in [79.0f32, 76.0, 84.0].iter().enumerate() {
                let b = fm(midi(*n), 2.2, 3.5, 2.0, 0.9);
                out.add(secs(i as f32 * 0.28), &b, 0.45, (i as f32 - 1.0) * 0.4);
            }
        }
        "signature" => {
            out = Buf::new(secs(2.6));
            for (i, n) in [60.0f32, 64.0, 67.0, 72.0, 76.0].iter().enumerate() {
                let pl = pluck(&mut rng, midi(*n), 1.6, 0.9);
                out.add(secs(i as f32 * 0.09), &pl, 0.4, (i as f32 - 2.0) * 0.3);
            }
            let b = fm(midi(84.0), 1.8, 3.5, 2.0, 0.8);
            out.add(secs(0.45), &b, 0.35, 0.0);
            out.add(secs(0.45), &kick(110.0, 50.0, 0.2), 0.4, 0.0);
        }
        "whoosh" => {
            let n = secs(1.3);
            let mut x = noise(&mut rng, n);
            bandpass_sweep(&mut x, 250.0, 5000.0, 0.5);
            let len = x.len() as f32;
            for (i, v) in x.iter_mut().enumerate() {
                *v *= (PI * i as f32 / len).sin().powf(2.0);
            }
            out = Buf::new(n);
            // balayage gauche → droite
            for (i, v) in x.iter().enumerate() {
                let a = (i as f32 / len) * PI / 2.0;
                out.l[i] = v * a.cos();
                out.r[i] = v * a.sin();
            }
        }
        "montee" => {
            let n = secs(3.0);
            let mut x = noise(&mut rng, n);
            bandpass_sweep(&mut x, 200.0, 7000.0, 0.4);
            let mut ph = 0.0f32;
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 / n as f32;
                ph += 2.0 * PI * (110.0 * 2f32.powf(t * 2.0)) / SR;
                *v = (*v * 0.7 + ph.sin() * 0.25) * t.powf(2.0);
            }
            out = Buf::new(n);
            out.add(0, &x, 0.8, 0.0);
        }
        "descente" => {
            let n = secs(1.6);
            let mut x = noise(&mut rng, n);
            bandpass_sweep(&mut x, 6000.0, 200.0, 0.4);
            let mut ph = 0.0f32;
            for (i, v) in x.iter_mut().enumerate() {
                let t = i as f32 / n as f32;
                ph += 2.0 * PI * (440.0 * 2f32.powf(-t * 2.0)) / SR;
                *v = (*v * 0.7 + ph.sin() * 0.25) * (1.0 - t).powf(1.5);
            }
            out = Buf::new(n);
            out.add(0, &x, 0.8, 0.0);
        }
        "impact" => {
            out = Buf::new(secs(3.0));
            let k = kick(80.0, 32.0, 0.9);
            out.add(0, &k, 0.8, 0.0);
            let mut nz = noise(&mut rng, secs(0.4));
            lowpass(&mut nz, 2500.0);
            env(&mut nz, 0.001, 0.08, 0.0, 0.05);
            out.add(0, &nz, 0.4, 0.0);
        }
        _ => {
            // « bip » : les bips horaires (3 courts, 1 long)
            out = Buf::new(secs(3.3));
            for (i, len) in [0.1f32, 0.1, 0.1, 0.5].iter().enumerate() {
                let mut s = sine(1000.0, secs(*len));
                env(&mut s, 0.003, 10.0, 1.0, 0.01);
                out.add(secs(i as f32), &s, 0.35, 0.0);
            }
        }
    }
    let wet = reverb(&out, 0.9);
    out.mix(&wet, if id == "bip" { 0.1 } else { 0.35 });
    out.normalize(0.8);
    out.interleaved()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn styles_et_effets() {
        for (s, _, _) in STYLES {
            let b = bed(s, 3.0, 1);
            assert_eq!(b.len(), secs(3.0) * 2);
            let p = b.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(p > 0.1 && p <= 0.71 && b.iter().all(|v| v.is_finite()), "{s} : crête {p}");
        }
        for (e, _) in EFFECTS {
            let x = effect(e);
            assert!(!x.is_empty() && x.iter().all(|v| v.is_finite()), "{e}");
        }
    }
}
