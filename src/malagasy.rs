//! Lecture du malgache pour les voix de synthèse : nombres, heures, dates et
//! montants écrits en toutes lettres, puis lettres et accent tonique.
//!
//! Les règles de lecture (symboles, accent tonique, mots empruntés) suivent
//! « mg_text.py » du modèle libre mg-voca (Apache-2.0,
//! huggingface.co/darioooooo0o/malagasy-tts-mgvoca) : la voix a été entraînée
//! avec elles, il faut donc lui donner exactement les mêmes.

use chrono::{Datelike, NaiveDate};

/// Mêmes symboles, même ordre que le modèle (le rang est le numéro envoyé).
pub const SYMBOLS: [&str; 45] = [
    "<pad>", "<bos>", "<eos>", "<sp>", "<unk>", ",", ".", "?", "!", ";", ":", "\"", "'", "(", ")", "—", "…", "b", "d", "f", "g", "h", "j", "k", "l", "m",
    "n", "ñ", "p", "r", "s", "t", "v", "z", "c", "q", "w", "x", "a", "e", "i", "y", "o", "ô", "u",
];
const BOS: i64 = 1;
const EOS: i64 = 2;
const SP: i64 = 3;
/// À partir d'ici, ce sont des lettres.
const FIRST_LETTER: i64 = 17;

const UNITS: [&str; 10] = ["aotra", "iray", "roa", "telo", "efatra", "dimy", "enina", "fito", "valo", "sivy"];
const TENS: [&str; 10] = ["", "folo", "roapolo", "telopolo", "efapolo", "dimampolo", "enimpolo", "fitopolo", "valopolo", "sivifolo"];
const HUNDREDS: [&str; 10] = ["", "zato", "roanjato", "telonjato", "efajato", "dimanjato", "eninjato", "fitonjato", "valonjato", "sivinjato"];
const MONTHS: [&str; 12] =
    ["Janoary", "Febroary", "Martsa", "Aprily", "Mey", "Jona", "Jolay", "Aogositra", "Septambra", "Oktobra", "Novambra", "Desambra"];
const DAYS: [&str; 7] = ["alatsinainy", "talata", "alarobia", "alakamisy", "zoma", "sabotsy", "alahady"];

/// Nombre en toutes lettres, les unités d'abord : 21 → « iraika amby roapolo ».
pub fn number_words(n: u64) -> String {
    if n < 10 {
        return UNITS[n as usize].into();
    }
    let digit = |div: u64| ((n / div) % 10) as usize;
    let (u, t, h) = (digit(1), digit(10), digit(100));
    let unit = if u == 1 { "iraika" } else { UNITS[u] };
    let mut parts: Vec<String> = vec![];
    match (u, t) {
        (0, 0) => {}
        (0, _) => parts.push(TENS[t].into()),
        (_, 0) => parts.push(unit.into()),
        (_, 1) => parts.push(format!("{unit} ambin'ny folo")),
        _ => parts.push(format!("{unit} amby {}", TENS[t])),
    }
    if h > 0 {
        parts.push(HUNDREDS[h].into());
    }
    let joined = parts.join(if n < 1000 { " amby " } else { " sy " });
    let mut out: Vec<String> = if joined.is_empty() { vec![] } else { vec![joined] };
    match digit(1000) {
        0 => {}
        1 => out.push("arivo".into()),
        k => out.push(format!("{} arivo", UNITS[k])),
    }
    for (div, word) in [(10_000, "alina"), (100_000, "hetsy")] {
        if digit(div) > 0 {
            out.push(format!("{} {word}", UNITS[digit(div)]));
        }
    }
    if n >= 1_000_000 {
        out.push(format!("{} tapitrisa", number_words(n / 1_000_000)));
    }
    out.join(" sy ")
}

fn digits_words(s: &str) -> String {
    s.chars().filter_map(|c| c.to_digit(10)).map(|d| UNITS[d as usize]).collect::<Vec<_>>().join(" ")
}

fn int_words(s: &str) -> String {
    if s.len() <= 12 { number_words(s.parse().unwrap_or(0)) } else { digits_words(s) }
}

fn ordinal(n: u64) -> String {
    if n == 1 {
        return "voalohany".into();
    }
    let w = number_words(n);
    if w.starts_with(['a', 'e', 'i', 'o', 'u', 'y']) { format!("fah{w}") } else { format!("faha{w}") }
}

