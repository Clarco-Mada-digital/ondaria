//! Outils embarqués : Ondaria télécharge et tient à jour ses propres copies
//! portables, rangées dans « <données>/outils ». Rien n'est installé dans le
//! système, rien ne dépend de Python, de pip ou des versions de la distribution.
//!
//! - yt-dlp : récupère le son de YouTube, Facebook, SoundCloud… (mis à jour chaque jour)
//! - Deno : moteur JavaScript dont yt-dlp a besoin pour lire YouTube
//! - Piper : voix de synthèse hors ligne (programme autonome)
//! - sherpa-onnx : moteur des autres voix (malgache, MMS, Kokoro… voir voices.rs)
//! - voix Piper : téléchargées à la demande depuis le catalogue officiel

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("outils")
}

fn exe(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

pub fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(exe(cmd))).find(|p| p.is_file()))
}

pub fn quiet(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // pas de fenêtre de console
    }
    cmd
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn set_exec(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755));
    }
    let _ = p;
}

// ------------------------------------------------------------------ Archives (zip, tar.gz)

fn safe_join(base: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let mut p = base.to_path_buf();
    for c in name.split('/') {
        match c {
            "" | "." => {}
            ".." => return None,
            c if c.contains(':') => return None,
            c => p.push(c),
        }
    }
    (p != base).then_some(p)
}

/// Extrait une archive .zip (stockée ou compressée « deflate »).
pub fn unzip(data: &[u8], dest: &Path) -> Result<()> {
    let u16_at = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]) as usize;
    let u32_at = |i: usize| u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
    let eocd = (0..data.len().saturating_sub(21)).rev().find(|&i| data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).context("archive zip abîmée")?;
    let count = u16_at(eocd + 10);
    let mut p = u32_at(eocd + 16);
    for _ in 0..count {
        if p + 46 > data.len() || data[p..p + 4] != [0x50, 0x4b, 0x01, 0x02] {
            bail!("archive zip abîmée");
        }
        let method = u16_at(p + 10);
        let csize = u32_at(p + 20);
        let (nlen, elen, clen) = (u16_at(p + 28), u16_at(p + 30), u16_at(p + 32));
        let attrs = u32_at(p + 38);
        let local = u32_at(p + 42);
        let name = String::from_utf8_lossy(&data[p + 46..p + 46 + nlen]).to_string();
        p += 46 + nlen + elen + clen;
        let Some(out) = safe_join(dest, &name) else { continue };
        if name.ends_with('/') {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        let start = local + 30 + u16_at(local + 26) + u16_at(local + 28);
        let raw = data.get(start..start + csize).context("archive zip tronquée")?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut v = vec![];
                flate2::read::DeflateDecoder::new(raw).read_to_end(&mut v)?;
                v
            }
            m => bail!("compression zip non prise en charge ({m})"),
        };
        if let Some(d) = out.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&out, bytes)?;
        if (attrs >> 16) & 0o111 != 0 {
            set_exec(&out);
        }
    }
    Ok(())
}

/// Extrait une archive .tar.gz (fichiers, dossiers, liens symboliques).
pub fn untar_gz(data: &[u8], dest: &Path) -> Result<()> {
    untar(flate2::read::GzDecoder::new(data), dest, &|_| true)
}

/// Extrait une archive tar lue au fil de l'eau (les voix pèsent lourd : rien
/// n'est gardé en mémoire). `keep` : quels fichiers garder, d'après leur nom.
pub fn untar(mut r: impl Read, dest: &Path, keep: &dyn Fn(&str) -> bool) -> Result<()> {
    let octal = |b: &[u8]| -> u64 {
        let s: String = b.iter().take_while(|c| **c != 0).map(|c| *c as char).collect();
        u64::from_str_radix(s.trim(), 8).unwrap_or(0)
    };
    let cstr = |b: &[u8]| -> String { String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).to_string() };
    let mut long_name: Option<String> = None;
    let mut h = [0u8; 512];
    loop {
        match r.read_exact(&mut h) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e).context("archive abîmée"),
        }
        if h.iter().all(|c| *c == 0) {
            break;
        }
        let size = octal(&h[124..136]);
        let kind = h[156];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" {
            let prefix = cstr(&h[345..500]);
            // (format GNU « ustar  » : ce champ contient autre chose)
            if !prefix.is_empty() && h[262] == 0 {
                name = format!("{prefix}/{name}");
            }
        }
        if kind != b'L' {
            if let Some(n) = long_name.take() {
                name = n;
            }
        }
        let mut body = (&mut r).take(size);
        match kind {
            b'L' => {
                let mut v = vec![];
                body.read_to_end(&mut v)?;
                long_name = Some(cstr(&v));
            }
            b'5' => {
                if let Some(o) = safe_join(dest, &name).filter(|_| keep(&name)) {
                    std::fs::create_dir_all(o)?;
                }
            }
            b'0' | 0 | b'7' => {
                if let Some(o) = safe_join(dest, &name).filter(|_| keep(&name)) {
                    if let Some(d) = o.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    let n = std::io::copy(&mut body, &mut std::fs::File::create(&o)?)?;
                    anyhow::ensure!(n == size, "archive tronquée");
                    if octal(&h[100..108]) & 0o111 != 0 {
                        set_exec(&o);
                    }
                }
            }
            b'2' => {
                #[cfg(unix)]
                if let Some(o) = safe_join(dest, &name).filter(|_| keep(&name)) {
                    let target = cstr(&h[157..257]);
                    if !target.starts_with('/') && !target.contains("..") {
                        if let Some(d) = o.parent() {
                            std::fs::create_dir_all(d)?;
                        }
                        let _ = std::fs::remove_file(&o);
                        let _ = std::os::unix::fs::symlink(target, &o);
                    }
                }
            }
            _ => {} // en-têtes étendus, etc.
        }
        // ce qui n'a pas été lu, puis le remplissage jusqu'au bloc suivant
        std::io::copy(&mut body, &mut std::io::sink())?;
        std::io::copy(&mut (&mut r).take(size.div_ceil(512) * 512 - size), &mut std::io::sink())?;
    }
    Ok(())
}

