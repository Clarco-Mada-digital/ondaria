//! Mises à jour : Ondaria regarde régulièrement s'il existe une nouvelle version
//! sur GitHub, montre ses notes de version, et peut s'installer tout seul
//! (de préférence à une heure creuse, car le redémarrage coupe l'antenne
//! quelques secondes ; la lecture reprend là où elle était).
//!
//! Selon la façon dont Ondaria a été installé :
//! - archive portable (.zip, .tar.gz) ou AppImage : remplacé sur place, puis redémarré ;
//! - installateur Windows (.msi) : le nouvel installateur est lancé ;
//! - paquet Linux (.deb, .rpm), Flatpak, macOS (.dmg) : le fichier est
//!   téléchargé et proposé ; l'installation se fait avec les outils du système.

use crate::app::App;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const REPO: &str = "Clarco-Mada-digital/ondaria";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// « sha256:… », publiée par GitHub
    #[serde(default)]
    pub digest: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct UpdateState {
    pub current: String,
    pub latest: String,
    pub available: bool,
    pub notes: String,
    pub published_at: String,
    pub page: String,
    /// « portable », « appimage », « msi », « deb », « rpm », « flatpak », « macos », « dev »
    pub install_kind: String,
    /// Peut s'installer tout seul (sinon : téléchargement proposé)
    pub can_self_install: bool,
    pub asset: Option<Asset>,
    pub checked_at: String,
    pub error: String,
    /// Étape en cours : « », « téléchargement… », « installation… », « redémarrage… »
    pub progress: String,
    /// Fichier téléchargé (installation manuelle)
    pub downloaded: String,
}

/// « 1.2.10 » > « 1.2.9 » ; les préversions (« 1.3.0-beta ») passent avant la version finale.
pub fn newer(a: &str, b: &str) -> bool {
    fn parse(v: &str) -> (Vec<u64>, bool) {
        let v = v.trim().trim_start_matches('v');
        let (main, pre) = v.split_once('-').map(|(m, p)| (m, !p.is_empty())).unwrap_or((v, false));
        (main.split('.').map(|x| x.parse().unwrap_or(0)).collect(), pre)
    }
    let (va, pa) = parse(a);
    let (vb, pb) = parse(b);
    for i in 0..va.len().max(vb.len()) {
        let (x, y) = (va.get(i).copied().unwrap_or(0), vb.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    !pa && pb
}

fn exe() -> PathBuf {
    std::env::current_exe().and_then(|p| p.canonicalize()).unwrap_or_default()
}

/// Comment Ondaria a-t-il été installé ?
pub fn install_kind() -> String {
    let e = exe();
    let s = e.to_string_lossy().to_lowercase();
    if std::env::var_os("FLATPAK_ID").is_some() || s.starts_with("/app/") {
        return "flatpak".into();
    }
    if std::env::var_os("APPIMAGE").is_some() {
        return "appimage".into();
    }
    if s.contains("/target/debug/") || s.contains("/target/release/") || s.contains("\\target\\") {
        return "dev".into();
    }
    if cfg!(windows) {
        if s.contains("program files") || s.contains("\\programdata\\") {
            return "msi".into();
        }
        return "portable".into();
    }
    if cfg!(target_os = "macos") {
        return if s.contains(".app/contents/macos") { "macos".into() } else { "portable".into() };
    }
    if s.starts_with("/usr/") || s.starts_with("/opt/") {
        if Path::new("/usr/bin/rpm").exists() && !Path::new("/usr/bin/dpkg").exists() {
            return "rpm".into();
        }
        return "deb".into();
    }
    "portable".into()
}

fn arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x86_64"
    }
}

