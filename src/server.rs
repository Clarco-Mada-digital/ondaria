//! Serveur web : la même interface en local et à distance, protégée par jeton.
//! API REST + WebSocket (état de l'antenne en direct).

use crate::app::{run_scan, App};
use crate::audio::engine::{Cmd, QueueItem};
use crate::auth::{self, Role, TokenInfo};
use crate::db::new_id;
use crate::library::{self, Track};
use crate::models::*;
use crate::planner::{self, item_from_path, item_from_track};
use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Path as AxPath, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use axum::{Extension, Json, Router};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(rust_embed::RustEmbed)]
#[folder = "ui/dist/"]
struct Assets;

type S = State<Arc<App>>;
type Me = Extension<TokenInfo>;

pub struct ApiErr(StatusCode, String);

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl<E: std::fmt::Display> From<E> for ApiErr {
    fn from(e: E) -> Self {
        ApiErr(StatusCode::BAD_REQUEST, e.to_string())
    }
}

type R<T = Json<Value>> = Result<T, ApiErr>;

fn need(me: &TokenInfo, r: Role) -> Result<(), ApiErr> {
    if me.role >= r {
        Ok(())
    } else {
        Err(ApiErr(StatusCode::FORBIDDEN, "droits insuffisants pour cette action".into()))
    }
}

fn ok() -> R {
    Ok(Json(json!({ "ok": true })))
}

fn author(me: &TokenInfo) -> String {
    me.name.clone()
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("tâche de fond")
}

// ------------------------------------------------------------------ Authentification

fn token_from(req: &Request) -> Option<String> {
    if let Some(h) = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(t) = h.strip_prefix("Bearer ") {
            return Some(t.trim().to_string());
        }
    }
    if let Some(h) = req.headers().get("x-ondaria-token").and_then(|v| v.to_str().ok()) {
        return Some(h.trim().to_string());
    }
    req.uri().query().and_then(|q| {
        q.split('&').find_map(|kv| kv.strip_prefix("token=").map(|v| v.to_string()))
    })
}

/// Vrai si la requête vient de cet ordinateur même, sans passer par un
/// tunnel ou un proxy (Cloudflare, Tailscale Serve, nginx… ajoutent ces en-têtes).
fn is_local(addr: &SocketAddr, h: &HeaderMap) -> bool {
    addr.ip().is_loopback()
        && !["x-forwarded-for", "forwarded", "cf-connecting-ip", "x-real-ip", "tailscale-user-login"]
            .iter()
            .any(|k| h.contains_key(*k))
        && local_names(h)
}

/// Protection contre le « DNS rebinding » : une page web piégée (evil.com qui
/// pointe vers 127.0.0.1) ne doit pas profiter de l'accès sans jeton. On exige
/// que le navigateur parle bien à « localhost » / « 127.0.0.1 », et qu'une
/// éventuelle origine soit elle aussi locale.
fn local_names(h: &HeaderMap) -> bool {
    fn local_host(v: &str) -> bool {
        let v = v.trim().trim_start_matches("http://").trim_start_matches("https://");
        let host = if v.starts_with('[') { v.split(']').next().map(|x| format!("{x}]")).unwrap_or_default() } else { v.split(':').next().unwrap_or("").to_string() };
        matches!(host.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost")
    }
    let host_ok = h.get(header::HOST).and_then(|v| v.to_str().ok()).map(local_host).unwrap_or(true);
    let origin_ok = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()).map(|o| o == "null" || local_host(o)).unwrap_or(true);
    // Une page d'un autre site (même dans un cadre isolé, dont l'origine est
    // « null ») est signalée comme telle par le navigateur.
    let other_site = h.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v == "cross-site");
    host_ok && origin_ok && !other_site
}

pub fn local_identity() -> TokenInfo {
    TokenInfo {
        id: "local".into(),
        name: "Cet ordinateur".into(),
        role: Role::Admin,
        created_at: String::new(),
        last_used: None,
    }
}

async fn auth_mw(State(app): S, ConnectInfo(addr): ConnectInfo<SocketAddr>, mut req: Request, next: Next) -> Response {
    let Some(tok) = token_from(&req).filter(|t| !t.is_empty()) else {
        // Sur l'ordinateur de la radio, pas besoin de jeton
        if app.settings().server.trust_local && is_local(&addr, req.headers()) {
            req.extensions_mut().insert(local_identity());
            return next.run(req).await;
        }
        return ApiErr(StatusCode::UNAUTHORIZED, "jeton d'accès requis".into()).into_response();
    };
    let db = app.db.clone();
    let info = blocking(move || auth::check(&db, &tok)).await;
    match info {
        Some(i) => {
            req.extensions_mut().insert(i);
            next.run(req).await
        }
        None if app.settings().server.trust_local && is_local(&addr, req.headers()) => {
            req.extensions_mut().insert(local_identity());
            next.run(req).await
        }
        None => ApiErr(StatusCode::UNAUTHORIZED, "jeton invalide ou révoqué".into()).into_response(),
    }
}

// ------------------------------------------------------------------ Routeur

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/me", get(me))
        .route("/status", get(status))
        .route("/ws", get(ws))
        .route("/meta", get(meta))
        // antenne
        .route("/player/skip", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::Skip); ok() }))
        .route("/player/stop", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::Stop); ok() }))
        .route("/player/pause", post(pause))
        .route("/antenna", post(antenna))
        .route("/power/cancel", post(power_cancel))
        .route("/mic", post(mic))
        .route("/monitor", post(monitor_set))
        .route("/devices/inputs", get(|| async { Json(json!(crate::audio::mic::list_inputs())) }))
        .route("/player/play", post(play))
        .route("/player/overlay", post(overlay))
        .route("/player/bed", post(bed_start))
        .route("/player/bed/stop", post(bed_stop))
        .route("/player/stop_overlays", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::StopOverlays); ok() }))
        .route("/queue/clear", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::Clear); ok() }))
        .route("/queue/remove", post(queue_remove))
        .route("/queue/move", post(queue_move))
        .route("/queue/fill", post(queue_fill))
        // bibliothèque
        .route("/tracks", get(tracks))
        .route("/tracks/{id}", patch(track_patch))
        .route("/tracks/bulk", post(tracks_bulk))
        .route("/tracks/remove", post(tracks_remove))
        .route("/tracks/restore", post(tracks_restore))
        .route("/tracks/{id}/peaks", get(track_peaks))
        .route("/tracks/{id}/reanalyze", post(track_reanalyze))
        .route("/library/stats", get(lib_stats))
        .route("/library/scan", post(lib_scan))
        .route("/fs", get(fs_browse))
        .route("/upload", post(upload).layer(DefaultBodyLimit::max(4 * 1024 * 1024 * 1024)))
        // documents versionnés
        .route("/c/{kind}", get(doc_list).post(doc_create))
        .route("/c/{kind}/{id}", put(doc_put).delete(doc_delete))
        .route("/history", get(history))
        .route("/history/restore", post(history_restore))
        .route("/settings", get(settings_get).put(settings_put))
        // programmation
        .route("/sources/{id}/preview", get(source_preview))
        .route("/sources/{id}/refresh", post(source_refresh))
        .route("/cache/save", post(cache_save))
        .route("/live", get(|| async { Json(json!(crate::live::status())) }).post(live_start))
        .route("/live/{id}", delete(live_cancel))
        .route("/live/test", post(live_test))
        .route("/online/search", get(online_search))
        .route("/online/fetch", post(online_fetch))
        .route("/online/jobs", get(|| async { Json(json!(crate::online::jobs())) }))
        .route("/online/files", get(online_files))
        .route("/online/delete", post(online_delete))
        .route("/sources/date-test", get(date_test))
        .route("/sources/test-links", post(test_links))
        .route("/forecast", get(forecast))
        .route("/log", get(play_log))
        .route("/report/campaign/{id}", get(campaign_report))
        // diffusion
        .route("/streams/test", post(stream_test))
        .route("/devices", get(|| async { Json(json!(crate::audio::output::list_devices())) }))
        .route("/sorties", get(|| async { Json(json!(blocking(crate::audio::cue::devices).await)) }))
        .route("/telegram/essai", post(telegram_try))
        .route("/retranscrire", post(transcribe_add))
        .route("/retranscrire/etat", get(|| async { Json(json!(crate::transcribe::state())) }))
        .route("/retranscriptions", get(transcripts_search))
        .route("/retranscription", get(transcript_get))
        .route("/rds/essai", post(rds_try))
        .route("/interventions", get(vt_list))
        .route("/interventions/enregistrer", post(vt_start))
        .route("/interventions/stop", post(vt_stop))
        .route("/interventions/etat", get(vt_state))
        .route("/interventions/source", post(vt_source))
        .route("/interventions/supprimer", post(vt_delete))
        .route("/tableau-de-bord", get(dashboard_summary))
        .route("/facture/{id}", get(invoice))
        .route("/alimentation", get(|| async { Json(json!(blocking(crate::safety::power_now).await)) }))
        .route("/sauvegarde-externe", post(external_backup))
        .route("/communiques", get(messages_list))
        .route("/communiques/lien", get(messages_link))
        .route("/communiques/{id}", put(messages_update).delete(messages_delete))
        .route("/communiques/{id}/voix", post(messages_voice))
        .route("/communiques/{id}/lu", post(messages_read))
        .route("/journal-parle/generer", post(bulletin_generate))
        .route("/rapport-annonceur", get(advertiser_report))
        .route("/meteo/villes", get(weather_cities))
        .route("/meteo/generer", post(weather_generate))
        .route("/enregistrements", get(recordings))
        .route("/enregistrements/fichier", get(recording_file))
        .route("/rediffusion/source", post(replay_source))
        .route("/notifications", get(notices_list))
        .route("/notifications/lu", post(notices_read))
        .route("/attention", get(attention))
        .route("/attention/masquer", post(attention_hide))
        .route("/notifications/effacer", post(notices_delete))
        .route("/preecoute", get(cue_status))
        .route("/preecoute/jouer", post(cue_play))
        .route("/preecoute/bip", post(cue_beep))
        .route("/preecoute/stop", post(cue_stop))
        // accès
        .route("/tokens", get(tokens_list).post(tokens_create))
        .route("/tokens/{id}", delete(tokens_delete))
        .route("/tokens/{id}/renew", post(tokens_renew))
        .route("/access", get(access))
        .route("/tunnel", get(tunnel_get))
        .route("/tunnel/start", post(tunnel_start))
        .route("/tunnel/stop", post(tunnel_stop))
        .route("/backup", get(backup))
        .route("/mises-a-jour", get(updates_state))
        .route("/mises-a-jour/verifier", post(updates_check))
        .route("/mises-a-jour/installer", post(updates_install))
        .route("/mises-a-jour/ouvrir", post(updates_open))
        .route("/config/export", get(config_export))
        .route("/config/import", post(config_import).layer(DefaultBodyLimit::max(64 * 1024 * 1024)))
        .route("/desktop/show", post(desktop_show))
        .route("/desktop/enregistrer", post(desktop_save).layer(DefaultBodyLimit::max(4 * 1024 * 1024 * 1024)))
        .route("/desktop/montrer", post(desktop_reveal))
        .route("/outils", get(tools_status))
        .route("/outils/{id}", post(tools_install).delete(tools_remove))
        .route("/voix-dossier", get(voices_dir_get).post(voices_dir_set))
        .route("/voix-dossier/ouvrir", post(voices_dir_open))
        .route("/voix", get(voices_list))
        .route("/voix/{key}", post(voice_install).delete(voice_remove))
        .route("/studio/meta", get(studio_meta))
        .route("/studio/apercu", post(studio_preview))
        .route("/studio/fichier", get(studio_file))
        .route("/studio/rendre/{id}", post(studio_render))
        .route("/studio/express", post(studio_express))
        .route("/studio/espace", get(studio_usage))
        .route("/studio/menage/{what}", post(studio_clean))
        .route("/studio/creation/{id}/references", get(studio_refs))
        .route("/studio/creation/{id}/supprimer", post(studio_delete))
        .route("/annonces", get(annonces))
        .route("/annonces/generer", post(annonces_generer))
        .route("/annonces/test", post(annonces_test))
        .route("/annonces/maintenant", post(annonces_now))
        .fallback(|| async { ApiErr(StatusCode::NOT_FOUND, "adresse d'API inconnue".into()) })
        .layer(middleware::from_fn_with_state(app.clone(), auth_mw));

    Router::new()
        .nest("/api", api)
        .route("/public/nowplaying.json", get(public_nowplaying))
        .route("/communiquer", get(messages_form))
        .route("/radio", get(public_page))
        .route("/podcast.xml", get(podcast_rss))
        .route("/podcast/{id}", get(podcast_file))
        .route("/public/communique", post(messages_submit))
        .route("/ecoute.mp3", get(listen_stream))
        .fallback(static_file)
        .with_state(app)
}

async fn static_file(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let (file, name) = match Assets::get(path) {
        Some(f) => (f, path.to_string()),
        None => match Assets::get("index.html") {
            Some(f) => (f, "index.html".to_string()),
            None => return (StatusCode::NOT_FOUND, "interface absente").into_response(),
        },
    };
    let mime = mime_guess::from_path(&name).first_or_octet_stream();
    let cache = if name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, cache)
        // l'interface ne s'affiche pas dans la page d'un autre site (clics piégés)
        .header(header::X_FRAME_OPTIONS, "SAMEORIGIN")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(file.data.into_owned()))
        .unwrap()
}

// ------------------------------------------------------------------ État

async fn me(me: Me) -> R {
    Ok(Json(json!(me.0)))
}

fn status_value(app: &App) -> Value {
    let snap = app.engine.snapshot.read().clone();
    let s = app.settings();
    json!({
        "snapshot": snap,
        "streams": app.streams.statuses(),
        "station": { "name": s.station_name, "slogan": s.station_slogan },
        "automation": s.automation,
        "on_air": s.on_air,
        // Extinction programmée (ms) : l'interface affiche le compte à rebours.
        "shutdown_at": app.shutdown_at.load(std::sync::atomic::Ordering::Relaxed),
        "listeners": app.listen.listeners(),
        "monitor": { "volume": app.monitor.volume(), "muted": app.monitor.muted(), "enabled": s.local_output },
        "scanning": app.scanning.load(std::sync::atomic::Ordering::Relaxed),
        "started_at": app.started_at,
        "version": env!("CARGO_PKG_VERSION"),
    })
}

async fn status(State(app): S) -> R {
    Ok(Json(status_value(&app)))
}

async fn ws(State(app): S, up: WebSocketUpgrade) -> Response {
    up.on_upgrade(move |sock| ws_loop(app, sock))
}

async fn ws_loop(app: Arc<App>, mut sock: WebSocket) {
    let mut notices = app.notices.subscribe();
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(250));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let v = json!({ "type": "status", "data": status_value(&app) });
                if sock.send(Message::Text(v.to_string().into())).await.is_err() { break; }
            }
            n = notices.recv() => {
                if let Ok(n) = n {
                    let v = json!({ "type": "notice", "data": n });
                    if sock.send(Message::Text(v.to_string().into())).await.is_err() { break; }
                }
            }
            m = sock.recv() => {
                match m { Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break, _ => {} }
            }
        }
    }
}

async fn meta() -> R {
    Ok(Json(json!({
        "protocols": [
            {"id":"icecast2","label":"Icecast 2.4+","port":8000},
            {"id":"icecast_legacy","label":"Icecast 2.0–2.3 (SOURCE)","port":8000},
            {"id":"icecast1","label":"Icecast 1 / x-audiocast","port":8000},
            {"id":"shoutcast1","label":"Shoutcast v1","port":8000},
            {"id":"shoutcast2","label":"Shoutcast v2 (DNAS 2)","port":8000}
        ],
        "codecs": [ {"id":"mp3","label":"MP3"}, {"id":"vorbis","label":"Ogg Vorbis"} ],
        "bitrates": crate::stream::encoder::MP3_BITRATES,
        "sample_rates": crate::stream::encoder::SAMPLE_RATES,
        "date_patterns": crate::rules::AUTO_PATTERNS,
        "kinds": ["music","jingle","spot","show","voice","other"],
    })))
}