/// Requête pour un gros fichier : aucune limite de durée totale (les connexions
/// lentes finissent aussi), mais on abandonne si plus rien n'arrive pendant 1 min.
pub fn long_get(url: &str) -> Result<ureq::Response> {
    use std::time::Duration;
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(30)).timeout_read(Duration::from_secs(60)).build();
    agent.get(url).call().with_context(|| format!("téléchargement de {url}"))
}

pub fn sha256_hex(data: impl Read) -> Result<String> {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    let mut r = data;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect());
        }
        h.update(&buf[..n]);
    }
}

fn fetch_bytes(url: &str) -> Result<Vec<u8>> {
    tracing::info!("téléchargement {url}");
    let resp = long_get(url)?;
    let mut v = vec![];
    resp.into_reader().take(500 * 1024 * 1024).read_to_end(&mut v)?;
    Ok(v)
}

/// Télécharge une archive et l'installe dans `outils/<nom>` (remplacement atomique).
fn install_archive(data_dir: &Path, name: &str, url: &str) -> Result<PathBuf> {
    let bytes = fetch_bytes(url)?;
    install_with(data_dir, name, |tmp| if url.ends_with(".zip") { unzip(&bytes, tmp) } else { untar_gz(&bytes, tmp) })
}

fn install_with(data_dir: &Path, name: &str, extract: impl FnOnce(&Path) -> Result<()>) -> Result<PathBuf> {
    let base = dir(data_dir);
    let tmp = base.join(format!("{name}.nouveau"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    if let Err(e) = extract(&tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    let target = base.join(name);
    let old = base.join(format!("{name}.ancien"));
    let _ = std::fs::remove_dir_all(&old);
    if target.exists() {
        std::fs::rename(&target, &old)?;
    }
    std::fs::rename(&tmp, &target)?;
    let _ = std::fs::remove_dir_all(&old);
    Ok(target)
}

fn find_file(root: &Path, name: &str) -> Option<PathBuf> {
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
    dirs.iter().find_map(|d| find_file(d, name))
}

// ------------------------------------------------------------------ yt-dlp

/// yt-dlp : notre copie, mise à jour une fois par jour (les sites changent
/// souvent ; une version trop vieille ne sait plus lire YouTube). Celle du
/// système ne sert qu'en secours. Retourne (chemin, c'est notre copie).
pub fn ytdlp(data_dir: &Path, force: bool) -> Result<(PathBuf, bool)> {
    let d = dir(data_dir);
    std::fs::create_dir_all(&d)?;
    let local = d.join(exe("yt-dlp"));
    let asset = if cfg!(windows) {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    };
    let stamp = d.join("yt-dlp.maj");
    let fresh = std::fs::read_to_string(&stamp).map(|x| x.trim() == today()).unwrap_or(false);
    if force || !local.exists() || !fresh {
        let url = format!("https://github.com/yt-dlp/yt-dlp/releases/latest/download/{asset}");
        let tmp = d.join(format!("{asset}.nouveau"));
        match crate::remote::download(&url, &tmp) {
            Ok(()) => {
                std::fs::rename(&tmp, &local)?;
                set_exec(&local);
                let _ = std::fs::write(&stamp, today());
            }
            Err(e) if !local.exists() => {
                if let Some(p) = which("yt-dlp") {
                    tracing::warn!("yt-dlp : installation impossible ({e:#}), version du système utilisée");
                    return Ok((p, false));
                }
                return Err(e.context("installation de yt-dlp impossible"));
            }
            Err(_) => {} // hors ligne : on garde notre version
        }
    }
    Ok((local, true))
}

// ------------------------------------------------------------------ Deno

pub fn deno_path(data_dir: &Path) -> Option<PathBuf> {
    let p = dir(data_dir).join("deno").join(exe("deno"));
    p.exists().then_some(p).or_else(|| which("deno"))
}

/// Deno : nécessaire à yt-dlp pour YouTube (déchiffrement des liens vidéo).
pub fn deno(data_dir: &Path, force: bool) -> Result<PathBuf> {
    let p = dir(data_dir).join("deno").join(exe("deno"));
    if p.exists() && !force {
        return Ok(p);
    }
    let target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "aarch64-apple-darwin" } else { "x86_64-apple-darwin" }
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    install_archive(data_dir, "deno", &format!("https://github.com/denoland/deno/releases/latest/download/deno-{target}.zip"))?;
    set_exec(&p);
    anyhow::ensure!(p.exists(), "Deno : fichier introuvable dans l'archive");
    Ok(p)
}

// ------------------------------------------------------------------ Piper

const PIPER_RELEASE: &str = "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/";

pub fn piper_path(data_dir: &Path) -> Option<PathBuf> {
    find_file(&dir(data_dir).join("piper"), &exe("piper"))
}

/// Piper autonome (programme + bibliothèques + données de prononciation).
pub fn piper(data_dir: &Path, force: bool) -> Result<PathBuf> {
    if !force {
        if let Some(p) = piper_path(data_dir) {
            return Ok(p);
        }
    }
    let asset = if cfg!(windows) {
        "piper_windows_amd64.zip"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") { "piper_macos_aarch64.tar.gz" } else { "piper_macos_x64.tar.gz" }
    } else if cfg!(target_arch = "aarch64") {
        "piper_linux_aarch64.tar.gz"
    } else if cfg!(target_arch = "arm") {
        "piper_linux_armv7l.tar.gz"
    } else {
        "piper_linux_x86_64.tar.gz"
    };
    install_archive(data_dir, "piper", &format!("{PIPER_RELEASE}{asset}"))?;
    let p = piper_path(data_dir).context("Piper : programme introuvable dans l'archive")?;
    set_exec(&p);
    Ok(p)
}

/// Bibliothèques placées à côté d'un programme (Linux, macOS).
pub fn library_path(cmd: &mut std::process::Command, bin: &Path) {
    let Some(root) = bin.parent().and_then(|p| p.parent()) else { return };
    let lib = root.join("lib");
    if cfg!(target_os = "linux") {
        cmd.env("LD_LIBRARY_PATH", lib);
    } else if cfg!(target_os = "macos") {
        cmd.env("DYLD_LIBRARY_PATH", lib);
    }
}

// ------------------------------------------------------------------ sherpa-onnx (autres voix)

const SHERPA_VERSION: &str = "1.13.8";

/// Archive du moteur pour cet ordinateur, et son empreinte.
fn sherpa_asset() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("win-x64-shared-MT-Release", "6dffdc715a4465b989446a6105265d2cb345e7101591a17d35534b6758f6e8df")
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            ("osx-arm64-shared", "b10e5c7e2c30ea03de9c442655d14860d9edc475c6251d58a8f5f06e913a1d56")
        } else {
            ("osx-x64-shared", "54aad64acee9d2d596535a6080d6f22602a720af5460e1d50461b1e1b06bee40")
        }
    } else if cfg!(target_arch = "aarch64") {
        ("linux-aarch64-shared-cpu", "4e3734f82bc1379fd91f219f5869c7e9d03b7a4f7561907d8abca4849c51a789")
    } else if cfg!(target_arch = "arm") {
        ("linux-arm-gnueabihf-shared", "832c200eb361e361c587812f116436760e7728d2ee93ea4759ad5d59ab5c2e6c")
    } else {
        ("linux-x64-shared", "c0bdb7907d3a74bba1d55d22bf4d9fa75586cf1530614ebe88a27b9118e015c4")
    }
}

