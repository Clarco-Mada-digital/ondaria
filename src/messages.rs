//! Communiqués des auditeurs (fonction optionnelle) : avis, annonces, dédicaces,
//! avis de décès… envoyés depuis un téléphone (lien ou QR code), validés par la
//! radio, puis lus par l'animateur ou par la voix de synthèse.
//!
//! Les messages contiennent des noms et des numéros de téléphone : ils restent
//! dans leur propre table et ne partent jamais dans l'export de configuration.

use crate::app::App;
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct MessagesFeature {
    pub enabled: bool,
    /// Le formulaire public accepte de nouveaux messages
    pub open: bool,
    /// Texte d'accueil du formulaire
    pub welcome: String,
    pub kinds: Vec<String>,
    /// Prix d'un passage (0 = gratuit) et monnaie
    pub price: u32,
    pub currency: String,
    pub max_length: u32,
    /// Paiement mobile (Orange Money, MVola…) proposé quand il y a un tarif ;
    /// aucun par défaut : la radio ajoute les siens.
    pub payments: Vec<PayMethod>,
    /// L'auditeur doit indiquer un paiement pour envoyer (sinon il peut payer à la radio)
    pub pay_required: bool,
}

/// Un moyen de paiement par transfert mobile : l'auditeur envoie le montant au
/// numéro de la radio, puis recopie le code de transaction reçu par SMS. La radio
/// vérifie sur son propre téléphone et marque le message payé.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct PayMethod {
    pub enabled: bool,
    /// « Orange Money », « MVola », « Airtel Money »…
    pub name: String,
    /// Numéro de la radio qui reçoit
    pub number: String,
    /// Nom du titulaire affiché à l'auditeur (pour qu'il vérifie avant d'envoyer)
    pub holder: String,
    /// Code à composer pour ouvrir le menu (ex. #144#), facultatif
    pub ussd: String,
}

