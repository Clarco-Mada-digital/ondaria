//! Sources à règles : comment choisir LE fichier à diffuser dans un dossier.
//! Par date dans le nom, par numéro d'épisode, au hasard sans répétition,
//! le plus récent, le plus ancien, par ordre alphabétique.
//!
//! Les fichiers sont toujours relus sur le disque au moment du choix : un
//! fichier ajouté (ou retiré) entre-temps est pris en compte aussitôt.
//! Les sous-dossiers comptent : « 2026/Janvier/1. Titre.mp3 » est rangé
//! après « 2025/Décembre/12. Titre.mp3 », et les mois sont reconnus par leur nom.

use crate::audio::decoder::is_audio_file;
use crate::db::Db;
use crate::models::{Advance, MissingPolicy, PickMode, Source, SourceOrigin};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn rand_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::getrandom(&mut b).ok();
    u64::from_le_bytes(b)
}

pub fn pick_index(n: usize) -> usize {
    if n == 0 {
        0
    } else {
        (rand_u64() % n as u64) as usize
    }
}

/// Hasard « du jour » : avec « une fois par jour », le tirage dépend de la date
/// (et de la source). L'aperçu, la vérification et l'antenne tombent donc sur le
/// même fichier, même avant la première diffusion de la journée.
struct Dice(Option<u64>);

impl Dice {
    fn for_day(s: &Source, date: NaiveDate) -> Self {
        if s.advance != Advance::Daily {
            return Dice(None);
        }
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in format!("{}|{date}", s.id).bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        Dice(Some(h | 1))
    }
    fn pick(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        match &mut self.0 {
            Some(x) => {
                *x ^= *x << 13;
                *x ^= *x >> 7;
                *x ^= *x << 17;
                (*x % n as u64) as usize
            }
            None => pick_index(n),
        }
    }
}

// ------------------------------------------------------------------ Mémoire

/// Où sont mémorisées les positions (dernier épisode, tirages…).
pub trait Store {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str);
}

impl Store for Db {
    fn get(&self, key: &str) -> Option<String> {
        self.kv_get(key)
    }
    fn set(&self, key: &str, value: &str) {
        self.kv_set(key, value)
    }
}

/// Mémoire de simulation : lit la vraie, écrit à part. Sert aux aperçus, pour
/// dérouler plusieurs jours de diffusion sans rien changer à l'antenne.
pub struct Sim<'a> {
    base: &'a dyn Store,
    over: RefCell<HashMap<String, String>>,
}

impl<'a> Sim<'a> {
    pub fn new(base: &'a dyn Store) -> Self {
        Self { base, over: RefCell::new(HashMap::new()) }
    }
}

impl Store for Sim<'_> {
    fn get(&self, key: &str) -> Option<String> {
        self.over.borrow().get(key).cloned().or_else(|| self.base.get(key))
    }
    fn set(&self, key: &str, value: &str) {
        self.over.borrow_mut().insert(key.to_string(), value.to_string());
    }
}

// ------------------------------------------------------------------ Dates dans les noms

/// Formats proposés. Seul l'ordre jour/mois/année compte : les séparateurs sont
/// libres (« 2026-12-01 », « 2026_12_01 », « 20261201 », « 2026/12/01 »…), la
/// date peut être n'importe où dans le nom (début, milieu, fin) ou dans les
/// dossiers, et le mois peut être écrit en toutes lettres (« 1er décembre 2026 »).
pub const AUTO_PATTERNS: &[&str] = &["AAAA-MM-JJ", "JJ-MM-AAAA", "MM-JJ-AAAA", "AA-MM-JJ", "JJ-MM-AA"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Order {
    Ymd,
    Dmy,
    Mdy,
}

#[derive(Clone, Copy, Debug)]
struct DateFmt {
    order: Order,
    short_year: bool,
}

fn parse_fmt(p: &str) -> Option<DateFmt> {
    let p = p.to_uppercase().replace("YYYY", "AAAA").replace("YY", "AA").replace("DD", "JJ");
    let (a, m, j) = (p.find('A')?, p.find('M')?, p.find('J')?);
    let order = if a < m && m < j {
        Order::Ymd
    } else if j < m && m < a {
        Order::Dmy
    } else if m < j && j < a {
        Order::Mdy
    } else {
        return None;
    };
    Some(DateFmt { order, short_year: !p.contains("AAAA") })
}

fn fmts_of(patterns: &[String]) -> Vec<DateFmt> {
    let v: Vec<DateFmt> = patterns.iter().filter_map(|p| parse_fmt(p)).collect();
    if v.is_empty() {
        // Détection automatique : année sur 4 chiffres, au début ou à la fin
        vec![DateFmt { order: Order::Ymd, short_year: false }, DateFmt { order: Order::Dmy, short_year: false }]
    } else {
        v
    }
}

fn fold(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' => 'i',
        'ô' | 'ö' | 'ó' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        _ => c,
    }
}

fn folded(s: &str) -> Vec<char> {
    s.chars().flat_map(|c| c.to_lowercase()).map(fold).collect()
}

