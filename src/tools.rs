//! Outils embarqués : Ondaria télécharge et tient à jour ses propres copies
//! portables, rangées dans « <données>/outils ». Rien n'est installé dans le
//! système, rien ne dépend de Python, de pip ou des versions de la distribution.
//!
//! - yt-dlp : récupère le son de YouTube, Facebook, SoundCloud… (mis à jour chaque jour)
//! - Deno : moteur JavaScript dont yt-dlp a besoin pour lire YouTube
//! - Piper : voix de synthèse hors ligne (programme autonome)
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
    let mut raw = vec![];
    flate2::read::GzDecoder::new(data).read_to_end(&mut raw)?;
    let octal = |b: &[u8]| -> usize {
        let s: String = b.iter().take_while(|c| **c != 0).map(|c| *c as char).collect();
        usize::from_str_radix(s.trim(), 8).unwrap_or(0)
    };
    let cstr = |b: &[u8]| -> String { String::from_utf8_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]).to_string() };
    let mut p = 0;
    let mut long_name: Option<String> = None;
    while p + 512 <= raw.len() {
        let h = &raw[p..p + 512];
        if h.iter().all(|c| *c == 0) {
            break;
        }
        let size = octal(&h[124..136]);
        let kind = h[156];
        let mut name = cstr(&h[0..100]);
        if &h[257..262] == b"ustar" {
            let prefix = cstr(&h[345..500]);
            if !prefix.is_empty() {
                name = format!("{prefix}/{name}");
            }
        }
        if let Some(n) = long_name.take() {
            name = n;
        }
        let body = p + 512;
        let end = (body + size).min(raw.len());
        match kind {
            b'L' => long_name = Some(cstr(&raw[body..end])),
            b'5' => {
                if let Some(o) = safe_join(dest, &name) {
                    std::fs::create_dir_all(o)?;
                }
            }
            b'0' | 0 | b'7' => {
                if let Some(o) = safe_join(dest, &name) {
                    if let Some(d) = o.parent() {
                        std::fs::create_dir_all(d)?;
                    }
                    std::fs::write(&o, &raw[body..end])?;
                    if octal(&h[100..108]) & 0o111 != 0 {
                        set_exec(&o);
                    }
                }
            }
            b'2' => {
                #[cfg(unix)]
                if let Some(o) = safe_join(dest, &name) {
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
        p = body + size.div_ceil(512) * 512;
    }
    Ok(())
}

fn fetch_bytes(url: &str) -> Result<Vec<u8>> {
    tracing::info!("téléchargement {url}");
    let resp = ureq::get(url).timeout(std::time::Duration::from_secs(900)).call().with_context(|| format!("téléchargement de {url}"))?;
    let mut v = vec![];
    resp.into_reader().take(500 * 1024 * 1024).read_to_end(&mut v)?;
    Ok(v)
}

/// Télécharge une archive et l'installe dans `outils/<nom>` (remplacement atomique).
fn install_archive(data_dir: &Path, name: &str, url: &str) -> Result<PathBuf> {
    let bytes = fetch_bytes(url)?;
    let base = dir(data_dir);
    let tmp = base.join(format!("{name}.nouveau"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    if url.ends_with(".zip") {
        unzip(&bytes, &tmp)?;
    } else {
        untar_gz(&bytes, &tmp)?;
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

// ------------------------------------------------------------------ Voix Piper

pub const DEFAULT_VOICE: &str = "fr_FR-siwis-medium";
const VOICES_BASE: &str = "https://huggingface.co/rhasspy/piper-voices/resolve/main/";

pub fn voices_dir(data_dir: &Path) -> PathBuf {
    dir(data_dir).join("voix")
}

/// « fr_FR-siwis-medium » → « fr/fr_FR/siwis/medium/fr_FR-siwis-medium »
fn voice_remote_path(key: &str) -> Option<String> {
    let (code, rest) = key.split_once('-')?;
    let (name, quality) = rest.rsplit_once('-')?;
    let family = code.split('_').next()?;
    Some(format!("{family}/{code}/{name}/{quality}/{key}"))
}

pub fn voice_installed(data_dir: &Path, key: &str) -> bool {
    let d = voices_dir(data_dir);
    d.join(format!("{key}.onnx")).exists() && d.join(format!("{key}.onnx.json")).exists()
}

/// Le modèle d'une voix (téléchargé au premier besoin).
pub fn voice_model(data_dir: &Path, key: &str) -> Result<PathBuf> {
    let key = if key.trim().is_empty() { DEFAULT_VOICE } else { key.trim() };
    anyhow::ensure!(key.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)), "nom de voix invalide");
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
    anyhow::ensure!(key.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)), "nom de voix invalide");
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
    pub language: String,
    pub code: String,
    pub quality: String,
    pub speakers: Vec<String>,
    pub size_mb: f64,
    pub installed: bool,
}

/// Catalogue officiel des voix Piper (gardé une semaine en cache).
pub fn catalogue(data_dir: &Path) -> Result<Vec<VoiceInfo>> {
    let d = voices_dir(data_dir);
    std::fs::create_dir_all(&d)?;
    let cache = d.join("catalogue.json");
    let old = std::fs::metadata(&cache).and_then(|m| m.modified()).map(|t| t.elapsed().map(|e| e.as_secs() > 7 * 86400).unwrap_or(true)).unwrap_or(true);
    if old {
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
        });
    }
    out.sort_by(|a, b| (&a.code, &a.key).cmp(&(&b.code, &b.key)));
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

fn dir_size(p: &Path) -> u64 {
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
        .unwrap_or(0);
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
            desc: "Les voix installées (fichiers de modèle Piper).",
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