async fn public_nowplaying(State(app): S) -> Response {
    let snap = app.engine.snapshot.read().clone();
    let s = app.settings();
    let cur = snap.current.as_ref().map(|c| json!({ "title": c.item.title, "artist": c.item.artist, "kind": c.item.kind, "duration": c.item.length(), "position": c.pos - c.item.cue_in }));
    let next: Vec<Value> = snap.queue.iter().filter(|q| q.kind == ItemKind::Music || q.kind == ItemKind::Show).take(3)
        .map(|q| json!({ "title": q.title, "artist": q.artist, "eta": q.eta })).collect();
    let mut r = Json(json!({ "station": s.station_name, "slogan": s.station_slogan, "now": cur, "next": next })).into_response();
    r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().unwrap());
    r
}

// ------------------------------------------------------------------ Antenne

#[derive(Deserialize)]
struct PauseReq {
    paused: bool,
}

async fn pause(State(app): S, me: Me, Json(r): Json<PauseReq>) -> R {
    need(&me, Role::Host)?;
    app.engine.send(Cmd::Pause(r.paused));
    ok()
}

#[derive(Deserialize)]
struct AntennaReq {
    on: bool,
}

/// Interrupteur général de l'antenne.
async fn antenna(State(app): S, me: Me, Json(r): Json<AntennaReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let name = me.name.clone();
    // Rallumer l'antenne annule une extinction programmée.
    if r.on && crate::power::cancel_shutdown(&app) {
        app.alert("🌙 Extinction annulée : l'antenne repart".into(), false);
    }
    blocking(move || a.set_on_air(r.on, &name)).await;
    ok()
}

/// Annule l'extinction de l'ordinateur programmée par une automatisation.
async fn power_cancel(State(app): S, me: Me) -> R {
    need(&me, Role::Host)?;
    if crate::power::cancel_shutdown(&app) {
        app.alert("🌙 Extinction de l'ordinateur annulée".into(), false);
    }
    ok()
}

#[derive(Deserialize)]
struct MicReq {
    open: bool,
}

/// Ouvre / ferme le micro de l'animateur.
async fn mic(State(app): S, me: Me, Json(r): Json<MicReq>) -> R {
    need(&me, Role::Host)?;
    if r.open {
        *app.engine.mic.error.write() = String::new();
    }
    app.engine.mic.open.store(r.open, std::sync::atomic::Ordering::Relaxed);
    ok()
}

#[derive(Deserialize)]
struct PlayReq {
    track_id: Option<i64>,
    path: Option<String>,
    #[serde(default)]
    mode: String,
    #[serde(default = "two")]
    fade: f32,
    /// Déposé dans la file : juste avant ce titre
    #[serde(default)]
    before: Option<u64>,
}
fn two() -> f32 {
    2.0
}

fn build_item(app: &App, track_id: Option<i64>, path: Option<String>) -> Result<QueueItem, ApiErr> {
    let s = app.settings();
    let mut it = if let Some(id) = track_id {
        let t = library::get_track(&app.db, id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "titre introuvable".into()))?;
        let kind = planner::kind_of_category(app, &t.category);
        let mut it = item_from_track(&t, kind, "Manuel", &s);
        it.color = planner::color_of_category(app, &t.category);
        it
    } else if let Some(p) = path {
        item_from_path(app, &p, ItemKind::Other, "Manuel", &s)
            .ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "fichier introuvable".into()))?
    } else {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "titre ou chemin requis".into()));
    };
    it.origin = "Manuel".into();
    Ok(it)
}

async fn play(State(app): S, me: Me, Json(r): Json<PlayReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let it = blocking(move || build_item(&a, r.track_id, r.path)).await?;
    match r.mode.as_str() {
        "now" => app.engine.send(Cmd::PlayNow { items: vec![it], fade: r.fade }),
        "next" => app.engine.send(Cmd::InsertNext(vec![it])),
        _ => {
            let at = r.before.and_then(|b| app.engine.snapshot.read().queue.iter().position(|q| q.uid == b));
            let uid = it.uid;
            app.engine.send(Cmd::Enqueue(vec![it]));
            if let Some(to) = at {
                app.engine.send(Cmd::Move { uid, to });
            }
        }
    }
    ok()
}

#[derive(Deserialize)]
struct OverlayReq {
    path: String,
    #[serde(default)]
    duck_db: f32,
}

async fn overlay(State(app): S, me: Me, Json(r): Json<OverlayReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let mut it = blocking(move || build_item(&a, None, Some(r.path))).await?;
    it.kind = ItemKind::Jingle;
    it.origin = "Cartwall".into();
    app.engine.send(Cmd::Overlay { item: it, duck_db: r.duck_db });
    ok()
}

#[derive(Deserialize)]
struct BedReq {
    path: String,
    #[serde(default = "default_fade")]
    fade_in: f32,
    #[serde(default = "yes")]
    pause_program: bool,
    #[serde(default)]
    duck_db: f32,
    /// Ouvrir le micro en même temps
    #[serde(default)]
    mic: bool,
    #[serde(default)]
    label: String,
}
fn default_fade() -> f32 {
    0.8
}
fn yes() -> bool {
    true
}

/// Fond d'antenne : le programme se met en pause (en fondu), un son tourne en
/// boucle pendant que l'animateur parle.
async fn bed_start(State(app): S, me: Me, Json(r): Json<BedReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let path = r.path.clone();
    let mut it = blocking(move || build_item(&a, None, Some(path))).await?;
    it.kind = ItemKind::Jingle;
    it.origin = "Fond d'antenne".into();
    if !r.label.is_empty() {
        it.title = r.label.clone();
    }
    app.engine.send(Cmd::Bed { item: it, fade_in: r.fade_in, pause_program: r.pause_program, duck_db: r.duck_db });
    if r.mic {
        app.engine.mic.open.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    ok()
}

#[derive(Deserialize)]
struct BedStopReq {
    #[serde(default = "default_fade")]
    fade_out: f32,
    #[serde(default = "yes")]
    resume: bool,
    #[serde(default)]
    close_mic: bool,
}

async fn bed_stop(State(app): S, me: Me, Json(r): Json<BedStopReq>) -> R {
    need(&me, Role::Host)?;
    app.engine.send(Cmd::StopBed { fade_out: r.fade_out, resume: r.resume });
    if r.close_mic {
        app.engine.mic.open.store(false, std::sync::atomic::Ordering::Relaxed);
    }
    ok()
}

#[derive(Deserialize)]
struct UidReq {
    uid: u64,
    #[serde(default)]
    to: usize,
}

async fn queue_remove(State(app): S, me: Me, Json(r): Json<UidReq>) -> R {
    need(&me, Role::Host)?;
    app.engine.send(Cmd::Remove(r.uid));
    ok()
}

async fn queue_move(State(app): S, me: Me, Json(r): Json<UidReq>) -> R {
    need(&me, Role::Host)?;
    app.engine.send(Cmd::Move { uid: r.uid, to: r.to });
    ok()
}

#[derive(Deserialize)]
struct MonitorReq {
    volume: Option<f32>,
    muted: Option<bool>,
}

/// Volume des haut-parleurs de l'ordinateur de la radio (la diffusion n'est pas touchée).
async fn monitor_set(State(app): S, me: Me, Json(r): Json<MonitorReq>) -> R {
    need(&me, Role::Host)?;
    if let Some(v) = r.volume.filter(|v| v.is_finite()) {
        app.monitor.set_volume(v);
        app.db.kv_set("monitor:volume", &format!("{:.3}", app.monitor.volume()));
    }
    if let Some(m) = r.muted {
        app.monitor.set_muted(m);
        app.db.kv_set("monitor:muted", if m { "1" } else { "0" });
    }
    Ok(Json(json!({ "volume": app.monitor.volume(), "muted": app.monitor.muted() })))
}

#[derive(Deserialize)]
struct FillReq {
    category: String,
    #[serde(default = "one")]
    count: u32,
}
fn one() -> u32 {
    1
}

async fn queue_fill(State(app): S, me: Me, Json(r): Json<FillReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let items = blocking(move || {
        let p = planner::Planner::new(a.clone());
        let s = a.settings();
        let mut v: Vec<QueueItem> = vec![];
        for _ in 0..r.count.min(50) {
            if let Some(it) = p.pick_category_ex(&r.category, &s, "Manuel", &v) {
                v.push(it);
            }
        }
        v
    })
    .await;
    let n = items.len();
    app.engine.send(Cmd::Enqueue(items));
    Ok(Json(json!({ "added": n })))
}

// ------------------------------------------------------------------ Bibliothèque

#[derive(Deserialize)]
struct TrackQuery {
    q: Option<String>,
    category: Option<String>,
    folder: Option<String>,
    #[serde(default)]
    missing: bool,
    /// « missing », « disabled », « pending » (pas encore analysé), « never » (jamais diffusé)
    #[serde(default)]
    status: String,
    limit: Option<i64>,
    offset: Option<i64>,
    sort: Option<String>,
}

async fn tracks(State(app): S, Query(q): Query<TrackQuery>) -> R {
    let db = app.db.clone();
    let (items, total) = blocking(move || {
        let like = format!("%{}%", q.q.clone().unwrap_or_default().to_lowercase());
        let cat = q.category.clone().unwrap_or_default();
        let folder = q.folder.clone().unwrap_or_default();
        let order = match q.sort.as_deref() {
            Some("artist") => "lower(artist), lower(title)",
            Some("recent") => "added_at DESC",
            Some("played") => "COALESCE(last_played,'') DESC",
            Some("duration") => "duration DESC",
            _ => "lower(title)",
        };
        let status = match (q.missing, q.status.as_str()) {
            (_, "removed") => " AND removed=1",
            (true, _) | (_, "missing") => " AND removed=0 AND missing=1",
            (_, "disabled") => " AND removed=0 AND enabled=0",
            (_, "pending") => " AND removed=0 AND analyzed=0 AND missing=0",
            (_, "never") => " AND removed=0 AND play_count=0 AND missing=0",
            (_, "active") => " AND removed=0 AND enabled=1 AND missing=0",
            _ => " AND removed=0",
        };
        let wh = format!(
            "WHERE (lower(title) LIKE ?1 OR lower(artist) LIKE ?1 OR lower(album) LIKE ?1 OR lower(path) LIKE ?1)
                  AND (?2='' OR category=?2) AND (?3='' OR folder_id=?3) AND (?4=0 OR 1=1){status}"
        );
        db.with(|c| {
            let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM tracks {wh}"), params![like, cat, folder, q.missing as i64], |r| r.get(0))?;
            let mut st = c.prepare(&format!("SELECT {} FROM tracks {wh} ORDER BY {order} LIMIT ?5 OFFSET ?6", library::TRACK_COLS))?;
            let v: Vec<Track> = st
                .query_map(params![like, cat, folder, q.missing as i64, q.limit.unwrap_or(100).min(1000), q.offset.unwrap_or(0)], library::row_track)?
                .filter_map(|x| x.ok())
                .collect();
            Ok((v, total))
        })
    })
    .await?;
    Ok(Json(json!({ "items": items, "total": total })))
}

#[derive(Deserialize)]
struct BulkReq {
    ids: Vec<i64>,
    category: Option<String>,
    enabled: Option<bool>,
}

/// Modification de plusieurs titres d'un coup (catégorie, exclusion de la rotation).
async fn tracks_bulk(State(app): S, me: Me, Json(r): Json<BulkReq>) -> R {
    need(&me, Role::Programmer)?;
    let db = app.db.clone();
    let n = blocking(move || {
        db.with(|c| {
            let tx = c.unchecked_transaction()?;
            for id in &r.ids {
                if let Some(cat) = &r.category {
                    tx.execute("UPDATE tracks SET category=?2 WHERE id=?1", params![id, cat])?;
                }
                if let Some(e) = r.enabled {
                    tx.execute("UPDATE tracks SET enabled=?2 WHERE id=?1", params![id, e as i64])?;
                }
            }
            tx.commit()?;
            Ok(r.ids.len())
        })
    })
    .await?;
    Ok(Json(json!({ "updated": n })))
}

#[derive(Deserialize)]
struct IdsReq {
    ids: Vec<i64>,
}

/// Supprimer de la bibliothèque (voir `library::remove_tracks`).
async fn tracks_remove(State(app): S, me: Me, Json(r): Json<IdsReq>) -> R {
    need(&me, Role::Programmer)?;
    let (db, dir) = (app.db.clone(), app.data_dir.clone());
    let rep = blocking(move || library::remove_tracks(&db, &dir, &r.ids)).await?;
    Ok(Json(json!(rep)))
}

async fn tracks_restore(State(app): S, me: Me, Json(r): Json<IdsReq>) -> R {
    need(&me, Role::Programmer)?;
    let db = app.db.clone();
    let n = blocking(move || library::restore_tracks(&db, &r.ids)).await?;
    Ok(Json(json!({ "restored": n })))
}

async fn track_patch(State(app): S, me: Me, AxPath(id): AxPath<i64>, Json(v): Json<Value>) -> R {
    need(&me, Role::Programmer)?;
    let db = app.db.clone();
    blocking(move || -> anyhow::Result<()> {
        let fields_txt = ["title", "artist", "album", "genre", "category"];
        let fields_num = ["cue_in", "cue_out", "mix_point"];
        for f in fields_txt {
            if let Some(x) = v.get(f).and_then(|x| x.as_str()) {
                db.with(|c| c.execute(&format!("UPDATE tracks SET {f}=?2 WHERE id=?1"), params![id, x]))?;
            }
        }
        for f in fields_num {
            if let Some(x) = v.get(f).and_then(|x| x.as_f64()) {
                db.with(|c| c.execute(&format!("UPDATE tracks SET {f}=?2 WHERE id=?1"), params![id, x]))?;
            }
        }
        if let Some(x) = v.get("enabled").and_then(|x| x.as_bool()) {
            db.with(|c| c.execute("UPDATE tracks SET enabled=?2 WHERE id=?1", params![id, x as i64]))?;
        }
        Ok(())
    })
    .await?;
    Ok(Json(json!(library::get_track(&app.db, id))))
}

async fn track_peaks(State(app): S, AxPath(id): AxPath<i64>) -> R {
    let db = app.db.clone();
    let p = blocking(move || library::peaks(&db, id)).await;
    Ok(Json(json!(p)))
}

async fn track_reanalyze(State(app): S, me: Me, AxPath(id): AxPath<i64>) -> R {
    need(&me, Role::Programmer)?;
    app.db.with(|c| c.execute("UPDATE tracks SET analyzed=0 WHERE id=?1", [id]))?;
    app.wake_analyzer();
    ok()
}

async fn lib_stats(State(app): S) -> R {
    let db = app.db.clone();
    let v = blocking(move || {
        db.with(|c| {
            let (total, analyzed, missing, dur): (i64, i64, i64, f64) = c.query_row(
                "SELECT COUNT(*), SUM(analyzed>0), SUM(missing), COALESCE(SUM(duration),0) FROM tracks WHERE removed=0",
                [],
                |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get::<_, Option<i64>>(2)?.unwrap_or(0), r.get(3)?)),
            )?;
            let mut st = c.prepare("SELECT category, COUNT(*) FROM tracks WHERE missing=0 AND removed=0 GROUP BY category ORDER BY 2 DESC")?;
            let cats: Vec<Value> = st
                .query_map([], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)? })))?
                .filter_map(|x| x.ok())
                .collect();
            let mut st = c.prepare("SELECT COALESCE(folder_id,''), COUNT(*), SUM(missing) FROM tracks WHERE removed=0 GROUP BY folder_id")?;
            let folders: Vec<Value> = st
                .query_map([], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)?, "missing": r.get::<_, Option<i64>>(2)?.unwrap_or(0) })))?
                .filter_map(|x| x.ok())
                .collect();
            let disabled: i64 = c.query_row("SELECT COUNT(*) FROM tracks WHERE enabled=0 AND removed=0", [], |r| r.get(0))?;
            let removed: i64 = c.query_row("SELECT COUNT(*) FROM tracks WHERE removed=1", [], |r| r.get(0))?;
            Ok(json!({ "total": total, "analyzed": analyzed, "missing": missing, "disabled": disabled, "removed": removed, "duration": dur, "categories": cats, "folders": folders }))
        })
    })
    .await?;
    Ok(Json(v))
}