/// Le programme en ligne de commande lit mal les accents sous Windows : les
/// paquets qui en dépendent n'y sont pas proposés (MMS et mg-voca, si).
pub fn has_sherpa_cli() -> bool {
    !cfg!(windows)
}

pub fn sherpa_path(data_dir: &Path) -> Option<PathBuf> {
    find_file(&dir(data_dir).join("sherpa"), &exe("sherpa-onnx-offline-tts"))
}

pub fn onnx_library(data_dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else {
        "libonnxruntime.so"
    };
    find_file(&dir(data_dir).join("sherpa"), name)
}

/// Moteur sherpa-onnx : on ne garde que la synthèse vocale et ses bibliothèques.
pub fn sherpa(data_dir: &Path, force: bool) -> Result<PathBuf> {
    if !force {
        if let Some(p) = sherpa_path(data_dir) {
            return Ok(p);
        }
    }
    let (asset, sum) = sherpa_asset();
    let bytes = fetch_bytes(&format!("https://github.com/k2-fsa/sherpa-onnx/releases/download/v{SHERPA_VERSION}/sherpa-onnx-v{SHERPA_VERSION}-{asset}.tar.bz2"))?;
    anyhow::ensure!(sha256_hex(&bytes[..])? == sum, "moteur de voix : téléchargement abîmé, réessayez");
    let program = exe("sherpa-onnx-offline-tts");
    install_with(data_dir, "sherpa", |tmp| {
        untar(bzip2::read::BzDecoder::new(&bytes[..]), tmp, &|n| {
            let file = n.rsplit('/').next().unwrap_or("");
            file == program || (file.contains("onnxruntime") && !file.contains("providers") && !n.contains("/include/"))
        })
    })?;
    let p = sherpa_path(data_dir).context("moteur de voix : programme introuvable dans l'archive")?;
    set_exec(&p);
    Ok(p)
}

