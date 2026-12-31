#![cfg_attr(all(windows, feature = "bureau", not(debug_assertions)), windows_subsystem = "windows")]
//! Ondaria — automate de diffusion radio.
//!
//! Le moteur tourne en continu ; l'interface (navigateur ou téléphone) s'y
//! connecte. Fermer l'interface ne coupe jamais l'antenne.

mod app;
mod audio;
mod auth;
mod bulletin;
mod dashboard;
mod db;
#[cfg(feature = "bureau")]
mod desktop;
mod library;
mod links;
mod live;
mod malagasy;
mod online;
mod messages;
mod models;
mod planner;
mod podcast;
mod power;
mod rds;
mod recorder;
mod remote;
mod reports;
mod rules;
mod safety;
mod server;
mod stream;
mod telegram;
mod transcribe;
mod tunnel;
mod update;
mod studio;
mod tools;
mod voice;
mod voices;
mod voicetrack;
mod weather;

use anyhow::{Context, Result};
use models::*;
use std::path::PathBuf;

struct Args {
    data: Option<PathBuf>,
    port: Option<u16>,
    open_browser: bool,
    browser: bool,
    print_token: bool,
}

fn parse_args() -> Args {
    let mut a = Args { data: None, port: None, open_browser: true, browser: false, print_token: false };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--data" | "-d" => {
                a.data = it.next().map(|d| {
                    // AppImage : le lanceur change de dossier, on garde le chemin d'origine
                    let p = PathBuf::from(d);
                    match std::env::var_os("ONDARIA_CWD") {
                        Some(cwd) if p.is_relative() => PathBuf::from(cwd).join(p),
                        _ => p,
                    }
                })
            }
            "--port" | "-p" => a.port = it.next().and_then(|p| p.parse().ok()),
            "--no-browser" | "--serveur" | "--headless" => a.open_browser = false,
            "--token" => a.print_token = true,
            "--navigateur" | "--browser" => a.browser = true,
            "--version" | "-V" => {
                println!("Ondaria {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "Ondaria {} — automate de diffusion radio\n\n\
                     Options :\n  --data <dossier>   dossier des données (par défaut : dossier utilisateur)\n  \
                     --port <port>      port de l'interface web (7380)\n  --navigateur       interface dans le navigateur au lieu de la fenêtre\n  --serveur          sans écran (serveur, service système)\n  \
                     --token            afficher le lien d'accès administrateur\n",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            _ => {}
        }
    }
    a
}

/// Mode portable : un fichier « ondaria.portable » à côté du programme
/// → toutes les données restent dans ./ondaria-data (clé USB, etc.).
fn data_dir(arg: Option<PathBuf>) -> PathBuf {
    if let Some(d) = arg {
        return d;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if dir.join("ondaria.portable").exists() {
                return dir.join("ondaria-data");
            }
        }
    }
    dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Ondaria")
}

pub(crate) fn open_browser(url: &str) {
    #[cfg(target_os = "linux")]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let r: std::io::Result<()> = Ok(());
    if let Err(e) = r {
        tracing::info!("ouvrez {url} dans votre navigateur ({e})");
    }
}

fn first_run(db: &db::Db) -> Result<()> {
    if db.doc_get(K_SETTINGS, "main")?.is_some() {
        return Ok(());
    }
    tracing::info!("premier démarrage : création de la configuration de base");
    db.doc_put_typed(K_SETTINGS, "main", &Settings::default(), "installation")?;
    let cats = [
        ("Musique", "#e8a33d", ItemKind::Music),
        ("Jingles", "#5fb7a5", ItemKind::Jingle),
        ("Pubs", "#d0574f", ItemKind::Spot),
        ("Émissions", "#8f7ad8", ItemKind::Show),
    ];
    for (name, color, kind) in cats {
        let id = db::new_id();
        db.doc_put_typed(K_CATEGORIES, &id, &Category { id: id.clone(), name: name.into(), color: color.into(), kind }, "installation")?;
    }
    // Une horloge de base : 3 titres, un jingle
    let cid = db::new_id();
    let clock = Clock {
        id: cid.clone(),
        name: "Rotation standard".into(),
        color: "#e8a33d".into(),
        items: vec![
            ClockItem::Category { category: "Jingles".into(), count: 1 }.into(),
            ClockItem::Category { category: "Musique".into(), count: 3 }.into(),
        ],
    };
    db.doc_put_typed(K_CLOCKS, &cid, &clock, "installation")?;
    let mut s = Settings::default();
    s.default_clock = Some(cid);
    db.doc_put_typed(K_SETTINGS, "main", &s, "installation")?;
    Ok(())
}