impl Default for MessagesFeature {
    fn default() -> Self {
        Self {
            enabled: false,
            open: true,
            welcome: "Envoyez votre communiqué : il sera lu à l'antenne après validation par la radio.".into(),
            kinds: vec!["Communiqué".into(), "Annonce".into(), "Dédicace".into(), "Avis de décès".into(), "Objet perdu / trouvé".into()],
            price: 0,
            currency: "Ar".into(),
            max_length: 1000,
            payments: vec![],
            pay_required: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Message {
    pub id: i64,
    pub at: String,
    pub kind: String,
    pub name: String,
    pub contact: String,
    pub text: String,
    /// Date souhaitée (AAAA-MM-JJ, vide = dès que possible)
    pub wanted: String,
    pub passes: u32,
    /// « nouveau », « accepte », « refuse », « diffuse »
    pub status: String,
    pub price: u32,
    pub paid: bool,
    pub note: String,
    /// Lu en direct par l'animateur (nombre de fois)
    pub read_count: u32,
    /// « animateur », « voix » ou « journal » (lu dans le journal parlé)
    pub mode: String,
    pub creation_id: String,
    pub event_id: String,
    /// Paiement annoncé par l'auditeur (à vérifier par la radio)
    pub pay_method: String,
    pub pay_from: String,
    pub pay_ref: String,
}

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    data TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'nouveau'
);";

fn ensure(app: &App) -> Result<()> {
    app.db.with(|c| c.execute_batch(SCHEMA))?;
    Ok(())
}

pub fn list(app: &App, status: &str) -> Result<Vec<Message>> {
    ensure(app)?;
    app.db.with(|c| {
        let mut st = c.prepare("SELECT id, data FROM messages WHERE (?1 = '' OR status = ?1) ORDER BY id DESC LIMIT 500")?;
        let v = st
            .query_map([status], |r| {
                let id: i64 = r.get(0)?;
                let d: String = r.get(1)?;
                let mut m: Message = serde_json::from_str(&d).unwrap_or_default();
                m.id = id;
                Ok(m)
            })?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    })
}

pub fn get(app: &App, id: i64) -> Option<Message> {
    ensure(app).ok()?;
    app.db
        .with(|c| {
            c.query_row("SELECT data FROM messages WHERE id=?1", [id], |r| r.get::<_, String>(0)).map(|d| {
                let mut m: Message = serde_json::from_str(&d).unwrap_or_default();
                m.id = id;
                m
            })
        })
        .ok()
}

pub fn save(app: &App, m: &Message) -> Result<i64> {
    ensure(app)?;
    let data = serde_json::to_string(m)?;
    app.db.with(|c| {
        if m.id > 0 {
            c.execute("UPDATE messages SET data=?2, status=?3 WHERE id=?1", params![m.id, data, m.status])?;
            Ok(m.id)
        } else {
            c.execute("INSERT INTO messages(at, data, status) VALUES(?1, ?2, ?3)", params![m.at, data, m.status])?;
            Ok(c.last_insert_rowid())
        }
    })
}

/// Lu une fois de plus à l'antenne ; classé « diffuse » au dernier passage demandé.
pub fn mark_read(app: &App, id: i64) -> Result<Message> {
    let mut m = get(app, id).context("message introuvable")?;
    m.read_count += 1;
    if m.read_count >= m.passes.max(1) {
        m.status = "diffuse".into();
    }
    save(app, &m)?;
    Ok(m)
}

pub fn delete(app: &App, id: i64) -> Result<()> {
    ensure(app)?;
    app.db.with(|c| c.execute("DELETE FROM messages WHERE id=?1", [id]))?;
    Ok(())
}

/// Anti-abus du formulaire public : au plus 5 envois par heure et par adresse,
/// et 200 en tout (l'adresse annoncée par un relais peut être inventée).
fn rate_ok(ip: &str) -> bool {
    static SEEN: OnceLock<Mutex<HashMap<String, Vec<std::time::Instant>>>> = OnceLock::new();
    let mut m = SEEN.get_or_init(|| Mutex::new(HashMap::new())).lock();
    let now = std::time::Instant::now();
    m.retain(|_, v| {
        v.retain(|t| now.duration_since(*t).as_secs() < 3600);
        !v.is_empty()
    });
    if m.values().map(|v| v.len()).sum::<usize>() >= 200 {
        return false;
    }
    let v = m.entry(ip.to_string()).or_default();
    if v.len() >= 5 {
        return false;
    }
    v.push(now);
    true
}

#[derive(Deserialize, Debug, Default)]
#[serde(default)]
pub struct Submission {
    pub kind: String,
    pub name: String,
    pub contact: String,
    pub text: String,
    pub wanted: String,
    pub passes: u32,
    /// Piège à robots : un humain ne remplit jamais ce champ caché
    pub site: String,
    pub pay_method: String,
    pub pay_from: String,
    pub pay_ref: String,
}

/// Nouveau message depuis le formulaire public.
pub fn submit(app: &App, s: Submission, ip: &str) -> Result<i64> {
    let f = app.settings().features.messages;
    anyhow::ensure!(f.enabled && f.open, "les communiqués ne sont pas ouverts pour le moment");
    anyhow::ensure!(s.site.is_empty(), "envoi refusé");
    anyhow::ensure!(rate_ok(ip), "trop d'envois : réessayez dans une heure");
    let clean = |t: &str, n: usize| t.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(n).collect::<String>();
    let text = clean(&s.text, f.max_length.clamp(100, 5000) as usize);
    anyhow::ensure!(text.chars().count() >= 5, "le texte est vide");
    let name = clean(&s.name, 80);
    anyhow::ensure!(!name.is_empty(), "indiquez votre nom");
    let kind = if f.kinds.contains(&s.kind) { s.kind } else { f.kinds.first().cloned().unwrap_or_default() };
    let wanted = if chrono::NaiveDate::parse_from_str(s.wanted.trim(), "%Y-%m-%d").is_ok() { s.wanted.trim().to_string() } else { String::new() };
    let passes = s.passes.clamp(1, 30);
    // Paiement mobile annoncé (seulement vers un moyen activé par la radio)
    let methods: Vec<&PayMethod> = f.payments.iter().filter(|p| p.enabled && !p.name.trim().is_empty()).collect();
    let pay_method = if f.price > 0 { methods.iter().find(|p| p.name == s.pay_method).map(|p| p.name.clone()).unwrap_or_default() } else { String::new() };
    let pay_ref: String = if pay_method.is_empty() { String::new() } else { clean(&s.pay_ref, 40).chars().filter(|c| c.is_alphanumeric() || "-_./:".contains(*c)).collect() };
    let pay_from = if pay_method.is_empty() { String::new() } else { clean(&s.pay_from, 30) };
    if !pay_method.is_empty() {
        anyhow::ensure!(pay_ref.len() >= 4, "recopiez le code de la transaction reçu par SMS");
    }
    if f.price > 0 && f.pay_required && !methods.is_empty() {
        anyhow::ensure!(!pay_method.is_empty(), "choisissez un moyen de paiement");
    }
    let m = Message {
        at: crate::db::now_str(),
        kind: kind.clone(),
        name: name.clone(),
        contact: clean(&s.contact, 80),
        text,
        wanted,
        passes,
        status: "nouveau".into(),
        price: f.price * passes,
        pay_method: pay_method.clone(),
        pay_from,
        pay_ref: pay_ref.clone(),
        ..Default::default()
    };
    let id = save(app, &m)?;
    let pay = if pay_method.is_empty() { String::new() } else { format!(" — paiement annoncé : {} {} par {pay_method}, réf. {pay_ref} (à vérifier)", m.price, f.currency) };
    app.alert(format!("📨 Nouveau message d'auditeur à valider : {kind} de {name}{pay}"), false);
    Ok(id)
}

/// Accepté pour la voix de synthèse : création du Studio + automatisation des passages.
pub fn accept_voice(app: &App, id: i64, times: &[String], from: &str, until: &str, voice: crate::voice::VoiceOpts, bed: &str, author: &str) -> Result<Message> {
    let mut m = get(app, id).context("message introuvable")?;
    let intro = match m.kind.as_str() {
        "Avis de décès" => "Avis de décès.".to_string(),
        "Dédicace" => format!("Dédicace de {}.", m.name),
        k => format!("{k}."),
    };
    let cid = format!("communique-{id}");
    let c = crate::studio::Creation {
        id: cid.clone(),
        name: format!("{} · {}", m.kind, m.name),
        text: format!("{intro} {}", m.text),
        voice,
        mix: crate::studio::MixOpts { bed: bed.to_string(), fx_start: if m.kind == "Avis de décès" { String::new() } else { "ding".into() }, pre_s: 1.0, post_s: 1.5, duck_db: -18.0, ..Default::default() },
        kind: crate::models::ItemKind::Voice,
        ..Default::default()
    };
    let c = crate::studio::render(app, &c)?;
    app.db.doc_put_typed(crate::models::K_CREATIONS, &cid, &c, author)?;
    let eid = if m.event_id.is_empty() { crate::db::new_id() } else { m.event_id.clone() };
    let ev = crate::models::Event {
        id: eid.clone(),
        name: format!("Communiqué · {}", m.name),
        enabled: true,
        color: "#5c9ee8".into(),
        times: times.to_vec(),
        from: Some(from.to_string()).filter(|x| !x.is_empty()),
        until: Some(until.to_string()).filter(|x| !x.is_empty()),
        start: crate::models::StartMode::Soft,
        action: crate::models::EventAction::File { path: c.file.clone() },
        ..Default::default()
    };
    app.db.doc_put_typed(crate::models::K_EVENTS, &eid, &ev, author)?;
    m.status = "accepte".into();
    m.mode = "voix".into();
    m.creation_id = cid;
    m.event_id = eid;
    save(app, &m)?;
    Ok(m)
}