// ------------------------------------------------------------------ Voix Piper

pub const DEFAULT_VOICE: &str = "fr_FR-siwis-medium";
const VOICES_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/";

/// Dossier des voix : « outils/voix », ou celui choisi par l'utilisateur
/// (outils/emplacements.json), par exemple un dossier partagé avec d'autres
/// programmes (Orbit…) pour ne garder qu'un exemplaire de chaque voix.
pub fn voices_dir(data_dir: &Path) -> PathBuf {
    chosen_voices_dir(data_dir).unwrap_or_else(|| default_voices_dir(data_dir))
}

pub fn default_voices_dir(data_dir: &Path) -> PathBuf {
    dir(data_dir).join("voix")
}

fn places_file(data_dir: &Path) -> PathBuf {
    dir(data_dir).join("emplacements.json")
}

fn chosen_voices_dir(data_dir: &Path) -> Option<PathBuf> {
    let s = std::fs::read_to_string(places_file(data_dir)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let p = PathBuf::from(v.get("voix")?.as_str()?.trim());
    p.is_absolute().then_some(p)
}

/// « ~/x » → dossier personnel ; un chemin relatif est refusé plus loin.
pub fn expand_home(raw: &str) -> PathBuf {
    let raw = raw.trim();
    match raw.strip_prefix("~/").or(if raw == "~" { Some("") } else { None }) {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => PathBuf::from(raw),
    }
}

#[derive(Serialize, Default, Debug)]
pub struct MoveReport {
    pub moved: u32,
    pub deduplicated: u32,
    pub saved_bytes: u64,
    pub conflicts: Vec<String>,
}

/// Change le dossier des voix. `target` None = revenir à « outils/voix ».
/// `move_files` : fusionne l'ancien dossier dans le nouveau. Un fichier déjà
/// présent à l'arrivée (même nom, même taille) n'est pas recopié : l'original
/// est supprimé. Un fichier de même nom mais différent n'est jamais écrasé ; il
/// reste à sa place et il est signalé. Sans `move_files`, le dossier est
/// utilisé tel quel (les voix d'un autre programme, par exemple).
pub fn set_voices_dir(data_dir: &Path, target: Option<PathBuf>, move_files: bool) -> Result<MoveReport> {
    let current = voices_dir(data_dir);
    let default = default_voices_dir(data_dir);
    let target = target.unwrap_or_else(|| default.clone());
    anyhow::ensure!(target.is_absolute(), "indiquez un chemin complet (par exemple ~/.local/share/voix-piper)");
    anyhow::ensure!(target.parent().is_some(), "la racine du disque ne peut pas servir de dossier");
    anyhow::ensure!(target != current, "c'est déjà ce dossier");
    anyhow::ensure!(!target.starts_with(&current) && !current.starts_with(&target), "le nouveau dossier ne peut pas être à l'intérieur de l'actuel (ni l'inverse)");
    // Un lien symbolique peut cacher le même dossier : déplacer prendrait
    // chaque voix pour son propre doublon et la supprimerait.
    let (rt, rc) = (real_path(&target), real_path(&current));
    anyhow::ensure!(rt != rc, "c'est déjà ce dossier (par un lien symbolique)");
    anyhow::ensure!(!rt.starts_with(&rc) && !rc.starts_with(&rt), "le nouveau dossier ne peut pas être à l'intérieur de l'actuel (ni l'inverse)");
    std::fs::create_dir_all(&target).with_context(|| format!("impossible de créer {}", target.display()))?;
    let mut report = MoveReport::default();
    if move_files && current.is_dir() {
        merge_into(&current, &target, &current, &mut report)?;
    }
    let file = places_file(data_dir);
    let mut v: serde_json::Value = std::fs::read_to_string(&file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| serde_json::json!({}));
    if !v.is_object() {
        v = serde_json::json!({});
    }
    if target == default {
        v.as_object_mut().unwrap().remove("voix");
    } else {
        v["voix"] = serde_json::json!(target.to_string_lossy());
    }
    std::fs::create_dir_all(dir(data_dir))?;
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&v)?)?;
    std::fs::rename(&tmp, &file)?;
    Ok(report)
}