async fn lib_scan(State(app): S, me: Me) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let rep = blocking(move || run_scan(&a)).await;
    Ok(Json(json!(rep)))
}

#[derive(Deserialize)]
struct FsQuery {
    path: Option<String>,
}

/// Explorateur de dossiers (pour choisir un dossier même à distance).
async fn fs_browse(me: Me, Query(q): Query<FsQuery>) -> R {
    need(&me, Role::Programmer)?;
    let v = blocking(move || {
        let path = q.path.filter(|p| !p.is_empty());
        let Some(p) = path else {
            let mut roots: Vec<Value> = vec![];
            if let Some(h) = dirs::home_dir() {
                roots.push(json!({ "name": "Dossier personnel", "path": h }));
            }
            if let Some(m) = dirs::audio_dir() {
                roots.push(json!({ "name": "Musique", "path": m }));
            }
            #[cfg(windows)]
            for l in b'C'..=b'Z' {
                let d = format!("{}:\\", l as char);
                if Path::new(&d).exists() {
                    roots.push(json!({ "name": d, "path": d }));
                }
            }
            #[cfg(not(windows))]
            {
                roots.push(json!({ "name": "/", "path": "/" }));
                for m in ["/media", "/mnt", "/Volumes"] {
                    if Path::new(m).is_dir() {
                        roots.push(json!({ "name": m, "path": m }));
                    }
                }
            }
            return json!({ "path": "", "parent": null, "dirs": roots, "files": [] });
        };
        let pb = PathBuf::from(&p);
        let mut dirs_v = vec![];
        let mut files = vec![];
        if let Ok(rd) = std::fs::read_dir(&pb) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with('.') {
                    continue;
                }
                let ep = e.path();
                if ep.is_dir() {
                    dirs_v.push(json!({ "name": n, "path": ep }));
                } else if crate::audio::decoder::is_audio_file(&ep) {
                    files.push(json!({ "name": n, "path": ep }));
                }
            }
        }
        dirs_v.sort_by_key(|d| d["name"].as_str().unwrap_or("").to_lowercase());
        files.sort_by_key(|d| d["name"].as_str().unwrap_or("").to_lowercase());
        json!({ "path": pb, "parent": pb.parent(), "dirs": dirs_v, "files": files })
    })
    .await;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct UploadQuery {
    /// « folder:<id> » ou « source:<id> »
    target: String,
}

/// Envoi de fichiers à distance (ex. l'émission de demain depuis le téléphone).
/// Seuls les dossiers déclarés dans Ondaria sont acceptés comme destination.
async fn upload(State(app): S, me: Me, Query(q): Query<UploadQuery>, mut mp: Multipart) -> R {
    need(&me, Role::Programmer)?;
    let mut src_cat: Option<String> = None;
    let (dir, folder): (PathBuf, Option<Folder>) = if let Some(id) = q.target.strip_prefix("folder:") {
        let f: Folder = app.db.doc_get_typed(K_FOLDERS, id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "dossier inconnu".into()))?;
        (PathBuf::from(&f.path), Some(f))
    } else if let Some(id) = q.target.strip_prefix("source:") {
        let s: Source = app.db.doc_get_typed(K_SOURCES, id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "source inconnue".into()))?;
        src_cat = Some(library::category_for(&app.db, &s.category, &s.kind));
        (crate::rules::source_dir(&app.data_dir, &s), None)
    } else {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "destination invalide".into()));
    };
    tokio::fs::create_dir_all(&dir).await?;
    let mut saved = vec![];
    while let Some(mut field) = mp.next_field().await? {
        let Some(name) = field.file_name().map(|n| n.to_string()) else { continue };
        let safe: String = Path::new(&name).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if safe.is_empty() || !crate::audio::decoder::is_audio_file(Path::new(&safe)) {
            return Err(ApiErr(StatusCode::BAD_REQUEST, format!("« {name} » n'est pas un fichier audio reconnu")));
        }
        let dest = dir.join(&safe);
        let tmp = dir.join(format!(".{safe}.part"));
        let mut f = tokio::fs::File::create(&tmp).await?;
        use tokio::io::AsyncWriteExt;
        while let Some(chunk) = field.chunk().await? {
            f.write_all(&chunk).await?;
        }
        f.sync_all().await?;
        drop(f);
        tokio::fs::rename(&tmp, &dest).await?;
        saved.push(dest.to_string_lossy().to_string());
    }
    let a = app.clone();
    let list = saved.clone();
    tokio::task::spawn_blocking(move || {
        for p in list {
            match &src_cat {
                // déposé dans une source : rangé dans sa catégorie
                Some(c) => {
                    let _ = library::set_file_category(&a.db, Path::new(&p), c);
                }
                None => {
                    let _ = library::ensure_file(&a.db, Path::new(&p), folder.as_ref());
                }
            }
        }
        run_scan(&a);
    });
    app.alert(format!("📥 {} fichier(s) reçu(s) de « {} »", saved.len(), me.name), false);
    Ok(Json(json!({ "saved": saved })))
}

// ------------------------------------------------------------------ Documents versionnés

fn check_kind(kind: &str) -> Result<(), ApiErr> {
    if ALL_KINDS.contains(&kind) && kind != K_SETTINGS {
        Ok(())
    } else {
        Err(ApiErr(StatusCode::NOT_FOUND, "collection inconnue".into()))
    }
}

fn kind_role(kind: &str) -> Role {
    match kind {
        K_STREAMS => Role::Admin,
        K_CARTWALL => Role::Host,
        K_CREATIONS => Role::Programmer,
        K_RUNDOWNS => Role::Host,
        _ => Role::Programmer,
    }
}

async fn doc_list(State(app): S, me: Me, AxPath(kind): AxPath<String>) -> R {
    check_kind(&kind)?;
    let mut v = app.db.doc_list(&kind)?;
    // Les mots de passe des serveurs de diffusion ne sont montrés qu'à l'administrateur
    if kind == K_STREAMS && me.role < Role::Admin {
        for d in v.iter_mut() {
            if d.get("password").is_some() {
                d["password"] = json!("");
            }
        }
    }
    if kind == K_SOURCES {
        // état du cache pour les sources distantes
        for d in v.iter_mut() {
            if !serde_json::from_value::<Source>(d.clone()).is_ok_and(|s| s.is_remote()) {
                continue;
            }
            if let Some(id) = d.get("id").and_then(|x| x.as_str()) {
                if let Some(st) = app.db.kv_get(&format!("remote:{id}")).and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
                    d["remote_status"] = st;
                }
                if let Ok(src) = serde_json::from_value::<Source>(d.clone()) {
                    d["remote_next"] = json!(crate::remote::plan(&app, &src, chrono::Local::now().naive_local()).1);
                }
            }
        }
    }
    Ok(Json(json!(v)))
}

/// Les documents sont validés par leur type Rust avant d'être enregistrés.
fn normalize(kind: &str, v: Value) -> Result<Value, ApiErr> {
    fn n<T: serde::de::DeserializeOwned + serde::Serialize>(v: Value) -> Result<Value, ApiErr> {
        let t: T = serde_json::from_value(v).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("données invalides : {e}")))?;
        Ok(serde_json::to_value(t)?)
    }
    match kind {
        K_FOLDERS => n::<Folder>(v),
        K_CATEGORIES => n::<Category>(v),
        K_SOURCES => n::<Source>(v),
        K_CLOCKS => n::<Clock>(v),
        K_GRID => n::<GridBlock>(v),
        K_EVENTS => n::<Event>(v),
        K_CAMPAIGNS => n::<Campaign>(v),
        K_STREAMS => n::<StreamOutput>(v),
        K_CARTWALL => n::<CartPage>(v),
        K_CREATIONS => n::<crate::studio::Creation>(v),
        K_RUNDOWNS => n::<Rundown>(v),
        _ => Ok(v),
    }
}

fn after_change(app: &Arc<App>, kind: &str) {
    match kind {
        K_STREAMS => app.apply_streams(),
        K_FOLDERS => {
            let a = app.clone();
            std::thread::spawn(move || run_scan(&a));
        }
        K_SOURCES => {
            let a = app.clone();
            std::thread::spawn(move || crate::remote::refresh_all(&a));
        }
        _ => {}
    }
}

async fn doc_create(State(app): S, me: Me, AxPath(kind): AxPath<String>, Json(mut v): Json<Value>) -> R {
    check_kind(&kind)?;
    need(&me, kind_role(&kind))?;
    let id = new_id();
    v["id"] = json!(id);
    let v = normalize(&kind, v)?;
    app.db.doc_put(&kind, &id, &v, &author(&me))?;
    after_change(&app, &kind);
    Ok(Json(v))
}

async fn doc_put(State(app): S, me: Me, AxPath((kind, id)): AxPath<(String, String)>, Json(mut v): Json<Value>) -> R {
    check_kind(&kind)?;
    need(&me, kind_role(&kind))?;
    v["id"] = json!(id);
    let v = normalize(&kind, v)?;
    let old: Option<Folder> = if kind == K_FOLDERS {
        app.db.doc_get_typed(K_FOLDERS, &id)
    } else {
        None
    };
    let old_source: Option<Source> = if kind == K_SOURCES { app.db.doc_get_typed(K_SOURCES, &id) } else { None };
    app.db.doc_put(&kind, &id, &v, &author(&me))?;
    // Les fichiers d'une source suivent sa catégorie ; une création aussi
    if kind == K_SOURCES {
        if let Ok(new) = serde_json::from_value::<Source>(v.clone()) {
            let a = app.clone();
            std::thread::spawn(move || {
                let old_cat = old_source.map(|o| library::category_for(&a.db, &o.category, &o.kind));
                crate::remote::tag_source(&a, &new, old_cat.as_deref());
            });
        }
    }
    if kind == K_CREATIONS {
        if let Ok(c) = serde_json::from_value::<crate::studio::Creation>(v.clone()) {
            if !c.file.is_empty() && std::path::Path::new(&c.file).exists() {
                let cat = library::category_for(&app.db, &c.category, &c.kind);
                let _ = library::set_file_category(&app.db, std::path::Path::new(&c.file), &cat);
            }
        }
    }
    // Un changement de catégorie de dossier s'applique aussitôt aux titres
    // qui suivaient la catégorie du dossier (les choix faits à la main restent).
    if let Some(old) = old {
        if let Ok(new) = serde_json::from_value::<Folder>(v.clone()) {
            if let Err(e) = library::reassign_folder_category(&app.db, &new.id, &old.category, &new.category) {
                tracing::warn!("propagation de catégorie du dossier {} : {e}", new.id);
            }
        }
    }
    after_change(&app, &kind);
    Ok(Json(v))
}

async fn doc_delete(State(app): S, me: Me, AxPath((kind, id)): AxPath<(String, String)>) -> R {
    check_kind(&kind)?;
    need(&me, kind_role(&kind))?;
    let folder: Option<Folder> = if kind == K_FOLDERS {
        app.db.doc_get_typed(K_FOLDERS, &id)
    } else {
        None
    };
    app.db.doc_delete(&kind, &id, &author(&me))?;
    // Plus de dossier : ses titres sont détachés et marqués manquants, jamais
    // supprimés (ils reviennent si le dossier est réajouté).
    if let Some(f) = folder {
        if let Err(e) = library::detach_folder(&app.db, &f.id) {
            tracing::warn!("détachement des titres du dossier {} : {e}", f.id);
        }
    }
    after_change(&app, &kind);
    ok()
}

#[derive(Deserialize)]
struct HistQuery {
    kind: Option<String>,
    id: Option<String>,
    limit: Option<i64>,
}

async fn history(State(app): S, me: Me, Query(q): Query<HistQuery>) -> R {
    need(&me, Role::Programmer)?;
    let mut v = app.db.doc_history(q.kind.as_deref(), q.id.as_deref(), q.limit.unwrap_or(200))?;
    // On ne renvoie jamais les mots de passe des serveurs dans l'historique
    for h in v.iter_mut() {
        if h["kind"] == K_STREAMS {
            if let Some(d) = h.get_mut("data").and_then(|d| d.as_object_mut()) {
                if d.contains_key("password") {
                    d.insert("password".into(), json!("••••••"));
                }
            }
        }
    }
    Ok(Json(json!(v)))
}

#[derive(Deserialize)]
struct RestoreReq {
    rev: i64,
}

async fn history_restore(State(app): S, me: Me, Json(r): Json<RestoreReq>) -> R {
    need(&me, Role::Programmer)?;
    let (kind, id) = app.db.doc_restore(r.rev, &format!("{} (restauration)", me.name))?;
    if kind == K_SETTINGS {
        if let Some(s) = app.db.doc_get_typed::<Settings>(K_SETTINGS, "main") {
            app.apply_settings(&s);
            app.save_settings(s, &author(&me))?;
        }
    }
    after_change(&app, &kind);
    Ok(Json(json!({ "kind": kind, "id": id })))
}

async fn settings_get(State(app): S, me: Me) -> R {
    let mut v = json!(app.settings());
    if me.role < Role::Admin {
        v["alerts"]["telegram_bot_token"] = json!("");
        v["alerts"]["webhook_url"] = json!("");
    }
    Ok(Json(v))
}

async fn settings_put(State(app): S, me: Me, Json(v): Json<Value>) -> R {
    // L'apparence peut être changée par tous ; le reste par l'administrateur
    let mut s = app.settings();
    if me.role >= Role::Admin {
        let mut cur = json!(s);
        merge(&mut cur, v);
        s = serde_json::from_value(cur)?;
    } else if let Some(a) = v.get("appearance") {
        s.appearance = a.clone();
    } else {
        return Err(ApiErr(StatusCode::FORBIDDEN, "droits insuffisants".into()));
    }
    app.save_settings(s, &author(&me))?;
    // (sans les secrets si ce n'est pas l'administrateur)
    settings_get(State(app), me).await
}

fn merge(a: &mut Value, b: Value) {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                if k == "appearance" || k == "custom" {
                    a.insert(k, v);
                } else {
                    merge(a.entry(k).or_insert(Value::Null), v);
                }
            }
        }
        (a, b) => *a = b,
    }
}

// ------------------------------------------------------------------ Programmation

#[derive(Deserialize)]
struct DateQuery {
    date: Option<String>,
    days: Option<u32>,
}

