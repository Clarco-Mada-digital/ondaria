//! Pont public : donne à Ondaria une adresse https accessible depuis Internet,
//! sans ouvrir de port ni toucher à la box. Il s'appuie sur `cloudflared`
//! (tunnel rapide Cloudflare, gratuit et sans compte), téléchargé au premier
//! usage puis lancé en tâche de fond. Les jetons d'accès existants continuent
//! de protéger l'interface : le pont ne fait que rendre l'adresse joignable.

use crate::app::App;
use serde::Serialize;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

#[derive(Serialize, Clone, Default)]
pub struct TunnelStatus {
    pub running: bool,
    pub url: String,
    pub message: String,
    pub started_at: String,
}

static STATUS: OnceLock<Mutex<TunnelStatus>> = OnceLock::new();
static CHILD: OnceLock<Mutex<Option<Child>>> = OnceLock::new();

fn status() -> &'static Mutex<TunnelStatus> {
    STATUS.get_or_init(|| Mutex::new(TunnelStatus::default()))
}

fn child() -> &'static Mutex<Option<Child>> {
    CHILD.get_or_init(|| Mutex::new(None))
}

pub fn state() -> TunnelStatus {
    status().lock().map(|s| s.clone()).unwrap_or_default()
}

/// Ouvre le pont. Le téléchargement éventuel de cloudflared peut prendre
/// quelques dizaines de secondes ; l'URL définitive arrive ensuite dans l'état.
pub fn start(app: &App) -> Result<(), String> {
    {
        let mut st = status().lock().map_err(|_| "état du pont indisponible".to_string())?;
        if st.running {
            return Err("un pont est déjà ouvert".into());
        }
        st.message = "Préparation du pont…".into();
        st.url.clear();
    }
    let bin = ensure_binary(&app.data_dir).map_err(|e| {
        set_message(&format!("⚠️ {e:#}"));
        format!("{e:#}")
    })?;

    let port = app.settings().server.port;
    let mut cmd = Command::new(&bin);
    cmd.arg("tunnel")
        .arg("--url")
        .arg(format!("http://127.0.0.1:{port}"))
        .arg("--no-autoupdate")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // pas de fenêtre de console
    }
    let mut proc = cmd.spawn().map_err(|e| {
        let msg = format!("lancement de cloudflared impossible : {e}");
        set_message(&format!("⚠️ {msg}"));
        msg
    })?;

    let stderr = proc.stderr.take();
    {
        let mut guard = child().lock().map_err(|_| "pont indisponible".to_string())?;
        *guard = Some(proc);
    }
    if let Ok(mut st) = status().lock() {
        st.running = true;
        st.message = "Connexion à Cloudflare…".into();
        st.started_at = crate::db::now_str();
    }
    tracing::info!("pont public : ouverture sur le port {port}");

    // Lit la sortie de cloudflared pour récupérer l'adresse publique.
    if let Some(err) = stderr {
        std::thread::Builder::new()
            .name("pont-lecture".into())
            .spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    tracing::debug!("cloudflared : {line}");
                    if let Some(url) = find_url(&line) {
                        if let Ok(mut st) = status().lock() {
                            st.url = url.clone();
                            st.message = "Pont ouvert".into();
                        }
                        tracing::info!("pont public : {url}");
                    }
                }
            })
            .ok();
    }

    // Surveille la fin du processus pour refléter l'état réel.
    std::thread::Builder::new()
        .name("pont-veille".into())
        .spawn(|| loop {
            std::thread::sleep(Duration::from_secs(1));
            let mut guard = match child().lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let Some(p) = guard.as_mut() else { return };
            match p.try_wait() {
                Ok(Some(_)) => {
                    *guard = None;
                    drop(guard);
                    if let Ok(mut st) = status().lock() {
                        st.running = false;
                        st.url.clear();
                        st.message = "Pont fermé".into();
                    }
                    return;
                }
                Ok(None) => {}
                Err(_) => return,
            }
        })
        .ok();

    Ok(())
}

/// Ferme le pont. Retourne vrai si un pont était ouvert.
pub fn stop() -> bool {
    let was_running = status().lock().map(|s| s.running).unwrap_or(false);
    {
        let mut guard = match child().lock() {
            Ok(g) => g,
            Err(_) => return was_running,
        };
        if let Some(mut p) = guard.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
    }
    if let Ok(mut st) = status().lock() {
        st.running = false;
        st.url.clear();
        st.message = "Pont fermé".into();
    }
    was_running
}

fn set_message(msg: &str) {
    if let Ok(mut st) = status().lock() {
        st.message = msg.to_string();
        st.running = false;
        st.url.clear();
    }
}

fn find_url(line: &str) -> Option<String> {
    let i = line.find("https://")?;
    let rest = &line[i..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '|' || c == '\r')
        .unwrap_or(rest.len());
    let url = rest[..end].trim_end_matches(['.', ',', ')']).to_string();
    url.contains("trycloudflare.com").then_some(url)
}

fn ensure_binary(data_dir: &Path) -> anyhow::Result<PathBuf> {
    if let Some(p) = in_path("cloudflared") {
        return Ok(p);
    }
    let dir = data_dir.join("outils");
    std::fs::create_dir_all(&dir)?;
    let exe = if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" };
    let local = dir.join(exe);
    if local.is_file() {
        return Ok(local);
    }

    let asset = asset_name()
        .ok_or_else(|| anyhow::anyhow!("cloudflared n'est pas disponible pour cette plateforme : installez-le manuellement"))?;
    let url = format!("https://github.com/cloudflare/cloudflared/releases/latest/download/{asset}");
    tracing::info!("téléchargement de cloudflared ({asset})");
    let tmp = dir.join(format!("{asset}.part"));
    crate::remote::download(&url, &tmp)?;

    if asset.ends_with(".tgz") {
        let st = Command::new("tar")
            .arg("-xzf")
            .arg(&tmp)
            .arg("-C")
            .arg(&dir)
            .status()
            .map_err(|e| anyhow::anyhow!("décompression de cloudflared impossible : {e}"))?;
        let _ = std::fs::remove_file(&tmp);
        if !st.success() || !local.is_file() {
            anyhow::bail!("l'archive cloudflared n'a pas pu être extraite");
        }
    } else {
        std::fs::rename(&tmp, &local)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&local, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(local)
}

fn in_path(cmd: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{cmd}.exe") } else { cmd.to_string() };
    std::env::var_os("PATH")
        .and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(&exe)).find(|p| p.is_file()))
}

fn asset_name() -> Option<&'static str> {
    if cfg!(windows) {
        Some("cloudflared-windows-amd64.exe")
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            Some("cloudflared-darwin-arm64.tgz")
        } else {
            Some("cloudflared-darwin-amd64.tgz")
        }
    } else if cfg!(all(unix, target_arch = "aarch64")) {
        Some("cloudflared-linux-arm64")
    } else if cfg!(all(unix, target_arch = "arm")) {
        Some("cloudflared-linux-arm")
    } else if cfg!(unix) {
        Some("cloudflared-linux-amd64")
    } else {
        None
    }
}