/// Le fichier de la release qui correspond à ce système et à ce type d'installation.
fn pick_asset(kind: &str, assets: &[Asset]) -> Option<Asset> {
    let a = arch();
    let deb_arch = if a == "aarch64" { "arm64" } else { "amd64" };
    let want: Vec<String> = match kind {
        "msi" => vec![".msi".into()],
        "appimage" => vec![".appimage".into()],
        "deb" => vec![format!("{deb_arch}.deb"), ".deb".into()],
        "rpm" => vec![format!("{a}.rpm"), ".rpm".into()],
        "flatpak" => vec![".flatpak".into()],
        "macos" => vec![format!("macos-{a}.dmg"), ".dmg".into()],
        _ if cfg!(windows) => vec![format!("windows-{a}.zip"), "windows".into()],
        _ if cfg!(target_os = "macos") => vec![format!("macos-{a}.tar.gz")],
        _ => vec![format!("linux-{a}.tar.gz")],
    };
    for w in &want {
        if let Some(x) = assets.iter().find(|x| x.name.to_lowercase().ends_with(w.as_str()) || (w == "windows" && x.name.to_lowercase().contains(w.as_str()) && x.name.ends_with(".zip"))) {
            return Some(x.clone());
        }
    }
    None
}

fn http_get(url: &str) -> Result<ureq::Response> {
    ureq::get(url)
        .set("User-Agent", "Ondaria-mise-a-jour")
        .set("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30))
        .call()
        .with_context(|| format!("GitHub injoignable ({url})"))
}

fn load(app: &App) -> UpdateState {
    app.db.kv_get("update.etat").and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn store(app: &App, st: &UpdateState) {
    app.db.kv_set("update.etat", &serde_json::to_string(st).unwrap_or_default());
}

pub fn state(app: &App) -> UpdateState {
    let mut st = load(app);
    st.current = CURRENT.into();
    st.available = !st.latest.is_empty() && newer(&st.latest, CURRENT);
    st.install_kind = install_kind();
    st
}

/// Interroge GitHub et enregistre le résultat.
pub fn check(app: &App) -> Result<UpdateState> {
    let mut st = load(app);
    st.current = CURRENT.into();
    st.install_kind = install_kind();
    st.checked_at = crate::db::now_str();
    let r = http_get(&format!("https://api.github.com/repos/{REPO}/releases/latest"));
    let v: serde_json::Value = match r {
        Ok(resp) => serde_json::from_reader(resp.into_reader().take(5_000_000))?,
        Err(e) if e.downcast_ref::<ureq::Error>().map(|x| matches!(x, ureq::Error::Status(404, _))).unwrap_or(false) => {
            // pas encore de version publiée
            st.latest.clear();
            st.available = false;
            st.error = "aucune version publiée pour l'instant".into();
            store(app, &st);
            return Ok(st);
        }
        Err(e) => {
            st.error = format!("{e:#}");
            store(app, &st);
            return Err(e);
        }
    };
    let tag = v["tag_name"].as_str().unwrap_or("").trim_start_matches('v').to_string();
    let assets: Vec<Asset> = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| Asset {
                    name: x["name"].as_str().unwrap_or("").into(),
                    url: x["browser_download_url"].as_str().unwrap_or("").into(),
                    size: x["size"].as_u64().unwrap_or(0),
                    digest: x["digest"].as_str().unwrap_or("").into(),
                })
                .collect()
        })
        .unwrap_or_default();
    let was_known = st.latest == tag;
    st.latest = tag;
    st.notes = v["body"].as_str().unwrap_or("").to_string();
    st.published_at = v["published_at"].as_str().unwrap_or("").to_string();
    st.page = v["html_url"].as_str().unwrap_or("").to_string();
    st.available = newer(&st.latest, CURRENT);
    st.asset = pick_asset(&st.install_kind, &assets);
    st.can_self_install = matches!(st.install_kind.as_str(), "portable" | "appimage" | "msi") && st.asset.is_some();
    st.error.clear();
    store(app, &st);
    if st.available && !was_known {
        app.alert(format!("⬆️ Ondaria {} est disponible (vous avez la {CURRENT}). Voir Réglages → Mises à jour.", st.latest), false);
    }
    Ok(st)
}