async fn source_preview(State(app): S, AxPath(id): AxPath<String>, Query(q): Query<DateQuery>) -> R {
    let src: Source = app.db.doc_get_typed(K_SOURCES, &id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "source inconnue".into()))?;
    let a = app.clone();
    let v = blocking(move || {
        let now = chrono::Local::now().naive_local();
        let day = q.date.and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()).unwrap_or(now.date());
        let dir = crate::rules::source_dir(&a.data_dir, &src);
        let described = crate::rules::describe_files(&src, &dir);
        let files: Vec<&String> = described.iter().map(|(r, _)| r).collect();
        let dates: Vec<Option<String>> = described.iter().map(|(_, d)| d.map(|d| d.to_string())).collect();
        // Combien de fois la source passe chaque jour (émissions à heure fixe).
        // Utilisée seulement dans des horloges : on compte une diffusion par jour.
        let events: Vec<crate::models::Event> = a.db.doc_list_typed(crate::models::K_EVENTS);
        let mine: Vec<&crate::models::Event> = events
            .iter()
            .filter(|e| e.enabled && matches!(&e.action, crate::models::EventAction::Source { source, rerun_days: 0 } if *source == src.id))
            .collect();
        let plays_on = |d: chrono::NaiveDate| -> usize {
            if mine.is_empty() {
                return 1;
            }
            let hm = now.format("%H:%M").to_string();
            mine.iter()
                .filter(|e| planner::occurs_on(e, d))
                .flat_map(|e| e.times_on(d).iter())
                .filter(|t| d != now.date() || t.as_str() >= hm.as_str())
                .count()
        };
        // On déroule les jours dans une mémoire de simulation : les épisodes
        // avancent comme ils avanceront vraiment, sans toucher à l'antenne.
        let sim = crate::rules::Sim::new(&a.db);
        let week: Vec<Value> = (0..7)
            .map(|k| {
                let d = day + chrono::Duration::days(k);
                let n = plays_on(d);
                let r = crate::rules::resolve(&sim, &a.data_dir, &src, d, n > 0);
                for _ in 1..n {
                    crate::rules::resolve(&sim, &a.data_dir, &src, d, true);
                }
                json!({ "date": d.to_string(), "ok": r.ok, "reason": r.reason, "files": r.files, "plays": n, "scheduled": !mine.is_empty() })
            })
            .collect();
        let r = week.first().cloned().unwrap_or(Value::Null);
        // Fichiers venus des liens de secours d'un dossier
        let backup: Vec<String> = if src.folder_backup() {
            crate::rules::list_files(&crate::rules::cache_dir(&a.data_dir, &src), false).iter().map(|p| crate::rules::file_name(p)).collect()
        } else {
            vec![]
        };
        json!({ "resolution": r, "dir": dir, "files": files, "dates": dates, "week": week, "backup": backup })
    })
    .await;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct DateTestQuery {
    name: String,
    #[serde(default)]
    patterns: String,
}

/// Teste la lecture de la date dans un nom de fichier (avant même d'enregistrer).
async fn date_test(Query(q): Query<DateTestQuery>) -> R {
    let pats: Vec<String> = q.patterns.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let dates: Vec<String> = crate::rules::detect_dates(&q.name, &pats).iter().map(|d| d.to_string()).collect();
    Ok(Json(json!({ "dates": dates })))
}

/// Essai des liens d'une source (même pas encore enregistrée) : ce qui serait téléchargé, et pourquoi.
async fn test_links(State(app): S, me: Me, Json(src): Json<Source>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let v = blocking(move || {
        let dir = crate::rules::cache_dir(&a.data_dir, &src);
        let _ = std::fs::create_dir_all(&dir);
        src.urls
            .iter()
            .filter(|u| !u.trim().is_empty() && !crate::remote::is_direct_audio(u))
            .map(|u| match crate::links::scan(&a.data_dir, &src, u, &dir, true, false) {
                Ok(list) => json!({ "url": u, "items": list }),
                Err(e) => json!({ "url": u, "error": format!("{e:#}") }),
            })
            .collect::<Vec<_>>()
    })
    .await;
    Ok(Json(json!(v)))
}

async fn source_refresh(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    let src: Source = app.db.doc_get_typed(K_SOURCES, &id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "source inconnue".into()))?;
    let a = app.clone();
    let r = blocking(move || crate::remote::refresh_now(&a, &src)).await;
    match r {
        Ok(n) => Ok(Json(json!({ "new": n }))),
        Err(e) => Err(ApiErr(StatusCode::BAD_GATEWAY, e)),
    }
}

#[derive(Deserialize)]
struct CacheSaveReq {
    /// Fichiers du cache d'Ondaria (sources par lien, podcasts, recherche en ligne)
    paths: Vec<String>,
    /// Dossier de l'ordinateur de la radio où les garder
    dest: String,
}

/// Garde une copie de fichiers téléchargés par Ondaria, qui seraient sinon
/// effacés du cache au bout d'un moment.
async fn cache_save(State(app): S, me: Me, Json(r): Json<CacheSaveReq>) -> R {
    need(&me, Role::Programmer)?;
    let dest = r.dest.trim().to_string();
    if dest.is_empty() || !looks_like_path(&dest) {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "choisissez un dossier".into()));
    }
    let cache = app.data_dir.join("cache").canonicalize().unwrap_or_else(|_| app.data_dir.join("cache"));
    let mut files = vec![];
    for p in &r.paths {
        let c = Path::new(p).canonicalize().map_err(|_| ApiErr(StatusCode::NOT_FOUND, format!("fichier introuvable : {p}")))?;
        if !c.starts_with(&cache) {
            return Err(ApiErr(StatusCode::FORBIDDEN, "seuls les fichiers téléchargés par Ondaria peuvent être copiés ainsi".into()));
        }
        files.push(c);
    }
    let d = dest.clone();
    let n = blocking(move || crate::remote::copy_files(&files, Path::new(&d))).await?;
    Ok(Json(json!({ "copied": n, "dest": dest })))
}

// ------------------------------------------------------------------ Recherche en ligne

#[derive(Deserialize)]
struct OnlineQuery {
    q: String,
    #[serde(default)]
    site: String,
}

async fn online_search(State(app): S, me: Me, Query(q): Query<OnlineQuery>) -> R {
    need(&me, Role::Host)?;
    let dir = app.data_dir.clone();
    let hits = blocking(move || crate::online::search(&dir, &q.q, &q.site, 15)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(hits)))
}

#[derive(Deserialize)]
struct OnlineFetchReq {
    url: String,
    #[serde(default)]
    title: String,
    /// « queue » (défaut), « next », « now », « none » (seulement télécharger)
    #[serde(default)]
    mode: String,
    /// Glissé dans la file : à placer juste avant ce titre (sinon à la fin)
    #[serde(default)]
    before: Option<u64>,
}

async fn online_fetch(State(app): S, me: Me, Json(r): Json<OnlineFetchReq>) -> R {
    need(&me, Role::Host)?;
    let mode = if r.mode.is_empty() { "queue".to_string() } else { r.mode };
    let before = r.before;
    let job = crate::online::start(app.clone(), r.url, r.title, mode, move |a, path, mode| {
        if mode == "none" {
            return;
        }
        let Some(mut it) = planner::item_from_path(a, path, ItemKind::Music, "Recherche en ligne", &a.settings()) else { return };
        it.origin = "Recherche en ligne".into();
        match mode {
            "now" => a.engine.send(Cmd::PlayNow { items: vec![it], fade: 2.0 }),
            "next" => a.engine.send(Cmd::InsertNext(vec![it])),
            _ => {
                // position voulue : avant le titre sur lequel on l'a déposé, s'il est toujours là
                let at = before.and_then(|b| a.engine.snapshot.read().queue.iter().position(|q| q.uid == b));
                let uid = it.uid;
                a.engine.send(Cmd::Enqueue(vec![it]));
                if let Some(to) = at {
                    a.engine.send(Cmd::Move { uid, to });
                }
            }
        }
    })
    .map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Json(json!(job)))
}

#[derive(Deserialize)]
struct LiveReq {
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default = "live_minutes")]
    minutes: u32,
    /// « now » (défaut), « next » ou « queue »
    #[serde(default)]
    mode: String,
}
fn live_minutes() -> u32 {
    60
}

/// Passer un direct à l'antenne, une fois, sans créer d'automatisation.
async fn live_start(State(app): S, me: Me, Json(r): Json<LiveReq>) -> R {
    need(&me, Role::Host)?;
    let req = crate::live::Request {
        url: r.url,
        title: r.title.trim().to_string(),
        origin: "Direct".into(),
        color: String::new(),
        minutes: r.minutes.clamp(1, 24 * 60),
        start: match r.mode.as_str() {
            "next" => StartMode::Soft,
            "queue" => StartMode::Queue,
            _ => StartMode::Hard,
        },
        intro: None,
        outro: None,
        event: None,
    };
    let id = crate::live::follow(app, req).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Json(json!({ "id": id })))
}

async fn live_cancel(State(app): S, me: Me, AxPath(id): AxPath<u64>) -> R {
    need(&me, Role::Host)?;
    crate::live::cancel(&app, id);
    ok()
}

async fn live_test(me: Me, Json(r): Json<LiveReq>) -> R {
    need(&me, Role::Host)?;
    let title = blocking(move || crate::live::test(&r.url)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!({ "title": title })))
}

async fn online_files(State(app): S) -> R {
    let a = app.clone();
    let v = blocking(move || crate::online::files(&a)).await;
    Ok(Json(json!({ "files": v, "dir": crate::online::dir(&app.data_dir), "keep_days": app.settings().online_keep_days })))
}

#[derive(Deserialize)]
struct PathReq {
    path: String,
}

async fn online_delete(State(app): S, me: Me, Json(r): Json<PathReq>) -> R {
    need(&me, Role::Host)?;
    let p = Path::new(&r.path);
    let d = crate::online::dir(&app.data_dir);
    if p.parent().and_then(|x| x.canonicalize().ok()) != d.canonicalize().ok() {
        return Err(ApiErr(StatusCode::FORBIDDEN, "fichier hors du dossier de la recherche en ligne".into()));
    }
    crate::online::remove(&app, p)?;
    ok()
}

async fn forecast(State(app): S, Query(q): Query<DateQuery>) -> R {
    let a = app.clone();
    let v = blocking(move || planner::forecast(&a, q.days.unwrap_or(7).min(31))).await;
    Ok(Json(json!(v)))
}

async fn play_log(State(app): S, Query(q): Query<DateQuery>) -> R {
    let day = q.date.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    let db = app.db.clone();
    let v = blocking(move || {
        db.with(|c| {
            let mut st = c.prepare(
                "SELECT started_at,ended_at,title,artist,kind,origin,track_id FROM play_log WHERE substr(started_at,1,10)=?1 ORDER BY id DESC LIMIT 2000",
            )?;
            let v: Vec<Value> = st
                .query_map([&day], |r| {
                    Ok(json!({ "started_at": r.get::<_, String>(0)?, "ended_at": r.get::<_, Option<String>>(1)?, "title": r.get::<_, String>(2)?,
                        "artist": r.get::<_, String>(3)?, "kind": r.get::<_, String>(4)?, "origin": r.get::<_, String>(5)?, "track_id": r.get::<_, Option<i64>>(6)? }))
                })?
                .filter_map(|x| x.ok())
                .collect();
            Ok(v)
        })
    })
    .await?;
    Ok(Json(json!(v)))
}

/// Rapport de diffusion d'une campagne (preuve pour l'annonceur), en CSV.
async fn campaign_report(State(app): S, AxPath(id): AxPath<String>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiErr> {
    let camp: Campaign = app.db.doc_get_typed(K_CAMPAIGNS, &id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "campagne inconnue".into()))?;
    let from = q.get("from").cloned().unwrap_or_default();
    let to = q.get("to").cloned().unwrap_or_else(|| "9999".into());
    let db = app.db.clone();
    let cid = id.clone();
    let rows: Vec<(String, String, String)> = blocking(move || {
        db.with(|c| {
            let mut st = c.prepare(
                "SELECT started_at, title, path FROM play_log WHERE campaign_id=?1 AND substr(started_at,1,10)>=?2 AND substr(started_at,1,10)<=?3 ORDER BY id",
            )?;
            let v = st.query_map(params![cid, from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|x| x.ok()).collect();
            Ok(v)
        })
    })
    .await?;
    let mut csv = String::from("\u{feff}Date;Heure;Spot;Fichier\n");
    for (at, title, path) in &rows {
        let (d, h) = at.split_once('T').unwrap_or((at, ""));
        let file = Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        csv.push_str(&format!("{d};{h};{};{}\n", title.replace(';', ","), file.replace(';', ",")));
    }
    csv.push_str(&format!("\nTotal;{};Campagne;{} ({})\n", rows.len(), camp.name, camp.advertiser));
    let fname = format!("diffusion-{}.csv", camp.name.replace(|c: char| !c.is_alphanumeric(), "_"));
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{fname}\""))
        .body(Body::from(csv))
        .unwrap())
}

// ------------------------------------------------------------------ Diffusion

async fn stream_test(State(app): S, me: Me, Json(cfg): Json<StreamOutput>) -> R {
    need(&me, Role::Admin)?;
    let s = app.settings();
    let r = blocking(move || {
        let info = crate::stream::protocol::StationInfo {
            name: s.station_name,
            description: String::new(),
            genre: s.station_genre,
            url: s.station_url,
        };
        crate::stream::protocol::test(&cfg, &info).map_err(|e| e.to_string())
    })
    .await;
    match r {
        Ok(m) => Ok(Json(json!({ "ok": true, "message": m }))),
        Err(e) => Ok(Json(json!({ "ok": false, "message": e }))),
    }
}

// ------------------------------------------------------------------ Accès à distance

async fn tokens_list(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    Ok(Json(json!(auth::list(&app.db))))
}

#[derive(Deserialize)]
struct TokenReq {
    name: String,
    role: Role,
}

pub fn base_urls(app: &App) -> Vec<String> {
    let s = app.settings();
    let port = s.server.port;
    let mut v = vec![];
    if !s.server.public_url.trim().is_empty() {
        v.push(s.server.public_url.trim().trim_end_matches('/').to_string());
    }
    // Pont public ouvert : les liens d'accès créés maintenant doivent pointer
    // vers cette adresse, sinon ils ne seraient joignables que sur le réseau local.
    let t = crate::tunnel::state();
    if t.running && !t.url.is_empty() {
        v.push(t.url.trim_end_matches('/').to_string());
    }
    if s.server.listen_all {
        if let Some(ip) = local_ip() {
            v.push(format!("http://{ip}:{port}"));
        }
    }
    v.push(format!("http://127.0.0.1:{port}"));
    v
}

pub fn local_ip() -> Option<std::net::IpAddr> {
    // La route par défaut donne l'adresse de l'interface réseau active. On
    // sonde plusieurs destinations et on complète par les outils du système :
    // les box utilisent des plages variées (192.168.0.x, 192.168.1.x, 10.x…).
    for probe in ["8.8.8.8:80", "1.1.1.1:80", "192.168.1.1:80", "192.168.0.1:80", "10.0.0.1:80"] {
        let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") else { continue };
        if sock.connect(probe).is_err() {
            continue;
        }
        if let Ok(a) = sock.local_addr() {
            let ip = a.ip();
            if !ip.is_loopback() && !ip.is_unspecified() {
                return Some(ip);
            }
        }
    }
    fallback_ip()
}

#[cfg(target_os = "linux")]
fn fallback_ip() -> Option<std::net::IpAddr> {
    let out = std::process::Command::new("hostname").arg("-I").output().ok()?;
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
        .find(|ip| ip.is_ipv4() && !ip.is_loopback())
}

#[cfg(target_os = "macos")]
fn fallback_ip() -> Option<std::net::IpAddr> {
    for iface in ["en0", "en1"] {
        if let Ok(out) = std::process::Command::new("ipconfig").args(["getifaddr", iface]).output() {
            if let Ok(ip) = String::from_utf8_lossy(&out.stdout).trim().parse() {
                return Some(ip);
            }
        }
    }
    None
}

#[cfg(windows)]
fn fallback_ip() -> Option<std::net::IpAddr> {
    None
}

/// Pont public : état, ouverture et fermeture (Cloudflare quick tunnel).
async fn tunnel_get(State(_app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let st = crate::tunnel::state();
    let qr = if st.url.is_empty() { String::new() } else { qr_svg(&st.url) };
    Ok(Json(json!({
        "running": st.running,
        "url": st.url,
        "message": st.message,
        "started_at": st.started_at,
        "qr": qr,
    })))
}

async fn tunnel_start(State(app): S, me: Me) -> Result<Json<Value>, ApiErr> {
    need(&me, Role::Admin)?;
    let a = app.clone();
    blocking(move || crate::tunnel::start(&a))
        .await
        .map_err(|e| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!(crate::tunnel::state())))
}

