//! Tableau de bord (fonction optionnelle) et facturation des annonceurs.
//!
//! - Toutes les 5 minutes, le nombre d'auditeurs (flux Internet + écoute
//!   intégrée) est noté, seulement si le tableau de bord est activé.
//! - Les bilans (titres, pubs, recettes, incidents) viennent du journal de diffusion.
//! - Facture + attestation de diffusion d'une campagne, d'après les passages réels.

use crate::app::App;
use crate::models::{Campaign, K_CAMPAIGNS};
use anyhow::{Context, Result};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS listeners (ts TEXT NOT NULL, n INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS listeners_ts ON listeners(ts);";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct InvoicingFeature {
    pub enabled: bool,
    pub company: String,
    pub address: String,
    pub phone: String,
    pub email: String,
    /// Identifiants fiscaux (NIF, STAT, RCS…), libres
    pub ids: String,
    pub currency: String,
    /// TVA en % (0 = sans TVA)
    pub tax: f64,
    pub footer: String,
    /// Préfixe des numéros de facture
    pub prefix: String,
}

impl Default for InvoicingFeature {
    fn default() -> Self {
        Self {
            enabled: false,
            company: String::new(),
            address: String::new(),
            phone: String::new(),
            email: String::new(),
            ids: String::new(),
            currency: "Ar".into(),
            tax: 0.0,
            footer: "Merci de votre confiance.".into(),
            prefix: "F".into(),
        }
    }
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-statistiques".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(300));
            if !app.settings().features.dashboard {
                continue;
            }
            let n = app.listen.listeners() as i64 + app.streams.statuses().iter().filter_map(|s| s.listeners).map(|x| x as i64).sum::<i64>();
            let _ = app.db.with(|c| {
                c.execute_batch(SCHEMA)?;
                c.execute("INSERT INTO listeners(ts, n) VALUES(?1, ?2)", params![crate::db::now_str(), n])?;
                // un an d'historique au plus
                c.execute("DELETE FROM listeners WHERE ts < datetime('now', '-400 days')", [])?;
                Ok(())
            });
        })
        .ok();
}

