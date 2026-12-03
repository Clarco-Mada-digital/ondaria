//! Pilotage par Telegram (fonction optionnelle) : le bot qui envoie les alertes
//! répond aussi à des commandes. Seules les conversations autorisées sont
//! écoutées (celle des alertes, et celles ajoutées dans les réglages).

use crate::app::App;
use crate::audio::engine::Cmd;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const HELP: &str = "Commandes Ondaria :
/etat — ce qui passe, la suite, les flux
/verifier — ce qui demande votre attention
/suivant — passer au titre suivant
/pause — mettre en pause · /reprise — reprendre
/annonce <texte> — la voix le dit à l'antenne, par-dessus la musique
/heure — annoncer l'heure maintenant
/aide — cette liste";

fn api(token: &str, method: &str, body: Value, timeout: u64) -> anyhow::Result<Value> {
    let url = format!("https://api.telegram.org/bot{token}/{method}");
    let r = ureq::post(&url)
        .timeout(Duration::from_secs(timeout))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())?;
    Ok(serde_json::from_reader(r.into_reader())?)
}

fn send(token: &str, chat: &str, text: &str) {
    let _ = api(token, "sendMessage", json!({ "chat_id": chat, "text": text }), 15);
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-telegram".into())
        .spawn(move || {
            let mut offset: i64 = app.db.kv_get("telegram.offset").and_then(|v| v.parse().ok()).unwrap_or(0);
            loop {
                let s = app.settings();
                let token = s.alerts.telegram_bot_token.trim().to_string();
                if !s.features.telegram.enabled || token.is_empty() {
                    std::thread::sleep(Duration::from_secs(10));
                    continue;
                }
                // Attente longue : Telegram répond dès qu'un message arrive (ou au bout de 30 s)
                let r = api(&token, "getUpdates", json!({ "offset": offset, "timeout": 30, "allowed_updates": ["message"] }), 40);
                let v = match r {
                    Ok(v) => v,
                    Err(e) => {
                        // (l'erreur contient l'adresse, donc le jeton du bot : on le masque)
                        tracing::warn!("Telegram : {}", e.to_string().replace(&token, "•••"));
                        std::thread::sleep(Duration::from_secs(15));
                        continue;
                    }
                };
                for u in v["result"].as_array().cloned().unwrap_or_default() {
                    offset = u["update_id"].as_i64().unwrap_or(offset) + 1;
                    app.db.kv_set("telegram.offset", &offset.to_string());
                    let chat = u["message"]["chat"]["id"].as_i64().map(|c| c.to_string()).unwrap_or_default();
                    let text = u["message"]["text"].as_str().unwrap_or("").trim().to_string();
                    if chat.is_empty() || text.is_empty() {
                        continue;
                    }
                    let s = app.settings();
                    let allowed = s.alerts.telegram_chat_id.trim() == chat || s.features.telegram.chats.iter().any(|c| c.trim() == chat);
                    if !allowed {
                        tracing::warn!("Telegram : commande refusée d'une conversation inconnue ({chat})");
                        send(&token, &chat, &format!("Cette conversation n'est pas autorisée à piloter Ondaria.\nSon numéro : {chat} (à ajouter dans Réglages → Fonctions → Telegram)."));
                        continue;
                    }
                    let reply = handle(&app, &text, s.features.telegram.actions);
                    send(&token, &chat, &reply);
                }
            }
        })
        .ok();
}

