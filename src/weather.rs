//! Bulletin météo automatique (fonction optionnelle). Chaque jour à l'heure
//! choisie : prévisions des villes (Open-Meteo, gratuit, sans compte), texte en
//! français ou en malgache selon la voix choisie, lu par la voix de synthèse sur un fond musical. Le résultat est une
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

/// Les prévisions d'une ville pour un jour.
#[derive(Clone, Debug, Default)]
pub struct Forecast {
    pub city: String,
    pub code: i64,
    pub min: i64,
    pub max: i64,
    /// Risque de pluie (%)
    pub rain: i64,
}

/// Prévisions d'une ville : aujourd'hui, ou demain.
pub fn forecast(c: &City, tomorrow: bool) -> Result<Forecast> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&timezone=auto&forecast_days=2",
        c.lat, c.lon
    );
    let v = get(&url).with_context(|| format!("météo de {}", c.name))?;
    let (d, i) = (&v["daily"], tomorrow as usize);
    let temp = |k: &str| d[k][i].as_f64().map(|t| t.round() as i64).with_context(|| format!("prévisions incomplètes pour {}", c.name));
    Ok(Forecast {
        city: c.name.clone(),
        code: d["weather_code"][i].as_i64().unwrap_or(-1),
        min: temp("temperature_2m_min")?,
        max: temp("temperature_2m_max")?,
        rain: d["precipitation_probability_max"][i].as_i64().unwrap_or(0),
    })
}

/// Code météo (OMM) → description en malgache.
fn sky_mg(code: i64) -> &'static str {
    match code {
        0 => "mazava tsara ny lanitra",
        1 => "mazava ny andro",
        2 => "misy rahona ny lanitra",
        3 => "rakotra rahona ny lanitra",
        45 | 48 => "misy zavona",
        51..=57 => "misy erika",
        61 | 66 => "misy orana kely",
        63 => "avy ny orana",
        65 | 67 => "avy be ny orana",
        71..=77 | 85 | 86 => "misy lanezy",
        80 | 81 => "misy ranonorana mandalo",
        82 => "misy ranonorana mahery",
        95 => "misy oram-baratra",
        96 | 99 => "misy oram-baratra sy havandra",
        _ => "miovaova ny andro",
    }
}

/// La phrase d'une ville, en français ou en malgache.
pub fn sentence(f: &Forecast, malagasy: bool) -> String {
    let mut p = if malagasy {
        let temp = if f.min == f.max { format!("manodidina ny {} degre ny mari-pana", f.max) } else { format!("eo anelanelan'ny {} sy {} degre ny mari-pana", f.min, f.max) };
        format!("Any {} : {}, {temp}", f.city, sky_mg(f.code))
    } else {
        let hi = degrees(f.max as f64);
        let temp = if f.min == f.max { format!("autour de {hi}") } else { format!("entre {} et {hi}", f.min) };
        format!("À {} : {}, {temp}", f.city, sky(f.code))
    };
    if f.rain >= 20 {
        p.push_str(&if malagasy { format!(", {} isan-jato ny mety hisian'ny orana", f.rain) } else { format!(", risque de pluie {} pour cent", f.rain) });
    }
    p + "."
}

/// Le texte du bulletin.
pub fn bulletin(app: &App, w: &WeatherFeature) -> Result<String> {
    anyhow::ensure!(!w.cities.is_empty(), "ajoutez au moins une ville");
    let tomorrow = w.day == "tomorrow";
    let mg = crate::voices::is_malagasy(&w.voice.voice);
    let mut parts = vec![];
    for c in &w.cities {
        parts.push(sentence(&forecast(c, tomorrow)?, mg));
    }
    // Phrases d'origine jamais modifiées : dites dans la langue de la voix
    let d = WeatherFeature::default();
    let own = |text: &str, default: &str, malagasy: &str| if mg && text == default { malagasy.to_string() } else { text.to_string() };
    let intro = own(&w.intro, &d.intro, "{station}. Ny toetry ny andro, {date}.");
    let outro = own(&w.outro, &d.outro, "Mirary tontolo andro mahafinaritra ho anareo ny {station} !");
    let today = chrono::Local::now().date_naive();
    let date = if tomorrow { today.succ_opt().unwrap_or(today) } else { today };
    let intro = crate::studio::expand_dates(&intro, &w.voice.voice, date);
    let text = format!("{} {} {}", intro, parts.join(" "), outro);
    Ok(crate::studio::expand(app, &text, &w.voice.voice))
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
        let f = Forecast { city: "Toamasina".into(), code: 63, min: 19, max: 26, rain: 60 };
        assert_eq!(sentence(&f, false), "À Toamasina : pluie, entre 19 et 26 degrés, risque de pluie 60 pour cent.");
        assert_eq!(sentence(&f, true), "Any Toamasina : avy ny orana, eo anelanelan'ny 19 sy 26 degre ny mari-pana, 60 isan-jato ny mety hisian'ny orana.");
        assert_eq!(degrees(1.2), "1 degré");
        assert_eq!(degrees(25.6), "26 degrés");
        assert_eq!(urlencode("Fianarantsoa é"), "Fianarantsoa%20%C3%A9");
    }
}