/// Nom de mois (français, anglais, malgache, abréviations) → numéro.
fn month_of(w: &str) -> Option<u32> {
    Some(match w {
        "janvier" | "janv" | "jan" | "january" | "janoary" => 1,
        "fevrier" | "fevr" | "fev" | "february" | "feb" | "febroary" => 2,
        "mars" | "mar" | "march" | "martsa" => 3,
        "avril" | "avr" | "april" | "apr" | "aprily" => 4,
        "mai" | "may" | "mey" => 5,
        "juin" | "june" | "jun" | "jona" => 6,
        "juillet" | "juil" | "july" | "jul" | "jolay" => 7,
        "aout" | "august" | "aug" | "aogositra" => 8,
        "septembre" | "sept" | "sep" | "september" | "septambra" => 9,
        "octobre" | "oct" | "october" | "oktobra" => 10,
        "novembre" | "nov" | "november" | "novambra" => 11,
        "decembre" | "dec" | "december" | "desambra" => 12,
        _ => return None,
    })
}

#[derive(Clone, Debug)]
enum Tok {
    /// valeur, nombre de chiffres
    Num(u32, usize),
    Month(u32),
    Word,
}

fn tokens(text: &str) -> Vec<Tok> {
    let c = folded(text);
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() {
            let j = (i..c.len()).find(|&k| !c[k].is_ascii_digit()).unwrap_or(c.len());
            let digits: String = c[i..j].iter().collect();
            let v = if j - i <= 9 { digits.parse().unwrap_or(0) } else { 0 };
            out.push(Tok::Num(v, j - i));
            i = j;
        } else if c[i].is_alphabetic() {
            let j = (i..c.len()).find(|&k| !c[k].is_alphabetic()).unwrap_or(c.len());
            let w: String = c[i..j].iter().collect();
            // « 1er », « 2ème » : le suffixe ne coupe pas la date
            let suffix = matches!(w.as_str(), "er" | "eme" | "e" | "st" | "nd" | "rd" | "th") && matches!(out.last(), Some(Tok::Num(_, 1..=2)));
            if !suffix {
                out.push(month_of(&w).map(Tok::Month).unwrap_or(Tok::Word));
            }
            i = j;
        } else {
            i += 1; // séparateur : espace, tiret, point, barre…
        }
    }
    out
}

fn ymd(y: u32, m: u32, d: u32) -> Option<NaiveDate> {
    if !(1990..=2200).contains(&y) {
        return None;
    }
    NaiveDate::from_ymd_opt(y as i32, m, d)
}

fn dates_with(text: &str, fmts: &[DateFmt]) -> Vec<NaiveDate> {
    let t = tokens(text);
    let mut out: Vec<NaiveDate> = vec![];
    let year = |t: &Tok, short: bool| match *t {
        Tok::Num(v, 4) if !short => Some(v),
        Tok::Num(v, 2) if short => Some(2000 + v),
        _ => None,
    };
    let month = |t: &Tok| match *t {
        Tok::Num(v, 1..=2) => Some(v),
        Tok::Month(m) => Some(m),
        _ => None,
    };
    let day = |t: &Tok| match *t {
        Tok::Num(v, 1..=2) => Some(v),
        _ => None,
    };
    for i in 0..t.len() {
        for f in fmts {
            // Collé : 20261201, 01122026, 261201…
            if let Tok::Num(v, len) = t[i] {
                let yl = if f.short_year { 2 } else { 4 };
                if len == yl + 4 {
                    let s = format!("{v:0len$}");
                    let n = |a: usize, b: usize| s[a..b].parse::<u32>().unwrap_or(0);
                    let (y, m, d) = match f.order {
                        Order::Ymd => (n(0, yl), n(yl, yl + 2), n(yl + 2, yl + 4)),
                        Order::Dmy => (n(4, 4 + yl), n(2, 4), n(0, 2)),
                        Order::Mdy => (n(4, 4 + yl), n(0, 2), n(2, 4)),
                    };
                    let y = if f.short_year { 2000 + y } else { y };
                    out.extend(ymd(y, m, d));
                }
            }
            // Séparé : 2026-12-01, 1er décembre 2026, 2026/12/01 (dossiers)…
            if i + 2 < t.len() {
                let (a, b, c) = (&t[i], &t[i + 1], &t[i + 2]);
                let r = match f.order {
                    Order::Ymd => year(a, f.short_year).zip(month(b)).zip(day(c)).map(|((y, m), d)| (y, m, d)),
                    Order::Dmy => year(c, f.short_year).zip(month(b)).zip(day(a)).map(|((y, m), d)| (y, m, d)),
                    Order::Mdy => year(c, f.short_year).zip(month(a)).zip(day(b)).map(|((y, m), d)| (y, m, d)),
                };
                if let Some((y, m, d)) = r {
                    out.extend(ymd(y, m, d));
                }
            }
        }
    }
    out.dedup();
    out
}

/// Toutes les dates reconnues dans un nom (ou un chemin relatif) de fichier.
pub fn detect_dates(name: &str, patterns: &[String]) -> Vec<NaiveDate> {
    dates_with(&strip_ext(name), &fmts_of(patterns))
}

fn strip_ext(name: &str) -> String {
    let p = Path::new(name);
    let ext_like = p.extension().map(|e| e.to_string_lossy()).map(|e| e.len() <= 4 && e.starts_with(|c: char| c.is_ascii_alphabetic())).unwrap_or(false);
    if is_audio_file(p) || ext_like {
        let stem = p.with_extension("");
        stem.to_string_lossy().replace('\\', "/")
    } else {
        name.replace('\\', "/")
    }
}

// ------------------------------------------------------------------ Fichiers et ordre

pub fn source_dir(data_dir: &Path, s: &Source) -> PathBuf {
    match s.origin {
        SourceOrigin::Folder => PathBuf::from(&s.folder),
        _ => cache_dir(data_dir, s),
    }
}