/// Chemin réel (liens résolus), même si la fin du chemin n'existe pas encore.
fn real_path(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(r) = std::fs::canonicalize(&cur) {
            return rest.iter().rev().fold(r, |acc: PathBuf, n: &std::ffi::OsString| acc.join(n));
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// Fichiers recalculés à la demande (cache du catalogue, réglages compatibles) :
/// en cas de doublon, celui de l'arrivée suffit.
fn disposable(name: &str) -> bool {
    (name.starts_with("catalogue") && name.ends_with(".json")) || name.ends_with(".compat.json")
}

fn merge_into(src: &Path, dst: &Path, base: &Path, report: &mut MoveReport) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    let mut entries: Vec<_> = std::fs::read_dir(src)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let (a, b) = (e.path(), dst.join(e.file_name()));
        let name = e.file_name().to_string_lossy().to_string();
        if !b.exists() {
            move_entry(&a, &b)?;
            report.moved += 1;
        } else if a.is_dir() && b.is_dir() {
            merge_into(&a, &b, base, report)?;
        } else if a.is_file() && b.is_file() && (disposable(&name) || std::fs::metadata(&a)?.len() == std::fs::metadata(&b)?.len()) {
            report.saved_bytes += std::fs::metadata(&a)?.len();
            std::fs::remove_file(&a)?;
            report.deduplicated += 1;
        } else {
            report.conflicts.push(a.strip_prefix(base).unwrap_or(&a).to_string_lossy().to_string());
        }
    }
    if std::fs::read_dir(src).map(|mut r| r.next().is_none()).unwrap_or(false) {
        let _ = std::fs::remove_dir(src);
    }
    Ok(())
}

/// Déplace un fichier ou un dossier, y compris vers un autre disque.
fn move_entry(a: &Path, b: &Path) -> Result<()> {
    if std::fs::rename(a, b).is_ok() {
        return Ok(());
    }
    if a.is_dir() {
        std::fs::create_dir_all(b)?;
        for e in std::fs::read_dir(a)?.flatten() {
            move_entry(&e.path(), &b.join(e.file_name()))?;
        }
        std::fs::remove_dir(a)?;
    } else {
        let part = b.with_extension("partiel");
        std::fs::copy(a, &part)?;
        std::fs::rename(&part, b)?;
        std::fs::remove_file(a)?;
    }
    Ok(())
}

/// « fr_FR-siwis-medium » → « fr/fr_FR/siwis/medium/fr_FR-siwis-medium »
fn voice_remote_path(key: &str) -> Option<String> {
    let (code, rest) = key.split_once('-')?;
    let (name, quality) = rest.rsplit_once('-')?;
    let family = code.split('_').next()?;
    Some(format!("{family}/{code}/{name}/{quality}/{key}"))
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
}

/// Fichier absent ou trop ancien (en secondes) ?
pub fn older_than(p: &Path, secs: u64) -> bool {
    std::fs::metadata(p).and_then(|m| m.modified()).map(|t| t.elapsed().map(|e| e.as_secs() > secs).unwrap_or(true)).unwrap_or(true)
}

pub fn voice_installed(data_dir: &Path, key: &str) -> bool {
    let d = voices_dir(data_dir);
    d.join(format!("{key}.onnx")).exists() && d.join(format!("{key}.onnx.json")).exists()
}

/// Le modèle d'une voix (téléchargé au premier besoin).
pub fn voice_model(data_dir: &Path, key: &str) -> Result<PathBuf> {
    let key = if key.trim().is_empty() { DEFAULT_VOICE } else { key.trim() };
    anyhow::ensure!(valid_key(key), "nom de voix invalide");
    let d = voices_dir(data_dir);
    std::fs::create_dir_all(&d)?;
    let remote = voice_remote_path(key).context("nom de voix invalide")?;
    for ext in [".onnx.json", ".onnx"] {
        let dest = d.join(format!("{key}{ext}"));
        if !dest.exists() {
            crate::remote::download(&format!("{VOICES_BASE}{remote}{ext}"), &dest).with_context(|| format!("téléchargement de la voix {key}"))?;
        }
    }
    Ok(d.join(format!("{key}.onnx")))
}

/// Réglages de la voix lisibles par Piper autonome. Les voix récentes (format
/// Piper 1.5) ajoutent des groupes de voyelles de plusieurs caractères (« aɪ »…)
/// que le programme refuse (« Phonemes must be one codepoint ») : on les retire,
/// ils ne servent pas à sa prononciation. Les autres sons gardent leur numéro,
/// la voix est donc identique.
pub fn voice_config(data_dir: &Path, key: &str) -> Result<PathBuf> {
    let d = voices_dir(data_dir);
    let src = d.join(format!("{key}.onnx.json"));
    let dst = d.join(format!("{key}.compat.json"));
    let newer = |a: &Path, b: &Path| -> bool {
        let m = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        match (m(a), m(b)) {
            (Some(x), Some(y)) => x > y,
            _ => true,
        }
    };
    if dst.exists() && !newer(&src, &dst) {
        return Ok(dst);
    }
    let mut v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&src).context("réglages de la voix introuvables")?)?;
    if let Some(m) = v.get_mut("phoneme_id_map").and_then(|m| m.as_object_mut()) {
        m.retain(|k, _| k.chars().count() == 1);
    }
    if let Some(o) = v.as_object_mut() {
        o.remove("vowel_clusters");
    }
    std::fs::write(&dst, serde_json::to_string(&v)?)?;
    Ok(dst)
}

pub fn voice_remove(data_dir: &Path, key: &str) -> Result<()> {
    anyhow::ensure!(valid_key(key), "nom de voix invalide");
    for ext in [".onnx", ".onnx.json", ".compat.json"] {
        let _ = std::fs::remove_file(voices_dir(data_dir).join(format!("{key}{ext}")));
    }
    Ok(())
}

