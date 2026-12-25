//! Rapport mensuel des annonceurs, en PDF : combien de fois leurs spots sont
//! passés, quels jours et à quelles heures, d'après le journal de diffusion.
//! Sur demande (page Pub & spots) ou tout seul, chaque début de mois.

use crate::app::App;
use crate::dashboard::fr;
use crate::models::{Campaign, K_CAMPAIGNS};
use anyhow::{Context, Result};
use chrono::{Datelike, NaiveDate};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const KV_MONTH: &str = "rapports.mois";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ReportsFeature {
    pub enabled: bool,
    /// Dossier des rapports (vide = « rapports » dans les données d'Ondaria)
    pub folder: String,
}

/// Les passages d'une campagne dans le mois : jour → heures.
struct Airings {
    campaign: String,
    days: BTreeMap<String, Vec<String>>,
}

impl Airings {
    fn total(&self) -> usize {
        self.days.values().map(|h| h.len()).sum()
    }
}

/// Nom de l'annonceur (à défaut, celui de la campagne).
fn owner(c: &Campaign) -> &str {
    let a = c.advertiser.trim();
    if a.is_empty() { c.name.trim() } else { a }
}

fn month_start(month: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").context("mois attendu : AAAA-MM")
}

/// « décembre 2026 »
fn month_fr(d: NaiveDate) -> String {
    let full = crate::studio::date_fr(d);
    full.splitn(3, ' ').nth(2).unwrap_or(&full).to_string()
}

fn airings(app: &App, advertiser: &str, month: &str) -> Result<Vec<Airings>> {
    let camps: Vec<Campaign> = app.db.doc_list_typed(K_CAMPAIGNS);
    let mut out = vec![];
    for c in camps.iter().filter(|c| owner(c).to_lowercase() == advertiser.trim().to_lowercase()) {
        let rows: Vec<String> = app.db.with(|db| {
            let mut st = db.prepare("SELECT started_at FROM play_log WHERE campaign_id=?1 AND substr(started_at,1,7)=?2 ORDER BY started_at")?;
            let v = st.query_map(params![c.id, month], |r| r.get(0))?.filter_map(|x| x.ok()).collect();
            Ok(v)
        })?;
        let mut days: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for at in &rows {
            let (d, h) = at.split_once('T').unwrap_or((at, ""));
            days.entry(d.into()).or_default().push(h.chars().take(5).collect());
        }
        out.push(Airings { campaign: c.name.clone(), days });
    }
    anyhow::ensure!(!out.is_empty(), "annonceur inconnu : {advertiser}");
    Ok(out)
}

/// Le rapport d'un annonceur pour un mois « AAAA-MM » : (nom du fichier, PDF).
pub fn advertiser(app: &App, name: &str, month: &str) -> Result<(String, Vec<u8>)> {
    let first = month_start(month)?;
    let list = airings(app, name, month)?;
    let s = app.settings();
    let f = &s.features.invoicing;
    let company = if f.company.trim().is_empty() { s.station_name.clone() } else { f.company.clone() };
    let contact = [&f.address, &f.phone, &f.email, &f.ids].iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" · ");
    let slug: String = crate::links::fold(name.trim()).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let slug = slug.split('-').filter(|x| !x.is_empty()).collect::<Vec<_>>().join("-");
    let file = format!("rapport-{month}-{}.pdf", if slug.is_empty() { "annonceur" } else { &slug });
    Ok((file, render(&company, &contact, name.trim(), first, &list)))
}

fn render(company: &str, contact: &str, advertiser: &str, first: NaiveDate, list: &[Airings]) -> Vec<u8> {
    let mut p = Pdf::new();
    p.text(L, 16.0, true, company);
    p.down(16.0);
    if !contact.is_empty() {
        p.paragraph(L, R, 9.0, contact);
    }
    p.down(20.0);
    p.text(L, 18.0, true, "Rapport de diffusion publicitaire");
    p.down(20.0);
    p.text(L, 12.0, false, &format!("Annonceur : {advertiser}"));
    p.down(16.0);
    p.text(L, 12.0, false, &format!("Période : {}", month_fr(first)));
    p.down(26.0);

    p.row_head(&["Campagne", "Jours", "Passages"]);
    for a in list {
        p.row(&[&a.campaign, &a.days.len().to_string(), &a.total().to_string()], false);
    }
    p.row(&["Total", "", &list.iter().map(|a| a.total()).sum::<usize>().to_string()], true);

    for a in list.iter().filter(|a| a.total() > 0) {
        p.down(18.0);
        p.need(60.0); // le titre reste avec ses premières lignes
        p.text(L, 13.0, true, &fit(&format!("Heures de passage : {}", a.campaign), 13.0, true, R - L));
        p.down(18.0);
        for (day, hours) in &a.days {
            let date = NaiveDate::parse_from_str(day, "%Y-%m-%d").map(crate::studio::date_fr).unwrap_or_else(|_| fr(day));
            p.need(14.0);
            p.text(L, 10.0, true, &date);
            p.text_right(R, 10.0, false, &format!("{} fois", hours.len()));
            p.paragraph(L + 170.0, R - 50.0, 10.0, &hours.join("   "));
            p.line();
        }
    }
    p.down(14.0);
    p.need(40.0);
    p.paragraph(L, R, 9.0, &format!("Relevé automatique du journal de diffusion d'Ondaria, établi le {}.", fr(&chrono::Local::now().format("%Y-%m-%d").to_string())));
    p.finish()
}

