//! Journal parlé automatique (fonction optionnelle). À chaque heure choisie :
//! l'heure et la date, la météo des villes et les messages d'auditeurs que la
//! radio a acceptés pour le journal, lus par la voix de synthèse.
//!
//! Fabriqué quelques minutes avant l'heure, toujours dans le même fichier (une
//! création du Studio), puis diffusé par une automatisation tenue à jour ici.
//! Si la fabrication échoue, l'ancien fichier est retiré : un journal d'hier ne
//! passe jamais à l'antenne.

use crate::app::App;
use crate::messages::Message;
use crate::models::{Event, EventAction, StartMode, K_CREATIONS, K_EVENTS};
use crate::studio::{Creation, MixOpts};
use anyhow::Result;
use chrono::{Datelike, Local, NaiveDateTime, NaiveTime, Timelike};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// Identifiant de la création et de l'automatisation.
pub const ID: &str = "journal-parle";
/// Mode d'un message accepté pour le journal.
pub const MODE: &str = "journal";
/// Fabriqué tant de minutes avant l'heure.
const LEAD_MIN: i64 = 10;
/// Au-delà, on considère que le journal n'est pas passé.
const AIRED_WITHIN_MIN: i64 = 30;
const KV_DONE: &str = "journal-parle.fait";
const KV_PENDING: &str = "journal-parle.messages";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct BulletinFeature {
    pub enabled: bool,
    /// Heures de diffusion « HH:MM » (aucune : rien n'est diffusé)
    pub times: Vec<String>,
    /// Jours, 0 = lundi (vide = tous)
    pub days: Vec<u8>,
    /// Phrases d'ouverture et de fin (vides = dites dans la langue de la voix)
    pub intro: String,
    pub outro: String,
    /// Texte libre ajouté avant la fin
    pub extra: String,
    /// Météo : les villes sont celles du bulletin météo
    pub weather: bool,
    pub messages: bool,
    pub max_messages: u32,
    pub voice: crate::voice::VoiceOpts,
    pub bed: String,
}

impl Default for BulletinFeature {
    fn default() -> Self {
        Self {
            enabled: false,
            times: vec![],
            days: vec![],
            intro: String::new(),
            outro: String::new(),
            extra: String::new(),
            weather: true,
            messages: true,
            max_messages: 5,
            voice: crate::voice::VoiceOpts { voice: "mgvoca".into(), ..Default::default() },
            bed: "synth:douce".into(),
        }
    }
}

/// Le prochain journal après `now` (dans les 8 jours).
fn next_slot(f: &BulletinFeature, now: NaiveDateTime) -> Option<NaiveDateTime> {
    let times: Vec<NaiveTime> = f.times.iter().filter_map(|t| NaiveTime::parse_from_str(t.trim(), "%H:%M").ok()).collect();
    (0..8)
        .filter_map(|i| now.date().checked_add_days(chrono::Days::new(i)))
        .filter(|d| f.days.is_empty() || f.days.contains(&(d.weekday().num_days_from_monday() as u8)))
        .flat_map(|d| times.iter().map(move |t| d.and_time(*t)))
        .filter(|s| *s > now)
        .min()
}

/// Comment annoncer un message.
fn message_intro(m: &Message, mg: bool) -> String {
    match (m.kind.as_str(), mg) {
        ("Dédicace", true) => format!("Hafatra avy amin'i {}.", m.name),
        ("Dédicace", false) => format!("Dédicace de {}.", m.name),
        ("Communiqué" | "Annonce", true) => "Filazana.".into(),
        ("Avis de décès", true) => "Filazam-pahoriana.".into(),
        ("Objet perdu / trouvé", true) => "Zavatra very na hita.".into(),
        ("Objet perdu / trouvé", false) => "Objets perdus et trouvés.".into(),
        (k, _) => format!("{k}."),
    }
}