/// Locuteurs d'une voix installée (voix à plusieurs personnes).
pub fn voice_speakers(data_dir: &Path, key: &str) -> Vec<(String, u32)> {
    let p = voices_dir(data_dir).join(format!("{key}.onnx.json"));
    let Ok(s) = std::fs::read_to_string(p) else { return vec![] };
    let v: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
    let mut out: Vec<(String, u32)> = v["speaker_id_map"]
        .as_object()
        .map(|m| m.iter().filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n as u32))).collect())
        .unwrap_or_default();
    out.sort_by_key(|x| x.1);
    out
}

#[derive(Serialize, Clone)]
pub struct VoiceInfo {
    pub key: String,
    /// Nom lisible (vide = la clé).
    pub label: String,
    pub language: String,
    pub code: String,
    pub quality: String,
    pub speakers: Vec<String>,
    pub size_mb: f64,
    pub installed: bool,
    pub license: String,
    /// Interdite pour un usage commercial (pubs, messages payants…).
    pub non_commercial: bool,
    /// Publiée récemment.
    pub is_new: bool,
}

/// Toutes les voix : Piper, malgache, MMS, sherpa-onnx.
pub fn catalogue(data_dir: &Path, force: bool) -> Result<Vec<VoiceInfo>> {
    let piper = piper_catalogue(data_dir, force);
    let mut out = crate::voices::catalogue(data_dir, force);
    match piper {
        Ok(p) => out.extend(p),
        // (au moins une autre liste a été lue : on montre ce qu'on a)
        Err(e) if out.len() > 1 => tracing::warn!("{e:#}"),
        Err(e) => return Err(e),
    }
    out.sort_by(|a, b| (&a.code, a.non_commercial, &a.key).cmp(&(&b.code, b.non_commercial, &b.key)));
    crate::voices::mark_new(data_dir, &mut out);
    Ok(out)
}

/// Catalogue officiel des voix Piper (relu une fois par jour).
fn piper_catalogue(data_dir: &Path, force: bool) -> Result<Vec<VoiceInfo>> {
    let d = voices_dir(data_dir);
    std::fs::create_dir_all(&d)?;
    let cache = d.join("catalogue.json");
    if force || older_than(&cache, 86_400) {
        if let Err(e) = crate::remote::download(&format!("{VOICES_BASE}voices.json"), &cache) {
            if !cache.exists() {
                return Err(e.context("catalogue des voix injoignable"));
            }
        }
    }
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&cache)?)?;
    let mut out = vec![];
    for (key, x) in v.as_object().into_iter().flatten() {
        let size: u64 = x["files"].as_object().map(|f| f.iter().filter(|(k, _)| k.ends_with(".onnx")).filter_map(|(_, v)| v["size_bytes"].as_u64()).sum()).unwrap_or(0);
        let mut speakers: Vec<(String, u64)> =
            x["speaker_id_map"].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect()).unwrap_or_default();
        speakers.sort_by_key(|s| s.1);
        let lang = &x["language"];
        out.push(VoiceInfo {
            key: key.clone(),
            language: format!(
                "{} ({})",
                lang["name_native"].as_str().unwrap_or(""),
                lang["country_english"].as_str().unwrap_or("")
            ),
            code: lang["code"].as_str().unwrap_or("").to_string(),
            quality: x["quality"].as_str().unwrap_or("").to_string(),
            speakers: speakers.into_iter().map(|s| s.0).collect(),
            size_mb: (size as f64 / 1e5).round() / 10.0,
            installed: voice_installed(data_dir, key),
            label: String::new(),
            license: "libre (projet Piper)".into(),
            non_commercial: false,
            is_new: false,
        });
    }
    Ok(out)
}

// ------------------------------------------------------------------ Whisper (retranscription)

pub fn whisper_path(data_dir: &Path) -> Option<PathBuf> {
    let p = dir(data_dir).join(exe("whisperfile"));
    p.exists().then_some(p)
}

/// whisperfile (projet llamafile de Mozilla) : un seul exécutable, Linux / Windows / macOS.
pub fn whisper(data_dir: &Path, force: bool) -> Result<PathBuf> {
    let p = dir(data_dir).join(exe("whisperfile"));
    if p.exists() && !force {
        return Ok(p);
    }
    std::fs::create_dir_all(dir(data_dir))?;
    let rel: serde_json::Value = ureq::get("https://api.github.com/repos/Mozilla-Ocho/llamafile/releases/latest")
        .set("User-Agent", "Ondaria")
        .timeout(std::time::Duration::from_secs(30))
        .call()
        .context("GitHub injoignable")?
        .into_string()
        .map(|t| serde_json::from_str(&t))??;
    let url = rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().map(|n| n.starts_with("whisperfile")).unwrap_or(false)))
        .and_then(|x| x["browser_download_url"].as_str())
        .context("whisperfile introuvable dans la dernière version de llamafile")?
        .to_string();
    let tmp = p.with_extension("nouveau");
    crate::remote::download(&url, &tmp)?;
    std::fs::rename(&tmp, &p)?;
    set_exec(&p);
    Ok(p)
}