async fn tunnel_stop(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let stopped = crate::tunnel::stop();
    if stopped {
        app.alert("🌐 Pont public fermé".into(), false);
    }
    Ok(Json(json!(crate::tunnel::state())))
}

pub fn qr_svg(text: &str) -> String {
    qrcode::QrCode::new(text.as_bytes())
        .map(|c| {
            c.render::<qrcode::render::svg::Color>()
                .min_dimensions(220, 220)
                .dark_color(qrcode::render::svg::Color("#14110d"))
                .light_color(qrcode::render::svg::Color("#f6efe2"))
                .build()
        })
        .unwrap_or_default()
}

fn token_links(app: &App, tok: &str) -> Vec<Value> {
    base_urls(app)
        .into_iter()
        .map(|b| {
            let l = format!("{b}/#/connexion?t={tok}");
            json!({ "url": l, "qr": qr_svg(&l) })
        })
        .collect()
}

fn token_info(app: &App, id: &str) -> Result<auth::TokenInfo, ApiErr> {
    auth::list(&app.db).into_iter().find(|t| t.id == id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "accès introuvable".into()))
}

async fn tokens_create(State(app): S, me: Me, Json(r): Json<TokenReq>) -> R {
    need(&me, Role::Admin)?;
    let (info, tok) = auth::create(&app.db, r.name.trim(), r.role)?;
    Ok(Json(json!({ "info": info, "links": token_links(&app, &tok), "token": tok })))
}

/// Nouveau jeton pour le même accès : même nom, même rôle ; l'ancien lien cesse de fonctionner.
async fn tokens_renew(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Admin)?;
    if id == me.id {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "impossible de renouveler le jeton que vous utilisez".into()));
    }
    let tok = auth::renew(&app.db, &id)?;
    let info = token_info(&app, &id)?;
    Ok(Json(json!({ "info": info, "links": token_links(&app, &tok), "token": tok })))
}

async fn tokens_delete(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Admin)?;
    if id == me.id {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "impossible de révoquer le jeton que vous utilisez".into()));
    }
    auth::revoke(&app.db, &id)?;
    ok()
}

async fn access(State(app): S) -> R {
    let listen: Vec<Value> = base_urls(&app)
        .into_iter()
        .filter(|u| !u.contains("127.0.0.1"))
        .map(|b| {
            let l = format!("{b}/ecoute.mp3");
            json!({ "url": l, "qr": qr_svg(&l) })
        })
        .collect();
    Ok(Json(json!({ "urls": base_urls(&app), "data_dir": app.data_dir, "listen": listen, "public_listen": app.settings().server.public_listen })))
}

// ------------------------------------------------------------------ Export / import de la configuration

/// Toute la configuration (réglages, bibliothèques, catégories, sources,
/// horloges, grille, émissions, pubs, serveurs, cartouches) + la position des
/// sources (épisode en cours…), dans un fichier JSON lisible.
async fn config_export(State(app): S, me: Me) -> Result<Response, ApiErr> {
    need(&me, Role::Admin)?;
    let a = app.clone();
    let v = blocking(move || -> anyhow::Result<Value> {
        let mut docs = serde_json::Map::new();
        for k in ALL_KINDS.iter().filter(|k| **k != K_SETTINGS) {
            docs.insert(k.to_string(), json!(a.db.doc_list(k)?));
        }
        let state: Vec<(String, String)> = a.db.with(|c| {
            let mut st = c.prepare("SELECT key,value FROM kv WHERE key LIKE 'source:%'")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        })?;
        Ok(json!({
            "ondaria": "configuration",
            "version": env!("CARGO_PKG_VERSION"),
            "exported_at": crate::db::now_str(),
            "settings": a.settings(),
            "docs": docs,
            "state": state.into_iter().map(|(k, v)| (k, Value::String(v))).collect::<serde_json::Map<String, Value>>(),
        }))
    })
    .await?;
    let name = format!("ondaria-configuration-{}.json", chrono::Local::now().format("%Y-%m-%d"));
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
        .body(Body::from(serde_json::to_vec_pretty(&v)?))
        .unwrap())
}

#[derive(Deserialize)]
struct ImportReq {
    data: Value,
    /// Chemins à remplacer : [["/home/ancien/Musique", "/home/nouveau/Musique"], …]
    #[serde(default)]
    remap: Vec<(String, String)>,
    /// Analyse seulement (rien n'est changé).
    #[serde(default)]
    dry: bool,
}

fn looks_like_path(s: &str) -> bool {
    let b = s.as_bytes();
    (s.starts_with('/') && s.len() > 1 && !s.starts_with("//")) || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

fn remap_value(v: &mut Value, remap: &[(String, String)]) {
    match v {
        Value::String(s) => {
            for (from, to) in remap {
                let from = from.trim_end_matches(['/', '\\']);
                if from.is_empty() {
                    continue;
                }
                if let Some(rest) = s.strip_prefix(from) {
                    if rest.is_empty() || rest.starts_with(['/', '\\']) {
                        *s = format!("{}{rest}", to.trim_end_matches(['/', '\\']));
                        break;
                    }
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| remap_value(x, remap)),
        Value::Object(o) => o.values_mut().for_each(|x| remap_value(x, remap)),
        _ => {}
    }
}

fn missing_paths(v: &Value, out: &mut std::collections::BTreeSet<String>) {
    match v {
        Value::String(s) if looks_like_path(s) && !std::path::Path::new(s).exists() => {
            out.insert(s.clone());
        }
        Value::Array(a) => a.iter().for_each(|x| missing_paths(x, out)),
        Value::Object(o) => o.values().for_each(|x| missing_paths(x, out)),
        _ => {}
    }
}

/// Ce que l'import changera dans la bibliothèque : titres qui ne passeront
/// plus à l'antenne (leur dossier disparaît) et titres qui changeront de catégorie.
fn import_impact(app: &App, docs: &Value) -> anyhow::Result<Value> {
    let arr = |k: &str| docs.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
    let new_folders: Vec<(String, String)> = arr(K_FOLDERS)
        .iter()
        .filter_map(|f| Some((f.get("id")?.as_str()?.to_string(), f.get("category").and_then(|c| c.as_str()).unwrap_or("").to_string())))
        .collect();
    let new_cats: std::collections::HashSet<String> =
        arr(K_CATEGORIES).iter().filter_map(|c| c.get("name").and_then(|n| n.as_str()).map(|n| n.to_lowercase())).collect();
    let ids: std::collections::HashSet<&str> = new_folders.iter().map(|(i, _)| i.as_str()).collect();
    let rows: Vec<(String, String)> = app.db.with(|c| {
        let mut st = c.prepare("SELECT folder_id, category FROM tracks WHERE missing=0 AND removed=0 AND folder_id IS NOT NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.filter_map(|x| x.ok()).collect();
        Ok(v)
    })?;
    let old_cat = |fid: &str| app.db.doc_get_typed::<Folder>(K_FOLDERS, fid).map(|f| f.category).unwrap_or_default();
    let mut olds: std::collections::HashMap<String, String> = Default::default();
    let (mut detached, mut reclassed) = (0, 0);
    for (fid, cat) in &rows {
        if !ids.contains(fid.as_str()) {
            detached += 1;
            continue;
        }
        let new_cat = new_folders.iter().find(|(i, _)| i == fid).map(|(_, c)| c.as_str()).unwrap_or("");
        let old = olds.entry(fid.clone()).or_insert_with(|| old_cat(fid));
        let follows = cat.is_empty() || cat == old || (!new_cats.is_empty() && !new_cats.contains(&cat.to_lowercase()));
        if follows && cat != new_cat {
            reclassed += 1;
        }
    }
    Ok(json!({ "detached": detached, "reclassed": reclassed }))
}

async fn config_import(State(app): S, me: Me, Json(req): Json<ImportReq>) -> R {
    need(&me, Role::Admin)?;
    let mut data = req.data;
    if data.get("ondaria").and_then(|x| x.as_str()) != Some("configuration") {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "ce fichier n'est pas une configuration Ondaria".into()));
    }
    remap_value(&mut data, &req.remap);
    // Ce qui n'existe pas sur cet ordinateur : les bibliothèques et dossiers de
    // sources d'abord (à faire correspondre), puis tous les autres chemins.
    let mut missing = std::collections::BTreeSet::new();
    missing_paths(&data, &mut missing);
    let docs = data.get("docs").cloned().unwrap_or(json!({}));
    let mut roots: Vec<Value> = vec![];
    for f in docs.get(K_FOLDERS).and_then(|x| x.as_array()).into_iter().flatten() {
        if let Some(p) = f.get("path").and_then(|x| x.as_str()) {
            if missing.contains(p) {
                roots.push(json!({ "path": p, "what": "Bibliothèque" }));
            }
        }
    }
    for s in docs.get(K_SOURCES).and_then(|x| x.as_array()).into_iter().flatten() {
        if let Some(p) = s.get("folder").and_then(|x| x.as_str()) {
            if missing.contains(p) && s.get("origin").and_then(|x| x.as_str()) == Some("folder") {
                let n = s.get("name").and_then(|x| x.as_str()).unwrap_or("");
                roots.push(json!({ "path": p, "what": format!("Source « {n} »") }));
            }
        }
    }
    let counts: serde_json::Map<String, Value> =
        docs.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), json!(v.as_array().map(|a| a.len()).unwrap_or(0)))).collect()).unwrap_or_default();
    if req.dry {
        let a = app.clone();
        let d = docs.clone();
        let impact = blocking(move || import_impact(&a, &d)).await.unwrap_or(json!(null));
        return Ok(Json(json!({ "missing": missing, "roots": roots, "counts": counts, "library": impact, "version": data.get("version"), "exported_at": data.get("exported_at") })));
    }

    // Vérification de tout avant d'écrire quoi que ce soit
    let mut parsed: Vec<(&str, Vec<(String, Value)>)> = vec![];
    for k in ALL_KINDS.iter().filter(|k| **k != K_SETTINGS) {
        let mut items = vec![];
        for d in docs.get(*k).and_then(|x| x.as_array()).into_iter().flatten() {
            let id = d.get("id").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from).unwrap_or_else(new_id);
            let mut d = d.clone();
            d["id"] = json!(id);
            items.push((id, normalize(k, d)?));
        }
        parsed.push((k, items));
    }
    let new_settings: Option<Settings> = match data.get("settings") {
        Some(v) => Some(serde_json::from_value(v.clone()).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("réglages invalides : {e}")))?),
        None => None,
    };

    let a = app.clone();
    let who = author(&me);
    let state = data.get("state").cloned();
    blocking(move || -> anyhow::Result<()> {
        // Filet de sécurité : sauvegarde complète juste avant
        let dir = a.data_dir.join("sauvegardes");
        std::fs::create_dir_all(&dir)?;
        a.db.backup_to(&dir.join(format!("avant-import-{}.db", chrono::Local::now().format("%Y-%m-%d_%Hh%M%S"))))?;
        let old_folders: Vec<Folder> = a.db.doc_list_typed(K_FOLDERS);
        for (k, items) in &parsed {
            let keep: Vec<&String> = items.iter().map(|(id, _)| id).collect();
            for old in a.db.doc_list(k)? {
                if let Some(id) = old.get("id").and_then(|x| x.as_str()) {
                    if !keep.iter().any(|x| x.as_str() == id) {
                        a.db.doc_delete(k, id, &who)?;
                    }
                }
            }
            for (id, v) in items {
                a.db.doc_put(k, id, v, &who)?;
            }
        }
        if let Some(mut s) = new_settings {
            // Le matériel son est propre à chaque ordinateur
            let cur = a.settings();
            s.output_device = cur.output_device;
            s.cue_device = cur.cue_device;
            s.mic.device = cur.mic.device;
            a.save_settings(s, &who)?;
        }
        if let Some(Value::Object(st)) = state {
            for (k, v) in st {
                if let (true, Some(v)) = (k.starts_with("source:"), v.as_str()) {
                    a.db.kv_set(&k, v);
                }
            }
        }
        // La bibliothèque suit la configuration importée : les titres des
        // dossiers conservés prennent leur nouvelle catégorie, ceux des dossiers
        // disparus ne passent plus à l'antenne.
        for old in &old_folders {
            if let Some(new) = a.db.doc_get_typed::<Folder>(K_FOLDERS, &old.id) {
                library::reassign_folder_category(&a.db, &old.id, &old.category, &new.category)?;
            }
        }
        library::reconcile(&a.db)?;
        crate::remote::tag_sources(&a);
        Ok(())
    })
    .await?;
    for k in [K_STREAMS, K_FOLDERS, K_SOURCES] {
        after_change(&app, k);
    }
    app.alert(format!("📦 Configuration importée par « {} »", me.name), false);
    Ok(Json(json!({ "ok": true, "missing": missing, "counts": counts })))
}

// ------------------------------------------------------------------ Podcasts et page publique

/// Adresse publique vue par le visiteur : l'adresse configurée, sinon celle de sa requête.
fn public_base(app: &App, h: &HeaderMap) -> String {
    if let Some(b) = base_urls(app).into_iter().find(|b| !b.contains("127.0.0.1") && !b.contains("localhost")) {
        if !app.settings().server.public_url.trim().is_empty() || crate::tunnel::state().running {
            return b;
        }
    }
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("127.0.0.1");
    let proto = h.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or("http");
    format!("{proto}://{host}")
}

fn podcast_off() -> Response {
    (StatusCode::NOT_FOUND, "Cette page n'est pas activée.").into_response()
}

async fn public_page(State(app): S, h: HeaderMap) -> Response {
    let f = app.settings().features.podcast;
    if !f.enabled || !f.page {
        return podcast_off();
    }
    let base = public_base(&app, &h);
    let a = app.clone();
    let html = blocking(move || crate::podcast::page(&a, &base)).await;
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
}

async fn podcast_rss(State(app): S, h: HeaderMap) -> Response {
    if !app.settings().features.podcast.enabled {
        return podcast_off();
    }
    let base = public_base(&app, &h);
    let a = app.clone();
    let xml = blocking(move || crate::podcast::rss(&a, &base)).await;
    ([(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")], xml).into_response()
}

/// Un épisode, avec reprise de lecture (en-tête Range) pour avancer dans l'épisode.
async fn podcast_file(State(app): S, AxPath(id): AxPath<String>, h: HeaderMap) -> Response {
    if !app.settings().features.podcast.enabled {
        return podcast_off();
    }
    let a = app.clone();
    let Some(p) = blocking(move || crate::podcast::find(&a, &id)).await else { return podcast_off() };
    serve_audio(&p, &h, None).await
}

/// Envoie un fichier audio par morceaux (jamais en entier en mémoire), avec la
/// reprise de lecture (en-tête Range) que demandent lecteurs et applications.
async fn serve_audio(p: &std::path::Path, h: &HeaderMap, download_name: Option<&str>) -> Response {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    // seulement des fichiers audio : jamais la base de données ni les jetons
    if !crate::audio::decoder::is_audio_file(p) {
        return (StatusCode::FORBIDDEN, "fichier non audio").into_response();
    }
    let Ok(mut f) = tokio::fs::File::open(p).await else { return (StatusCode::NOT_FOUND, "fichier introuvable").into_response() };
    let total = f.metadata().await.map(|m| m.len()).unwrap_or(0);
    let mime = mime_guess::from_path(p).first_or_octet_stream().to_string();
    let range = h.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(|r| r.strip_prefix("bytes=")).and_then(|r| {
        let (a, b) = r.split_once('-')?;
        let start: u64 = a.parse().ok()?;
        let end: u64 = if b.is_empty() { total.saturating_sub(1) } else { b.parse().ok()? };
        (start < total && start <= end).then_some((start, end.min(total - 1)))
    });
    let (start, end) = range.unwrap_or((0, total.saturating_sub(1)));
    if start > 0 && f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return (StatusCode::INTERNAL_SERVER_ERROR, "lecture impossible").into_response();
    }
    let len = if total == 0 { 0 } else { end - start + 1 };
    let stream = futures_util::stream::unfold((f, len), |(mut f, left)| async move {
        if left == 0 {
            return None;
        }
        let mut buf = vec![0u8; (64 * 1024).min(left as usize)];
        match f.read(&mut buf).await {
            Ok(0) | Err(_) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(bytes::Bytes::from(buf)), (f, left - n as u64)))
            }
        }
    });
    let mut r = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, "no-store");
    if let Some(n) = download_name {
        r = r.header(header::CONTENT_DISPOSITION, format!("inline; filename=\"{}\"", n.replace(['"', '\\', '\n', '\r'], "")));
    }
    if range.is_some() {
        r = r.status(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
    }
    r.body(Body::from_stream(stream)).unwrap()
}