/// Où vont les fichiers téléchargés par cette source.
pub fn cache_dir(data_dir: &Path, s: &Source) -> PathBuf {
    data_dir.join("cache").join(format!("source-{}", s.id))
}

/// La même source vue comme une source par liens : sa mémoire (épisodes,
/// tirages) est séparée de celle du dossier.
fn links_only(s: &Source) -> Source {
    Source { id: format!("{}~liens", s.id), missing: MissingPolicy::Skip, recursive: false, fixed_file: String::new(), ..s.clone() }
}

/// Dossier d'abord ; s'il n'a rien pour ce jour, les fichiers pris dans les liens.
fn or_links(data_dir: &Path, s: &Source, main: Resolution, pick: impl FnOnce(&Source, &Path) -> Resolution) -> Resolution {
    if main.ok || !s.folder_backup() {
        return main;
    }
    let r = pick(&links_only(s), &cache_dir(data_dir, s));
    if r.ok { Resolution { reason: format!("rien dans le dossier → pris dans les liens : {}", r.reason), ..r } } else { main }
}

/// De quel lien vient chaque fichier du cache : nom du fichier → lien.
pub type LinkOrigins = HashMap<String, String>;

pub fn link_origins(dir: &Path) -> LinkOrigins {
    std::fs::read_to_string(dir.join(".liens.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Liens par ordre de priorité : ne garde que les fichiers du premier lien qui en a.
fn first_link_only(s: &Source, dir: &Path, files: Vec<PathBuf>) -> Vec<PathBuf> {
    if !s.ordered_links() || files.len() < 2 {
        return files;
    }
    let from = link_origins(dir);
    let rank = |p: &PathBuf| from.get(&file_name(p)).and_then(|u| s.urls.iter().position(|x| x.trim() == u)).unwrap_or(usize::MAX);
    let best = files.iter().map(rank).min().unwrap_or(usize::MAX);
    files.into_iter().filter(|p| rank(p) == best).collect()
}

#[cfg(test)]
pub fn resolve_in(st: &dyn Store, dir: &Path, s: &Source, date: NaiveDate) -> Resolution {
    resolve_dir(st, dir, s, date, false)
}

/// Le dossier seul a-t-il de quoi diffuser ce jour-là ?
pub fn folder_has(st: &dyn Store, s: &Source, date: NaiveDate) -> bool {
    resolve_dir(st, Path::new(&s.folder), s, date, false).ok
}

pub fn list_files(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut v = vec![];
    crate::library::walk(dir, recursive, &mut v);
    v
}

/// Chemin relatif au dossier de la source (« 2026/Janvier/1. Titre.mp3 »).
pub fn rel_of(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn mtime(p: &Path) -> std::time::SystemTime {
    std::fs::metadata(p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH)
}

fn mtime_secs(p: &Path) -> u64 {
    mtime(p).duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Élément d'une clé de tri « naturelle ». `S` sépare les dossiers.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum K {
    S,
    N(u64),
    T(String),
}

fn natural(text: &str, months: bool) -> Vec<K> {
    let c = folded(text);
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() {
            let j = (i..c.len()).find(|&k| !c[k].is_ascii_digit()).unwrap_or(c.len());
            let digits: String = c[i..j.min(i + 18)].iter().collect();
            out.push(K::N(digits.parse().unwrap_or(u64::MAX)));
            i = j;
        } else if c[i].is_alphanumeric() {
            let j = (i..c.len()).find(|&k| !c[k].is_alphanumeric() || c[k].is_ascii_digit()).unwrap_or(c.len());
            let w: String = c[i..j].iter().collect();
            match month_of(&w).filter(|_| months) {
                Some(m) => out.push(K::N(m as u64)),
                None => out.push(K::T(w)),
            }
            i = j;
        } else {
            i += 1;
        }
    }
    // Dossier « Mars 2026 » : l'année d'abord, pour un ordre chronologique
    if months {
        if let [K::N(m), K::N(y)] = out.as_slice() {
            if *m <= 12 && *y >= 1000 {
                out = vec![K::N(*y), K::N(*m)];
            }
        }
    }
    out
}

/// Clé de tri d'un chemin relatif : dossiers (années, mois en lettres…) puis
/// fichier. `number_first` : le premier nombre du nom de fichier compte d'abord
/// (« Épisode 2 » avant « Épisode 10 », quel que soit le texte autour).
pub fn path_key(rel: &str, number_first: bool) -> Vec<K> {
    let rel = strip_ext(rel);
    let parts: Vec<&str> = rel.split('/').filter(|s| !s.is_empty()).collect();
    let mut out = vec![];
    let Some((leaf, dirs)) = parts.split_last() else { return out };
    for d in dirs {
        out.extend(natural(d, true));
        out.push(K::S);
    }
    let nat = natural(leaf, false);
    if number_first {
        let first = nat.iter().find_map(|k| if let K::N(n) = k { Some(*n) } else { None });
        out.push(K::N(first.unwrap_or(u64::MAX)));
    }
    out.extend(nat);
    out
}

fn order_key(mode: &PickMode, dir: &Path, p: &Path) -> Vec<K> {
    let rel = rel_of(dir, p);
    match mode {
        PickMode::Oldest => {
            let mut k = vec![K::N(mtime_secs(p)), K::S];
            k.extend(path_key(&rel, false));
            k
        }
        PickMode::Alphabetical => path_key(&rel, false),
        _ => path_key(&rel, true),
    }
}

fn sorted_files(mode: &PickMode, dir: &Path, files: &[PathBuf]) -> Vec<(Vec<K>, PathBuf)> {
    let mut v: Vec<(Vec<K>, PathBuf)> = files.iter().map(|p| (order_key(mode, dir, p), p.clone())).collect();
    v.sort();
    v
}

/// Pour l'aperçu : chaque fichier (chemin relatif) et la date lue dans son nom.
pub fn describe_files(s: &Source, dir: &Path) -> Vec<(String, Option<NaiveDate>)> {
    let files = list_files(dir, s.recursive);
    let fmts = fmts_of(&s.date_patterns);
    let mut v: Vec<(Vec<K>, String, Option<NaiveDate>)> = files
        .iter()
        .map(|p| {
            let rel = rel_of(dir, p);
            let d = dates_with(&strip_ext(&rel), &fmts).into_iter().next();
            (order_key(&s.mode, dir, p), rel, d)
        })
        .collect();
    v.sort();
    v.into_iter().map(|(_, r, d)| (r, d)).collect()
}

// ------------------------------------------------------------------ Choix

#[derive(Serialize, Debug, Clone)]
pub struct Resolution {
    pub files: Vec<String>,
    /// Explication lisible du choix (affichée dans l'interface).
    pub reason: String,
    pub ok: bool,
}

/// Détermine le(s) fichier(s) à diffuser. Si `commit`, la position (épisode,
/// tirage aléatoire) est mémorisée : à n'utiliser qu'au moment de la diffusion
/// (ou avec une mémoire de simulation `Sim`).
pub fn resolve(st: &dyn Store, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    resolve_for(st, data_dir, s, date, commit, 0)
}

/// Comme `resolve`. Avec `rerun_days` > 0, c'est une rediffusion : on rejoue le
/// dernier épisode au lieu d'avancer (voir `rerun`).
pub fn resolve_for(st: &dyn Store, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool, rerun_days: u32) -> Resolution {
    let mut r = if rerun_days > 0 {
        let main = rerun(st, &source_dir(data_dir, s), s, date, rerun_days);
        or_links(data_dir, s, main, |s, dir| rerun(st, dir, s, date, rerun_days))
    } else {
        let r = resolve_hold(st, data_dir, s, date, commit);
        // Mémorisé pour une éventuelle rediffusion
        if commit && !r.files.is_empty() {
            let a = Aired { files: r.files.clone(), date: date.to_string() };
            st.set(&format!("source:{}:aired", s.id), &serde_json::to_string(&a).unwrap_or_default());
        }
        r
    };
    // Répéter chaque fichier N fois d'affilée
    let n = s.repeat_each.clamp(1, 20) as usize;
    if n > 1 && !r.files.is_empty() {
        r.files = r.files.iter().flat_map(|f| std::iter::repeat(f.clone()).take(n)).collect();
        r.reason = format!("{} — chaque fichier {n} fois", r.reason);
    }
    r
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Aired {
    files: Vec<String>,
    date: String,
}

/// Rediffusion : rien n'avance, rien n'est mémorisé.
/// - Par date : le fichier le plus récent daté entre J-`days` et J (décalage compris).
///   Ex. émission du lundi rediffusée le jeudi : le jeudi, on prend le fichier du lundi.
/// - Autres modes : le(s) fichier(s) de la dernière diffusion (même épisode).
fn rerun(st: &dyn Store, dir: &Path, s: &Source, date: NaiveDate, days: u32) -> Resolution {
    let files = if dir.is_dir() { list_files(dir, s.recursive) } else { vec![] };
    if s.mode == PickMode::Date {
        let target = date + chrono::Duration::days(s.date_offset as i64);
        let oldest = target - chrono::Duration::days(days as i64);
        let fmts = fmts_of(&s.date_patterns);
        let mut found: Vec<(NaiveDate, PathBuf)> = sorted_files(&PickMode::Sequence, dir, &files)
            .into_iter()
            .filter_map(|(_, p)| {
                let d = dates_with(&strip_ext(&rel_of(dir, &p)), &fmts).into_iter().filter(|d| *d >= oldest && *d <= target).max()?;
                Some((d, p))
            })
            .collect();
        let Some(best) = found.iter().map(|(d, _)| *d).max() else {
            return fallback(s, &files, format!("rediffusion : aucun fichier daté entre le {} et le {}", oldest.format("%d/%m/%Y"), target.format("%d/%m/%Y")));
        };
        found.retain(|(d, _)| *d == best);
        let n = s.count.max(1) as usize;
        let found = first_link_only(s, dir, found.into_iter().map(|(_, p)| p).collect());
        return ok(found.into_iter().take(n).collect(), format!("rediffusion du fichier daté du {}", best.format("%d/%m/%Y")));
    }
    let aired: Option<Aired> = st.get(&format!("source:{}:aired", s.id)).and_then(|v| serde_json::from_str(&v).ok());
    match aired {
        Some(a) if !a.files.is_empty() && a.files.iter().all(|f| Path::new(f).exists()) => {
            let label = Path::new(&a.files[0]).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let when = NaiveDate::parse_from_str(&a.date, "%Y-%m-%d").map(|d| d.format(" du %d/%m/%Y").to_string()).unwrap_or_default();
            Resolution { files: a.files, reason: format!("rediffusion de la diffusion{when} : {label}"), ok: true }
        }
        _ => fallback(s, &files, "rediffusion : rien n'a encore été diffusé par cette source".into()),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Hold {
    files: Vec<String>,
    date: String,
    plays: u32,
}

/// Garde le même choix pendant la journée ou pendant N diffusions, si demandé.
fn resolve_hold(st: &dyn Store, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    let holdable = !matches!(s.mode, PickMode::Date | PickMode::Fixed | PickMode::All | PickMode::Newest) && s.advance != Advance::EachPlay;
    if !holdable {
        return resolve_inner(st, data_dir, s, date, commit);
    }
    let key = format!("source:{}:hold", s.id);
    let ds = date.to_string();
    let hold: Option<Hold> = st.get(&key).and_then(|v| serde_json::from_str(&v).ok());
    if let Some(h) = hold {
        let still = match s.advance {
            Advance::Daily => h.date == ds,
            Advance::EveryN => h.plays < s.advance_every.max(1),
            Advance::EachPlay => false,
        };
        if still && !h.files.is_empty() && h.files.iter().all(|f| Path::new(f).exists()) {
            if commit {
                let nh = Hold { files: h.files.clone(), date: h.date.clone(), plays: h.plays + 1 };
                st.set(&key, &serde_json::to_string(&nh).unwrap_or_default());
            }
            let why = match s.advance {
                Advance::Daily => "même fichier toute la journée".to_string(),
                _ => format!("même fichier ({}/{} diffusions)", h.plays + 1, s.advance_every.max(1)),
            };
            return Resolution { files: h.files, reason: why, ok: true };
        }
    }
    let r = resolve_inner(st, data_dir, s, date, commit);
    if commit && r.ok && !r.files.is_empty() {
        let nh = Hold { files: r.files.clone(), date: ds, plays: 1 };
        st.set(&key, &serde_json::to_string(&nh).unwrap_or_default());
    }
    r
}

#[derive(Serialize, Deserialize)]
struct Pos {
    mode: PickMode,
    key: Vec<K>,
}

/// Modes « file d'attente » (par numéro, alphabétique, le plus ancien) : on
/// mémorise la clé du dernier diffusé et on prend le suivant dans l'ordre.
/// Un fichier ajouté plus loin dans l'ordre sera bien diffusé à son tour.
fn ordered(st: &dyn Store, s: &Source, dir: &Path, files: &[PathBuf], count: usize, commit: bool) -> Resolution {
    let v = sorted_files(&s.mode, dir, files);
    let pkey = format!("source:{}:pos", s.id);
    let last: Option<Vec<K>> = st
        .get(&pkey)
        .and_then(|x| serde_json::from_str::<Pos>(&x).ok())
        .filter(|p| p.mode == s.mode)
        .map(|p| p.key)
        .or_else(|| {
            // ancienne mémoire (nom du dernier épisode)
            (s.mode == PickMode::Sequence).then(|| st.get(&format!("source:{}:last", s.id))).flatten().map(|n| path_key(&n, true))
        });
    let mut start = match &last {
        Some(l) => v.iter().position(|(k, _)| k > l).unwrap_or(v.len()),
        None => 0,
    };
    if start >= v.len() {
        if s.sequence_loop {
            start = 0;
        } else {
            return fallback(s, files, "tout le dossier a déjà été diffusé".into());
        }
    }
    let chosen: Vec<&(Vec<K>, PathBuf)> = v.iter().cycle().skip(start).take(count.min(v.len())).collect();
    if commit {
        if let Some((k, _)) = chosen.last() {
            st.set(&pkey, &serde_json::to_string(&Pos { mode: s.mode.clone(), key: k.clone() }).unwrap_or_default());
        }
    }
    let label = chosen.first().map(|(_, p)| rel_of(dir, p)).unwrap_or_default();
    let why = match s.mode {
        PickMode::Sequence => format!("épisode suivant : {label}"),
        PickMode::Oldest => "le plus ancien pas encore diffusé".into(),
        _ => "suivant dans l'ordre alphabétique".into(),
    };
    ok(chosen.into_iter().map(|(_, p)| p.clone()).collect(), why)
}

fn resolve_inner(st: &dyn Store, data_dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    let main = resolve_dir(st, &source_dir(data_dir, s), s, date, commit);
    or_links(data_dir, s, main, |s, dir| resolve_dir(st, dir, s, date, commit))
}

fn resolve_dir(st: &dyn Store, dir: &Path, s: &Source, date: NaiveDate, commit: bool) -> Resolution {
    if !dir.is_dir() {
        return fallback(s, &[], format!("dossier introuvable : {}", dir.display()));
    }
    let files = list_files(dir, s.recursive);
    if files.is_empty() {
        return fallback(s, &files, "le dossier est vide".into());
    }
    let count = s.count.max(1) as usize;
    let mut dice = Dice::for_day(s, date);
    match s.mode {
        PickMode::Date => {
            let target = date + chrono::Duration::days(s.date_offset as i64);
            let fmts = fmts_of(&s.date_patterns);
            let found: Vec<PathBuf> = sorted_files(&PickMode::Sequence, dir, &files)
                .into_iter()
                .filter(|(_, p)| dates_with(&strip_ext(&rel_of(dir, p)), &fmts).contains(&target))
                .map(|(_, p)| p)
                .collect();
            if found.is_empty() {
                return fallback(s, &files, format!("aucun fichier daté du {}", target.format("%d/%m/%Y")));
            }
            let found = first_link_only(s, dir, found);
            ok(found.into_iter().take(count).collect(), format!("fichier daté du {}", target.format("%d/%m/%Y")))
        }
        PickMode::Sequence | PickMode::Alphabetical | PickMode::Oldest => ordered(st, s, dir, &files, count, commit),
        PickMode::All => {
            let sorted: Vec<PathBuf> = sorted_files(&PickMode::Sequence, dir, &files).into_iter().map(|(_, p)| p).collect();
            let n = sorted.len();
            ok(sorted, format!("tout le dossier : {n} fichier(s) dans l'ordre"))
        }
        PickMode::Random if s.random_no_repeat => {
            let key = format!("source:{}:played", s.id);
            let mut played: Vec<String> = st.get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
            let rel = |p: &PathBuf| rel_of(dir, p);
            let mut chosen: Vec<PathBuf> = vec![];
            for _ in 0..count.min(files.len()) {
                let mut pool: Vec<&PathBuf> = files.iter().filter(|p| !played.contains(&rel(p)) && !chosen.contains(*p)).collect();
                if pool.is_empty() {
                    // tout a été joué : on recommence, sauf le dernier pour éviter une répétition immédiate
                    let keep = played.last().cloned();
                    played.clear();
                    played.extend(keep);
                    pool = files.iter().filter(|p| !played.contains(&rel(p)) && !chosen.contains(*p)).collect();
                    if pool.is_empty() {
                        pool = files.iter().collect();
                    }
                }
                let p = pool[dice.pick(pool.len())].clone();
                played.push(rel(&p));
                chosen.push(p);
            }
            if commit {
                st.set(&key, &serde_json::to_string(&played).unwrap_or_default());
            }
            ok(chosen, "tirage aléatoire sans répétition".into())
        }
        PickMode::Fixed => {
            let f = if !s.fixed_file.is_empty() && Path::new(&s.fixed_file).exists() {
                PathBuf::from(&s.fixed_file)
            } else {
                sorted_files(&PickMode::Sequence, dir, &files).swap_remove(0).1
            };
            let label = rel_of(dir, &f);
            ok(vec![f], format!("toujours le même : {label}"))
        }
        PickMode::Random => {
            let lkey = format!("source:{}:lastrand", s.id);
            let last = st.get(&lkey);
            let mut chosen = vec![];
            for _ in 0..count.min(files.len()) {
                let pool: Vec<&PathBuf> = files.iter().filter(|p| Some(rel_of(dir, p)) != last || files.len() == 1).collect();
                chosen.push(pool[dice.pick(pool.len())].clone());
            }
            if commit {
                if let Some(l) = chosen.last() {
                    st.set(&lkey, &rel_of(dir, l));
                }
            }
            ok(chosen, "hasard total (répétitions possibles)".into())
        }
        PickMode::Newest => {
            let mut sorted = files.clone();
            sorted.sort_by_key(|p| std::cmp::Reverse(mtime(p)));
            if s.ordered_links() {
                // parmi les fichiers du dernier jour, ceux du lien prioritaire
                let days: Vec<Option<NaiveDate>> = sorted.iter().map(|p| detect_dates(&file_name(p), &[]).into_iter().next()).collect();
                if let Some(last) = days.iter().max().copied().flatten() {
                    let latest = sorted.iter().zip(&days).filter(|(_, d)| **d == Some(last)).map(|(p, _)| p.clone()).collect();
                    sorted = first_link_only(s, dir, latest);
                }
            }
            ok(sorted.into_iter().take(count).collect(), "le plus récent".into())
        }
    }
}

fn ok(files: Vec<PathBuf>, reason: String) -> Resolution {
    Resolution { files: files.iter().map(|p| p.to_string_lossy().to_string()).collect(), reason, ok: true }
}

fn fallback(s: &Source, files: &[PathBuf], why: String) -> Resolution {
    let audio: Vec<&PathBuf> = files.iter().filter(|p| is_audio_file(p)).collect();
    match s.missing {
        MissingPolicy::Skip => Resolution { files: vec![], reason: format!("{why} — rien ne sera diffusé"), ok: false },
        MissingPolicy::Newest if !audio.is_empty() => {
            let p = audio.iter().max_by_key(|p| mtime(p)).unwrap();
            Resolution { files: vec![p.to_string_lossy().to_string()], reason: format!("{why} — remplacé par le plus récent"), ok: false }
        }
        MissingPolicy::Random if !audio.is_empty() => {
            let p = audio[pick_index(audio.len())];
            Resolution { files: vec![p.to_string_lossy().to_string()], reason: format!("{why} — remplacé au hasard"), ok: false }
        }
        MissingPolicy::Fallback if !s.fallback_path.is_empty() && Path::new(&s.fallback_path).exists() => Resolution {
            files: vec![s.fallback_path.clone()],
            reason: format!("{why} — fichier de remplacement"),
            ok: false,
        },
        _ => Resolution { files: vec![], reason: format!("{why} — aucun remplacement possible"), ok: false },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, j: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, j).unwrap()
    }
    fn det(name: &str, pats: &[&str]) -> Vec<NaiveDate> {
        detect_dates(name, &pats.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn dossier_puis_liens() {
        let base = std::env::temp_dir().join(format!("ondaria-secours-{}", rand_u64()));
        let (folder, day) = (base.join("local"), d(2026, 12, 25));
        let s = Source { id: "s1".into(), folder: folder.to_string_lossy().into(), folder_links: true, urls: vec!["https://x.org/@a".into()], ..Default::default() };
        let cache = cache_dir(&base, &s);
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(cache.join("2026-12-25 - lien.mp3"), "x").unwrap();
        let db = crate::db::Db::open(&base.join("t.db")).unwrap();
        let sim = Sim::new(&db);
        let name = |s: &Source| resolve(&sim, &base, s, day, false).files.first().map(|f| file_name(Path::new(f)));
        assert!(!folder_has(&sim, &s, day));
        assert_eq!(name(&s).as_deref(), Some("2026-12-25 - lien.mp3"));
        assert_eq!(name(&Source { folder_links: false, ..s.clone() }), None);
        // le dossier passe toujours avant
        std::fs::write(folder.join("2026-12-25 - local.mp3"), "x").unwrap();
        assert!(folder_has(&sim, &s, day));
        assert_eq!(name(&s).as_deref(), Some("2026-12-25 - local.mp3"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn dates() {
        let x = d(2026, 12, 1);
        // n'importe où dans le nom, séparateurs libres
        assert_eq!(det("journal_2026-12-01.mp3", &[]), [x]);
        assert_eq!(det("2026-12-01 - Le journal du matin.mp3", &[]), [x]);
        assert_eq!(det("Le journal 01.12.2026.mp3", &[]), [x]);
        assert_eq!(det("Le journal 1-12-2026 (final).mp3", &[]), [x]);
        assert_eq!(det("JOURNAL20261201.mp3", &[]), [x]);
        assert_eq!(det("Emission du 1er décembre 2026.mp3", &[]), [x]);
        assert_eq!(det("Fandaharana 01 Desambra 2026.mp3", &[]), [x]);
        // dans les dossiers
        assert_eq!(det("2026/12/01 - journal.mp3", &[]), [x]);
        assert_eq!(det("2026/Décembre/01.mp3", &[]), [x]);
        // formats précisés
        assert_eq!(det("emission 261201.mp3", &["AA-MM-JJ"]), [x]);
        assert_eq!(det("emission 01-12-26.mp3", &["JJ.MM.AA"]), [x]);
        assert_eq!(det("show 12-01-2026.mp3", &["MM-JJ-AAAA"]), [x]);
        assert_eq!(det("show 12-01-2026.mp3", &[]), [d(2026, 1, 12)]);
        // les numéros d'épisode ne sont pas des dates
        assert!(det("1 - Inona ny soa 2 - Jeremia toko 1 3 - Ny Bokin'i Da.mp3", &[]).is_empty());
        assert_eq!(det("2026-09-12 - 1 - Inona ny soa 2 - Jeremia toko 1 3.mp3", &[]), [d(2026, 9, 12)]);
        assert!(det("Episode 12.mp3", &[]).is_empty());
    }

    #[test]
    fn folder_order() {
        let mut v = vec![
            "2026/Février/1. Titre.mp3",
            "2025/Décembre/2. Autre.mp3",
            "2026/Janvier/10. Dix.mp3",
            "2026/Janvier/2. Deux.mp3",
            "2025/Décembre/1. Un.mp3",
        ];
        v.sort_by_key(|r| path_key(r, true));
        assert_eq!(
            v,
            ["2025/Décembre/1. Un.mp3", "2025/Décembre/2. Autre.mp3", "2026/Janvier/2. Deux.mp3", "2026/Janvier/10. Dix.mp3", "2026/Février/1. Titre.mp3"]
        );
        assert!(path_key("Episode 2.mp3", true) < path_key("Episode 10.mp3", true));
        assert!(path_key("Mars 2025/x.mp3", true) < path_key("Janvier 2026/x.mp3", true));
    }

    fn setup(name: &str, files: &[&str]) -> (Db, PathBuf, Source) {
        let dir = std::env::temp_dir().join(format!("ondaria-test-{name}-{}", rand_u64()));
        for f in files {
            let p = dir.join("eps").join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let db = Db::open(&dir.join("t.db")).unwrap();
        let mut s = Source::default();
        s.id = "s".into();
        s.folder = dir.join("eps").to_string_lossy().to_string();
        s.mode = PickMode::Sequence;
        (db, dir, s)
    }
    const EPS: &[&str] = &["Episode 1.mp3", "Episode 2.mp3", "Episode 3.mp3"];
    fn pick(st: &dyn Store, dir: &Path, s: &Source, d: NaiveDate) -> Vec<String> {
        resolve(st, dir, s, d, true).files.iter().map(|f| rel_of(Path::new(&s.folder), Path::new(f))).collect()
    }

    #[test]
    fn repetitions() {
        let d1 = d(2026, 12, 1);
        let d2 = d1.succ_opt().unwrap();
        // à chaque diffusion : 1, 2, 3, 1
        let (db, dir, s) = setup("each", EPS);
        let v: Vec<_> = (0..4).map(|_| pick(&db, &dir, &s, d1)[0].clone()).collect();
        assert_eq!(v, ["Episode 1.mp3", "Episode 2.mp3", "Episode 3.mp3", "Episode 1.mp3"]);
        // une fois par jour : le même toute la journée, le suivant demain
        let (db, dir, mut s) = setup("daily", EPS);
        s.advance = Advance::Daily;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d2), ["Episode 2.mp3"]);
        // toutes les 2 diffusions
        let (db, dir, mut s) = setup("every", EPS);
        s.advance = Advance::EveryN;
        s.advance_every = 2;
        let v: Vec<_> = (0..5).map(|_| pick(&db, &dir, &s, d1)[0].clone()).collect();
        assert_eq!(v, ["Episode 1.mp3", "Episode 1.mp3", "Episode 2.mp3", "Episode 2.mp3", "Episode 3.mp3"]);
        // chaque fichier 3 fois d'affilée
        let (db, dir, mut s) = setup("repeat", EPS);
        s.repeat_each = 3;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3", "Episode 1.mp3", "Episode 1.mp3"]);
        // toujours le même
        let (db, dir, mut s) = setup("fixed", EPS);
        s.mode = PickMode::Fixed;
        assert_eq!(pick(&db, &dir, &s, d1), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d2), ["Episode 1.mp3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn aleatoire_une_fois_par_jour() {
        // Matin, après-midi, soir : le même fichier ; le lendemain, un autre tirage
        let files: Vec<String> = (1..=12).map(|i| format!("Emission {i}.mp3")).collect();
        let refs: Vec<&str> = files.iter().map(|s| s.as_str()).collect();
        for no_repeat in [true, false] {
            let (db, dir, mut s) = setup(&format!("rnd{no_repeat}"), &refs);
            s.mode = PickMode::Random;
            s.random_no_repeat = no_repeat;
            s.advance = Advance::Daily;
            let d1 = d(2026, 12, 1);
            let matin = pick(&db, &dir, &s, d1);
            assert_eq!(pick(&db, &dir, &s, d1), matin, "après-midi (sans répétition : {no_repeat})");
            assert_eq!(pick(&db, &dir, &s, d1), matin, "soir (sans répétition : {no_repeat})");
            // L'aperçu et la vérification annoncent ce qui passera vraiment
            let (db2, dir2, mut s2) = setup(&format!("rndp{no_repeat}"), &refs);
            s2.mode = PickMode::Random;
            s2.random_no_repeat = no_repeat;
            s2.advance = Advance::Daily;
            let d2 = d(2026, 12, 2);
            let annonces: Vec<_> = (0..3).map(|_| pick(&Sim::new(&db2), &dir2, &s2, d2)).collect();
            assert!(annonces.windows(2).all(|w| w[0] == w[1]), "aperçus différents : {annonces:?}");
            assert_eq!(pick(&db2, &dir2, &s2, d2), annonces[0], "l'antenne doit jouer ce qu'annonçait l'aperçu");
            let _ = std::fs::remove_dir_all(dir2);
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn alphabetical_advances_and_preview_simulates() {
        let (db, dir, mut s) = setup("alpha", &["b.mp3", "a.mp3", "c.mp3"]);
        s.mode = PickMode::Alphabetical;
        s.advance = Advance::Daily;
        // L'aperçu déroule les jours sans toucher à la vraie mémoire
        let sim = Sim::new(&db);
        let days: Vec<_> = (0..4).map(|k| pick(&sim, &dir, &s, d(2026, 12, 1 + k))[0].clone()).collect();
        assert_eq!(days, ["a.mp3", "b.mp3", "c.mp3", "a.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d(2026, 12, 1)), ["a.mp3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rediffusion() {
        // Par date : émission du lundi 30/11, rediffusée le jeudi 3/12
        let (db, dir, mut s) = setup("rerun", &["emission 2026-11-23.mp3", "emission 2026-11-30.mp3"]);
        s.mode = PickMode::Date;
        let jeudi = d(2026, 12, 3);
        assert!(resolve(&db, &dir, &s, jeudi, true).files.is_empty(), "pas de fichier daté du jeudi");
        let r = resolve_for(&db, &dir, &s, jeudi, true, 7);
        assert!(r.ok);
        assert_eq!(pick_rel(&s, &r), ["emission 2026-11-30.mp3"]);
        // trop loin en arrière : rien
        assert!(!resolve_for(&db, &dir, &s, d(2026, 12, 12), true, 7).ok);
        // la première diffusion, elle, prend toujours la date du jour
        assert_eq!(pick(&db, &dir, &s, d(2026, 11, 30)), ["emission 2026-11-30.mp3"]);

        // Par numéro : la rediffusion rejoue le même épisode, sans avancer
        let (db, dir, s) = setup("rerunseq", EPS);
        assert!(!resolve_for(&db, &dir, &s, jeudi, true, 7).ok, "rien encore diffusé");
        assert_eq!(pick(&db, &dir, &s, d(2026, 11, 30)), ["Episode 1.mp3"]);
        let r = resolve_for(&db, &dir, &s, jeudi, true, 7);
        assert_eq!(pick_rel(&s, &r), ["Episode 1.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d(2026, 12, 7)), ["Episode 2.mp3"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn pick_rel(s: &Source, r: &Resolution) -> Vec<String> {
        r.files.iter().map(|f| rel_of(Path::new(&s.folder), Path::new(f))).collect()
    }

    #[test]
    fn subfolders_and_new_files() {
        let (db, dir, mut s) = setup("sub", &["2025/Décembre/1. Un.mp3", "2026/Janvier/1. Un.mp3", "2025/Décembre/2. Deux.mp3"]);
        s.recursive = true;
        let d1 = d(2026, 12, 1);
        assert_eq!(pick(&db, &dir, &s, d1), ["2025/Décembre/1. Un.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d1), ["2025/Décembre/2. Deux.mp3"]);
        // ajouté entre-temps : pris à son tour
        std::fs::create_dir_all(Path::new(&s.folder).join("2025/Décembre")).unwrap();
        std::fs::write(Path::new(&s.folder).join("2025/Décembre/3. Trois.mp3"), b"x").unwrap();
        assert_eq!(pick(&db, &dir, &s, d1), ["2025/Décembre/3. Trois.mp3"]);
        assert_eq!(pick(&db, &dir, &s, d1), ["2026/Janvier/1. Un.mp3"]);
        // par date, dans les dossiers
        s.mode = PickMode::Date;
        std::fs::write(Path::new(&s.folder).join("journal 2026-12-01.mp3"), b"x").unwrap();
        assert_eq!(pick(&db, &dir, &s, d1), ["journal 2026-12-01.mp3"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