pub fn handle(app: &Arc<App>, text: &str, actions: bool) -> String {
    let (cmd, arg) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    let cmd = cmd.trim_start_matches('/').split('@').next().unwrap_or("").to_lowercase();
    let arg = arg.trim();
    let need_actions = matches!(cmd.as_str(), "suivant" | "pause" | "reprise" | "annonce" | "heure");
    if need_actions && !actions {
        return "Les commandes qui agissent sur l'antenne sont désactivées (Réglages → Fonctions → Telegram). /etat et /verifier restent disponibles.".into();
    }
    match cmd.as_str() {
        "start" | "aide" | "help" => HELP.into(),
        "etat" | "état" | "status" => status(app),
        "verifier" | "vérifier" => {
            let list: Vec<_> = crate::server::attention_list(app).into_iter().filter(|a| a["hidden"] != true).collect();
            if list.is_empty() {
                "✓ Rien à signaler : les émissions des prochaines 48 h ont leurs fichiers, les flux sont en ligne.".into()
            } else {
                list.iter()
                    .map(|a| {
                        let lv = match a["level"].as_str() { Some("critical") => "🔴", Some("warn") => "🟠", _ => "ℹ️" };
                        format!("{lv} {}", a["text"].as_str().unwrap_or(""))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            }
        }
        "suivant" => {
            app.engine.send(Cmd::Skip);
            "⏭ Titre suivant.".into()
        }
        "pause" => {
            app.engine.send(Cmd::Pause(true));
            "⏸ Antenne en pause. /reprise pour repartir.".into()
        }
        "reprise" => {
            app.engine.send(Cmd::Pause(false));
            "▶️ Reprise.".into()
        }
        "annonce" => {
            if arg.is_empty() {
                return "Écrivez le texte après la commande : /annonce Bonjour à tous…".into();
            }
            let m = crate::studio::MixOpts { bed: String::new(), fx_start: "ding".into(), fx_end: String::new(), pre_s: 0.5, post_s: 0.8, ..Default::default() };
            match crate::studio::say_on_air(app, arg, &Default::default(), &m, "overlay", -14.0) {
                Ok(_) => format!("🗣 À l'antenne : « {arg} »"),
                Err(e) => format!("⚠️ Annonce impossible : {e:#}"),
            }
        }
        "heure" => {
            use chrono::Timelike;
            let now = chrono::Local::now();
            let s = app.settings();
            let info = crate::voice::resolve_slot(app, &s.time_announce, &s.station_name, now.hour() as u8, (now.minute() / 15 * 15) as u8);
            match info.file.and_then(|f| crate::planner::item_from_path(app, &f, crate::models::ItemKind::Voice, "Annonce de l'heure", &s)) {
                Some(it) => {
                    app.engine.send(Cmd::Overlay { item: it, duck_db: s.time_announce.duck_db.min(0.0) });
                    "🕐 Heure annoncée.".into()
                }
                None => "Aucune annonce de l'heure prête (Programmation → Heure).".into(),
            }
        }
        _ => format!("Commande inconnue.\n\n{HELP}"),
    }
}

fn status(app: &App) -> String {
    let snap = app.engine.snapshot.read().clone();
    let s = app.settings();
    let mut out = vec![format!("📻 {}", s.station_name)];
    if !s.on_air {
        out.push("⏹ Antenne arrêtée".into());
    } else if snap.paused {
        out.push("⏸ En pause".into());
    }
    match &snap.current {
        Some(c) => {
            let left = (c.item.mix_at() - c.pos).max(0.0) as u64;
            out.push(format!("▶️ {} — {} (reste {}:{:02})", c.item.title, c.item.artist, left / 60, left % 60));
        }
        None => out.push("Rien ne joue en ce moment".into()),
    }
    for q in snap.queue.iter().take(3) {
        out.push(format!("  ensuite : {} — {}", q.title, q.artist));
    }
    for st in app.streams.statuses() {
        let l = st.listeners.map(|n| format!(" · {n} auditeur(s)")).unwrap_or_default();
        out.push(format!("📡 {} : {}{l}", st.name, st.state));
    }
    let n = crate::server::attention_list(app).iter().filter(|a| a["level"] != "info" && a["hidden"] != true).count();
    if n > 0 {
        out.push(format!("⚠️ {n} point(s) à vérifier : /verifier"));
    }
    out.join("\n")
}