/// Le texte complet, avant les variables ({station}, {date}, {heure}…).
fn compose(f: &BulletinFeature, weather: &[String], tomorrow: bool, messages: &[Message], mg: bool) -> String {
    let or = |t: &str, d: &str| if t.trim().is_empty() { d.to_string() } else { t.trim().to_string() };
    let mut out = vec![or(&f.intro, if mg { "{station}. Ny vaovao amin'ny {heure}, {date}." } else { "{station}. Le journal de {heure}, {date}." })];
    if !weather.is_empty() {
        out.push(
            match (mg, tomorrow) {
                (true, false) => "Ny toetry ny andro anio.",
                (true, true) => "Ny toetry ny andro rahampitso.",
                (false, false) => "La météo d'aujourd'hui.",
                (false, true) => "La météo de demain.",
            }
            .into(),
        );
        out.extend(weather.iter().cloned());
    }
    if !messages.is_empty() {
        out.push(if mg { "Ny hafatry ny mpihaino." } else { "Les messages des auditeurs." }.into());
        for m in messages {
            let t = m.text.trim();
            let dot = if t.ends_with(['.', '!', '?', '…']) { "" } else { "." };
            out.push(format!("{} {t}{dot}", message_intro(m, mg)));
        }
    }
    if !f.extra.trim().is_empty() {
        out.push(f.extra.trim().into());
    }
    out.push(or(&f.outro, if mg { "Misaotra anareo nihaino ny {station}." } else { "Merci d'avoir écouté {station}." }));
    out.join("\n")
}

/// Messages acceptés pour le journal et pas encore passés assez de fois, les plus anciens d'abord.
fn messages_for(app: &App, f: &BulletinFeature, slot: NaiveDateTime) -> Vec<Message> {
    if !f.messages || !app.settings().features.messages.enabled {
        return vec![];
    }
    let day = slot.format("%Y-%m-%d").to_string();
    let mut v = crate::messages::list(app, "accepte").unwrap_or_default();
    v.retain(|m| m.mode == MODE && m.wanted <= day);
    v.sort_by_key(|m| m.id);
    v.truncate(f.max_messages.clamp(1, 20) as usize);
    v
}

/// Fabrique le journal d'une heure donnée.
fn generate(app: &App, slot: NaiveDateTime) -> Result<Creation> {
    let f = app.settings().features.bulletin;
    let mg = crate::voices::is_malagasy(&f.voice.voice);
    // Le soir, on annonce le temps du lendemain
    let tomorrow = slot.hour() >= 17;
    let mut weather = vec![];
    if f.weather {
        for c in &app.settings().features.weather.cities {
            match crate::weather::forecast(c, tomorrow) {
                Ok(x) => weather.push(crate::weather::sentence(&x, mg)),
                // Sans Internet : le journal passe quand même, sans la météo
                Err(e) => {
                    app.alert(format!("⚠️ Journal parlé de {} : pas de météo ({e:#})", slot.format("%H:%M")), false);
                    break;
                }
            }
        }
    }
    let msgs = messages_for(app, &f, slot);
    let text = compose(&f, &weather, tomorrow, &msgs, mg);
    // la date et l'heure sont celles du journal, pas celles de la fabrication
    let text = crate::studio::expand_dates(&text, &f.voice.voice, slot.date())
        .replace("{heure}", &crate::voice::heure(&f.voice.voice, slot.hour() as u8, slot.minute() as u8));
    let old: Option<Creation> = app.db.doc_get_typed(K_CREATIONS, ID);
    let c = Creation {
        id: ID.into(),
        name: "Journal parlé".into(),
        color: "#5fb7a5".into(),
        kind: crate::models::ItemKind::Voice,
        file: old.map(|o| o.file).unwrap_or_default(),
        text,
        voice: f.voice.clone(),
        mix: MixOpts { bed: f.bed.clone(), fx_start: "carillon".into(), fx_end: String::new(), pre_s: 1.5, post_s: 2.0, ..Default::default() },
        ..Default::default()
    };
    let c = crate::studio::render(app, &c)?;
    app.db.doc_put_typed(K_CREATIONS, ID, &c, "journal parlé")?;
    // comptés comme lus seulement une fois le journal vraiment passé
    let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
    app.db.kv_set(KV_PENDING, &serde_json::to_string(&(slot, ids))?);
    sync_event(app, &f)?;
    Ok(c)
}