/// Modèle Whisper : « tiny » (75 Mo, rapide), « base » (142 Mo), « small » (466 Mo, précis).
pub fn whisper_model(data_dir: &Path, name: &str) -> Result<PathBuf> {
    let name = match name {
        "tiny" | "base" | "small" | "medium" => name,
        _ => "base",
    };
    let d = dir(data_dir).join("whisper");
    std::fs::create_dir_all(&d)?;
    let p = d.join(format!("ggml-{name}.bin"));
    if !p.exists() {
        crate::remote::download(&format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{name}.bin"), &p)
            .with_context(|| format!("téléchargement du modèle Whisper « {name} »"))?;
    }
    Ok(p)
}

// ------------------------------------------------------------------ État

#[derive(Serialize)]
pub struct ToolStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub installed: bool,
    pub ours: bool,
    pub path: String,
    pub version: String,
    pub size_mb: f64,
}

pub fn dir_size(p: &Path) -> u64 {
    if p.is_file() {
        return std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    }
    std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| dir_size(&e.path())).sum()).unwrap_or(0)
}

fn version_of(bin: &Path, arg: &str) -> String {
    let mut c = std::process::Command::new(bin);
    c.arg(arg);
    quiet(&mut c)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string())
        .unwrap_or_default()
}

pub fn status(data_dir: &Path) -> Vec<ToolStatus> {
    let d = dir(data_dir);
    let mb = |b: u64| (b as f64 / 1e5).round() / 10.0;
    let yt_local = d.join(exe("yt-dlp"));
    let yt = if yt_local.exists() { Some((yt_local.clone(), true)) } else { which("yt-dlp").map(|p| (p, false)) };
    let deno_local = d.join("deno").join(exe("deno"));
    let dn = deno_path(data_dir);
    let pp = piper_path(data_dir);
    let voices = std::fs::read_dir(voices_dir(data_dir))
        .map(|rd| rd.flatten().filter(|e| e.path().extension().map(|x| x == "onnx").unwrap_or(false)).count())
        .unwrap_or(0)
        + crate::voices::list_installed(data_dir).len();
    let sh = sherpa_path(data_dir);
    vec![
        ToolStatus {
            id: "yt-dlp",
            name: "yt-dlp",
            desc: "Récupère le son des liens YouTube, Facebook, SoundCloud… Mis à jour automatiquement chaque jour.",
            installed: yt.is_some(),
            ours: yt.as_ref().map(|y| y.1).unwrap_or(false),
            path: yt.as_ref().map(|y| y.0.to_string_lossy().to_string()).unwrap_or_default(),
            version: yt.as_ref().map(|y| version_of(&y.0, "--version")).unwrap_or_default(),
            size_mb: mb(yt.as_ref().map(|y| dir_size(&y.0)).unwrap_or(0)),
        },
        ToolStatus {
            id: "deno",
            name: "Deno",
            desc: "Moteur JavaScript dont yt-dlp a besoin pour lire YouTube. Installé automatiquement au premier lien YouTube.",
            installed: dn.is_some(),
            ours: deno_local.exists(),
            path: dn.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            version: dn.as_ref().map(|p| version_of(p, "--version")).unwrap_or_default(),
            size_mb: mb(dn.as_ref().map(|p| dir_size(p)).unwrap_or(0)),
        },
        ToolStatus {
            id: "piper",
            name: "Piper",
            desc: "Voix de synthèse, hors ligne, sans Python. Pour l'heure, les créations du Studio et les annonces express.",
            installed: pp.is_some(),
            ours: true,
            path: pp.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            version: if pp.is_some() { "2023.11.14-2".into() } else { String::new() },
            size_mb: mb(dir_size(&d.join("piper"))),
        },
        ToolStatus {
            id: "sherpa",
            name: "Moteur des autres voix",
            desc: "Voix malgache, MMS (plus de 1000 langues), Kokoro… Projet libre sherpa-onnx, installé à la première de ces voix.",
            installed: sh.is_some(),
            ours: true,
            path: sh.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            version: if sh.is_some() { SHERPA_VERSION.into() } else { String::new() },
            size_mb: mb(dir_size(&d.join("sherpa"))),
        },
        ToolStatus {
            id: "whisper",
            name: "Whisper",
            desc: "Retranscription des émissions (fonction optionnelle), hors ligne. Installé au premier usage.",
            installed: whisper_path(data_dir).is_some(),
            ours: true,
            path: whisper_path(data_dir).map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            version: String::new(),
            size_mb: mb(dir_size(&d.join(exe("whisperfile"))) + dir_size(&d.join("whisper"))),
        },
        ToolStatus {
            id: "voix",
            name: "Voix",
            desc: "Les voix installées.",
            installed: voices > 0,
            ours: true,
            path: voices_dir(data_dir).to_string_lossy().to_string(),
            version: format!("{voices} voix"),
            size_mb: mb(dir_size(&voices_dir(data_dir))),
        },
    ]
}