// ------------------------------------------------------------------ Communiqués des auditeurs

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Formulaire public (sans jeton) : une page simple, pensée pour le téléphone.
async fn messages_form(State(app): S) -> Response {
    let s = app.settings();
    let f = s.features.messages;
    let open = f.enabled && f.open;
    let price = if f.price > 0 {
        format!("<div class=\"price\" id=\"price\">💳 <span>Tarif : <b>{} {}</b> par passage · total <b id=\"total\"></b>, à régler auprès de la radio.</span></div>", f.price, html_escape(&f.currency))
    } else {
        String::new()
    };
    let body = if open {
        format!(
            r#"<form id="f" novalidate>
  <div class="step"><b>1</b> Quel type de message ?</div>
  <div class="kinds" id="kinds" role="radiogroup"></div>
  <div class="step"><b>2</b> Votre message</div>
  <label class="f"><span>Votre texte</span><textarea name="text" required maxlength="{max}" placeholder="Écrivez ici le message à lire à l’antenne…"></textarea><span class="count" id="count"></span></label>
  <div class="row">
    <label class="f"><span>À diffuser à partir du</span><input type="date" name="wanted"><small>Laissez vide : dès que possible</small></label>
    <label class="f"><span>Nombre de passages</span><div class="stepper"><button type="button" id="minus" aria-label="Moins">−</button><input type="number" name="passes" min="1" max="30" value="1" inputmode="numeric"><button type="button" id="plus" aria-label="Plus">+</button></div></label>
  </div>
  {price}
  <div class="step"><b>3</b> Vos coordonnées</div>
  <div class="row">
    <label class="f"><span>Votre nom</span><input name="name" required maxlength="80" autocomplete="name" placeholder="Prénom et nom"></label>
    <label class="f"><span>Téléphone</span><input name="contact" maxlength="80" inputmode="tel" autocomplete="tel" placeholder="Pour vous joindre si besoin"></label>
  </div>
  <div id="pay"></div>
  <input name="site" class="hp" tabindex="-1" autocomplete="off" aria-hidden="true">
  <button class="send" type="submit"><span class="spin"></span>Envoyer à la radio</button>
  <p class="msg" id="m" role="status"></p>
  <p class="privacy">🔒 Vos coordonnées restent à la radio et ne servent qu’à vous recontacter au sujet de ce message.</p>
</form>"#,
            max = f.max_length
        )
    } else {
        String::new()
    };
    // configuration pour le script de la page (JSON sûr dans une balise <script>)
    let pays: Vec<Value> = if f.price > 0 {
        f.payments.iter().filter(|p| p.enabled && !p.name.trim().is_empty() && !p.number.trim().is_empty()).map(|p| json!({ "name": p.name, "number": p.number, "holder": p.holder, "ussd": p.ussd })).collect()
    } else {
        vec![]
    };
    let cfg = json!({ "open": open, "kinds": f.kinds, "max": f.max_length, "price": f.price, "currency": f.currency, "payments": pays, "payRequired": f.pay_required })
        .to_string()
        .replace('<', "\\u003c");
    let page = include_str!("web/communiquer.html")
        .replace("{{STATION}}", &html_escape(&s.station_name))
        .replace("{{WELCOME}}", &html_escape(if open { &f.welcome } else { "" }))
        .replace("{{CFG}}", &cfg)
        .replace("{{BODY}}", &body);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], page).into_response()
}

async fn messages_submit(State(app): S, ConnectInfo(addr): ConnectInfo<SocketAddr>, h: HeaderMap, Json(s): Json<crate::messages::Submission>) -> R {
    // Derrière le pont public, l'adresse réelle est dans l'en-tête du relais
    let ip = ["cf-connecting-ip", "x-forwarded-for"]
        .iter()
        .find_map(|k| h.get(*k).and_then(|v| v.to_str().ok()).map(|v| v.split(',').next().unwrap_or("").trim().to_string()))
        .unwrap_or_else(|| addr.ip().to_string());
    let a = app.clone();
    let id = blocking(move || crate::messages::submit(&a, s, &ip)).await.map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

#[derive(Deserialize)]
struct MsgQuery {
    #[serde(default)]
    status: String,
}

async fn messages_list(State(app): S, me: Me, Query(q): Query<MsgQuery>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let v = blocking(move || crate::messages::list(&a, &q.status)).await?;
    Ok(Json(json!(v)))
}

async fn messages_link(State(app): S) -> R {
    let links: Vec<Value> = base_urls(&app)
        .into_iter()
        .map(|b| {
            let l = format!("{b}/communiquer");
            json!({ "url": l, "qr": qr_svg(&l) })
        })
        .collect();
    Ok(Json(json!(links)))
}

async fn messages_update(State(app): S, me: Me, AxPath(id): AxPath<i64>, Json(mut m): Json<crate::messages::Message>) -> R {
    need(&me, Role::Programmer)?;
    m.id = id;
    let a = app.clone();
    blocking(move || crate::messages::save(&a, &m)).await?;
    ok()
}

async fn messages_delete(State(app): S, me: Me, AxPath(id): AxPath<i64>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    blocking(move || crate::messages::delete(&a, id)).await?;
    ok()
}

#[derive(Deserialize)]
struct MsgVoiceReq {
    times: Vec<String>,
    #[serde(default)]
    from: String,
    #[serde(default)]
    until: String,
    #[serde(default)]
    voice: crate::voice::VoiceOpts,
    #[serde(default)]
    bed: String,
}

/// Accepté pour la voix de synthèse : fabriqué et programmé.
async fn messages_voice(State(app): S, me: Me, AxPath(id): AxPath<i64>, Json(r): Json<MsgVoiceReq>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let who = author(&me);
    let m = blocking(move || crate::messages::accept_voice(&a, id, &r.times, &r.from, &r.until, r.voice, &r.bed, &who))
        .await
        .map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(m)))
}

/// L'animateur vient de le lire à l'antenne.
async fn messages_read(State(app): S, me: Me, AxPath(id): AxPath<i64>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let m = blocking(move || crate::messages::mark_read(&a, id)).await?;
    Ok(Json(json!(m)))
}

#[derive(Deserialize)]
struct CityQuery {
    q: String,
}

async fn weather_cities(Query(q): Query<CityQuery>) -> R {
    let v = blocking(move || crate::weather::search(&q.q)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(v)))
}

/// Fabrique le bulletin tout de suite (bouton « Faire le bulletin maintenant »).
async fn weather_generate(State(app): S, me: Me) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let c = blocking(move || crate::weather::generate(&a)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(c)))
}

/// Fabrique le prochain journal parlé tout de suite (pour l'écouter avant l'heure).
async fn bulletin_generate(State(app): S, me: Me) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let c = blocking(move || crate::bulletin::generate_next(&a)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(c)))
}

#[derive(Deserialize)]
struct ReportQuery {
    annonceur: String,
    /// « AAAA-MM »
    mois: String,
}

/// Rapport mensuel d'un annonceur (PDF).
async fn advertiser_report(State(app): S, me: Me, Query(q): Query<ReportQuery>) -> Result<Response, ApiErr> {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let (name, pdf) = blocking(move || crate::reports::advertiser(&a, &q.annonceur, &q.mois)).await.map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/pdf")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
        .body(Body::from(pdf))
        .unwrap())
}

#[derive(Deserialize)]
struct DaysQuery {
    days: Option<u32>,
}

async fn dashboard_summary(State(app): S, me: Me, Query(q): Query<DaysQuery>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let v = blocking(move || crate::dashboard::summary(&a, q.days.unwrap_or(7).clamp(1, 365))).await?;
    Ok(Json(v))
}

/// Facture et attestation de diffusion d'une campagne (page HTML à imprimer).
async fn invoice(State(app): S, me: Me, AxPath(id): AxPath<String>, Query(q): Query<HashMap<String, String>>) -> Result<Response, ApiErr> {
    need(&me, Role::Programmer)?;
    let from = q.get("from").cloned().unwrap_or_else(|| "0000-00-00".into());
    let to = q.get("to").cloned().unwrap_or_else(|| "9999-12-31".into());
    let a = app.clone();
    let (number, html) = blocking(move || crate::dashboard::invoice(&a, &id, &from, &to)).await.map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"facture-{number}.html\""))
        .body(Body::from(html))
        .unwrap())
}

// ------------------------------------------------------------------ Interventions préparées

async fn vt_list(State(app): S) -> R {
    let a = app.clone();
    Ok(Json(json!(blocking(move || crate::voicetrack::list(&a)).await)))
}

#[derive(Deserialize)]
struct VtStart {
    series: String,
    #[serde(default)]
    name: String,
}

async fn vt_start(State(app): S, me: Me, Json(r): Json<VtStart>) -> R {
    need(&me, Role::Host)?;
    app.voice_rec.start(&app, &r.series, &r.name).map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    ok()
}

async fn vt_stop(State(app): S, me: Me) -> R {
    need(&me, Role::Host)?;
    app.voice_rec.stop();
    ok()
}

async fn vt_state(State(app): S) -> R {
    Ok(Json(json!(app.voice_rec.state.lock().clone())))
}

#[derive(Deserialize)]
struct VtSeries {
    series: String,
}

/// Source « Par numéro » qui diffuse la série dans l'ordre.
async fn vt_source(State(app): S, me: Me, Json(r): Json<VtSeries>) -> R {
    need(&me, Role::Programmer)?;
    let dir = crate::voicetrack::series_dir(&app, &r.series);
    std::fs::create_dir_all(&dir)?;
    let id = new_id();
    let src = Source {
        id: id.clone(),
        name: format!("Interventions · {}", r.series),
        origin: SourceOrigin::Folder,
        folder: dir.to_string_lossy().to_string(),
        mode: PickMode::Sequence,
        sequence_loop: false,
        kind: ItemKind::Voice,
        missing: MissingPolicy::Skip,
        ..Default::default()
    };
    app.db.doc_put_typed(K_SOURCES, &id, &src, &author(&me))?;
    Ok(Json(json!(src)))
}

#[derive(Deserialize)]
struct VtDelete {
    path: String,
}

async fn vt_delete(State(app): S, me: Me, Json(r): Json<VtDelete>) -> R {
    need(&me, Role::Host)?;
    let p = std::path::PathBuf::from(&r.path);
    let ok_path = std::fs::canonicalize(&p).ok().zip(std::fs::canonicalize(crate::voicetrack::root(&app)).ok()).map(|(a, b)| a.starts_with(b)).unwrap_or(false);
    if !ok_path {
        return Err(ApiErr(StatusCode::FORBIDDEN, "ce fichier n'est pas une intervention".into()));
    }
    std::fs::remove_file(&p)?;
    let ps = r.path.clone();
    let _ = app.db.with(|c| c.execute("DELETE FROM tracks WHERE path=?1", [&ps]));
    ok()
}

/// Envoie le titre en cours (ou un texte d'essai) à l'encodeur RDS.
async fn rds_try(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let s = app.settings();
    let f = s.features.rds.clone();
    let (title, artist) = app.engine.snapshot.read().current.as_ref().map(|c| (c.item.title.clone(), c.item.artist.clone())).unwrap_or_else(|| ("Essai RDS".into(), s.station_name.clone()));
    let text = crate::rds::text_for(&f, &s.station_name, &title, &artist, true).unwrap_or_default();
    let t2 = text.clone();
    blocking(move || crate::rds::send(&f, &t2, &title, &artist, &s.station_name)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!({ "sent": text })))
}

// ------------------------------------------------------------------ Retranscription

async fn transcribe_add(State(app): S, me: Me, Json(r): Json<PathReq>) -> R {
    need(&me, Role::Host)?;
    if !app.settings().features.transcription.enabled {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "la retranscription n'est pas activée (Réglages → Fonctions)".into()));
    }
    let p = std::path::PathBuf::from(&r.path);
    // seulement les enregistrements de l'antenne et les fichiers de la bibliothèque
    let known = crate::recorder::is_recording(&app, &p) || library::get_track_by_path(&app.db, &r.path).is_some();
    if !known || !p.is_file() {
        return Err(ApiErr(StatusCode::FORBIDDEN, "fichier non retranscriptible".into()));
    }
    crate::transcribe::enqueue(p);
    Ok(Json(json!(crate::transcribe::state())))
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

async fn transcripts_search(State(app): S, Query(q): Query<SearchQuery>) -> R {
    let a = app.clone();
    let v = blocking(move || crate::transcribe::search(&a, &q.q)).await?;
    Ok(Json(json!(v)))
}

async fn transcript_get(State(app): S, Query(q): Query<FileQuery>) -> R {
    Ok(Json(json!({ "text": crate::transcribe::get(&app, &q.path) })))
}

async fn external_backup(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let a = app.clone();
    let p = blocking(move || crate::safety::backup_now(&a)).await.map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Json(json!({ "path": p })))
}

#[derive(Deserialize)]
struct TelegramTry {
    text: String,
}

/// Essai d'une commande Telegram depuis les réglages (même traitement que le bot).
async fn telegram_try(State(app): S, me: Me, Json(r): Json<TelegramTry>) -> R {
    need(&me, Role::Admin)?;
    let a = app.clone();
    let actions = app.settings().features.telegram.actions;
    let reply = blocking(move || crate::telegram::handle(&a, &r.text, actions)).await;
    Ok(Json(json!({ "reply": reply })))
}

// ------------------------------------------------------------------ Enregistrements

async fn recordings(State(app): S) -> R {
    let a = app.clone();
    let v = blocking(move || json!({ "dir": crate::recorder::logger_dir(&a), "days": crate::recorder::days(&a), "settings": a.settings().features.logger })).await;
    Ok(Json(v))
}

/// Réécoute / téléchargement d'un enregistrement de l'antenne.
async fn recording_file(State(app): S, Query(q): Query<FileQuery>, h: HeaderMap) -> Result<Response, ApiErr> {
    let p = std::path::PathBuf::from(&q.path);
    if !crate::recorder::is_recording(&app, &p) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "ce fichier n'est pas un enregistrement d'Ondaria".into()));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(serve_audio(&p, &h, Some(&name)).await)
}

#[derive(Deserialize)]
struct ReplaySourceReq {
    event_id: String,
}