/// 14 h 30 → « roa ora sy sasany tolakandro »
pub fn heure(h: u8, m: u8) -> String {
    let moment = match h {
        0 | 20..=23 => "alina",
        1..=10 => "maraina",
        11..=13 => "atoandro",
        14..=17 => "tolakandro",
        _ => "hariva",
    };
    let twelve = if h % 12 == 0 { 12 } else { h % 12 };
    let min = match m {
        0 => String::new(),
        15 => " sy fahefany".into(),
        30 => " sy sasany".into(),
        m => format!(" sy {} minitra", number_words(m as u64)),
    };
    format!("{} ora{min} {moment}", number_words(twelve as u64))
}

pub fn day_name(d: NaiveDate) -> &'static str {
    DAYS[d.weekday().num_days_from_monday() as usize]
}
pub fn month_name(d: NaiveDate) -> &'static str {
    MONTHS[d.month0() as usize]
}
/// « talata voalohany Desambra 2026 »
pub fn date(d: NaiveDate) -> String {
    let day = if d.day() == 1 { "voalohany".to_string() } else { d.day().to_string() };
    format!("{} {day} {} {}", day_name(d), month_name(d), d.year())
}

const ABBREV: [(&str, &str); 5] =
    [("atoa", "Andriamatoa"), ("rtoa", "Ramatoa"), ("rtsk", "Ramatoakely"), ("dr", "Dokotera"), ("pr", "Profesora")];
/// Mots français ou anglais courants, écrits comme on les dit.
const RESPELL: [(&str, &str); 41] = [
    ("paramètres", "paramètra"), ("paramètre", "paramètra"), ("parametres", "paramètra"), ("wifi", "waify"), ("wi-fi", "waify"),
    ("bluetooth", "blotota"), ("email", "imely"), ("e-mail", "imely"), ("mail", "mely"), ("whatsapp", "watsapy"), ("facebook", "fesboky"),
    ("messenger", "mesenjera"), ("mvola", "emvola"), ("orange", "oranjy"), ("money", "mony"), ("airtel", "ertely"), ("crédit", "kredy"),
    ("credit", "kredy"), ("code", "kaody"), ("pin", "piny"), ("promo", "pirômô"), ("panier", "panie"), ("ok", "okey"), ("okay", "okey"),
    ("internet", "internety"), ("application", "aplikasiô"), ("app", "apy"), ("mode", "môda"), ("bonjour", "bonjora"), ("merci", "mersy"),
    ("taxi", "taksy"), ("gps", "jy py esy"), ("sms", "esy emy esy"), ("pdf", "py dy efa"), ("selfie", "selfy"), ("video", "vidéo"),
    ("vidéo", "videô"), ("photo", "fôtô"), ("contact", "kôntakta"), ("menu", "meny"), ("kg", "kilao"),
];
const UNITS_OF_MEASURE: [(&str, &str); 3] = [("km", "kilometatra"), ("cm", "santimetatra"), ("mn", "minitra")];

