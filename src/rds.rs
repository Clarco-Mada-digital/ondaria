//! RDS (fonction optionnelle) : le titre en cours envoyé à l'encodeur RDS de
//! l'émetteur FM, pour l'afficher sur les autoradios. Les encodeurs se pilotent
//! de façons différentes : commande réseau (TCP / UDP, ex. « RT=Artiste - Titre »),
//! adresse web, ou fichier texte surveillé par l'encodeur. Tout est réglable.

use crate::app::App;
use crate::audio::engine::EngineEvent;
use crate::models::ItemKind;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct RdsFeature {
    pub enabled: bool,
    /// « tcp », « udp », « http », « fichier »
    pub mode: String,
    pub host: String,
    pub port: u16,
    /// Commande envoyée (tcp/udp/fichier) : {title} {artist} {station} {text}
    pub template: String,
    /// Adresse web (mode http) ; {text} est encodé
    pub url: String,
    pub file: String,
    /// Texte quand ce n'est pas de la musique (jingles, pubs…), vide = ne rien envoyer
    pub idle_text: String,
    /// Retirer les accents (certains encodeurs ne les affichent pas)
    pub ascii: bool,
    pub max_len: u32,
}

impl Default for RdsFeature {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: "tcp".into(),
            host: String::new(),
            port: 7000,
            template: "RT={text}\r\n".into(),
            url: String::new(),
            file: String::new(),
            idle_text: "{station}".into(),
            ascii: true,
            max_len: 64,
        }
    }
}

fn unaccent(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'À' | 'Â' | 'Ä' | 'Á' => 'A',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'î' | 'ï' | 'í' => 'i',
            'Î' | 'Ï' => 'I',
            'ô' | 'ö' | 'ó' | 'õ' => 'o',
            'Ô' | 'Ö' => 'O',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'Ù' | 'Û' | 'Ü' => 'U',
            'ç' => 'c',
            'Ç' => 'C',
            'ñ' => 'n',
            '’' | '‘' => '\'',
            '«' | '»' | '“' | '”' => '"',
            '–' | '—' => '-',
            c if c.is_ascii() => c,
            _ => ' ',
        })
        .collect()
}

/// Texte à afficher (« Artiste - Titre »), nettoyé et raccourci.
pub fn text_for(f: &RdsFeature, station: &str, title: &str, artist: &str, music: bool) -> Option<String> {
    let raw = if music {
        if artist.trim().is_empty() { title.trim().to_string() } else { format!("{} - {}", artist.trim(), title.trim()) }
    } else if f.idle_text.trim().is_empty() {
        return None;
    } else {
        f.idle_text.replace("{station}", station)
    };
    let mut t: String = raw.chars().filter(|c| !c.is_control()).collect();
    if f.ascii {
        t = unaccent(&t);
    }
    Some(t.chars().take(f.max_len.clamp(8, 128) as usize).collect())
}

fn fill(tpl: &str, text: &str, title: &str, artist: &str, station: &str) -> String {
    tpl.replace("\\r", "\r").replace("\\n", "\n").replace("{text}", text).replace("{title}", title).replace("{artist}", artist).replace("{station}", station)
}

/// Envoie un texte à l'encodeur.
pub fn send(f: &RdsFeature, text: &str, title: &str, artist: &str, station: &str) -> Result<()> {
    match f.mode.as_str() {
        "udp" => {
            let sock = std::net::UdpSocket::bind("0.0.0.0:0")?;
            sock.send_to(fill(&f.template, text, title, artist, station).as_bytes(), (f.host.trim(), f.port)).context("envoi UDP")?;
        }
        "http" => {
            let enc: String = text.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            let url = f.url.replace("{text}", &enc);
            anyhow::ensure!(url.starts_with("http://") || url.starts_with("https://"), "adresse web invalide");
            ureq::get(&url).timeout(Duration::from_secs(5)).call().context("encodeur injoignable")?;
        }
        "fichier" => {
            anyhow::ensure!(!f.file.trim().is_empty(), "choisissez le fichier");
            std::fs::write(f.file.trim(), fill(&f.template, text, title, artist, station)).context("écriture du fichier RDS")?;
        }
        _ => {
            let addr = std::net::ToSocketAddrs::to_socket_addrs(&(f.host.trim(), f.port))?.next().context("adresse de l'encodeur invalide")?;
            let mut s = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3)).context("encodeur injoignable")?;
            s.set_write_timeout(Some(Duration::from_secs(3)))?;
            s.write_all(fill(&f.template, text, title, artist, station).as_bytes())?;
        }
    }
    Ok(())
}

pub fn spawn(app: Arc<App>) {
    let mut rx = app.engine.events.subscribe();
    tokio::spawn(async move {
        let mut last = String::new();
        let mut failing = false;
        while let Ok(ev) = rx.recv().await {
            let EngineEvent::Started { item, .. } = ev else { continue };
            let s = app.settings();
            let f = s.features.rds.clone();
            if !f.enabled {
                continue;
            }
            let music = matches!(item.kind, ItemKind::Music | ItemKind::Show);
            let Some(text) = text_for(&f, &s.station_name, &item.title, &item.artist, music) else { continue };
            if text == last {
                continue;
            }
            last = text.clone();
            let station = s.station_name.clone();
            let a = app.clone();
            let r = tokio::task::spawn_blocking(move || send(&f, &text, &item.title, &item.artist, &station)).await;
            match r {
                Ok(Err(e)) if !failing => {
                    failing = true;
                    a.alert(format!("⚠️ RDS : {e:#} — le titre n'est plus affiché sur les autoradios"), false);
                }
                Ok(Ok(())) => failing = false,
                _ => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn textes() {
        let f = RdsFeature::default();
        assert_eq!(text_for(&f, "Radio Soleil", "Tsiky", "Mahaléo", true).unwrap(), "Mahaleo - Tsiky");
        assert_eq!(text_for(&f, "Radio Soleil", "Pub", "", false).unwrap(), "Radio Soleil");
        assert_eq!(fill("RT={text}\\r\\n", "A - B", "B", "A", "R"), "RT=A - B\r\n");
        let long = "x".repeat(100);
        assert_eq!(text_for(&f, "R", &long, "", true).unwrap().len(), 64);
    }
    #[test]
    fn envoi_tcp() {
        // un faux encodeur qui reçoit la commande
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut c, _) = l.accept().unwrap();
            let mut s = String::new();
            std::io::Read::read_to_string(&mut c, &mut s).unwrap();
            s
        });
        let f = RdsFeature { host: "127.0.0.1".into(), port, ..Default::default() };
        send(&f, "Mahaleo - Tsiky", "Tsiky", "Mahaleo", "R").unwrap();
        assert_eq!(h.join().unwrap(), "RT=Mahaleo - Tsiky\r\n");
    }
}