/// Deux fabrications en même temps écriraient le même fichier.
static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// Bouton « Fabriquer maintenant » : le prochain journal prévu (ou celui de tout de suite).
pub fn generate_next(app: &App) -> Result<Creation> {
    let _one = LOCK.lock();
    let now = Local::now().naive_local();
    generate(app, next_slot(&app.settings().features.bulletin, now).unwrap_or(now))
}

/// L'automatisation qui diffuse le journal suit les heures et les jours choisis.
/// Le reste (couleur, habillage, façon de démarrer) se règle librement dans Programmation.
fn sync_event(app: &App, f: &BulletinFeature) -> Result<()> {
    let old: Option<Event> = app.db.doc_get_typed(K_EVENTS, ID);
    let file = app.db.doc_get_typed::<Creation>(K_CREATIONS, ID).map(|c| c.file).unwrap_or_default();
    let on = f.enabled && !f.times.is_empty();
    if file.is_empty() || (old.is_none() && !on) {
        return Ok(());
    }
    let base = old.clone().unwrap_or(Event { id: ID.into(), name: "Journal parlé".into(), color: "#5fb7a5".into(), start: StartMode::Soft, ..Default::default() });
    let new = Event {
        enabled: on,
        times: if on { f.times.clone() } else { base.times.clone() },
        days: f.days.clone(),
        day_times: Default::default(),
        action: EventAction::File { path: file },
        ..base
    };
    if old.map(|o| serde_json::to_value(o).ok()) != Some(serde_json::to_value(&new).ok()) {
        app.db.doc_put_typed(K_EVENTS, ID, &new, "journal parlé")?;
    }
    Ok(())
}

/// Le dernier journal est-il passé ? Alors ses messages ont été lus une fois de plus.
fn settle(app: &App, now: NaiveDateTime) {
    let Some((slot, ids)) = app.db.kv_get(KV_PENDING).and_then(|v| serde_json::from_str::<(NaiveDateTime, Vec<i64>)>(&v).ok()) else { return };
    if now < slot {
        return;
    }
    let file = app.db.doc_get_typed::<Creation>(K_CREATIONS, ID).map(|c| c.file).unwrap_or_default();
    let since = slot.format("%Y-%m-%dT%H:%M:%S").to_string();
    let aired = app.db.with(|c| c.query_row("SELECT COUNT(*) FROM play_log WHERE path=?1 AND started_at>=?2", params![file, since], |r| r.get::<_, i64>(0))).unwrap_or(0) > 0;
    if aired {
        for id in ids {
            if let Err(e) = crate::messages::mark_read(app, id) {
                tracing::warn!("journal parlé : message {id} : {e:#}");
            }
        }
    }
    if aired || now - slot > chrono::Duration::minutes(AIRED_WITHIN_MIN) {
        app.db.kv_set(KV_PENDING, "");
    }
}

/// Retire le fichier du journal : mieux vaut rien qu'un ancien journal.
fn drop_file(app: &App) {
    if let Some(c) = app.db.doc_get_typed::<Creation>(K_CREATIONS, ID).filter(|c| !c.file.is_empty()) {
        let _ = std::fs::remove_file(&c.file);
    }
}

/// Clé d'un journal déjà fabriqué.
fn key_of(slot: NaiveDateTime) -> String {
    slot.format("%Y-%m-%dT%H:%M").to_string()
}

