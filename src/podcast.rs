//! Podcasts automatiques et page publique de la station (fonction optionnelle).
//!
//! Les fichiers des dossiers choisis (directs enregistrés, interventions…)
//! sont publiés dans un flux RSS de podcast (/podcast.xml) que toutes les
//! applications savent lire, et sur une page publique (/radio) : écoute en
//! direct, titre en cours, derniers épisodes, lien pour envoyer un message.
//! Les adresses des fichiers ne révèlent jamais les chemins de l'ordinateur.

use crate::app::App;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct PodcastFeature {
    pub enabled: bool,
    pub title: String,
    pub description: String,
    pub author: String,
    /// Dossiers publiés (directs enregistrés, émissions…)
    pub folders: Vec<String>,
    pub max_items: u32,
    /// Page publique /radio
    pub page: bool,
}

impl Default for PodcastFeature {
    fn default() -> Self {
        Self { enabled: false, title: String::new(), description: String::new(), author: String::new(), folders: vec![], max_items: 30, page: true }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Episode {
    pub id: String,
    pub title: String,
    pub date: String,
    pub size: u64,
    pub seconds: f64,
    #[serde(skip)]
    pub path: PathBuf,
}

/// Identifiant public d'un fichier (empreinte de son chemin).
fn id_of(p: &std::path::Path) -> String {
    let h = Sha256::digest(p.to_string_lossy().as_bytes());
    h.iter().take(10).map(|b| format!("{b:02x}")).collect()
}

/// Les épisodes publiés, du plus récent au plus ancien.
pub fn episodes(app: &App) -> Vec<Episode> {
    let f = app.settings().features.podcast;
    let mut v: Vec<Episode> = vec![];
    for dir in &f.folders {
        for p in crate::rules::list_files(std::path::Path::new(dir), false) {
            let meta = std::fs::metadata(&p).ok();
            let mtime = meta.as_ref().and_then(|m| m.modified().ok()).map(chrono::DateTime::<chrono::Local>::from);
            let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            // « 2026-12-03 - Le grand direct » → date et titre
            let (date, title) = match crate::rules::detect_dates(&stem, &[]).first() {
                Some(d) => (d.and_hms_opt(12, 0, 0).and_then(|x| x.and_local_timezone(chrono::Local).single()), stem.split_once(" - ").map(|x| x.1).unwrap_or(&stem).to_string()),
                None => (mtime, stem.clone()),
            };
            let date = date.or(mtime).map(|d| d.to_rfc2822()).unwrap_or_default();
            let seconds = crate::library::get_track_by_path(&app.db, &p.to_string_lossy()).map(|t| t.duration).unwrap_or(0.0);
            v.push(Episode { id: id_of(&p), title, date, size: meta.map(|m| m.len()).unwrap_or(0), seconds, path: p });
        }
    }
    v.sort_by_key(|e| std::cmp::Reverse(chrono::DateTime::parse_from_rfc2822(&e.date).map(|d| d.timestamp()).unwrap_or(0)));
    v.truncate(f.max_items.clamp(1, 500) as usize);
    v
}

pub fn find(app: &App, id: &str) -> Option<PathBuf> {
    episodes(app).into_iter().find(|e| e.id == id).map(|e| e.path)
}

fn x(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Flux RSS (iTunes / Apple Podcasts, Spotify, AntennaPod…).
pub fn rss(app: &App, base: &str) -> String {
    let s = app.settings();
    let f = s.features.podcast.clone();
    let title = if f.title.is_empty() { s.station_name.clone() } else { f.title.clone() };
    let items: String = episodes(app)
        .iter()
        .map(|e| {
            let mime = mime_guess::from_path(&e.path).first_or_octet_stream();
            let dur = e.seconds as u64;
            format!(
                "<item><title>{}</title><guid isPermaLink=\"false\">{}</guid><pubDate>{}</pubDate><enclosure url=\"{base}/podcast/{}\" length=\"{}\" type=\"{mime}\"/><itunes:duration>{}:{:02}:{:02}</itunes:duration></item>",
                x(&e.title), e.id, e.date, e.id, e.size, dur / 3600, dur / 60 % 60, dur % 60
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd"><channel>
<title>{t}</title><link>{base}/radio</link><language>fr</language>
<description>{d}</description><itunes:author>{a}</itunes:author><itunes:explicit>false</itunes:explicit>
<itunes:image href="{base}/icon.svg"/>
{items}
</channel></rss>"#,
        t = x(&title),
        d = x(if f.description.is_empty() { &s.station_slogan } else { &f.description }),
        a = x(if f.author.is_empty() { &s.station_name } else { &f.author }),
    )
}

/// Page publique de la station.
pub fn page(app: &App, base: &str) -> String {
    let s = app.settings();
    let station = x(&s.station_name);
    let eps: String = episodes(app)
        .iter()
        .take(20)
        .map(|e| {
            let d = chrono::DateTime::parse_from_rfc2822(&e.date).map(|d| d.format("%d/%m/%Y").to_string()).unwrap_or_default();
            format!("<li><div><b>{}</b> <span class=m>{d}</span></div><audio controls preload=none src=\"{base}/podcast/{}\"></audio></li>", x(&e.title), e.id)
        })
        .collect();
    let listen = if s.server.public_listen {
        format!("<section><h2>En direct</h2><audio controls preload=none src=\"{base}/ecoute.mp3\"></audio><p id=np class=m></p></section>")
    } else {
        "<p id=np class=m></p>".into()
    };
    let msg = if s.features.messages.enabled && s.features.messages.open {
        format!("<p><a class=btn href=\"{base}/communiquer\">✉ Envoyer un message à la radio</a></p>")
    } else {
        String::new()
    };
    let podcasts = if eps.is_empty() { String::new() } else { format!("<section><h2>À réécouter</h2><p class=m><a href=\"{base}/podcast.xml\">Flux du podcast</a> (à ajouter dans votre application de podcasts)</p><ul>{eps}</ul></section>") };
    format!(
        r#"<!doctype html><html lang="fr"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{station}</title>
<link rel="alternate" type="application/rss+xml" title="{station}" href="{base}/podcast.xml">
<style>body{{font-family:system-ui,sans-serif;background:#14110d;color:#f3ead9;margin:0;padding:24px;display:flex;justify-content:center}}main{{width:100%;max-width:640px}}
h1{{color:#e8a33d;margin:0 0 4px}}h2{{font-size:1.1rem;margin:28px 0 10px}}.m{{color:#a89a83;font-size:.9rem}}audio{{width:100%;margin-top:6px}}
ul{{list-style:none;padding:0;display:flex;flex-direction:column;gap:14px}}a{{color:#e8a33d}}.btn{{display:inline-block;background:#e8a33d;color:#14110d;padding:12px 18px;border-radius:12px;text-decoration:none;font-weight:700}}</style></head>
<body><main><h1>{station}</h1><p class=m>{slogan}</p>{listen}{msg}{podcasts}</main>
<script>async function np(){{try{{const r=await fetch('{base}/public/nowplaying.json');const j=await r.json();
document.getElementById('np').textContent=j.now?('En ce moment : '+j.now.title+(j.now.artist?' — '+j.now.artist:'')):''}}catch(e){{}}}}np();setInterval(np,20000)</script></body></html>"#,
        slogan = x(&s.station_slogan),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifiants() {
        let a = id_of(std::path::Path::new("/a/b.mp3"));
        assert_eq!(a.len(), 20);
        assert_ne!(a, id_of(std::path::Path::new("/a/c.mp3")));
        assert_eq!(x("a & <b>"), "a &amp; &lt;b&gt;");
    }
}
