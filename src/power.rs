//! Extinction de l'ordinateur, portable : Linux, macOS et Windows.
//!
//! L'extinction est demandée à la fin d'une fermeture d'antenne planifiée.
//! Un compte à rebours laisse le temps de l'annuler depuis l'interface ; sans
//! action, la machine s'éteint. Elle passe par la commande du système, donc
//! aucun droit particulier n'est requis au-delà de ceux de l'utilisateur qui
//! fait tourner Ondaria.

use crate::app::App;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// Délai d'annulation avant l'extinction, en secondes.
pub const DELAY_S: u64 = 30;

/// Programme l'extinction après un délai annulable. Sans annulation, la
/// machine s'éteint à l'échéance.
pub fn schedule_shutdown(app: Arc<App>) {
    let deadline = chrono::Utc::now().timestamp_millis() + (DELAY_S as i64) * 1000;
    app.shutdown_at.store(deadline, Ordering::SeqCst);
    let gen = app.shutdown_gen.fetch_add(1, Ordering::SeqCst) + 1;
    app.alert(
        format!("🌙 Extinction de l'ordinateur dans {DELAY_S} s — annulable depuis l'interface."),
        false,
    );

    let _ = std::thread::Builder::new()
        .name("extinction".into())
        .spawn(move || {
            while chrono::Utc::now().timestamp_millis() < deadline {
                std::thread::sleep(Duration::from_millis(250));
                if app.shutdown_gen.load(Ordering::SeqCst) != gen {
                    return; // annulée : le compte à rebours est abandonné
                }
            }
            // Dernière vérification : une annulation a pu arriver juste avant.
            if app.shutdown_at.load(Ordering::SeqCst) != deadline {
                return;
            }
            app.shutdown_at.store(0, Ordering::SeqCst);
            app.alert("🌙 Extinction de l'ordinateur…".into(), false);
            tracing::info!("extinction de l'ordinateur demandée");
            if let Err(e) = run() {
                tracing::warn!("extinction impossible : {e}");
                app.alert(
                    format!(
                        "⚠️ Extinction de l'ordinateur impossible : {e}. \
                         Vérifiez que l'utilisateur qui fait tourner Ondaria a le droit d'éteindre la machine."
                    ),
                    false,
                );
            }
        });
}

/// Annule le compte à rebours en cours. Retourne vrai s'il y en avait un.
pub fn cancel_shutdown(app: &App) -> bool {
    let prev = app.shutdown_at.swap(0, Ordering::SeqCst);
    if prev > 0 {
        app.shutdown_gen.fetch_add(1, Ordering::SeqCst);
        true
    } else {
        false
    }
}

fn run() -> std::io::Result<()> {
    let (program, args) = shutdown_command();
    let status = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("la commande {program} a échoué ({status})"),
        ))
    }
}

#[cfg(target_os = "windows")]
fn shutdown_command() -> (&'static str, Vec<String>) {
    ("shutdown", vec!["/s".into(), "/t".into(), "0".into()])
}

#[cfg(target_os = "macos")]
fn shutdown_command() -> (&'static str, Vec<String>) {
    (
        "osascript",
        vec!["-e".into(), "tell application \"System Events\" to shut down".into()],
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
fn shutdown_command() -> (&'static str, Vec<String>) {
    // systemctl couvre la plupart des distributions ; shutdown/poweroff en secours.
    (
        "sh",
        vec![
            "-c".into(),
            "systemctl poweroff 2>/dev/null || shutdown -h now 2>/dev/null || poweroff".into(),
        ],
    )
}