/// Un tour de surveillance.
fn tick(app: &App) {
    let f = app.settings().features.bulletin;
    let now = Local::now().naive_local();
    settle(app, now);
    if let Err(e) = sync_event(app, &f) {
        tracing::warn!("journal parlé : {e:#}");
    }
    if !f.enabled {
        return;
    }
    let Some(slot) = next_slot(&f, now) else { return };
    let key = key_of(slot);
    if slot - now > chrono::Duration::minutes(LEAD_MIN) || app.db.kv_get(KV_DONE).as_deref() == Some(key.as_str()) {
        return;
    }
    let _one = LOCK.lock();
    if slot - now < chrono::Duration::minutes(3) {
        // ordinateur allumé au dernier moment : si la voix n'a pas fini à l'heure
        // dite, il ne faut pas que le journal précédent passe à la place
        drop_file(app);
    }
    match generate(app, slot) {
        Ok(c) => {
            app.db.kv_set(KV_DONE, &key);
            tracing::info!("journal parlé de {} prêt ({:.0} s)", slot.format("%H:%M"), c.duration);
        }
        // il reste du temps : nouvel essai au prochain tour
        Err(e) if slot - Local::now().naive_local() > chrono::Duration::minutes(3) => tracing::warn!("journal parlé : {e:#}, nouvel essai"),
        Err(e) => {
            app.db.kv_set(KV_DONE, &key);
            drop_file(app);
            app.alert(format!("⚠️ Journal parlé de {} impossible ({e:#}) : il ne passera pas cette fois", slot.format("%H:%M")), true);
        }
    }
}

pub fn spawn(app: Arc<App>) {
    // Démarrage juste après l'heure : le programmateur rattrape encore 3 minutes,
    // le journal ne doit alors passer que s'il a bien été fabriqué pour cette heure.
    let f = app.settings().features.bulletin;
    let now = Local::now().naive_local();
    if let Some(slot) = next_slot(&f, now - chrono::Duration::minutes(3)).filter(|s| f.enabled && *s <= now) {
        if app.db.kv_get(KV_DONE).as_deref() != Some(key_of(slot).as_str()) {
            drop_file(&app);
        }
    }
    std::thread::Builder::new()
        .name("ondaria-journal-parle".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(20));
            tick(&app);
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }
    #[test]
    fn prochain_journal() {
        let mut f = BulletinFeature { times: vec!["18:00".into(), "07:00".into(), "faux".into()], ..Default::default() };
        assert_eq!(next_slot(&f, at("2026-12-25 06:50")), Some(at("2026-12-25 07:00")));
        assert_eq!(next_slot(&f, at("2026-12-25 07:00")), Some(at("2026-12-25 18:00")));
        assert_eq!(next_slot(&f, at("2026-12-25 18:01")), Some(at("2026-12-26 07:00")));
        f.days = vec![0]; // lundi seulement ; le 25 décembre 2026 est un vendredi
        assert_eq!(next_slot(&f, at("2026-12-25 18:01")), Some(at("2026-12-28 07:00")));
        f.times.clear();
        assert_eq!(next_slot(&f, at("2026-12-25 18:01")), None);
    }
    #[test]
    fn texte() {
        let f = BulletinFeature::default();
        let m = Message { kind: "Dédicace".into(), name: "Rina".into(), text: "Arahabaina ianareo".into(), ..Default::default() };
        let t = compose(&f, &["Any Toamasina : mazava ny andro.".into()], false, &[m], true);
        assert_eq!(
            t,
            "{station}. Ny vaovao amin'ny {heure}, {date}.\nNy toetry ny andro anio.\nAny Toamasina : mazava ny andro.\nNy hafatry ny mpihaino.\nHafatra avy amin'i Rina. Arahabaina ianareo.\nMisaotra anareo nihaino ny {station}."
        );
        // rien à dire : ni météo ni messages annoncés dans le vide
        assert_eq!(compose(&f, &[], false, &[], false), "{station}. Le journal de {heure}, {date}.\nMerci d'avoir écouté {station}.");
    }
}