/// Une instance tourne-t-elle déjà ? On lui demande de réafficher sa fenêtre.
/// Retourne None si personne n'écoute, Some(true) si la fenêtre a été réaffichée.
fn ask_existing(port: u16) -> Option<bool> {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(800)).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(3))).ok();
    s.write_all(b"POST /api/desktop/show HTTP/1.0\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n").ok()?;
    let mut buf = String::new();
    let _ = s.read_to_string(&mut buf);
    if !buf.contains("Ondaria") {
        return None; // un autre programme utilise ce port
    }
    Some(buf.contains("\"shown\":true"))
}

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    /// Fenêtre d'application (par défaut)
    Desktop,
    /// Interface dans le navigateur
    Browser,
    /// Serveur sans écran
    Server,
}

fn init_logging(dir: &std::path::Path) {
    use tracing_subscriber::fmt::writer::MakeWriterExt;
    let log = dir.join("ondaria.log");
    // On repart d'un fichier neuf au-delà de 5 Mo
    if std::fs::metadata(&log).map(|m| m.len() > 5_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&log, dir.join("ondaria.log.1"));
    }
    let file = std::fs::OpenOptions::new().create(true).append(true).open(&log);
    let filter = || tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "ondaria=info,warn".into());
    match file {
        Ok(f) => tracing_subscriber::fmt()
            .with_env_filter(filter())
            .with_target(false)
            .with_ansi(false)
            .with_writer(std::io::stdout.and(std::sync::Mutex::new(f)))
            .init(),
        Err(_) => tracing_subscriber::fmt().with_env_filter(filter()).with_target(false).init(),
    }
    // Une erreur fatale dans un fil (moteur, programmateur…) est écrite dans le
    // journal : sans cela, elle ne laisserait aucune trace dans ondaria.log.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let th = std::thread::current();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        tracing::error!("ERREUR FATALE dans « {} » : {msg} ({at})", th.name().unwrap_or("?"));
        default_hook(info);
    }));
}

