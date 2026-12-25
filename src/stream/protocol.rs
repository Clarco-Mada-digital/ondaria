//! Protocoles des serveurs de diffusion : Icecast 2 (PUT et SOURCE), Icecast 1
//! (x-audiocast), Shoutcast v1 et v2. Plus la mise à jour du titre en cours.

use crate::models::{Codec, Protocol, StreamOutput};
use anyhow::{anyhow, bail, Context, Result};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

pub struct StationInfo {
    pub name: String,
    pub description: String,
    pub genre: String,
    pub url: String,
}

pub fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for c in input.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn urlencode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

fn clean(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

fn mime(c: &Codec) -> &'static str {
    match c {
        Codec::Mp3 => "audio/mpeg",
        Codec::Vorbis => "application/ogg",
    }
}

fn mount(cfg: &StreamOutput) -> String {
    let m = cfg.mount.trim();
    if m.is_empty() {
        "/live".into()
    } else if m.starts_with('/') {
        m.into()
    } else {
        format!("/{m}")
    }
}

fn host(cfg: &StreamOutput) -> String {
    cfg.host.trim().trim_start_matches("http://").trim_start_matches("https://").trim_end_matches('/').to_string()
}

fn tcp(host: &str, port: u16) -> Result<TcpStream> {
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .with_context(|| format!("adresse introuvable « {host} » (connexion Internet ?)"))?
        .collect();
    let mut last = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, Duration::from_secs(8)) {
            Ok(s) => {
                s.set_nodelay(true).ok();
                s.set_read_timeout(Some(Duration::from_secs(8))).ok();
                return Ok(s);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(anyhow!("connexion refusée par {host}:{port} : {}", last.map(|e| e.to_string()).unwrap_or_default()))
}

fn read_line(r: &mut impl BufRead) -> Result<String> {
    let mut l = String::new();
    r.read_line(&mut l)?;
    Ok(l.trim_end().to_string())
}

/// Ouvre la connexion source et effectue la poignée de main. La socket retournée
/// est prête à recevoir l'audio encodé.
pub fn connect(cfg: &StreamOutput, info: &StationInfo) -> Result<TcpStream> {
    let h = host(cfg);
    if h.is_empty() {
        bail!("adresse du serveur non renseignée");
    }
    let br = cfg.bitrate;
    let audio_info = format!("ice-samplerate={};ice-bitrate={};ice-channels={}", cfg.sample_rate, br, cfg.channels);
    match cfg.protocol {
        Protocol::Icecast2 | Protocol::IcecastLegacy => {
            let mut s = tcp(&h, cfg.port)?;
            let user = if cfg.user.is_empty() { "source" } else { cfg.user.as_str() };
            let auth = base64(format!("{user}:{}", cfg.password).as_bytes());
            let (method, ver) = if cfg.protocol == Protocol::Icecast2 { ("PUT", "1.1") } else { ("SOURCE", "1.0") };
            let mut req = format!(
                "{method} {} HTTP/{ver}\r\nHost: {h}:{}\r\nAuthorization: Basic {auth}\r\nUser-Agent: Ondaria/{}\r\n\
                 Content-Type: {}\r\nIce-Public: {}\r\nIce-Name: {}\r\nIce-Description: {}\r\nIce-Genre: {}\r\nIce-Url: {}\r\n\
                 Ice-Audio-Info: {audio_info}\r\nIce-Bitrate: {br}\r\n",
                mount(cfg),
                cfg.port,
                env!("CARGO_PKG_VERSION"),
                mime(&cfg.codec),
                cfg.public as u8,
                clean(&info.name),
                clean(&info.description),
                clean(&info.genre),
                clean(&info.url),
            );
            if method == "PUT" {
                req.push_str("Expect: 100-continue\r\n");
            }
            req.push_str("\r\n");
            s.write_all(req.as_bytes())?;
            let mut r = BufReader::new(s.try_clone()?);
            let status = read_line(&mut r)?;
            let code: u16 = status.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
            // Consommer les en-têtes de réponse
            loop {
                let l = read_line(&mut r)?;
                if l.is_empty() {
                    break;
                }
            }
            match code {
                100 | 200 => Ok(s),
                401 => bail!("mot de passe ou utilisateur refusé (401)"),
                403 => bail!("point de montage occupé ou interdit (403)"),
                404 => bail!("point de montage introuvable (404)"),
                0 => bail!("réponse inattendue du serveur : « {status} »"),
                c => bail!("le serveur a refusé la connexion ({c}) : {status}"),
            }
        }
        Protocol::Icecast1 => {
            let mut s = tcp(&h, cfg.port)?;
            let req = format!(
                "SOURCE {} {}\nx-audiocast-name: {}\nx-audiocast-genre: {}\nx-audiocast-url: {}\nx-audiocast-public: {}\n\
                 x-audiocast-bitrate: {br}\nx-audiocast-description: {}\ncontent-type: {}\n\n",
                cfg.password,
                mount(cfg),
                clean(&info.name),
                clean(&info.genre),
                clean(&info.url),
                cfg.public as u8,
                clean(&info.description),
                mime(&cfg.codec)
            );
            s.write_all(req.as_bytes())?;
            let mut r = BufReader::new(s.try_clone()?);
            let l = read_line(&mut r)?;
            if !l.starts_with("OK") {
                bail!("refusé par le serveur Icecast 1 : « {l} »");
            }
            Ok(s)
        }
        Protocol::Shoutcast1 | Protocol::Shoutcast2 => {
            // Shoutcast : la connexion source se fait sur le port + 1
            let mut s = tcp(&h, cfg.port.saturating_add(1))?;
            let pass = if cfg.protocol == Protocol::Shoutcast2 {
                if cfg.user.is_empty() || cfg.user == "source" {
                    format!("{}:#{}", cfg.password, cfg.stream_id.max(1))
                } else {
                    format!("{}:{}:#{}", cfg.user, cfg.password, cfg.stream_id.max(1))
                }
            } else {
                cfg.password.clone()
            };
            s.write_all(format!("{pass}\r\n").as_bytes())?;
            let mut r = BufReader::new(s.try_clone()?);
            let l = read_line(&mut r)?;
            if !l.starts_with("OK") {
                if l.to_lowercase().contains("invalid") {
                    bail!("mot de passe Shoutcast refusé");
                }
                bail!("refusé par le serveur Shoutcast : « {l} »");
            }
            // Le serveur peut envoyer d'autres lignes (icy-caps) ; on les ignore
            s.set_read_timeout(Some(Duration::from_millis(300))).ok();
            let mut junk = [0u8; 256];
            let _ = r.get_mut().read(&mut junk);
            s.set_read_timeout(Some(Duration::from_secs(8))).ok();
            let hdr = format!(
                "content-type:{}\r\nicy-name:{}\r\nicy-genre:{}\r\nicy-url:{}\r\nicy-pub:{}\r\nicy-br:{br}\r\n\r\n",
                mime(&cfg.codec),
                clean(&info.name),
                clean(&info.genre),
                clean(&info.url),
                cfg.public as u8
            );
            s.write_all(hdr.as_bytes())?;
            Ok(s)
        }
    }
}

/// Envoie le titre en cours au serveur (MP3 : via l'interface d'administration).
pub fn send_metadata(cfg: &StreamOutput, text: &str) -> Result<()> {
    let h = host(cfg);
    let song = urlencode(text);
    let (path, auth) = match cfg.protocol {
        Protocol::Icecast2 | Protocol::IcecastLegacy | Protocol::Icecast1 => {
            let user = if cfg.user.is_empty() { "source" } else { cfg.user.as_str() };
            (
                format!("/admin/metadata?mount={}&mode=updinfo&song={song}&charset=UTF-8", urlencode(&mount(cfg))),
                Some(base64(format!("{user}:{}", cfg.password).as_bytes())),
            )
        }
        Protocol::Shoutcast1 => (format!("/admin.cgi?pass={}&mode=updinfo&song={song}", urlencode(&cfg.password)), None),
        Protocol::Shoutcast2 => (
            format!("/admin.cgi?sid={}&pass={}&mode=updinfo&song={song}", cfg.stream_id.max(1), urlencode(&cfg.password)),
            None,
        ),
    };
    let mut s = tcp(&h, cfg.port)?;
    let mut req = format!(
        "GET {path} HTTP/1.0\r\nHost: {h}:{}\r\nUser-Agent: Mozilla/5.0 (Ondaria/{})\r\n",
        cfg.port,
        env!("CARGO_PKG_VERSION")
    );
    if let Some(a) = auth {
        req.push_str(&format!("Authorization: Basic {a}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes())?;
    let mut r = BufReader::new(s);
    let status = read_line(&mut r)?;
    if status.contains(" 200") || status.is_empty() {
        Ok(())
    } else {
        bail!("{status}")
    }
}

/// Nombre d'auditeurs annoncé par le serveur (page d'état publique).
/// `None` : le serveur répond, mais ne donne pas ce nombre.
pub fn listeners(cfg: &StreamOutput) -> Result<Option<u32>> {
    let base = format!("http://{}:{}", host(cfg), cfg.port);
    let fetch = |path: String| -> Result<String> {
        // (certains serveurs Shoutcast ne répondent qu'à un « navigateur »)
        let r = ureq::get(&format!("{base}{path}")).set("User-Agent", "Mozilla/5.0").timeout(Duration::from_secs(8)).call()?;
        let mut t = Vec::new();
        r.into_reader().take(1 << 20).read_to_end(&mut t)?;
        Ok(String::from_utf8_lossy(&t).into_owned())
    };
    Ok(match cfg.protocol {
        Protocol::Icecast2 | Protocol::IcecastLegacy | Protocol::Icecast1 => icecast_listeners(&fetch("/status-json.xsl".into())?, &mount(cfg)),
        Protocol::Shoutcast2 => {
            let v: serde_json::Value = serde_json::from_str(&fetch(format!("/stats?sid={}&json=1", cfg.stream_id.max(1)))?)?;
            v["currentlisteners"].as_u64().map(|n| n as u32)
        }
        Protocol::Shoutcast1 => shoutcast1_listeners(&fetch("/7.html".into())?),
    })
}

/// « source » est un objet s'il n'y a qu'un flux sur le serveur, sinon une liste.
fn icecast_listeners(json: &str, mount: &str) -> Option<u32> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let src = &v["icestats"]["source"];
    let one = std::slice::from_ref(src);
    let list = src.as_array().map(|a| a.as_slice()).unwrap_or(one);
    let path = |u: &str| u.split_once("://").map(|(_, r)| r).unwrap_or(u).find('/').map(|i| u.split_once("://").map(|(_, r)| r).unwrap_or(u)[i..].to_string());
    list.iter().find(|s| s["listenurl"].as_str().and_then(path).as_deref() == Some(mount)).and_then(|s| s["listeners"].as_u64()).map(|n| n as u32)
}

/// « <body>5,1,10,100,5,128,Titre</body> » : le premier nombre.
fn shoutcast1_listeners(html: &str) -> Option<u32> {
    let l = html.to_lowercase();
    let body = l.split_once("<body>").map(|(_, r)| r).unwrap_or(&l);
    body.split(',').next()?.trim().parse().ok()
}

/// Test de connexion rapide (pour le bouton « Tester »).
pub fn test(cfg: &StreamOutput, info: &StationInfo) -> Result<String> {
    let s = connect(cfg, info)?;
    drop(s);
    Ok("Connexion acceptée par le serveur ✔".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auditeurs() {
        let one = r#"{"icestats":{"source":{"listenurl":"http://radio.example:8000/live","listeners":7}}}"#;
        assert_eq!(icecast_listeners(one, "/live"), Some(7));
        assert_eq!(icecast_listeners(one, "/autre"), None);
        let two = r#"{"icestats":{"source":[{"listenurl":"http://h:8000/a","listeners":1},{"listenurl":"http://h:8000/live","listeners":12}]}}"#;
        assert_eq!(icecast_listeners(two, "/live"), Some(12));
        assert_eq!(icecast_listeners(r#"{"icestats":{}}"#, "/live"), None);
        assert_eq!(shoutcast1_listeners("<HTML><head></head><body>5,1,10,100,5,128,Titre</body></html>"), Some(5));
    }
}