/// Installe ou met à jour un outil.
pub fn install(data_dir: &Path, id: &str) -> Result<()> {
    match id {
        "yt-dlp" => ytdlp(data_dir, true).map(|_| ()),
        "deno" => deno(data_dir, true).map(|_| ()),
        "piper" => piper(data_dir, true).map(|_| ()),
        "sherpa" => sherpa(data_dir, true).map(|_| ()),
        "voix" => voice_model(data_dir, DEFAULT_VOICE).map(|_| ()),
        "whisper" => whisper(data_dir, true).map(|_| ()),
        _ => bail!("outil inconnu"),
    }
}

pub fn uninstall(data_dir: &Path, id: &str) -> Result<()> {
    let d = dir(data_dir);
    match id {
        "yt-dlp" => {
            let _ = std::fs::remove_file(d.join(exe("yt-dlp")));
            let _ = std::fs::remove_file(d.join("yt-dlp.maj"));
        }
        "deno" => {
            let _ = std::fs::remove_dir_all(d.join("deno"));
        }
        "piper" => {
            let _ = std::fs::remove_dir_all(d.join("piper"));
        }
        "sherpa" => {
            let _ = std::fs::remove_dir_all(d.join("sherpa"));
        }
        "whisper" => {
            let _ = std::fs::remove_file(d.join(exe("whisperfile")));
            let _ = std::fs::remove_dir_all(d.join("whisper"));
        }
        _ => bail!("outil inconnu"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chemins_des_voix() {
        assert_eq!(voice_remote_path("fr_FR-siwis-medium").unwrap(), "fr/fr_FR/siwis/medium/fr_FR-siwis-medium");
        assert_eq!(voice_remote_path("en_US-libritts_r-medium").unwrap(), "en/en_US/libritts_r/medium/en_US-libritts_r-medium");
    }
    #[test]
    fn dossier_des_voix_partage() {
        let base = std::env::temp_dir().join(format!("ondaria-voix-{}", crate::rules::rand_u64()));
        let data = base.join("data");
        let shared = base.join("partage");
        let own = default_voices_dir(&data);
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(own.join("a.onnx"), "1234").unwrap(); // doublon
        std::fs::write(shared.join("a.onnx"), "1234").unwrap();
        std::fs::write(own.join("b.onnx"), "xx").unwrap(); // déplacé
        std::fs::write(own.join("c.onnx"), "propre").unwrap(); // conflit
        std::fs::write(shared.join("c.onnx"), "autre version").unwrap();
        std::fs::write(own.join("catalogue.json"), "[1]").unwrap(); // jetable
        std::fs::write(shared.join("catalogue.json"), "[1,2]").unwrap();
        assert!(set_voices_dir(&data, Some(PathBuf::from("relatif")), true).is_err());
        assert!(set_voices_dir(&data, Some(own.join("sous")), true).is_err());
        let r = set_voices_dir(&data, Some(shared.clone()), true).unwrap();
        assert_eq!((r.moved, r.deduplicated), (1, 2));
        assert_eq!(r.conflicts, vec!["c.onnx".to_string()]);
        assert_eq!(voices_dir(&data), shared);
        assert_eq!(std::fs::read_to_string(shared.join("c.onnx")).unwrap(), "autre version");
        assert!(own.join("c.onnx").exists() && !own.join("a.onnx").exists());
        // un lien symbolique vers le partage n'est pas un autre dossier
        #[cfg(unix)]
        {
            let link = base.join("lien");
            std::os::unix::fs::symlink(&shared, &link).unwrap();
            assert!(set_voices_dir(&data, Some(link), true).is_err());
            assert!(shared.join("b.onnx").exists());
        }
        // retour au dossier par défaut, sans déplacer : le partage reste intact
        set_voices_dir(&data, None, false).unwrap();
        assert_eq!(voices_dir(&data), own);
        assert!(shared.join("b.onnx").exists());
        let _ = std::fs::remove_dir_all(base);
    }
    #[test]
    fn zip_et_tar() {
        let base = std::env::temp_dir().join(format!("ondaria-arch-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&base).unwrap();
        // archive de test fabriquée avec les outils du système, si présents
        let src = base.join("src/sous");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("a.txt"), "bonjour").unwrap();
        let ok_tar = std::process::Command::new("tar").args(["czf", "t.tgz", "src"]).current_dir(&base).status().map(|s| s.success()).unwrap_or(false);
        if ok_tar {
            untar_gz(&std::fs::read(base.join("t.tgz")).unwrap(), &base.join("o1")).unwrap();
            assert_eq!(std::fs::read_to_string(base.join("o1/src/sous/a.txt")).unwrap(), "bonjour");
        }
        let ok_zip = std::process::Command::new("zip").args(["-qr", "t.zip", "src"]).current_dir(&base).status().map(|s| s.success()).unwrap_or(false);
        if ok_zip {
            unzip(&std::fs::read(base.join("t.zip")).unwrap(), &base.join("o2")).unwrap();
            assert_eq!(std::fs::read_to_string(base.join("o2/src/sous/a.txt")).unwrap(), "bonjour");
        }
        assert!(safe_join(&base, "../x").is_none());
        let _ = std::fs::remove_dir_all(base);
    }
}
