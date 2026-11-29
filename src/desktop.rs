//! Fenêtre d'application native. Elle affiche l'interface avec le moteur web
//! du système (WebKitGTK sous Linux, WebView2 sous Windows, WKWebView sous
//! macOS) : pas de navigateur à ouvrir, et presque aucune mémoire en plus.
//!
//! Fermer la fenêtre propose de laisser la radio tourner en arrière-plan.
//! Relancer Ondaria fait alors simplement réapparaître la fenêtre.

use std::sync::OnceLock;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::{Icon, WindowBuilder};
use wry::WebViewBuilder;

#[derive(Debug)]
pub enum UserEvent {
    Show,
    Hide,
    Quit,
}

/// Permet au serveur web (« réouvre la fenêtre ») de parler à la fenêtre.
static PROXY: OnceLock<parking_lot::Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();

pub fn request_show() -> bool {
    match PROXY.get() {
        Some(p) => p.lock().send_event(UserEvent::Show).is_ok(),
        None => false,
    }
}

/// Icône dessinée au démarrage : une onde ambre sur fond encre.
fn icon() -> Option<Icon> {
    let n = 64usize;
    let mut px = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let i = (y * n + x) * 4;
            // carré arrondi
            let (dx, dy) = ((x as f32 - 31.5).abs() - 18.0, (y as f32 - 31.5).abs() - 18.0);
            let d = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt() - 13.5;
            if d > 0.5 {
                continue;
            }
            px[i..i + 4].copy_from_slice(&[0x14, 0x11, 0x0d, 255]);
            // onde
            let t = (x as f32 - 8.0) / 48.0;
            if (0.0..=1.0).contains(&t) {
                let wave = 32.0 - (t * std::f32::consts::PI * 3.0).sin() * 12.0 * (1.0 - (t - 0.5).abs());
                if (y as f32 - wave).abs() < 2.6 {
                    px[i..i + 4].copy_from_slice(&[0xe8, 0xa3, 0x3d, 255]);
                }
            }
        }
    }
    Icon::from_rgba(px, n as u32, n as u32).ok()
}

/// Ouvre la fenêtre et bloque jusqu'à la fermeture définitive.
/// `on_quit` est appelé quand l'utilisateur arrête vraiment Ondaria.
pub fn run(url: String, title: String) -> anyhow::Result<()> {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let _ = PROXY.set(parking_lot::Mutex::new(proxy.clone()));

    let window = WindowBuilder::new()
        .with_title(title)
        .with_inner_size(tao::dpi::LogicalSize::new(1360.0, 860.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(420.0, 560.0))
        .with_window_icon(icon())
        .build(&event_loop)?;

    let ipc_proxy = proxy.clone();
    let builder = WebViewBuilder::new()
        .with_url(&url)
        .with_background_color((0x14, 0x11, 0x0d, 255))
        .with_devtools(cfg!(debug_assertions))
        // L'interface sait qu'elle est dans l'application de bureau
        .with_initialization_script("window.ondariaDesktop = { send: (m) => window.ipc.postMessage(m) };")
        .with_ipc_handler(move |req| {
            let ev = match req.body().as_str() {
                "hide" => UserEvent::Hide,
                "quit" => UserEvent::Quit,
                _ => return,
            };
            let _ = ipc_proxy.send_event(ev);
        })
        // Les liens externes (aide, écoute du flux…) s'ouvrent dans le navigateur
        .with_navigation_handler({
            let base = url.split("/#").next().unwrap_or(&url).to_string();
            move |target| {
                if target.starts_with(&base) || target.starts_with("about:") || target.starts_with("data:") {
                    true
                } else {
                    crate::open_browser(&target);
                    false
                }
            }
        })
        .with_new_window_req_handler(|target, _| {
            crate::open_browser(&target);
            wry::NewWindowResponse::Deny
        });

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    let webview = builder.build(&window)?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().ok_or_else(|| anyhow::anyhow!("fenêtre GTK indisponible"))?;
        builder.build_gtk(vbox)?
    };

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                // L'interface demande : arrière-plan ou arrêt complet ?
                let asked = webview
                    .evaluate_script("window.ondariaCloseRequest ? window.ondariaCloseRequest() : window.ipc.postMessage('quit')")
                    .is_ok();
                if !asked {
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::UserEvent(UserEvent::Show) => {
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
            }
            Event::UserEvent(UserEvent::Hide) => {
                window.set_visible(false);
                tracing::info!("fenêtre masquée — la radio continue (relancez Ondaria pour la rouvrir)");
            }
            Event::UserEvent(UserEvent::Quit) => {
                *control_flow = ControlFlow::Exit;
            }
            _ => {}
        }
    });
}