fn folder(app: &App) -> PathBuf {
    let f = app.settings().features.reports.folder;
    if f.trim().is_empty() { app.data_dir.join("rapports") } else { f.trim().into() }
}

/// Un rapport par annonceur diffusé dans le mois ; renvoie leur nombre.
fn monthly(app: &App, month: &str) -> Result<usize> {
    let camps: Vec<Campaign> = app.db.doc_list_typed(K_CAMPAIGNS);
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for c in &camps {
        names.entry(owner(c).to_lowercase()).or_insert_with(|| owner(c).to_string());
    }
    let dir = folder(app).join(month);
    let mut done = std::collections::HashSet::new();
    for name in names.values() {
        if airings(app, name, month)?.iter().all(|a| a.total() == 0) {
            continue;
        }
        let (file, pdf) = advertiser(app, name, month)?;
        // deux noms proches (« A & B » et « A-B ») ne s'écrasent pas
        let mut n = 1;
        let mut unique = file.clone();
        while !done.insert(unique.clone()) {
            n += 1;
            unique = file.replace(".pdf", &format!("-{n}.pdf"));
        }
        std::fs::create_dir_all(&dir).with_context(|| format!("dossier {}", dir.display()))?;
        std::fs::write(dir.join(unique), pdf)?;
    }
    Ok(done.len())
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-rapports".into())
        .spawn(move || {
            // un échec (clé débranchée…) est signalé une seule fois par mois
            let mut failed = String::new();
            loop {
                std::thread::sleep(Duration::from_secs(300));
                if !app.settings().features.reports.enabled {
                    continue;
                }
                let today = chrono::Local::now().date_naive();
                let Some(last) = today.with_day(1).and_then(|d| d.pred_opt()) else { continue };
                let month = last.format("%Y-%m").to_string();
                if app.db.kv_get(KV_MONTH).as_deref() == Some(month.as_str()) {
                    continue;
                }
                match monthly(&app, &month) {
                    Ok(n) => {
                        app.db.kv_set(KV_MONTH, &month);
                        if n > 0 {
                            app.alert(format!("📄 Rapports des annonceurs de {} prêts ({n}) : {}", month_fr(last), folder(&app).join(&month).display()), false);
                        }
                    }
                    Err(e) if failed != month => {
                        failed = month;
                        app.alert(format!("⚠️ Rapports des annonceurs impossibles : {e:#} (nouvel essai toutes les 5 minutes)"), true);
                    }
                    Err(_) => {}
                }
            }
        })
        .ok();
}

// ------------------------------------------------------------------ PDF

// A4 en points, marges
const W: f32 = 595.0;
const H: f32 = 842.0;
const L: f32 = 50.0;
const R: f32 = W - 50.0;
const TOP: f32 = H - 60.0;
const BOTTOM: f32 = 60.0;

/// Largeurs de la police Helvetica (millièmes), de l'espace au tilde.
#[rustfmt::skip]
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn width(t: &str, size: f32, bold: bool) -> f32 {
    let units: u32 = crate::links::fold(t)
        .chars()
        .zip(t.chars())
        .map(|(folded, c)| {
            // (la largeur d'une lettre accentuée est celle de la lettre)
            let c = if c.is_ascii() { c } else if c.is_uppercase() { folded.to_ascii_uppercase() } else { folded };
            (c as usize).checked_sub(32).and_then(|i| WIDTHS.get(i)).copied().unwrap_or(556) as u32
        })
        .sum();
    // le gras est un peu plus large
    units as f32 / 1000.0 * size * if bold { 1.07 } else { 1.0 }
}

/// Coupe un texte trop long pour la largeur donnée.
fn fit(t: &str, size: f32, bold: bool, max: f32) -> String {
    if width(t, size, bold) <= max {
        return t.to_string();
    }
    let mut s: String = t.to_string();
    while !s.is_empty() && width(&format!("{s}…"), size, bold) > max {
        s.pop();
    }
    s + "…"
}

/// Texte en codage « WinAnsi », protégé pour une chaîne PDF.
fn encode(t: &str) -> Vec<u8> {
    let mut o = vec![];
    for c in t.chars() {
        let b = match c {
            '\u{202f}' | '\u{2009}' => b' ',
            '€' => 0x80,
            '…' => 0x85,
            'Œ' => 0x8c,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' => 0x96,
            '—' => 0x97,
            'œ' => 0x9c,
            ' '..='~' | '\u{a0}'..='\u{ff}' => c as u32 as u8,
            _ => b'?',
        };
        if matches!(b, b'(' | b')' | b'\\') {
            o.push(b'\\');
        }
        o.push(b);
    }
    o
}