/// Bilan des `days` derniers jours.
pub fn summary(app: &App, days: u32) -> Result<Value> {
    let since = (chrono::Local::now() - chrono::Duration::days(days as i64)).format("%Y-%m-%d").to_string();
    let campaigns: Vec<Campaign> = app.db.doc_list_typed(K_CAMPAIGNS);
    app.db.with(|c| {
        c.execute_batch(SCHEMA)?;
        // Auditeurs : moyenne et maximum par heure (ou par jour au-delà de 14 jours)
        let fmt = if days > 14 { "%Y-%m-%d" } else { "%Y-%m-%d %H:00" };
        let mut st = c.prepare(&format!("SELECT strftime('{fmt}', ts), AVG(n), MAX(n) FROM listeners WHERE ts >= ?1 GROUP BY 1 ORDER BY 1"))?;
        let listeners: Vec<Value> = st.query_map([&since], |r| Ok(json!({ "t": r.get::<_, String>(0)?, "avg": r.get::<_, f64>(1)?, "max": r.get::<_, i64>(2)? })))?.filter_map(|x| x.ok()).collect();
        let mut st = c.prepare("SELECT kind, COUNT(*) FROM play_log WHERE started_at >= ?1 GROUP BY kind")?;
        let by_kind: Vec<Value> = st.query_map([&since], |r| Ok(json!({ "kind": r.get::<_, String>(0)?, "n": r.get::<_, i64>(1)? })))?.filter_map(|x| x.ok()).collect();
        let mut st = c.prepare("SELECT title, artist, COUNT(*) n FROM play_log WHERE started_at >= ?1 AND kind='music' GROUP BY title, artist ORDER BY n DESC LIMIT 15")?;
        let top: Vec<Value> = st.query_map([&since], |r| Ok(json!({ "title": r.get::<_, String>(0)?, "artist": r.get::<_, String>(1)?, "n": r.get::<_, i64>(2)? })))?.filter_map(|x| x.ok()).collect();
        let mut st = c.prepare("SELECT artist, COUNT(*) n FROM play_log WHERE started_at >= ?1 AND kind='music' AND artist<>'' GROUP BY artist ORDER BY n DESC LIMIT 10")?;
        let artists: Vec<Value> = st.query_map([&since], |r| Ok(json!({ "artist": r.get::<_, String>(0)?, "n": r.get::<_, i64>(1)? })))?.filter_map(|x| x.ok()).collect();
        let mut st = c.prepare("SELECT campaign_id, COUNT(*) FROM play_log WHERE started_at >= ?1 AND campaign_id IS NOT NULL AND campaign_id<>'' GROUP BY campaign_id")?;
        let ads: Vec<Value> = st
            .query_map([&since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .filter_map(|x| x.ok())
            .map(|(id, n)| {
                let camp = campaigns.iter().find(|x| x.id == id);
                let unit = camp.map(|x| x.unit_price as i64).unwrap_or(0);
                json!({ "id": id, "name": camp.map(|x| x.name.clone()).unwrap_or_else(|| "(campagne supprimée)".into()),
                        "advertiser": camp.map(|x| x.advertiser.clone()).unwrap_or_default(), "n": n, "revenue": n * unit })
            })
            .collect();
        let incident = |pat: &str| -> i64 { c.query_row("SELECT COUNT(*) FROM notices WHERE at >= ?1 AND text LIKE ?2", params![since, pat], |r| r.get(0)).unwrap_or(0) };
        let dead_air = incident("🔇 Blanc%");
        let outages = incident("%Flux%hors ligne%");
        Ok(json!({ "days": days, "listeners": listeners, "by_kind": by_kind, "top": top, "artists": artists, "ads": ads, "dead_air": dead_air, "outages": outages }))
    })
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn money(v: f64, cur: &str) -> String {
    let n = v.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{202f}');
        }
        out.push(ch);
    }
    format!("{}{out} {cur}", if n < 0 { "-" } else { "" })
}

/// Facture + attestation de diffusion (page HTML à imprimer ou enregistrer en PDF).
pub fn invoice(app: &App, campaign_id: &str, from: &str, to: &str) -> Result<(String, String)> {
    let f = app.settings().features.invoicing;
    let s = app.settings();
    let camp: Campaign = app.db.doc_get_typed(K_CAMPAIGNS, campaign_id).context("campagne introuvable")?;
    let rows: Vec<(String, String)> = app.db.with(|c| {
        let mut st = c.prepare("SELECT started_at, title FROM play_log WHERE campaign_id=?1 AND substr(started_at,1,10)>=?2 AND substr(started_at,1,10)<=?3 ORDER BY id")?;
        let v = st.query_map(params![campaign_id, from, to], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
        Ok(v)
    })?;
    // Numéro : préfixe-année-compteur (le compteur ne revient jamais en arrière)
    let year = chrono::Local::now().format("%Y").to_string();
    let key = format!("facture.compteur.{year}");
    let n: u32 = app.db.kv_get(&key).and_then(|v| v.parse().ok()).unwrap_or(0) + 1;
    app.db.kv_set(&key, &n.to_string());
    let number = format!("{}-{year}-{n:04}", if f.prefix.is_empty() { "F" } else { &f.prefix });
    let cur = if f.currency.is_empty() { "Ar".to_string() } else { f.currency.clone() };
    let count = rows.len() as f64;
    let mut lines = vec![];
    if camp.flat_price > 0 {
        lines.push((format!("Campagne « {} » — forfait ({} passage(s) diffusé(s))", camp.name, rows.len()), 1.0, camp.flat_price as f64));
    } else {
        lines.push((format!("Diffusion du spot « {} »", camp.name), count, camp.unit_price as f64));
    }
    let subtotal: f64 = lines.iter().map(|(_, q, p)| q * p).sum();
    let tax = subtotal * f.tax / 100.0;
    let total = subtotal + tax;
    let period = format!("{} au {}", fr(from), fr(to));
    let mut airings = String::new();
    for (at, title) in &rows {
        let (d, h) = at.split_once('T').unwrap_or((at, ""));
        airings.push_str(&format!("<tr><td>{}</td><td>{}</td><td>{}</td></tr>", fr(d), &h[..h.len().min(8)], esc(title)));
    }
    let line_rows: String = lines
        .iter()
        .map(|(l, q, p)| format!("<tr><td>{}</td><td class=r>{}</td><td class=r>{}</td><td class=r>{}</td></tr>", esc(l), q, money(*p, &cur), money(q * p, &cur)))
        .collect();
    let company = if f.company.is_empty() { s.station_name.clone() } else { f.company.clone() };
    let html = format!(
        r#"<!doctype html><html lang="fr"><head><meta charset="utf-8"><title>Facture {number}</title>
<style>body{{font-family:system-ui,sans-serif;color:#222;max-width:820px;margin:30px auto;padding:0 20px;font-size:14px}}
h1{{font-size:22px;margin:0}}.top{{display:flex;justify-content:space-between;gap:20px;margin-bottom:30px}}.muted{{color:#666}}
table{{width:100%;border-collapse:collapse;margin:14px 0}}th,td{{border-bottom:1px solid #ddd;padding:7px 6px;text-align:left}}.r{{text-align:right}}
.tot td{{border:0}}.tot .big{{font-size:17px;font-weight:700}}.page{{page-break-before:always;margin-top:40px}}
@media print{{button{{display:none}}}}</style></head><body>
<button onclick="print()" style="float:right;padding:8px 14px">Imprimer / PDF</button>
<div class="top"><div><h1>{company}</h1><div class="muted">{addr}<br>{phone} {email}<br>{ids}</div></div>
<div><h1>Facture</h1><div>N° <b>{number}</b><br>Date : {today}<br>Période : {period}</div></div></div>
<div><b>Client :</b> {client}</div>
<table><tr><th>Désignation</th><th class=r>Quantité</th><th class=r>Prix unitaire</th><th class=r>Montant</th></tr>{line_rows}</table>
<table class="tot"><tr><td class=r>Sous-total</td><td class=r style="width:160px">{sub}</td></tr>
{tax_row}<tr><td class="r big">Total à payer</td><td class="r big">{tot}</td></tr></table>
<p class="muted">{footer}</p>
<div class="page"><h1>Attestation de diffusion</h1>
<p>{company} atteste avoir diffusé le spot de la campagne « {camp} » ({client}) <b>{n} fois</b> du {period}, aux dates et heures suivantes (relevé automatique du journal de diffusion) :</p>
<table><tr><th>Date</th><th>Heure</th><th>Spot</th></tr>{airings}</table>
<p>Fait le {today}.</p></div></body></html>"#,
        addr = esc(&f.address),
        phone = esc(&f.phone),
        email = esc(&f.email),
        ids = esc(&f.ids),
        today = fr(&chrono::Local::now().format("%Y-%m-%d").to_string()),
        client = esc(if camp.advertiser.is_empty() { &camp.name } else { &camp.advertiser }),
        sub = money(subtotal, &cur),
        tax_row = if f.tax > 0.0 { format!("<tr><td class=r>TVA {} %</td><td class=r>{}</td></tr>", f.tax, money(tax, &cur)) } else { String::new() },
        tot = money(total, &cur),
        footer = esc(&f.footer),
        company = esc(&company),
        camp = esc(&camp.name),
        n = rows.len(),
    );
    Ok((number, html))
}

fn fr(d: &str) -> String {
    let p: Vec<&str> = d.split('-').collect();
    if p.len() == 3 { format!("{}/{}/{}", p[2], p[1], p[0]) } else { d.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn montants() {
        assert_eq!(money(1234567.0, "Ar"), "1\u{202f}234\u{202f}567 Ar");
        assert_eq!(money(500.0, "€"), "500 €");
        assert_eq!(fr("2026-12-03"), "03/12/2026");
    }
}