/// Crée la source « Par date » qui rediffuse les enregistrements d'une automatisation.
async fn replay_source(State(app): S, me: Me, Json(r): Json<ReplaySourceReq>) -> R {
    need(&me, Role::Programmer)?;
    let ev: Event = app.db.doc_get_typed(K_EVENTS, &r.event_id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "automatisation introuvable".into()))?;
    let EventAction::Record { folder, .. } = &ev.action else {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "cette automatisation n'enregistre pas l'antenne".into()));
    };
    let dir = if folder.trim().is_empty() { crate::recorder::replay_dir(&app, &ev.name) } else { std::path::PathBuf::from(folder.trim()) };
    std::fs::create_dir_all(&dir)?;
    let id = new_id();
    let src = Source {
        id: id.clone(),
        name: format!("Rediffusion · {}", ev.name),
        origin: SourceOrigin::Folder,
        folder: dir.to_string_lossy().to_string(),
        mode: PickMode::Date,
        kind: ItemKind::Show,
        missing: MissingPolicy::Skip,
        ..Default::default()
    };
    app.db.doc_put_typed(K_SOURCES, &id, &src, &author(&me))?;
    Ok(Json(json!(src)))
}

// ------------------------------------------------------------------ Notifications

#[derive(Deserialize)]
struct NoticeQuery {
    limit: Option<i64>,
}

async fn notices_list(State(app): S, Query(q): Query<NoticeQuery>) -> R {
    let db = app.db.clone();
    let v = blocking(move || {
        db.with(|c| {
            let mut st = c.prepare("SELECT id,at,level,text,link,read FROM notices ORDER BY id DESC LIMIT ?1")?;
            let items: Vec<Value> = st
                .query_map([q.limit.unwrap_or(150).min(500)], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "at": r.get::<_, String>(1)?, "level": r.get::<_, String>(2)?,
                        "text": r.get::<_, String>(3)?, "link": r.get::<_, String>(4)?, "read": r.get::<_, i64>(5)? != 0 }))
                })?
                .filter_map(|x| x.ok())
                .collect();
            let unread: i64 = c.query_row("SELECT COUNT(*) FROM notices WHERE read=0 AND level<>'info'", [], |r| r.get(0))?;
            Ok(json!({ "items": items, "unread": unread }))
        })
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct ReadReq {
    #[serde(default)]
    ids: Vec<i64>,
    #[serde(default)]
    all: bool,
}

async fn notices_read(State(app): S, me: Me, Json(r): Json<ReadReq>) -> R {
    need(&me, Role::Host)?;
    let db = app.db.clone();
    blocking(move || {
        db.with(|c| {
            if r.all {
                c.execute("UPDATE notices SET read=1 WHERE read=0", [])?;
            }
            for id in &r.ids {
                c.execute("UPDATE notices SET read=1 WHERE id=?1", [id])?;
            }
            Ok(())
        })
    })
    .await?;
    ok()
}

/// Ce qui demande l'attention MAINTENANT (recalculé à chaque fois, disparaît
/// une fois réglé) : émissions sans fichier, flux coupés, blanc d'antenne…
async fn attention(State(app): S) -> R {
    let a = app.clone();
    Ok(Json(json!(blocking(move || attention_list(&a)).await)))
}

/// Ce qui demande l'attention maintenant (aussi utilisé par Telegram).
pub fn attention_list(a: &App) -> Vec<Value> {
    // Chaque écran ouvert la redemande chaque minute : on garde le calcul 20 s
    static CACHE: std::sync::OnceLock<parking_lot::Mutex<Option<(std::time::Instant, Vec<Value>)>>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| parking_lot::Mutex::new(None));
    let cached = cache.lock().as_ref().filter(|(t, _)| t.elapsed() < std::time::Duration::from_secs(20)).map(|(_, v)| v.clone());
    let mut out = match cached {
        Some(v) => v,
        None => {
            let v = attention_compute(a);
            *cache.lock() = Some((std::time::Instant::now(), v.clone()));
            v
        }
    };
    // Clé stable de chaque point (sans les chiffres qui bougent : %, secondes…),
    // et ceux que l'utilisateur a masqués
    let hidden = attention_hidden(a);
    let now_s = crate::db::now_str();
    // Deux points peuvent ne différer que par des chiffres (même émission à
    // 18:00 et 20:00) : on numérote les doublons pour que chaque clé soit unique.
    let mut seen: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    for x in out.iter_mut() {
        let base = attention_key(x["text"].as_str().unwrap_or(""));
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        let k = if *n == 1 { base } else { format!("{base}-{n}") };
        let masked = hidden.get(&k).map(|until| until.as_str() > now_s.as_str()).unwrap_or(false);
        x["key"] = json!(k);
        x["hidden"] = json!(masked);
    }
    out
}

fn attention_compute(a: &App) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    let now = chrono::Local::now().naive_local();
    let s = a.settings();
    let snap = a.engine.snapshot.read().clone();
    if s.on_air && snap.silent_for > s.dead_air_seconds.max(5) as f32 {
        out.push(json!({ "level": "critical", "text": format!("Blanc d'antenne depuis {} s", snap.silent_for as u32), "link": "antenne" }));
    }
    for st in a.streams.statuses() {
        if st.state == "erreur" || (st.state == "attente" && !st.message.is_empty()) {
            out.push(json!({ "level": "critical", "text": format!("Flux « {} » hors ligne : {}", st.name, st.message), "link": "diffusion" }));
        }
    }
    // Émissions des prochaines 48 h qui ne trouvent pas leur fichier
    for f in planner::forecast(a, 2).into_iter().filter(|f| !f.ok) {
        let Ok(when) = chrono::NaiveDateTime::parse_from_str(&format!("{} {}", f.date, f.time), "%Y-%m-%d %H:%M") else { continue };
        if when < now {
            continue;
        }
        let soon = when - now < chrono::Duration::hours(2);
        let day = if when.date() == now.date() { "aujourd'hui".to_string() } else { "demain".to_string() };
        out.push(json!({
            "level": if soon { "critical" } else { "warn" },
            "text": format!("« {} » {day} à {} : {}", f.name, f.time, f.reason),
            "link": "programmation?t=verification",
        }));
    }
    // Sources distantes en erreur
    for d in a.db.doc_list(K_SOURCES).unwrap_or_default() {
        if !serde_json::from_value::<Source>(d.clone()).is_ok_and(|s| s.is_remote()) {
            continue;
        }
        let id = d["id"].as_str().unwrap_or("");
        if let Some(st) = a.db.kv_get(&format!("remote:{id}")).and_then(|v| serde_json::from_str::<Value>(&v).ok()) {
            if st["ok"] == json!(false) {
                out.push(json!({ "level": "warn", "text": format!("Source « {} » : {}", d["name"].as_str().unwrap_or(""), st["message"].as_str().unwrap_or("")), "link": "programmation?t=sources" }));
            }
        }
    }
    for d in crate::safety::low_disks(a) {
        out.push(json!({ "level": if d.critical { "critical" } else { "warn" }, "text": d.text(), "link": "journal" }));
    }
    if s.features.battery.enabled {
        let p = crate::safety::power_now();
        if p.present && !p.on_ac {
            let lv = if p.percent <= s.features.battery.warn_percent { "critical" } else { "warn" };
            let left = p.minutes_left.map(|m| format!(", environ {} h {:02} restantes", m / 60, m % 60)).unwrap_or_default();
            out.push(json!({ "level": lv, "text": format!("Sur batterie : {} %{left} (coupure de courant ?)", p.percent), "link": "reglages?t=fonctions" }));
        }
    }
    if s.features.messages.enabled {
        let n = crate::messages::list(a, "nouveau").map(|v| v.len()).unwrap_or(0);
        if n > 0 {
            out.push(json!({ "level": "warn", "text": format!("{n} message(s) d'auditeur à valider"), "link": "messages" }));
        }
    }
    let missing: i64 = a.db.with(|c| c.query_row("SELECT COUNT(*) FROM tracks WHERE missing=1", [], |r| r.get(0))).unwrap_or(0);
    if missing > 0 {
        out.push(json!({ "level": "info", "text": format!("{missing} fichier(s) introuvable(s) dans la bibliothèque"), "link": "bibliotheque" }));
    }
    let up = crate::update::state(a);
    if up.available {
        out.push(json!({ "level": "info", "text": format!("Ondaria {} est disponible", up.latest), "link": "reglages?t=majs" }));
    }
    out.sort_by_key(|x| match x["level"].as_str() { Some("critical") => 0, Some("warn") => 1, _ => 2 });
    out
}

fn attention_key(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let t: String = text.chars().filter(|c| !c.is_ascii_digit()).collect();
    Sha256::digest(t.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Points masqués : clé → masqué jusqu'à (date « AAAA-MM-JJTHH:MM:SS »).
fn attention_hidden(a: &App) -> std::collections::HashMap<String, String> {
    a.db.kv_get("attention.masques").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

#[derive(Deserialize)]
struct HideReq {
    key: String,
    /// heures (0 = réafficher, 87600 ≈ définitivement)
    hours: i64,
}

async fn attention_hide(State(app): S, me: Me, Json(r): Json<HideReq>) -> R {
    need(&me, Role::Host)?;
    let mut h = attention_hidden(&app);
    let now = chrono::Local::now().naive_local();
    // ménage des masquages expirés
    let now_s = crate::db::now_str();
    h.retain(|_, until| until.as_str() > now_s.as_str());
    if r.hours <= 0 {
        h.remove(&r.key);
    } else {
        h.insert(r.key, (now + chrono::Duration::hours(r.hours)).format("%Y-%m-%dT%H:%M:%S").to_string());
    }
    app.db.kv_set("attention.masques", &serde_json::to_string(&h).unwrap_or_default());
    ok()
}

#[derive(Deserialize)]
struct DelNotices {
    #[serde(default)]
    ids: Vec<i64>,
    /// tout l'historique déjà lu
    #[serde(default)]
    read: bool,
}

async fn notices_delete(State(app): S, me: Me, Json(r): Json<DelNotices>) -> R {
    need(&me, Role::Host)?;
    let db = app.db.clone();
    blocking(move || {
        db.with(|c| {
            if r.read {
                c.execute("DELETE FROM notices WHERE read=1 OR level='info'", [])?;
            }
            for id in &r.ids {
                c.execute("DELETE FROM notices WHERE id=?1", [id])?;
            }
            Ok(())
        })
    })
    .await?;
    ok()
}

// ------------------------------------------------------------------ Pré-écoute

/// Où sortent les essais : sur une carte à part (sûr), ou risquent-ils de
/// passer à l'antenne (même carte son que l'antenne) ?
fn cue_check(app: &App) -> Value {
    use crate::audio::cue::{is_system_default, same_output};
    let s = app.settings();
    let air = s.output_device.clone().unwrap_or_default();
    let cue = s.cue_device.clone().unwrap_or_default();
    let (safe, risk, reason) = if !s.local_output {
        (true, "", "l'antenne ne sort pas sur une carte son de cet ordinateur (diffusion Internet seulement) : personne n'entend vos essais")
    } else if cue.is_empty() {
        (false, "same", "aucune carte de pré-écoute choisie : vos essais sortent sur la carte son de l'ordinateur, peut-être celle de l'antenne")
    } else if same_output(&air, &cue) {
        (false, "same", "la pré-écoute et l'antenne sortent sur la même carte son : vos auditeurs entendraient vos essais")
    } else if is_system_default(&air) || is_system_default(&cue) {
        (true, "check", "cartes différentes ; vérifiez seulement que la « sortie par défaut du système » n'est pas cette même carte (bouton Bip)")
    } else {
        (true, "", "pré-écoute sur une carte à part : les auditeurs n'entendent pas vos essais")
    };
    let devices = crate::audio::cue::devices();
    let label = |n: &str| devices.iter().find(|d| d.name == n).map(|d| d.label.clone()).unwrap_or_else(|| if n.is_empty() { "Sortie par défaut du système".into() } else { n.to_string() });
    let cards = devices.iter().filter(|d| d.kind == "card").count();
    json!({
        "safe": safe, "risk": risk, "reason": reason,
        "air": air, "air_label": label(&air), "local_output": s.local_output,
        "cue": cue, "cue_label": if cue.is_empty() { String::new() } else { label(&cue) },
        "cards": cards, "devices": devices, "state": app.cue.state(),
    })
}

async fn cue_status(State(app): S) -> R {
    let a = app.clone();
    Ok(Json(blocking(move || cue_check(&a)).await))
}

#[derive(Deserialize)]
struct CuePlayReq {
    path: String,
    /// Essayer une autre carte que celle des réglages (bouton Bip du choix)
    #[serde(default)]
    device: Option<String>,
}

async fn cue_play(State(app): S, me: Me, Json(r): Json<CuePlayReq>) -> R {
    need(&me, Role::Host)?;
    let dev = r.device.or(app.settings().cue_device).filter(|d| !d.is_empty())
        .ok_or_else(|| ApiErr(StatusCode::BAD_REQUEST, "aucune carte de pré-écoute choisie (Réglages → Son)".into()))?;
    let p = std::path::PathBuf::from(&r.path);
    if !p.is_file() || !crate::audio::decoder::is_audio_file(&p) {
        return Err(ApiErr(StatusCode::NOT_FOUND, "fichier audio introuvable".into()));
    }
    let a = app.clone();
    blocking(move || a.cue.play(p, dev)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(app.cue.state())))
}

#[derive(Deserialize)]
struct CueBeepReq {
    #[serde(default)]
    device: Option<String>,
}

/// Petit carillon sur une carte : pour reconnaître à l'oreille où sort la pré-écoute.
async fn cue_beep(State(app): S, me: Me, Json(r): Json<CueBeepReq>) -> R {
    need(&me, Role::Host)?;
    let dev = r.device.or(app.settings().cue_device).filter(|d| !d.is_empty())
        .ok_or_else(|| ApiErr(StatusCode::BAD_REQUEST, "choisissez d'abord une carte".into()))?;
    let a = app.clone();
    blocking(move || -> anyhow::Result<()> {
        let p = a.data_dir.join("studio").join(".apercus").join("bip-preecoute.wav");
        if !p.exists() {
            crate::studio::write_wav(&p, &crate::audio::synth::effect("ding"))?;
        }
        a.cue.play(p, dev)
    })
    .await
    .map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    ok()
}

async fn cue_stop(State(app): S, me: Me) -> R {
    need(&me, Role::Host)?;
    app.cue.stop();
    ok()
}

// ------------------------------------------------------------------ Mises à jour

async fn updates_state(State(app): S) -> R {
    Ok(Json(json!(crate::update::state(&app))))
}

async fn updates_check(State(app): S) -> R {
    let a = app.clone();
    let st = blocking(move || crate::update::check(&a)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(st)))
}

/// Lance l'installation en arrière-plan (l'interface suit l'avancement).
async fn updates_install(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let a = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = crate::update::install(&a) {
            tracing::warn!("mise à jour : {e:#}");
        }
    });
    ok()
}

/// Ouvre le paquet téléchargé avec l'installateur du système (sur cet ordinateur).
async fn updates_open(State(app): S, me: Me) -> R {
    need(&me, Role::Admin)?;
    let st = crate::update::state(&app);
    if st.downloaded.is_empty() || !std::path::Path::new(&st.downloaded).exists() {
        return Err(ApiErr(StatusCode::NOT_FOUND, "aucun fichier téléchargé".into()));
    }
    crate::open_browser(&st.downloaded);
    ok()
}

async fn backup(State(app): S, me: Me, _h: HeaderMap) -> Result<Response, ApiErr> {
    need(&me, Role::Admin)?;
    let a = app.clone();
    let bytes = blocking(move || -> anyhow::Result<Vec<u8>> {
        let tmp = a.data_dir.join("export-temp.db");
        a.db.backup_to(&tmp)?;
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    })
    .await?;
    let name = format!("ondaria-{}.db", chrono::Local::now().format("%Y-%m-%d_%Hh%M"));
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_DISPOSITION, format!("attachment; filename=\"{name}\""))
        .body(Body::from(bytes))
        .unwrap())
}

#[derive(Deserialize)]
struct SaveQuery {
    name: String,
}