/// Petit générateur de PDF : du texte, des traits, des pages. Polices standard
/// (présentes dans tous les lecteurs), donc aucun fichier à embarquer.
struct Pdf {
    pages: Vec<Vec<u8>>,
    y: f32,
}

impl Pdf {
    fn new() -> Self {
        Self { pages: vec![vec![]], y: TOP }
    }
    fn page(&mut self) -> &mut Vec<u8> {
        self.pages.last_mut().expect("toujours une page")
    }
    fn down(&mut self, h: f32) {
        self.y -= h;
    }
    /// Nouvelle page s'il ne reste pas assez de place.
    fn need(&mut self, h: f32) {
        if self.y - h < BOTTOM {
            self.pages.push(vec![]);
            self.y = TOP;
        }
    }
    fn raw_text(page: &mut Vec<u8>, x: f32, y: f32, size: f32, bold: bool, t: &str) {
        page.extend(format!("BT /F{} {size} Tf {x:.1} {y:.1} Td (", bold as u8 + 1).bytes());
        page.extend(encode(t));
        page.extend(b") Tj ET\n");
    }
    fn text(&mut self, x: f32, size: f32, bold: bool, t: &str) {
        let y = self.y;
        Self::raw_text(self.page(), x, y, size, bold, t);
    }
    fn text_right(&mut self, x: f32, size: f32, bold: bool, t: &str) {
        self.text(x - width(t, size, bold), size, bold, t);
    }
    /// Texte sur plusieurs lignes si besoin ; descend d'autant.
    fn paragraph(&mut self, x: f32, right: f32, size: f32, t: &str) {
        let mut line = String::new();
        for word in t.split(' ') {
            let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && width(&longer, size, false) > right - x {
                self.need(size * 1.4);
                self.text(x, size, false, line.trim_end());
                self.down(size * 1.4);
                line = word.to_string();
            } else {
                line = longer;
            }
        }
        self.need(size * 1.4);
        self.text(x, size, false, line.trim_end());
        self.down(size * 1.4);
    }
    fn line(&mut self) {
        let y = self.y + 6.0;
        self.page().extend(format!("0.85 G 0.5 w {L} {y:.1} m {R} {y:.1} l S\n").bytes());
        self.down(6.0);
    }
    fn row_head(&mut self, cells: &[&str; 3]) {
        self.row(cells, true);
    }
    fn row(&mut self, cells: &[&str; 3], bold: bool) {
        self.need(18.0);
        self.text(L, 11.0, bold, &fit(cells[0], 11.0, bold, 330.0));
        self.text_right(R - 90.0, 11.0, bold, cells[1]);
        self.text_right(R, 11.0, bold, cells[2]);
        self.down(12.0);
        self.line();
    }
    fn finish(mut self) -> Vec<u8> {
        let n = self.pages.len();
        for (i, p) in self.pages.iter_mut().enumerate() {
            let t = format!("Page {} / {n}", i + 1);
            Self::raw_text(p, R - width(&t, 8.0, false), 34.0, 8.0, false, &t);
        }
        // objets : 1 catalogue, 2 pages, 3 et 4 polices, puis page + contenu
        let mut objs: Vec<Vec<u8>> = vec![
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            format!("<< /Type /Pages /Count {n} /Kids [{}] >>", (0..n).map(|i| format!("{} 0 R", 5 + i * 2)).collect::<Vec<_>>().join(" ")).into_bytes(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec(),
        ];
        for (i, p) in self.pages.iter().enumerate() {
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {W} {H}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", 6 + i * 2).into_bytes());
            let mut c = format!("<< /Length {} >>\nstream\n", p.len()).into_bytes();
            c.extend(p);
            c.extend(b"\nendstream");
            objs.push(c);
        }
        let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut at = vec![];
        for (i, o) in objs.iter().enumerate() {
            at.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for a in at {
            out.extend(format!("{a:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rapport_pdf() {
        let days: BTreeMap<String, Vec<String>> = (1..=31).map(|d| (format!("2026-12-{d:02}"), (0..24).map(|h| format!("{h:02}:15")).collect())).collect();
        let list = [Airings { campaign: "Rentrée (été) \\ promo".into(), days }, Airings { campaign: "Vide".into(), days: Default::default() }];
        let pdf = render("Radio Fanambarana", "Lot II · 034 00", "Épicerie d'à côté", month_start("2026-12").unwrap(), &list);
        if let Ok(p) = std::env::var("ONDARIA_PDF_ESSAI") {
            std::fs::write(p, &pdf).unwrap();
        }
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let has = |t: &[u8]| pdf.windows(t.len()).any(|w| w == t);
        assert!(has(b"(744) Tj") && has(b"d\xe9cembre 2026") && has(b"Rentr\xe9e \\(\xe9t\xe9\\) \\\\ promo") && has(b"/Count 3"));
        assert!(month_start("décembre").is_err());
    }
    #[test]
    fn largeurs() {
        assert_eq!(width("AA", 10.0, false), 13.34);
        assert_eq!(width("Éé", 10.0, false), width("Ee", 10.0, false));
        assert!(fit("Une campagne au nom beaucoup trop long", 11.0, false, 60.0).ends_with('…'));
    }
}
