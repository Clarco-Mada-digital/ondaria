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
        .route("/mic", post(mic))
        .route("/devices/inputs", get(|| async { Json(json!(crate::audio::mic::list_inputs())) }))
        .route("/player/play", post(play))
        .route("/player/overlay", post(overlay))
        .route("/player/stop_overlays", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::StopOverlays); ok() }))
        .route("/queue/clear", post(|State(a): S, me: Me| async move { need(&me, Role::Host)?; a.engine.send(Cmd::Clear); ok() }))
        .route("/queue/remove", post(queue_remove))
        .route("/queue/move", post(queue_move))
        .route("/queue/fill", post(queue_fill))
        // bibliothèque
        .route("/tracks", get(tracks))
        .route("/tracks/{id}", patch(track_patch))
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
        .route("/forecast", get(forecast))
        .route("/log", get(play_log))
        .route("/report/campaign/{id}", get(campaign_report))
        // diffusion
        .route("/streams/test", post(stream_test))
        .route("/devices", get(|| async { Json(json!(crate::audio::output::list_devices())) }))
        // accès
        .route("/tokens", get(tokens_list).post(tokens_create))
        .route("/tokens/{id}", delete(tokens_delete))
        .route("/access", get(access))
        .route("/backup", get(backup))
        .route("/desktop/show", post(desktop_show))
        .route("/annonces", get(annonces))
        .route("/annonces/generer", post(annonces_generer))
        .route("/annonces/test", post(annonces_test))
        .route("/annonces/maintenant", post(annonces_now))
        .fallback(|| async { ApiErr(StatusCode::NOT_FOUND, "adresse d'API inconnue".into()) })
        .layer(middleware::from_fn_with_state(app.clone(), auth_mw));

    Router::new()
        .nest("/api", api)
        .route("/public/nowplaying.json", get(public_nowplaying))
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
        "listeners": app.listen.listeners(),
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
    blocking(move || a.set_on_air(r.on, &name)).await;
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
        _ => app.engine.send(Cmd::Enqueue(vec![it])),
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
        let wh = "WHERE (lower(title) LIKE ?1 OR lower(artist) LIKE ?1 OR lower(album) LIKE ?1 OR lower(path) LIKE ?1)
                  AND (?2='' OR category=?2) AND (?3='' OR folder_id=?3) AND (?4=0 OR missing=1)";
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
                "SELECT COUNT(*), SUM(analyzed>0), SUM(missing), COALESCE(SUM(duration),0) FROM tracks",
                [],
                |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0), r.get::<_, Option<i64>>(2)?.unwrap_or(0), r.get(3)?)),
            )?;
            let mut st = c.prepare("SELECT category, COUNT(*) FROM tracks WHERE missing=0 GROUP BY category ORDER BY 2 DESC")?;
            let cats: Vec<Value> = st
                .query_map([], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)? })))?
                .filter_map(|x| x.ok())
                .collect();
            Ok(json!({ "total": total, "analyzed": analyzed, "missing": missing, "duration": dur, "categories": cats }))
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
    let dir: PathBuf = if let Some(id) = q.target.strip_prefix("folder:") {
        let f: Folder = app.db.doc_get_typed(K_FOLDERS, id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "dossier inconnu".into()))?;
        PathBuf::from(f.path)
    } else if let Some(id) = q.target.strip_prefix("source:") {
        let s: Source = app.db.doc_get_typed(K_SOURCES, id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "source inconnue".into()))?;
        crate::rules::source_dir(&app.data_dir, &s)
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
            let _ = library::ensure_file(&a.db, Path::new(&p), None);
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
        _ => Role::Programmer,
    }
}

async fn doc_list(State(app): S, AxPath(kind): AxPath<String>) -> R {
    check_kind(&kind)?;
    let mut v = app.db.doc_list(&kind)?;
    if kind == K_SOURCES {
        // état du cache pour les sources distantes
        for d in v.iter_mut() {
            if let Some(id) = d.get("id").and_then(|x| x.as_str()) {
                if let Some(st) = app.db.kv_get(&format!("remote:{id}")).and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
                    d["remote_status"] = st;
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
    app.db.doc_put(&kind, &id, &v, &author(&me))?;
    after_change(&app, &kind);
    Ok(Json(v))
}

async fn doc_delete(State(app): S, me: Me, AxPath((kind, id)): AxPath<(String, String)>) -> R {
    check_kind(&kind)?;
    need(&me, kind_role(&kind))?;
    app.db.doc_delete(&kind, &id, &author(&me))?;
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
    app.save_settings(s.clone(), &author(&me))?;
    Ok(Json(json!(s)))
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
        let day = q
            .date
            .and_then(|d| chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok())
            .unwrap_or_else(|| chrono::Local::now().date_naive());
        let r = crate::rules::resolve(&a.db, &a.data_dir, &src, day, false);
        let dir = crate::rules::source_dir(&a.data_dir, &src);
        let mut files: Vec<String> = crate::rules::list_files(&dir, src.recursive)
            .into_iter()
            .map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
            .collect();
        files.sort();
        // les 7 prochains jours, pour les sources par date
        let week: Vec<Value> = (0..7)
            .map(|k| {
                let d = day + chrono::Duration::days(k);
                let r = crate::rules::resolve(&a.db, &a.data_dir, &src, d, false);
                json!({ "date": d.to_string(), "ok": r.ok, "reason": r.reason, "files": r.files })
            })
            .collect();
        json!({ "resolution": r, "dir": dir, "files": files, "week": week })
    })
    .await;
    Ok(Json(v))
}

async fn source_refresh(State(app): S, me: Me, AxPath(id): AxPath<String>) -> R {
    need(&me, Role::Programmer)?;
    let src: Source = app.db.doc_get_typed(K_SOURCES, &id).ok_or_else(|| ApiErr(StatusCode::NOT_FOUND, "source inconnue".into()))?;
    let a = app.clone();
    let r = blocking(move || crate::remote::refresh(&a, &src).map_err(|e| format!("{e:#}"))).await;
    match r {
        Ok(n) => Ok(Json(json!({ "new": n }))),
        Err(e) => Err(ApiErr(StatusCode::BAD_GATEWAY, e)),
    }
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
    if s.server.listen_all {
        if let Some(ip) = local_ip() {
            v.push(format!("http://{ip}:{port}"));
        }
    }
    v.push(format!("http://127.0.0.1:{port}"));
    v
}

pub fn local_ip() -> Option<std::net::IpAddr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.168.1.1:80").or_else(|_| sock.connect("10.0.0.1:80")).ok()?;
    sock.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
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

async fn tokens_create(State(app): S, me: Me, Json(r): Json<TokenReq>) -> R {
    need(&me, Role::Admin)?;
    let (info, tok) = auth::create(&app.db, r.name.trim(), r.role)?;
    let links: Vec<Value> = base_urls(&app)
        .into_iter()
        .map(|b| {
            let l = format!("{b}/#/connexion?t={tok}");
            json!({ "url": l, "qr": qr_svg(&l) })
        })
        .collect();
    Ok(Json(json!({ "info": info, "token": tok, "links": links })))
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

/// Un second lancement d'Ondaria demande de réafficher la fenêtre existante.
async fn desktop_show() -> R {
    #[cfg(feature = "bureau")]
    let shown = crate::desktop::request_show();
    #[cfg(not(feature = "bureau"))]
    let shown = false;
    Ok(Json(json!({ "app": "Ondaria", "shown": shown })))
}

// ------------------------------------------------------------------ Annonce de l'heure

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
