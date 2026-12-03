//! Bulletin météo automatique (fonction optionnelle). Chaque jour à l'heure
//! choisie : prévisions des villes (Open-Meteo, gratuit, sans compte), texte en
//! français, lu par la voix de synthèse sur un fond musical. Le résultat est une
//! création du Studio (« Météo du jour »), toujours au même fichier : il suffit
//! de la programmer une fois.

use crate::app::App;
use crate::studio::{Creation, MixOpts};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

pub const CREATION_ID: &str = "meteo-du-jour";

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WeatherFeature {
    pub enabled: bool,
    pub cities: Vec<City>,
    /// Heure de fabrication du bulletin « HH:MM »
    pub at: String,
    /// « today » (aujourd'hui) ou « tomorrow » (bulletin du soir pour demain)
    pub day: String,
    /// Phrase d'ouverture ({station}, {date}…)
    pub intro: String,
    pub outro: String,
    pub voice: crate::voice::VoiceOpts,
    pub bed: String,
}

impl Default for WeatherFeature {
    fn default() -> Self {
        Self {
            enabled: false,
            cities: vec![],
            at: "05:30".into(),
            day: "today".into(),
            intro: "{station}, la météo du {date}.".into(),
            outro: "Bonne journée sur {station} !".into(),
            voice: Default::default(),
            bed: "synth:matin".into(),
        }
    }
}

/// Code météo (OMM) → description en français.
pub fn sky(code: i64) -> &'static str {
    match code {
        0 => "ciel dégagé",
        1 => "temps plutôt ensoleillé",
        2 => "ciel partiellement nuageux",
        3 => "ciel couvert",
        45 | 48 => "brouillard",
        51 | 53 | 55 => "bruine",
        56 | 57 => "bruine verglaçante",
        61 => "faibles pluies",
        63 => "pluie",
        65 => "fortes pluies",
        66 | 67 => "pluie verglaçante",
        71..=77 => "neige",
        80 | 81 => "averses",
        82 => "fortes averses",
        85 | 86 => "averses de neige",
        95 => "orages",
        96 | 99 => "orages avec grêle",
        _ => "temps variable",
    }
}

fn get(url: &str) -> Result<serde_json::Value> {
    let r = ureq::get(url).set("User-Agent", "Ondaria").timeout(Duration::from_secs(20)).call().context("service météo injoignable")?;
    Ok(serde_json::from_reader(r.into_reader())?)
}

/// Recherche de villes (pour les ajouter au bulletin).
pub fn search(q: &str) -> Result<Vec<serde_json::Value>> {
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=8&language=fr&format=json", urlencode(q));
    let v = get(&url)?;
    Ok(v["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|c| {
            serde_json::json!({
                "name": c["name"], "lat": c["latitude"], "lon": c["longitude"],
                "region": c["admin1"], "country": c["country"],
            })
        })
        .collect())
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn degrees(t: f64) -> String {
    let n = t.round() as i64;
    if n.abs() == 1 { format!("{n} degré") } else { format!("{n} degrés") }
}

/// Le texte du bulletin.
pub fn bulletin(app: &App, w: &WeatherFeature) -> Result<String> {
    anyhow::ensure!(!w.cities.is_empty(), "ajoutez au moins une ville");
    let idx = if w.day == "tomorrow" { 1 } else { 0 };
    let mut parts = vec![];
    for c in &w.cities {
        let url = format!(
            "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=auto&forecast_days=2",
            c.lat, c.lon
        );
        let v = get(&url).with_context(|| format!("météo de {}", c.name))?;
        let d = &v["daily"];
        let code = d["weather_code"][idx].as_i64().unwrap_or(-1);
        let (tmin, tmax) = (d["temperature_2m_min"][idx].as_f64().unwrap_or(0.0), d["temperature_2m_max"][idx].as_f64().unwrap_or(0.0));
        let rain = d["precipitation_probability_max"][idx].as_i64().unwrap_or(0);
        let (lo, hi) = (tmin.round() as i64, tmax.round() as i64);
        let temp = if lo == hi { format!("autour de {}", degrees(tmax)) } else { format!("entre {lo} et {}", degrees(tmax)) };
        let mut p = format!("À {} : {}, {temp}", c.name, sky(code));
        if rain >= 20 {
            p.push_str(&format!(", risque de pluie {rain} pour cent"));
        }
        parts.push(p + ".");
    }
    let date = if idx == 1 { chrono::Local::now().date_naive().succ_opt().unwrap_or_default() } else { chrono::Local::now().date_naive() };
    let intro = crate::studio::expand_dates(&w.intro, date);
    let text = format!("{} {} {}", intro, parts.join(" "), w.outro);
    Ok(crate::studio::expand(app, &text))
}

/// Fabrique (ou refait) la création « Météo du jour ».
pub fn generate(app: &App) -> Result<Creation> {
    let w = app.settings().features.weather;
    let text = bulletin(app, &w)?;
    let mut c: Creation = app.db.doc_get_typed(crate::models::K_CREATIONS, CREATION_ID).unwrap_or_else(|| Creation {
        id: CREATION_ID.into(),
        name: "Météo du jour".into(),
        color: "#5c9ee8".into(),
        kind: crate::models::ItemKind::Voice,
        ..Default::default()
    });
    c.text = text;
    c.voice = w.voice.clone();
    c.mix = MixOpts { bed: w.bed.clone(), fx_start: "carillon".into(), fx_end: String::new(), pre_s: 1.5, post_s: 2.0, ..Default::default() };
    c.daily = false; // c'est la météo qui la refait, avec les nouvelles prévisions
    app.db.doc_put_typed(crate::models::K_CREATIONS, CREATION_ID, &c, "météo")?;
    let n = crate::studio::render(app, &c)?;
    app.db.doc_put_typed(crate::models::K_CREATIONS, CREATION_ID, &n, "météo")?;
    Ok(n)
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-meteo".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(60));
            let w = app.settings().features.weather;
            if !w.enabled || w.cities.is_empty() {
                continue;
            }
            let now = chrono::Local::now();
            let today = now.format("%Y-%m-%d").to_string();
            let Ok(at) = chrono::NaiveTime::parse_from_str(&w.at, "%H:%M") else { continue };
            if now.time() < at || app.db.kv_get("meteo.jour").as_deref() == Some(today.as_str()) {
                continue;
            }
            app.db.kv_set("meteo.jour", &today);
            match generate(&app) {
                Ok(c) => tracing::info!("météo : bulletin prêt ({:.0} s)", c.duration),
                // L'ancien bulletin daterait d'hier : on prévient pour qu'il ne passe pas sans contrôle
                Err(e) => app.alert(format!("⚠️ Météo : bulletin du jour impossible ({e:#}) — l'ancien est resté en place"), true),
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn textes() {
        assert_eq!(sky(63), "pluie");
        assert_eq!(degrees(1.2), "1 degré");
        assert_eq!(degrees(25.6), "26 degrés");
        assert_eq!(urlencode("Fianarantsoa é"), "Fianarantsoa%20%C3%A9");
    }
}