fn main() -> Result<()> {
    // Calcul d'une voix dans un programme à part (voir voices.rs)
    let mut it = std::env::args_os().skip(1);
    if it.next().is_some_and(|a| a == "--synthese") {
        return voices::run_child(std::path::Path::new(&it.next().context("--synthese : fichier manquant")?));
    }
    let args = parse_args();
    let dir = data_dir(args.data.clone());
    std::fs::create_dir_all(&dir).with_context(|| format!("création de {}", dir.display()))?;
    live::init(dir.clone());
    init_logging(&dir);

    let mode = if !args.open_browser {
        Mode::Server
    } else if args.browser || !cfg!(feature = "bureau") {
        Mode::Browser
    } else {
        Mode::Desktop
    };

    let db = db::Db::open(&dir.join("ondaria.db"))?;
    first_run(&db)?;
    let mut settings: Settings = db.doc_get_typed(K_SETTINGS, "main").unwrap_or_default();
    // Une fois : l'ancien rythme par défaut des sources distantes (toutes les
    // 60 min, souvent trop pour une émission hebdomadaire) devient « automatique ».
    if db.kv_get("migration:sources-auto").is_none() {
        if settings.remote_refresh_min == 60 {
            settings.remote_refresh_min = 0;
            db.doc_put_typed(K_SETTINGS, "main", &settings, "mise à jour")?;
        }
        db.kv_set("migration:sources-auto", "1");
    }
    if let Some(p) = args.port {
        settings.server.port = p;
    }
    let port = settings.server.port;
    let ui_url = format!("http://127.0.0.1:{port}/");

    // Juste après une mise à jour : l'ancienne version libère le port
    update::wait_after_update(port);
    // Déjà lancé ? On réaffiche la fenêtre existante au lieu de lancer une deuxième radio.
    if let Some(shown) = ask_existing(port) {
        tracing::info!("Ondaria est déjà en marche sur le port {port}");
        match mode {
            Mode::Server => anyhow::bail!("Ondaria est déjà en marche sur le port {port}"),
            Mode::Browser => open_browser(&ui_url),
            Mode::Desktop if shown => {}
            #[cfg(feature = "bureau")]
            Mode::Desktop => desktop::run(ui_url, settings.station_name.clone())?,
            #[cfg(not(feature = "bureau"))]
            Mode::Desktop => open_browser(&ui_url),
        }
        return Ok(());
    }

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("ondaria").build()?;
    let token = auth::local_admin_token(&db, &dir)?;
    let server = rt.block_on(start_station(&db, &dir, &settings))?;

    println!();
    println!("  ┌──────────────────────────────────────────────┐");
    println!("  │  ONDARIA {:<8}  ● l'antenne est en marche  │", env!("CARGO_PKG_VERSION"));
    println!("  └──────────────────────────────────────────────┘");
    println!("  Données    : {}", dir.display());
    println!("  Sur ce PC  : {ui_url}   (aucun jeton nécessaire)");
    if let Some(ip) = server::local_ip().filter(|_| settings.server.listen_all) {
        println!("  Réseau     : http://{ip}:{port}   (avec un lien créé dans « Accès distant »)");
    }
    if args.print_token {
        println!("  Lien administrateur : http://127.0.0.1:{port}/#/connexion?t={token}");
    }
    println!();

    match mode {
        Mode::Server | Mode::Browser => {
            if mode == Mode::Browser {
                open_browser(&ui_url);
            }
            rt.block_on(async {
                tokio::select! {
                    r = server => r,
                    _ = tokio::signal::ctrl_c() => {
                        tracing::info!("arrêt demandé — l'état de l'antenne est sauvegardé");
                        Ok(())
                    }
                }
            })?;
        }
        Mode::Desktop => {
            rt.spawn(async move {
                if let Err(e) = server.await {
                    tracing::error!("serveur : {e}");
                }
            });
            #[cfg(feature = "bureau")]
            desktop::run(ui_url, settings.station_name.clone())?;
        }
    }
    // Ne jamais laisser un pont public ouvert derrière soi.
    tunnel::stop();
    Ok(())
}

/// Démarre toute la station (moteur, programmateur, diffusion…) et retourne
/// la tâche du serveur web, prête à être lancée.
async fn start_station(
    db: &db::Db,
    dir: &std::path::Path,
    settings: &Settings,
) -> Result<impl std::future::Future<Output = Result<()>> + Send + 'static> {
    let engine = audio::engine::start(settings.sample_rate.clamp(22050, 96000), settings.crossfade, settings.master_gain_db);
    let streams = stream::StreamManager::new(engine.clone());
    let app = app::App::new(db.clone(), dir.to_path_buf(), engine.clone(), streams, settings.clone());
    app.apply_settings(settings);
    app.apply_streams();

    audio::output::start(engine.clone(), settings.output_device.clone(), app.local_output.clone(), app.monitor.clone());
    audio::mic::start(engine.mic.clone(), engine.sample_rate);
    {
        let a = app.clone();
        library::start_analyzer(db.clone(), app.analyzer_flag(), move |id, r| {
            a.engine.send(audio::engine::Cmd::Refresh { track_id: id, duration: r.duration, cue_in: r.cue_in, cue_out: r.cue_out, mix_point: r.mix_point })
        });
    }
    app::spawn_logger(app.clone());
    app::spawn_resume_saver(app.clone());
    app::spawn_scanner(app.clone());
    app::spawn_stream_alerts(app.clone());
    remote::spawn(app.clone());
    update::spawn(app.clone());
    recorder::spawn_logger(app.clone());
    telegram::spawn(app.clone());
    weather::spawn(app.clone());
    bulletin::spawn(app.clone());
    reports::spawn(app.clone());
    safety::spawn(app.clone());
    dashboard::spawn(app.clone());
    rds::spawn(app.clone());
    transcribe::spawn(app.clone());
    app::resume(&app);
    tokio::spawn(planner::Planner::new(app.clone()).run());

    let host = if settings.server.listen_all { "0.0.0.0" } else { "127.0.0.1" };
    let addr = format!("{host}:{}", settings.server.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("le port {} est déjà utilisé par un autre programme", settings.server.port))?;
    let router = server::router(app);
    Ok(async move {
        axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
        Ok(())
    })
}