fn lookup(table: &[(&str, &'static str)], w: &str) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == w).map(|(_, v)| *v)
}

/// Lit `len` chiffres (entre min et max) à partir de `i`.
fn digits(c: &[char], i: usize, min: usize, max: usize) -> Option<usize> {
    let n = c[i.min(c.len())..].iter().take_while(|x| x.is_ascii_digit()).count();
    (n >= min && n <= max).then_some(n)
}

fn text_of(c: &[char]) -> String {
    c.iter().filter(|x| x.is_ascii_digit()).collect()
}

/// Un nombre à la position `i` : (texte lu, position suivante).
fn read_number(c: &[char], i: usize) -> (String, usize) {
    let boundary = |k: usize| c.get(k).is_none_or(|x| !x.is_alphanumeric());
    // Téléphone : 034 12 345 67
    if c[i] == '0' && digits(c, i, 3, 3).is_some() {
        let (mut p, mut groups) = (i + 3, vec![text_of(&c[i..i + 3])]);
        while groups.len() < 5 && c.get(p) == Some(&' ') {
            let Some(n) = digits(c, p + 1, 2, 3) else { break };
            groups.push(text_of(&c[p + 1..p + 1 + n]));
            p += 1 + n;
        }
        if groups.len() >= 3 && boundary(p) {
            let said: Vec<String> = groups.iter().map(|g| if g.starts_with('0') { digits_words(g) } else { int_words(g) }).collect();
            return (said.join(", "), p);
        }
    }
    let n1 = c[i..].iter().take_while(|x| x.is_ascii_digit()).count();
    // Date : 18/11/2026 ou 18.11.26
    if n1 <= 2 && matches!(c.get(i + n1), Some('/' | '.')) {
        if let Some(n2) = digits(c, i + n1 + 1, 1, 2) {
            let q = i + n1 + 1 + n2;
            if matches!(c.get(q), Some('/' | '.')) {
                if let Some(n3) = digits(c, q + 1, 2, 4).filter(|n| *n != 3 && boundary(q + 1 + n)) {
                    let d: u64 = text_of(&c[i..i + n1]).parse().unwrap_or(0);
                    let m: usize = text_of(&c[i + n1 + 1..q]).parse().unwrap_or(0);
                    let y: u64 = text_of(&c[q + 1..q + 1 + n3]).parse().unwrap_or(0);
                    if (1..=31).contains(&d) && (1..=12).contains(&m) {
                        let day = if d == 1 { "voalohany".to_string() } else { number_words(d) };
                        let year = number_words(if n3 == 2 { y + 2000 } else { y });
                        return (format!("{day} {} {year}", MONTHS[m - 1]), q + 1 + n3);
                    }
                }
            }
        }
    }
    // Heure : 14:30, 14h30, 14h
    if n1 <= 2 && matches!(c.get(i + n1), Some(':' | 'h')) {
        let hour = int_words(&text_of(&c[i..i + n1]));
        if digits(c, i + n1 + 1, 2, 2).is_some() {
            let min = int_words(&text_of(&c[i + n1 + 1..i + n1 + 3]));
            return (format!("{hour} ora sy {min} minitra"), i + n1 + 3);
        }
        if c[i + n1] == 'h' && boundary(i + n1 + 1) {
            return (format!("{hour} ora"), i + n1 + 1);
        }
    }
    // Nombre, avec séparateurs de milliers : 25 000, 25.000
    let mut p = i + n1;
    if n1 <= 3 {
        while matches!(c.get(p), Some(' ' | '.')) && digits(c, p + 1, 3, 3).is_some() && boundary(p + 4) {
            p += 4;
        }
    }
    let mut said = int_words(&text_of(&c[i..p]));
    if matches!(c.get(p), Some(',' | '.')) {
        let n = c[p + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
        if n > 0 {
            said = format!("{said} faingo {}", digits_words(&text_of(&c[p + 1..p + 1 + n])));
            p += 1 + n;
        }
    }
    let q = if c.get(p) == Some(&' ') { p + 1 } else { p };
    if c.get(q) == Some(&'%') {
        return (format!("{said} isan-jato"), q + 1);
    }
    for unit in ["Ar", "MGA"] {
        let u: Vec<char> = unit.chars().collect();
        if c[q.min(c.len())..].starts_with(&u) && boundary(q + u.len()) {
            return (format!("{said} ariary"), q + u.len());
        }
    }
    (said, p)
}

/// Texte où tout est écrit en lettres : « 2500 Ar » → « dimanjato sy roa arivo ariary ».
pub fn normalize(text: &str) -> String {
    let c: Vec<char> = compose(text);
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() {
            let (s, p) = read_number(&c, i);
            out.push_str(&s);
            // « 2jona » : on sépare
            if c.get(p).is_some_and(|x| x.is_alphanumeric()) {
                out.push(' ');
            }
            i = p;
            continue;
        }
        if !c[i].is_alphabetic() {
            out.push(c[i]);
            i += 1;
            continue;
        }
        // mot (les traits d'union comptent : « wi-fi »)
        let mut p = i;
        while p < c.len() && (c[p].is_alphabetic() || (c[p] == '-' && c.get(p + 1).is_some_and(|x| x.is_alphabetic()))) {
            p += 1;
        }
        let word: String = c[i..p].iter().collect();
        let low = word.to_lowercase();
        // « Ar 2500 » se dit comme « 2500 Ar »
        if word == "Ar" || word == "MGA" {
            let mut q = p;
            if c.get(q) == Some(&'.') { q += 1; }
            if c.get(q) == Some(&' ') { q += 1; }
            if c.get(q).is_some_and(|x| x.is_ascii_digit()) {
                let (s, e) = read_number(&c, q);
                out.push_str(&s);
                if !s.ends_with("ariary") { out.push_str(" ariary"); }
                i = e;
                continue;
            }
        }
        // « faha-3 » → « fahatelo »
        if low == "faha" {
            let q = if matches!(c.get(p), Some('-' | ' ')) { p + 1 } else { p };
            let n = c[q.min(c.len())..].iter().take_while(|x| x.is_ascii_digit()).count();
            if (1..=12).contains(&n) {
                out.push_str(&ordinal(text_of(&c[q..q + n]).parse().unwrap_or(0)));
                i = q + n;
                continue;
            }
        }
        if let Some(full) = lookup(&ABBREV, &low) {
            let q = if c.get(p) == Some(&'.') { p + 1 } else { p };
            if c.get(q).is_none_or(|x| x.is_whitespace()) {
                out.push_str(full);
                i = q;
                continue;
            }
        }
        if low == "sns" {
            out.push_str("sy ny sisa");
        } else if let Some(r) = lookup(&RESPELL, &low).or_else(|| lookup(&UNITS_OF_MEASURE, &low)) {
            out.push_str(r);
        } else {
            out.push_str(&word);
        }
        i = p;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Guillemets, tirets et accents séparés ramenés à une seule écriture.
fn compose(text: &str) -> Vec<char> {
    let mut c: Vec<char> = vec![];
    for x in text.replace("...", "…").replace("--", "—").replace(" - ", " — ").chars() {
        let accent = match x {
            '\u{300}' => Some(["aàeèiìyỳoòuù", "AÀEÈIÌYỲOÒUÙ"]),
            '\u{301}' => Some(["aáeéiíyýoóuú", "AÁEÉIÍYÝOÓUÚ"]),
            '\u{302}' => Some(["aâeêiîoôuû", "AÂEÊIÎOÔUÛ"]),
            '\u{308}' => Some(["aäeëiïoöuü", "AÄEËIÏOÖUÜ"]),
            '\u{303}' => Some(["nñ", "NÑ"]),
            _ => None,
        };
        if let (Some(tables), Some(last)) = (accent, c.last().copied()) {
            for t in tables {
                let t: Vec<char> = t.chars().collect();
                if let Some(p) = t.chunks(2).find(|p| p[0] == last) {
                    *c.last_mut().unwrap() = p[1];
                }
            }
            continue;
        }
        c.push(match x {
            '‘' | '’' | '‚' | '‛' | '`' | '´' => '\'',
            '“' | '”' | '„' | '‟' | '«' | '»' => '"',
            '–' | '―' => '—',
            '[' | '{' => '(',
            ']' | '}' => ')',
            '\u{a0}' | '\u{202f}' | '\u{2009}' => ' ',
            x => x,
        });
    }
    c
}

/// Une lettre → (symbole, accent tonique écrit).
fn letter(ch: char) -> Option<(&'static str, i64)> {
    let base = |s: &'static str, stress| Some((s, stress));
    match ch {
        'à' | 'á' => base("a", 1),
        'â' | 'ä' | 'ã' | 'å' => base("a", 0),
        'è' => base("e", 1),
        'é' | 'ê' | 'ë' => base("e", 0),
        'ì' | 'í' => base("i", 1),
        'î' | 'ï' => base("i", 0),
        'ỳ' | 'ý' => base("y", 1),
        'ÿ' => base("y", 0),
        'ò' | 'ó' => base("o", 1),
        'ö' | 'õ' => base("o", 0),
        'ù' | 'ú' => base("u", 1),
        'û' | 'ü' => base("u", 0),
        'ç' => base("s", 0),
        'ŋ' => base("ñ", 0),
        _ => SYMBOLS[FIRST_LETTER as usize..].iter().find(|s| s.chars().eq([ch])).map(|s| (*s, 0)),
    }
}

/// Accent tonique d'un mot : écrit, sinon l'avant-dernière voyelle (celle
/// d'avant pour les finales faibles -ka, -tra, -na).
fn word_stress(letters: &[(&'static str, i64)]) -> Vec<i64> {
    if letters.iter().any(|l| l.1 > 0) {
        return letters.iter().map(|l| l.1).collect();
    }
    let mut out = vec![0; letters.len()];
    let vowels: Vec<usize> = (0..letters.len()).filter(|i| ["a", "e", "i", "y", "o", "ô", "u"].contains(&letters[*i].0)).collect();
    if vowels.len() < 2 {
        return out;
    }
    let word: String = letters.iter().map(|l| l.0).collect();
    let weak = vowels.len() >= 3 && ["ka", "tra", "na"].iter().any(|e| word.ends_with(e));
    out[vowels[vowels.len() - if weak { 3 } else { 2 }]] = 1;
    out
}

/// Texte déjà normalisé → numéros des symboles et accents, pour mg-voca.
/// `None` : rien à prononcer.
pub fn symbols(text: &str) -> Option<(Vec<i64>, Vec<i64>)> {
    let c: Vec<char> = text.chars().collect();
    let (mut ids, mut stress) = (vec![BOS], vec![0]);
    let mut i = 0;
    while i < c.len() {
        if c[i].is_alphabetic() {
            let mut p = i + 1;
            while p < c.len() && (c[p].is_alphabetic() || ("'-".contains(c[p]) && c.get(p + 1).is_some_and(|x| x.is_alphabetic()))) {
                p += 1;
            }
            let word: String = c[i..p].iter().collect();
            let letters: Vec<_> = word.to_lowercase().chars().filter_map(letter).collect();
            if *ids.last().unwrap() >= FIRST_LETTER {
                ids.push(SP);
                stress.push(0);
            }
            for ((sym, _), s) in letters.iter().zip(word_stress(&letters)) {
                ids.push(SYMBOLS.iter().position(|x| x == sym).unwrap_or(4) as i64);
                stress.push(s);
            }
            i = p;
            continue;
        }
        if let Some(k) = SYMBOLS[5..FIRST_LETTER as usize].iter().position(|s| s.chars().eq([c[i]])) {
            let k = k as i64 + 5;
            if *ids.last().unwrap() != k {
                ids.push(k);
                stress.push(0);
            }
        }
        i += 1;
    }
    ids.push(EOS);
    stress.push(0);
    ids.iter().any(|i| *i >= FIRST_LETTER).then_some((ids, stress))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nombres_et_heures() {
        assert_eq!(number_words(21), "iraika amby roapolo");
        assert_eq!(number_words(14), "efatra ambin'ny folo");
        assert_eq!(number_words(2500), "dimanjato sy roa arivo");
        assert_eq!(heure(14, 30), "roa ora sy sasany tolakandro");
        assert_eq!(heure(0, 0), "roa ambin'ny folo ora alina");
        assert_eq!(heure(7, 5), "fito ora sy dimy minitra maraina");
        assert_eq!(normalize("Ar 2500"), "dimanjato sy roa arivo ariary");
        assert_eq!(normalize("10 000 Ar"), "iray alina ariary");
        assert_eq!(normalize("14h30"), "efatra ambin'ny folo ora sy telopolo minitra");
        assert_eq!(date(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()), "talata voalohany Desambra 2026");
    }

    #[test]
    fn symboles_et_accent() {
        // valeurs calculées à la main d'après les règles du modèle
        let (ids, st) = symbols(&normalize("Misaotra betsaka.")).unwrap();
        assert_eq!(ids, [1, 25, 40, 30, 38, 42, 31, 29, 38, 3, 17, 39, 31, 30, 38, 23, 38, 6, 2]);
        assert_eq!(st, [0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
        // accent écrit : « tanàna » (village) n'est pas « tanana » (main)
        assert_eq!(symbols("tanàna").unwrap().1, [0, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(symbols("tanana").unwrap().1, [0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(normalize("Atoa Rakoto sy ny wifi, 15%"), "Andriamatoa Rakoto sy ny waify, dimy ambin'ny folo isan-jato");
        assert_eq!(normalize("faha-3 taona, 18/11/2026"), "fahatelo taona, valo ambin'ny folo Novambra enina amby roapolo sy roa arivo");
        assert_eq!(normalize("Antsoy ny 034 12 345"), "Antsoy ny aotra telo efatra, roa ambin'ny folo, dimy amby efapolo amby telonjato");
        assert!(symbols("… !").is_none());
    }
}