fn download_to(app: &App, a: &Asset, dest: &Path) -> Result<()> {
    let mut st = load(app);
    st.progress = format!("téléchargement de {}…", a.name);
    store(app, &st);
    let resp = crate::tools::long_get(&a.url)?;
    let tmp = dest.with_extension("part");
    let mut f = std::fs::File::create(&tmp)?;
    let mut r = resp.into_reader().take(2 * 1024 * 1024 * 1024);
    let mut buf = vec![0u8; 256 * 1024];
    let (mut done, mut last) = (0u64, 0u64);
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut f, &buf[..n])?;
        done += n as u64;
        if a.size > 0 && done - last > a.size / 50 {
            last = done;
            let mut st = load(app);
            st.progress = format!("téléchargement… {} %", done * 100 / a.size);
            store(app, &st);
        }
    }
    f.sync_all()?;
    drop(f);
    if a.size > 0 && done != a.size {
        bail!("téléchargement incomplet ({done} octets sur {})", a.size);
    }
    // Empreinte publiée par GitHub : un fichier modifié ou abîmé est refusé
    if let Some(sum) = a.digest.strip_prefix("sha256:") {
        if crate::tools::sha256_hex(std::fs::File::open(&tmp)?)? != sum {
            let _ = std::fs::remove_file(&tmp);
            bail!("le fichier téléchargé ne correspond pas à celui publié : réessayez");
        }
    }
    std::fs::rename(tmp, dest)?;
    Ok(())
}

fn set_progress(app: &App, p: &str) {
    let mut st = load(app);
    st.progress = p.to_string();
    store(app, &st);
}

/// Télécharge et installe la dernière version. Pour une installation par
/// paquet, le fichier est seulement téléchargé (chemin dans `downloaded`).
pub fn install(app: &Arc<App>) -> Result<String> {
    let st = check(app)?;
    if !st.available {
        bail!("Ondaria est déjà à jour ({CURRENT})");
    }
    let a = st.asset.clone().context("aucun fichier de cette version ne correspond à cet ordinateur")?;
    let dir = app.data_dir.join("mises-a-jour");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let file = dir.join(&a.name);
    let r = (|| -> Result<String> {
        download_to(app, &a, &file)?;
        match st.install_kind.as_str() {
            "portable" => {
                set_progress(app, "installation…");
                let out = dir.join("contenu");
                let bytes = std::fs::read(&file)?;
                if a.name.ends_with(".zip") {
                    crate::tools::unzip(&bytes, &out)?;
                } else {
                    crate::tools::untar_gz(&bytes, &out)?;
                }
                let name = if cfg!(windows) { "ondaria.exe" } else { "ondaria" };
                let new = find(&out, name).context("programme introuvable dans l'archive")?;
                replace_exe(&new)?;
                restart(app);
            }
            "appimage" => {
                set_progress(app, "installation…");
                let target = PathBuf::from(std::env::var_os("APPIMAGE").context("AppImage introuvable")?);
                replace_file(&file, &target)?;
                restart_path(app, &target);
            }
            "msi" => {
                set_progress(app, "lancement de l'installateur…");
                #[cfg(windows)]
                {
                    // L'installateur remplace Ondaria puis le relance ; on lui laisse la place.
                    std::process::Command::new("msiexec").arg("/i").arg(&file).arg("/passive").spawn().context("lancement de l'installateur")?;
                    std::thread::sleep(Duration::from_secs(2));
                    std::process::exit(0);
                }
            }
            _ => {
                let msg = file.to_string_lossy().to_string();
                let mut s = load(app);
                s.downloaded = msg.clone();
                s.progress.clear();
                store(app, &s);
                return Ok(msg);
            }
        }
        Ok(String::new())
    })();
    if let Err(e) = &r {
        let mut s = load(app);
        s.progress.clear();
        s.error = format!("{e:#}");
        store(app, &s);
    }
    r
}

fn find(root: &Path, name: &str) -> Option<PathBuf> {
    let rd = std::fs::read_dir(root).ok()?;
    let mut dirs = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            dirs.push(p);
        } else if p.file_name().map(|n| n == name).unwrap_or(false) {
            return Some(p);
        }
    }
    dirs.iter().find_map(|d| find(d, name))
}

fn set_exec(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
    }
    let _ = p;
}

/// Remplace un fichier par un autre, même s'il est en cours d'utilisation.
fn replace_file(new: &Path, target: &Path) -> Result<()> {
    let staged = target.with_extension("nouveau");
    std::fs::copy(new, &staged).with_context(|| format!("écriture impossible dans {} (droits ?)", target.display()))?;
    set_exec(&staged);
    if cfg!(windows) {
        // Windows refuse d'écraser un programme lancé, mais accepte de le renommer.
        let old = target.with_extension("ancien.exe");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(target, &old)?;
    }
    std::fs::rename(&staged, target)?;
    Ok(())
}