/// Fenêtre de l'application : les téléchargements y sont enregistrés directement
/// dans le dossier « Téléchargements » (la fenêtre ne sait pas les gérer elle-même).
/// Réservé à l'ordinateur de la radio.
async fn desktop_save(me: Me, ConnectInfo(addr): ConnectInfo<SocketAddr>, h: HeaderMap, Query(q): Query<SaveQuery>, body: bytes::Bytes) -> R {
    if me.id != "local" && !is_local(&addr, &h) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "réservé à l'ordinateur de la radio".into()));
    }
    let safe: String = q.name.chars().map(|c| if c.is_alphanumeric() || "-_. ()".contains(c) { c } else { '_' }).collect();
    let safe = safe.trim_start_matches('.').to_string();
    let safe = if safe.is_empty() { "ondaria-fichier".to_string() } else { safe };
    let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or_else(|| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "dossier Téléchargements introuvable".into()))?;
    tokio::fs::create_dir_all(&dir).await?;
    // jamais d'écrasement : « nom (2).json »…
    let p = Path::new(&safe);
    let (stem, ext) = (p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(), p.extension().map(|x| format!(".{}", x.to_string_lossy())).unwrap_or_default());
    let mut dest = dir.join(&safe);
    let mut n = 2;
    while dest.exists() {
        dest = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    tokio::fs::write(&dest, &body).await?;
    Ok(Json(json!({ "path": dest, "dir": dir })))
}

#[derive(Deserialize)]
struct RevealReq {
    path: String,
}

/// Ouvre le dossier qui contient un fichier enregistré par Ondaria.
async fn desktop_reveal(me: Me, ConnectInfo(addr): ConnectInfo<SocketAddr>, h: HeaderMap, Json(r): Json<RevealReq>) -> R {
    if me.id != "local" && !is_local(&addr, &h) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "réservé à l'ordinateur de la radio".into()));
    }
    let p = Path::new(&r.path);
    let dir = if p.is_dir() { p.to_path_buf() } else { p.parent().map(Path::to_path_buf).unwrap_or_default() };
    if dir.is_dir() {
        crate::open_browser(&dir.to_string_lossy());
    }
    ok()
}

/// Un second lancement d'Ondaria demande de réafficher la fenêtre existante.
async fn desktop_show() -> R {
    #[cfg(feature = "bureau")]
    let shown = crate::desktop::request_show();
    #[cfg(not(feature = "bureau"))]
    let shown = false;
    Ok(Json(json!({ "app": "Ondaria", "shown": shown })))
}

// ------------------------------------------------------------------ Annonce de l'heure

// ------------------------------------------------------------------ Outils embarqués, voix, Studio

async fn tools_status(State(app): S) -> R {
    let d = app.data_dir.clone();
    Ok(Json(json!(blocking(move || crate::tools::status(&d)).await)))
}

async fn tools_install(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Admin)?;
    let d = app.data_dir.clone();
    blocking(move || crate::tools::install(&d, &id)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    ok()
}

async fn tools_remove(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Admin)?;
    let d = app.data_dir.clone();
    blocking(move || crate::tools::uninstall(&d, &id)).await?;
    ok()
}

fn voices_dir_info(d: &std::path::Path) -> Value {
    let cur = crate::tools::voices_dir(d);
    let def = crate::tools::default_voices_dir(d);
    let bytes = crate::tools::dir_size(&cur);
    json!({ "path": cur.to_string_lossy(), "default": def.to_string_lossy(), "custom": cur != def,
            "size_mb": (bytes as f64 / 1e5).round() / 10.0 })
}

async fn voices_dir_get(State(app): S) -> R {
    let d = app.data_dir.clone();
    Ok(Json(blocking(move || voices_dir_info(&d)).await))
}

#[derive(Deserialize)]
struct VoicesDirReq {
    #[serde(default)]
    path: String,
    #[serde(default, rename = "move")]
    move_files: bool,
}

/// Change le dossier des voix (chemin vide = dossier d'Ondaria).
async fn voices_dir_set(State(app): S, me: Me, Json(r): Json<VoicesDirReq>) -> R {
    need(&me, Role::Admin)?;
    let d = app.data_dir.clone();
    let res = blocking(move || {
        let target = if r.path.trim().is_empty() { None } else { Some(crate::tools::expand_home(&r.path)) };
        crate::tools::set_voices_dir(&d, target, r.move_files).map(|rep| {
            let mut v = voices_dir_info(&d);
            v["report"] = json!(rep);
            v
        })
    })
    .await
    .map_err(|e| ApiErr(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    Ok(Json(res))
}

/// Ouvre le dossier des voix dans le gestionnaire de fichiers — seulement
/// depuis cet ordinateur même (pas à travers un tunnel).
async fn voices_dir_open(State(app): S, me: Me, ConnectInfo(addr): ConnectInfo<SocketAddr>, h: HeaderMap) -> R {
    need(&me, Role::Admin)?;
    if !is_local(&addr, &h) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "à ouvrir depuis l'ordinateur d'Ondaria".into()));
    }
    let dir = crate::tools::voices_dir(&app.data_dir);
    let _ = std::fs::create_dir_all(&dir);
    crate::open_browser(&dir.to_string_lossy());
    ok()
}

#[derive(Deserialize)]
struct VoicesQuery {
    /// Relire les listes en ligne tout de suite
    #[serde(default)]
    maj: bool,
}

async fn voices_list(State(app): S, me: Me, Query(q): Query<VoicesQuery>) -> R {
    if q.maj {
        need(&me, Role::Programmer)?;
    }
    let d = app.data_dir.clone();
    let v = blocking(move || crate::tools::catalogue(&d, q.maj)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(v)))
}

async fn voice_install(State(app): S, me: Me, AxPath(key): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    let d = app.data_dir.clone();
    let sp = blocking(move || {
        if crate::voices::handles(&key) {
            return crate::voices::install(&d, &key).map(|_| crate::voices::speakers(&d, &key));
        }
        crate::tools::voice_model(&d, &key).map(|_| crate::tools::voice_speakers(&d, &key))
    })
        .await
        .map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!({ "speakers": sp })))
}

async fn voice_remove(State(app): S, me: Me, AxPath(key): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    if key == crate::tools::DEFAULT_VOICE {
        return Err(ApiErr(StatusCode::BAD_REQUEST, "la voix par défaut est gardée".into()));
    }
    if crate::voices::handles(&key) {
        crate::voices::remove(&app.data_dir, &key)?;
    } else {
        crate::tools::voice_remove(&app.data_dir, &key)?;
    }
    ok()
}

async fn studio_meta(State(app): S) -> R {
    let d = app.data_dir.clone();
    let installed: Vec<Value> = blocking(move || {
        let mut v: Vec<Value> = std::fs::read_dir(crate::tools::voices_dir(&d))
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".onnx").map(String::from))
                    .map(|k| json!({ "key": k, "speakers": crate::tools::voice_speakers(&d, &k) }))
                    .collect()
            })
            .unwrap_or_default();
        for (k, label) in crate::voices::list_installed(&d) {
            v.push(json!({ "key": k, "label": label, "speakers": crate::voices::speakers(&d, &k) }));
        }
        v.sort_by(|a, b| a["key"].as_str().cmp(&b["key"].as_str()));
        v
    })
    .await;
    Ok(Json(json!({
        "styles": crate::audio::synth::STYLES.iter().map(|(id, l, d)| json!({ "id": id, "label": l, "desc": d })).collect::<Vec<_>>(),
        "effects": crate::audio::synth::EFFECTS.iter().map(|(id, l)| json!({ "id": id, "label": l })).collect::<Vec<_>>(),
        "voices": installed,
        "default_voice": crate::tools::DEFAULT_VOICE,
        "piper": crate::tools::piper_path(&app.data_dir).is_some(),
    })))
}

#[derive(Deserialize)]
struct PreviewReq {
    /// « synth:pop », « fx:ding », ou vide pour une voix
    #[serde(default)]
    what: String,
    #[serde(default)]
    variation: u32,
    #[serde(default)]
    text: String,
    #[serde(default)]
    voice: crate::voice::VoiceOpts,
    /// Création complète à écouter avant de l'enregistrer
    #[serde(default)]
    mix: Option<crate::studio::MixOpts>,
}

async fn studio_preview(State(app): S, me: Me, Json(r): Json<PreviewReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let p = blocking(move || match r.mix {
        Some(m) => crate::studio::express(&a, &r.text, &r.voice, &m),
        None => crate::studio::preview(&a, &r.what, r.variation, &r.text, &r.voice),
    })
    .await
    .map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!({ "path": p })))
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
}

/// Écoute dans le navigateur d'un fichier fabriqué par Ondaria (dossier des données seulement).
async fn studio_file(State(app): S, Query(q): Query<FileQuery>, h: HeaderMap) -> Result<Response, ApiErr> {
    let base = std::fs::canonicalize(&app.data_dir)?;
    let p = std::fs::canonicalize(&q.path).map_err(|_| ApiErr(StatusCode::NOT_FOUND, "fichier introuvable".into()))?;
    if !p.starts_with(&base) {
        return Err(ApiErr(StatusCode::FORBIDDEN, "fichier hors du dossier d'Ondaria".into()));
    }
    // (serve_audio refuse tout ce qui n'est pas audio : base de données, jetons…)
    Ok(serve_audio(&p, &h, None).await)
}

async fn studio_usage(State(app): S) -> R {
    let a = app.clone();
    Ok(Json(json!(blocking(move || crate::studio::usage(&a)).await)))
}

async fn studio_clean(State(app): S, me: Me, AxPath(what): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let (n, bytes) = blocking(move || crate::studio::clean(&a, &what)).await?;
    Ok(Json(json!({ "count": n, "bytes": bytes })))
}

async fn studio_refs(State(app): S, AxPath(id): AxPath<String>) -> R {
    let c: crate::studio::Creation = app.db.doc_get_typed(K_CREATIONS, &id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "création introuvable".into()))?;
    let a = app.clone();
    let refs = blocking(move || crate::studio::references(&a, &c.file)).await;
    Ok(Json(json!({ "references": refs })))
}

#[derive(Deserialize)]
struct DeleteCreationReq {
    #[serde(default)]
    with_file: bool,
}

async fn studio_delete(State(app): S, me: Me, AxPath(id): AxPath<String>, Json(r): Json<DeleteCreationReq>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let who = author(&me);
    let bytes = blocking(move || crate::studio::delete_creation(&a, &id, r.with_file, &who)).await?;
    Ok(Json(json!({ "bytes": bytes })))
}

async fn studio_render(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    let who = author(&me);
    let c = blocking(move || crate::studio::render_and_save(&a, &id, &who)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    Ok(Json(json!(c)))
}

#[derive(Deserialize)]
struct ExpressReq {
    text: String,
    #[serde(default)]
    voice: crate::voice::VoiceOpts,
    #[serde(default)]
    mix: crate::studio::MixOpts,
    /// « overlay » (par-dessus, musique baissée), « now », « next »
    #[serde(default)]
    mode: String,
    #[serde(default = "default_duck")]
    duck_db: f32,
}
fn default_duck() -> f32 {
    -14.0
}

async fn studio_express(State(app): S, me: Me, Json(r): Json<ExpressReq>) -> R {
    need(&me, Role::Host)?;
    let a = app.clone();
    let text = r.text.clone();
    let p = blocking(move || crate::studio::express(&a, &r.text, &r.voice, &r.mix)).await.map_err(|e| ApiErr(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    let a = app.clone();
    let ps = p.to_string_lossy().to_string();
    let mut it = blocking(move || {
        let s = a.settings();
        planner::item_from_path(&a, &ps, ItemKind::Voice, "Annonce express", &s)
    })
    .await
    .ok_or_else(|| ApiErr(StatusCode::INTERNAL_SERVER_ERROR, "annonce introuvable".into()))?;
    it.title = text.chars().take(60).collect();
    it.no_crossfade = true;
    match r.mode.as_str() {
        "now" => app.engine.send(Cmd::PlayNow { items: vec![it], fade: 1.0 }),
        "next" => app.engine.send(Cmd::InsertNext(vec![it])),
        _ => app.engine.send(Cmd::Overlay { item: it, duck_db: r.duck_db }),
    }
    Ok(Json(json!({ "path": p })))
}

async fn annonces(State(app): S) -> R {
    let a = app.clone();
    let v = blocking(move || {
        let s = a.settings();
        let slots: Vec<_> = crate::voice::slots(&s.time_announce)
            .into_iter()
            .map(|(h, m)| crate::voice::resolve_slot(&a, &s.time_announce, &s.station_name, h, m))
            .collect();
        json!({ "slots": slots, "etat": a.db.kv_get("annonces.etat").unwrap_or_default(), "dossier_voix": crate::voice::generated_dir(&a) })
    })
    .await;
    Ok(Json(v))
}

async fn annonces_generer(State(app): S, me: Me) -> R {
    need(&me, Role::Programmer)?;
    let a = app.clone();
    std::thread::spawn(move || match crate::voice::generate_all(&a) {
        Ok(n) => a.alert(format!("🗣 {n} annonces de l'heure générées"), false),
        Err(e) => {
            a.db.kv_set("annonces.etat", &format!("✗ {e:#}"));
            a.alert(format!("Annonces de l'heure : {e:#}"), false);
        }
    });
    ok()
}

#[derive(Deserialize)]
struct AnnTest {
    time: String,
}

async fn annonces_test(State(app): S, me: Me, Json(r): Json<AnnTest>) -> R {
    need(&me, Role::Host)?;
    let (h, m) = r.time.split_once(':').and_then(|(h, m)| Some((h.parse::<u8>().ok()?, m.parse::<u8>().ok()?))).ok_or_else(|| ApiErr(StatusCode::BAD_REQUEST, "horaire invalide".into()))?;
    let a = app.clone();
    let it = blocking(move || {
        let s = a.settings();
        let info = crate::voice::resolve_slot(&a, &s.time_announce, &s.station_name, h, m);
        info.file.and_then(|f| item_from_path(&a, &f, ItemKind::Voice, "Annonce de l'heure (essai)", &s))
    })
    .await
    .ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "aucun fichier pour cet horaire : générez la voix ou attribuez un fichier".into()))?;
    let duck = app.settings().time_announce.duck_db.min(0.0);
    app.engine.send(Cmd::Overlay { item: it, duck_db: duck });
    ok()
}

/// Annonce l'heure tout de suite (horaire configuré le plus proche, avant maintenant).
async fn annonces_now(State(app): S, me: Me) -> R {
    use chrono::Timelike;
    let now = chrono::Local::now();
    let s = app.settings();
    let mut mins = s.time_announce.minutes.clone();
    mins.sort();
    let m = mins.iter().rev().find(|&&m| (m as u32) <= now.minute()).copied().unwrap_or(0);
    annonces_test(State(app), me, Json(AnnTest { time: format!("{:02}:{:02}", now.hour(), m) })).await
}

/// Écoute intégrée : flux MP3 continu, lisible par tout lecteur (navigateur, VLC, téléphone…).
async fn listen_stream(State(app): S, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, Query(q): Query<HashMap<String, String>>) -> Response {
    let s = app.settings();
    if !s.server.public_listen {
        let local = s.server.trust_local && is_local(&addr, &headers);
        let tok = q.get("token").cloned().unwrap_or_default();
        let db = app.db.clone();
        let ok_tok = !tok.is_empty() && blocking(move || auth::check(&db, &tok)).await.is_some();
        if !local && !ok_tok {
            return ApiErr(StatusCode::UNAUTHORIZED, "écoute réservée (jeton requis)".into()).into_response();
        }
    }
    let rx = app.listen.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(b) => return Some((Ok::<_, std::io::Error>(b), rx)),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue, // auditeur trop lent : on saute
                Err(_) => return None,
            }
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "audio/mpeg")
        .header(header::CACHE_CONTROL, "no-cache, no-store")
        .header("icy-name", s.station_name.replace(['\r', '\n'], " "))
        .header("icy-br", app.listen.bitrate.to_string())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from_stream(stream))
        .unwrap()
}