fn replace_exe(new: &Path) -> Result<()> {
    replace_file(new, &exe())
}

fn restart(app: &App) {
    restart_path(app, &exe());
}

/// Relance Ondaria (mêmes options) et quitte celui-ci. Le nouveau attend que le
/// port soit libéré, puis reprend la lecture là où elle était.
fn restart_path(app: &App, path: &Path) {
    set_progress(app, "redémarrage…");
    app.alert(format!("⬆️ Ondaria se met à jour ({} → {}) et redémarre…", CURRENT, load(app).latest), false);
    std::thread::sleep(Duration::from_millis(800));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cmd = std::process::Command::new(path);
    cmd.args(&args).env("ONDARIA_APRES_MAJ", "1");
    match cmd.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => set_progress(app, &format!("redémarrage impossible : {e} — relancez Ondaria à la main")),
    }
}

/// Au démarrage après une mise à jour : on attend que l'ancienne version ait libéré le port.
pub fn wait_after_update(port: u16) {
    if std::env::var_os("ONDARIA_APRES_MAJ").is_none() {
        return;
    }
    std::env::remove_var("ONDARIA_APRES_MAJ");
    for _ in 0..60 {
        if std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(200)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Vérification régulière ; installation automatique à l'heure choisie si demandé.
pub fn spawn(app: Arc<App>) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        // nettoyage d'une mise à jour précédente (Windows garde l'ancien programme)
        let _ = std::fs::remove_file(exe().with_extension("ancien.exe"));
        if install_kind() != "dev" {
            let _ = std::fs::remove_dir_all(app.data_dir.join("mises-a-jour"));
        }
        let mut last_check: Option<std::time::Instant> = None;
        loop {
            let u = app.settings().updates;
            if u.auto_check && install_kind() != "dev" && last_check.map(|t| t.elapsed() > Duration::from_secs(6 * 3600)).unwrap_or(true) {
                last_check = Some(std::time::Instant::now());
                let a = app.clone();
                let _ = tokio::task::spawn_blocking(move || check(&a)).await;
            }
            // Installation automatique : à l'heure creuse choisie, une fois par jour
            if u.auto_install {
                let now = chrono::Local::now();
                let today = now.format("%Y-%m-%d").to_string();
                let at = chrono::NaiveTime::parse_from_str(&u.install_at, "%H:%M").ok();
                let st = state(&app);
                if let Some(at) = at {
                    let t = now.time();
                    let in_window = t >= at && t < at + chrono::Duration::minutes(30);
                    if in_window && st.available && st.can_self_install && app.db.kv_get("update.auto").as_deref() != Some(today.as_str()) {
                        app.db.kv_set("update.auto", &today);
                        let a = app.clone();
                        let _ = tokio::task::spawn_blocking(move || install(&a)).await;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("1.0.10", "1.0.9"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(newer("1.0.0", "1.0.0-beta"));
        assert!(!newer("1.0.0-beta", "1.0.0"));
    }
    #[test]
    fn fichiers() {
        let a = |n: &str| Asset { name: n.into(), url: String::new(), size: 1, digest: String::new() };
        let list = vec![
            a("ondaria-v0.2.0-linux-x86_64.tar.gz"),
            a("ondaria-v0.2.0-linux-aarch64.tar.gz"),
            a("ondaria-v0.2.0-macos-aarch64.tar.gz"),
            a("ondaria_0.2.0_amd64.deb"),
            a("ondaria-0.2.0-1.x86_64.rpm"),
            a("Ondaria-0.2.0-x86_64.AppImage"),
            a("ondaria-v0.2.0-windows-x86_64.zip"),
            a("Ondaria-0.2.0-x86_64.msi"),
        ];
        if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
            assert_eq!(pick_asset("portable", &list).unwrap().name, "ondaria-v0.2.0-linux-x86_64.tar.gz");
            assert_eq!(pick_asset("deb", &list).unwrap().name, "ondaria_0.2.0_amd64.deb");
            assert_eq!(pick_asset("appimage", &list).unwrap().name, "Ondaria-0.2.0-x86_64.AppImage");
            assert_eq!(pick_asset("rpm", &list).unwrap().name, "ondaria-0.2.0-1.x86_64.rpm");
        }
    }
}
