//! Directs extérieurs passés à l'antenne : radio, YouTube, Facebook…
//!
//! - `open` : d'une adresse (flux, vidéo, chaîne, page) au son décodé ;
//! - `LiveDecoder` : ce que lit la platine, alimenté par un fil à part, qui se
//!   reconnecte tout seul ;
//! - `follow` : suit un direct pendant sa durée. Il n'entre à l'antenne que
//!   lorsque le son arrive (jamais de blanc en l'attendant) ; s'il tombe, la
//!   programmation reprend, et il revient dès qu'il est de nouveau là.

use crate::app::App;
use crate::audio::decoder::Decoder;
use crate::audio::engine::{next_uid, Cmd, EngineEvent, QueueItem};
use crate::audio::segments::Segments;
use crate::models::{Event, ItemKind, StartMode, K_EVENTS};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn init(data_dir: PathBuf) {
    let _ = DATA_DIR.set(data_dir);
}

// ------------------------------------------------------------------ De l'adresse au flux

/// Rien en direct à cette adresse : ni une panne, ni une coupure.
#[derive(Debug)]
struct NotLive(&'static str);
impl std::fmt::Display for NotLive {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for NotLive {}
const NOTHING: NotLive = NotLive("rien en direct à cette adresse pour l'instant");

fn is_site(host: &str, names: &[&str]) -> bool {
    names.iter().any(|n| host == *n || host.strip_suffix(n).is_some_and(|h| h.ends_with('.')))
}

/// Une chaîne YouTube → son direct du moment.
fn youtube_page(u: &url::Url) -> String {
    let mut parts = u.path_segments().map(|p| p.collect::<Vec<_>>()).unwrap_or_default();
    parts.retain(|p| !p.is_empty());
    let n = match parts.first() {
        Some(p) if p.starts_with('@') => 1,
        Some(&"channel" | &"c" | &"user") if parts.len() > 1 => 2,
        _ => return u.to_string(),
    };
    format!("https://www.youtube.com/{}/live", parts[..n].join("/"))
}

#[derive(Debug, PartialEq)]
enum Facebook {
    Video(String),
    Page(String),
}

fn facebook_target(u: &url::Url) -> Option<Facebook> {
    let digits = |s: &str| s.len() >= 8 && s.bytes().all(|b| b.is_ascii_digit());
    let query = |k: &str| u.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.to_string());
    let parts: Vec<&str> = u.path_segments()?.filter(|p| !p.is_empty()).collect();
    if let Some(i) = parts.iter().position(|p| matches!(*p, "videos" | "reel")) {
        if let Some(id) = parts[i + 1..].iter().take(2).find(|p| digits(p)) {
            return Some(Facebook::Video(id.to_string()));
        }
    }
    if let Some(v) = query("v").filter(|v| digits(v)) {
        return Some(Facebook::Video(v));
    }
    let page = |n: &str| Some(Facebook::Page(format!("https://www.facebook.com/{n}/live")));
    match parts.first()? {
        // Lien de partage : la page où il mène dit de quelle vidéo il s'agit.
        _ if u.host_str() == Some("fb.watch") => Some(Facebook::Page(u.to_string())),
        &"share" | &"watch" | &"story.php" => Some(Facebook::Page(u.to_string())),
        &"profile.php" => page(&query("id")?),
        &"pages" | &"people" => page(parts.get(2)?),
        n => page(n),
    }
}

/// Le direct en cours d'après une page Facebook.
fn facebook_live_id(html: &str) -> Option<String> {
    let id = |s: &str| {
        let d: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        (d.len() >= 8 && s[d.len()..].starts_with('"')).then_some(d)
    };
    if let Some(d) = html.split("\"currently_live_video\":{\"id\":\"").nth(1).and_then(id) {
        return Some(d);
    }
    html.split("\"id\":\"").skip(1).find_map(|s| {
        let d = id(s)?;
        let near = s.split(['{', '}']).next().unwrap_or("");
        (near.contains("\"broadcast_status\":\"LIVE\"") || near.contains("\"is_live_streaming\":true")).then_some(d)
    })
}

/// L'adresse du son dans la page d'intégration publique d'une vidéo Facebook.
fn facebook_manifest(html: &str) -> Option<String> {
    ["\"hd_src\":", "\"sd_src\":"].iter().find_map(|k| {
        let s = html.split(k).nth(1)?.strip_prefix('"')?;
        let url: String = serde_json::from_str(&format!("\"{}\"", s.split('"').next()?)).ok()?;
        url.split('?').next().unwrap_or("").ends_with(".mpd").then_some(url)
    })
}

fn facebook(u: &url::Url) -> Result<String> {
    let get = |url: &str| -> Result<String> {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build();
        let r = agent
            .get(url)
            .set("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36")
            .set("Accept", "text/html")
            .set("Sec-Fetch-Mode", "navigate")
            .call()
            .context("Facebook ne répond pas")?;
        let mut v = vec![];
        std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), 16 << 20), &mut v)?;
        Ok(String::from_utf8_lossy(&v).into_owned())
    };
    let id = match facebook_target(u).context("lien Facebook non reconnu : donnez la vidéo ou la page")? {
        Facebook::Video(id) => id,
        Facebook::Page(p) => facebook_live_id(&get(&p)?).ok_or(NOTHING)?,
    };
    let href: String = url::form_urlencoded::byte_serialize(format!("https://www.facebook.com/watch/?v={id}").as_bytes()).collect();
    let html = get(&format!("https://www.facebook.com/plugins/video.php?href={href}"))?;
    Ok(facebook_manifest(&html).ok_or(NotLive("pas de direct public ici (terminé, pas commencé, ou réservé)"))?)
}

/// YouTube et les autres sites, par yt-dlp : (adresse du son, titre).
fn site(page: &str) -> Result<(String, String)> {
    let dir = DATA_DIR.get().context("données introuvables")?;
    let out = crate::links::ytdlp(dir, page)?
        .args(["--no-playlist", "--socket-timeout", "20"])
        .args(["-f", "ba[protocol^=m3u8][acodec=mp4a.40.2]/w[protocol^=m3u8][acodec=mp4a.40.2]/ba[protocol^=m3u8]/w[protocol^=m3u8]/ba/w"])
        .args(["--print", "%(is_live)s", "--print", "%(title)s", "--print", "urls", "--", page])
        .output()
        .context("lancement de yt-dlp")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let l: Vec<&str> = text.lines().collect();
    if l.len() < 3 {
        let err = crate::links::ytdlp_error(&out.stderr);
        if ["not currently live", "will begin", "Premieres in", "Offline", "offline"].iter().any(|k| err.contains(k)) {
            return Err(NOTHING.into());
        }
        anyhow::bail!("{err}");
    }
    if l[0] != "True" {
        return Err(NotLive("ce n'est pas un direct en cours : cherchez-le plutôt dans « En ligne », il sera téléchargé").into());
    }
    Ok((l[2].to_string(), l[1].to_string()))
}

/// Ouvre un direct, d'où qu'il vienne. Retourne le décodeur et le titre, s'il est connu.
pub fn open(url: &str, rate: u32) -> Result<(Decoder, String)> {
    crate::links::check_url(url)?;
    let u = url::Url::parse(url.trim())?;
    let host = u.host_str().unwrap_or("").to_string();
    let mut title = String::new();
    let mut resolved = true;
    let mut addr = if is_site(&host, &["youtube.com", "youtu.be"]) {
        let (a, t) = site(&youtube_page(&u))?;
        title = t;
        a
    } else if is_site(&host, &["facebook.com", "fb.watch"]) {
        facebook(&u)?
    } else {
        resolved = false;
        u.to_string()
    };
    // (pas de délai global : un direct dure ; seulement connexion et silence réseau)
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(20))
        .user_agent("Ondaria (relais)")
        .build();
    for _ in 0..4 {
        let r = match agent.get(&addr).call() {
            // Un site qui refuse les programmes : yt-dlp saura peut-être.
            Err(ureq::Error::Status(..)) if !resolved => {
                resolved = true;
                (addr, title) = site(&addr)?;
                continue;
            }
            r => r.map_err(|e| anyhow::anyhow!("flux injoignable : {e}"))?,
        };
        let at = r.get_url().to_string();
        let kind = r.content_type().to_ascii_lowercase();
        let path = at.split(['?', '#']).next().unwrap_or("").to_ascii_lowercase();
        if ["mpegurl", "dash+xml", "scpls"].iter().any(|k| kind.contains(k)) || [".m3u8", ".m3u", ".mpd", ".pls"].iter().any(|e| path.ends_with(e)) {
            let text = r.into_string()?;
            if text.contains("#EXT-X-") || text.contains("<MPD") {
                let (s, hint) = Segments::open(agent, &at, &text)?;
                return Ok((Decoder::from_stream(Box::new(s), hint, rate)?, title));
            }
            // Simple liste (M3U, PLS) : la première adresse
            addr = text
                .lines()
                .map(|l| l.trim().split_once('=').filter(|(k, _)| k.starts_with("File")).map(|(_, v)| v).unwrap_or(l.trim()))
                .find(|l| l.starts_with("http"))
                .context("cette liste ne contient aucune adresse")?
                .to_string();
            continue;
        }
        if kind.contains("html") {
            anyhow::ensure!(!resolved, "aucun flux à cette adresse");
            resolved = true;
            (addr, title) = site(&at)?;
            continue;
        }
        let hint = match kind.as_str() {
            k if k.contains("mpeg") || k.contains("mp3") => "mp3",
            k if k.contains("aac") => "aac",
            k if k.contains("ogg") => "ogg",
            _ => path.rsplit('.').next().unwrap_or(""),
        };
        return Ok((Decoder::from_stream(r.into_reader(), hint, rate)?, title));
    }
    anyhow::bail!("adresse introuvable : trop de listes à la suite")
}

// ------------------------------------------------------------------ Lecture

/// Sans son depuis ce temps, le direct rend l'antenne.
const SILENCE: f64 = 15.0;

/// Partagé entre le fil qui reçoit le direct et la platine qui le joue.
#[derive(Default)]
struct Feed {
    ring: Mutex<VecDeque<f32>>,
    stop: AtomicBool,
    /// La platine a renoncé (coupure trop longue, ou direct terminé).
    lost: AtomicBool,
    /// Le site dit qu'il n'y a plus (ou pas encore) de direct.
    gone: AtomicBool,
    title: Mutex<String>,
    error: Mutex<String>,
}

pub struct LiveDecoder {
    feed: Arc<Feed>,
    produced: u64,
    starved: u64,
    rate: u32,
}

/// Directs connectés d'avance, en attente de leur platine.
static READY: Mutex<Option<HashMap<u64, LiveDecoder>>> = Mutex::new(None);

/// Le direct préparé pour cet élément ; sinon on se connecte maintenant.
pub fn take(uid: u64, url: &str, rate: u32) -> LiveDecoder {
    READY.lock().as_mut().and_then(|m| m.remove(&uid)).unwrap_or_else(|| LiveDecoder::start(url.to_string(), rate))
}

impl LiveDecoder {
    pub fn start(url: String, rate: u32) -> Self {
        let feed = Arc::new(Feed::default());
        let f = feed.clone();
        let _ = std::thread::Builder::new().name("ondaria-direct".into()).spawn(move || {
            let cap = rate as usize * 2 * 8; // 8 s d'avance au plus
            let mut buf = vec![0f32; 4096 * 2];
            let mut wait = 1;
            while !f.stop.load(Relaxed) {
                match open(&url, rate) {
                    Ok((mut dec, title)) => {
                        tracing::info!("direct : connecté à {url}");
                        *f.title.lock() = title;
                        f.gone.store(false, Relaxed);
                        let mut got = 0;
                        while !f.stop.load(Relaxed) {
                            if f.ring.lock().len() > cap {
                                std::thread::sleep(Duration::from_millis(50));
                                continue;
                            }
                            let n = dec.read(&mut buf);
                            if n == 0 {
                                break; // flux coupé : on se reconnecte
                            }
                            got += n;
                            f.ring.lock().extend(buf[..n * 2].iter().copied());
                        }
                        // Une connexion qui ne donne rien ne compte pas comme un succès.
                        if got > rate as usize * 10 {
                            wait = 1;
                        }
                        *f.error.lock() = "le flux s'est coupé".into();
                    }
                    Err(e) => {
                        tracing::warn!("direct {url} : {e:#}");
                        f.gone.store(e.is::<NotLive>(), Relaxed);
                        *f.error.lock() = format!("{e:#}");
                    }
                }
                for _ in 0..wait * 10 {
                    if f.stop.load(Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                wait = (wait * 2).min(15);
            }
        });
        Self { feed, produced: 0, starved: 0, rate }
    }

    pub fn position(&self) -> f64 {
        self.produced as f64 / self.rate as f64
    }

    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let want = out.len() / 2;
        let mut r = self.feed.ring.lock();
        let have = (r.len() / 2).min(want);
        for (o, s) in out.iter_mut().zip(r.drain(..have * 2)) {
            *o = s;
        }
        drop(r);
        if have == want {
            self.starved = 0;
        } else {
            self.starved += (want - have) as u64;
            if self.feed.gone.load(Relaxed) || self.starved as f64 > SILENCE * self.rate as f64 {
                self.feed.lost.store(true, Relaxed);
                self.produced += have as u64;
                return have; // la programmation reprend
            }
            out[have * 2..].fill(0.0); // réseau lent : un instant de silence
        }
        self.produced += want as u64;
        want
    }

    /// Attend que le son arrive. Faux : pas de direct pour l'instant.
    fn wait_ready(&self, max: Duration, cancelled: &dyn Fn() -> bool) -> bool {
        let t = Instant::now();
        while t.elapsed() < max && !cancelled() && !self.feed.gone.load(Relaxed) {
            if self.feed.ring.lock().len() > self.rate as usize * 2 * 2 {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

impl Drop for LiveDecoder {
    fn drop(&mut self) {
        self.feed.stop.store(true, Relaxed);
    }
}

// ------------------------------------------------------------------ Suivi

/// Un direct à passer à l'antenne.
pub struct Request {
    pub url: String,
    /// Vide : le titre donné par le site, sinon le nom du site.
    pub title: String,
    pub origin: String,
    pub color: String,
    pub minutes: u32,
    pub start: StartMode,
    pub intro: Option<QueueItem>,
    pub outro: Option<QueueItem>,
    /// L'automatisation à l'origine (désactivée ou supprimée : on n'attend plus).
    pub event: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Status {
    pub id: u64,
    pub title: String,
    pub url: String,
    /// « connecting », « waiting » (pas encore en direct ou coupé), « on_air »
    pub state: String,
    pub message: String,
    /// Fin prévue « AAAA-MM-JJTHH:MM:SS »
    pub until: String,
}

static FOLLOWED: Mutex<Vec<Status>> = Mutex::new(Vec::new());

pub fn status() -> Vec<Status> {
    FOLLOWED.lock().clone()
}

/// N'attend plus ce direct ; s'il est à l'antenne, on passe à la suite.
pub fn cancel(app: &App, id: u64) {
    FOLLOWED.lock().retain(|s| s.id != id);
    if app.engine.snapshot.read().current.as_ref().is_some_and(|c| c.item.uid == id) {
        app.engine.send(Cmd::Skip);
    }
}

fn update(id: u64, state: &str, message: &str) {
    if let Some(s) = FOLLOWED.lock().iter_mut().find(|s| s.id == id) {
        (s.state, s.message) = (state.into(), message.into());
    }
}

pub fn site_name(url: &str) -> String {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_else(|| url.to_string())
}

/// Délai avant de réessayer : court au début, puis plus rare (YouTube bloque
/// les ordinateurs qui demandent trop souvent).
fn retry_after(waited: Duration) -> Duration {
    Duration::from_secs(if waited < Duration::from_secs(600) { 45 } else { 180 })
}

pub fn follow(app: Arc<App>, req: Request) -> Result<u64> {
    crate::links::check_url(&req.url)?;
    let id = next_uid();
    let until = chrono::Local::now().naive_local() + chrono::Duration::minutes(req.minutes.max(1) as i64);
    {
        let mut f = FOLLOWED.lock();
        anyhow::ensure!(!f.iter().any(|s| s.url == req.url.trim()), "ce direct est déjà suivi");
        f.push(Status {
            id,
            title: if req.title.is_empty() { site_name(&req.url) } else { req.title.clone() },
            url: req.url.trim().to_string(),
            state: "connecting".into(),
            message: "connexion…".into(),
            until: until.format("%Y-%m-%dT%H:%M:%S").to_string(),
        });
    }
    let r = std::thread::Builder::new().name("ondaria-suivi".into()).spawn(move || {
        run(&app, req, id, until);
        FOLLOWED.lock().retain(|s| s.id != id);
        if let Some(m) = READY.lock().as_mut() {
            m.remove(&id);
        }
    });
    if let Err(e) = r {
        FOLLOWED.lock().retain(|s| s.id != id);
        return Err(e.into());
    }
    Ok(id)
}

fn run(app: &Arc<App>, mut req: Request, id: u64, until: chrono::NaiveDateTime) {
    let started = Instant::now();
    let was_on_air = app.settings().on_air;
    let left = || (until - chrono::Local::now().naive_local()).num_milliseconds() as f64 / 1000.0;
    let over = || {
        left() < 5.0
            || !FOLLOWED.lock().iter().any(|s| s.id == id)
            || (was_on_air && !app.settings().on_air)
            || req_event_gone(app, req.event.as_deref())
    };
    let pause = |d: Duration| {
        let t = Instant::now();
        while t.elapsed() < d && !over() {
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let mut told = false;
    let mut played = false;
    let mut waiting = Instant::now();
    loop {
        if over() {
            return;
        }
        // Arrivé en retard, ou revenu après une coupure : jamais par-dessus une autre émission.
        let late = played || started.elapsed() > Duration::from_secs(60);
        let busy = app.engine.snapshot.read().current.as_ref().is_some_and(|c| matches!(c.item.kind, ItemKind::Show | ItemKind::Spot) && c.item.origin != req.origin);
        if late && busy {
            update(id, "waiting", "attend la fin de l'émission en cours");
            pause(Duration::from_secs(5));
            continue;
        }
        let dec = LiveDecoder::start(req.url.trim().to_string(), app.engine.sample_rate);
        let feed = dec.feed.clone();
        if !dec.wait_ready(Duration::from_secs(60), &over) {
            if over() {
                return;
            }
            let why = feed.error.lock().clone();
            let why = if why.is_empty() { "le son n'arrive pas".to_string() } else { why };
            update(id, "waiting", &why);
            if !told {
                told = true;
                app.alert(format!("⏳ Direct « {} » : {why}. La programmation continue, Ondaria réessaie jusqu'à {}.", title_of(id), until.format("%H:%M")), app.settings().alerts.on_missing_show);
            }
            drop(dec);
            pause(retry_after(waiting.elapsed()));
            continue;
        }
        let known = feed.title.lock().clone();
        if req.title.is_empty() && !known.is_empty() {
            req.title = known;
            if let Some(s) = FOLLOWED.lock().iter_mut().find(|s| s.id == id) {
                s.title = req.title.clone();
            }
        }
        let secs = left();
        let mut items: Vec<QueueItem> = req.intro.take().into_iter().collect();
        items.push(QueueItem {
            uid: id,
            path: req.url.trim().to_string(),
            title: title_of(id),
            artist: "En direct".into(),
            kind: ItemKind::Show,
            duration: secs,
            cue_out: secs,
            origin: req.origin.clone(),
            color: req.color.clone(),
            no_crossfade: true,
            ..Default::default()
        });
        if !played {
            items.extend(req.outro.clone());
        }
        let mut events = app.engine.events.subscribe();
        READY.lock().get_or_insert_with(HashMap::new).insert(id, dec);
        app.engine.send(match req.start {
            StartMode::Hard => Cmd::PlayNow { items, fade: 2.0 },
            StartMode::Soft => Cmd::InsertNext(items),
            StartMode::Queue => Cmd::Enqueue(items),
        });
        update(id, "on_air", "");
        // Jusqu'à la fin de ce passage
        loop {
            match events.try_recv() {
                Ok(EngineEvent::Ended { item, .. }) if item.uid == id => break,
                Ok(EngineEvent::Started { item, .. }) if item.uid == id => played = true,
                Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
                Err(_) => {
                    // (retiré de la file à la main, ou antenne coupée)
                    let snap = app.engine.snapshot.read();
                    let there = snap.current.as_ref().is_some_and(|c| c.item.uid == id) || snap.queue.iter().any(|q| q.uid == id);
                    drop(snap);
                    if (left() < -5.0 && !there) || !FOLLOWED.lock().iter().any(|s| s.id == id) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }
        // Passé à la main, ou arrivé au bout : c'est fini. Tombé : on y revient.
        if !feed.lost.load(Relaxed) || over() {
            return;
        }
        let gone = feed.gone.load(Relaxed);
        if gone && req.event.is_none() {
            app.alert(format!("✅ Le direct « {} » est terminé, la programmation reprend.", title_of(id)), false);
            return;
        }
        update(id, "waiting", if gone { "le direct s'est arrêté" } else { "le direct est coupé" });
        app.alert(format!("⚠️ Le direct « {} » s'est arrêté : la programmation reprend. S'il revient avant {}, il repassera à l'antenne.", title_of(id), until.format("%H:%M")), app.settings().alerts.on_missing_show);
        told = true;
        waiting = Instant::now();
        pause(Duration::from_secs(10));
    }
}

fn title_of(id: u64) -> String {
    FOLLOWED.lock().iter().find(|s| s.id == id).map(|s| s.title.clone()).unwrap_or_default()
}

fn req_event_gone(app: &App, id: Option<&str>) -> bool {
    id.is_some_and(|id| !app.db.doc_get_typed::<Event>(K_EVENTS, id).is_some_and(|e| e.enabled))
}

/// Essai d'une adresse, sans rien passer à l'antenne : titre du direct.
pub fn test(url: &str) -> Result<String> {
    let (mut dec, title) = open(url, 44100)?;
    let mut buf = vec![0f32; 44100 * 2];
    anyhow::ensure!(dec.read(&mut buf) == 44100, "le flux répond, mais le son n'arrive pas");
    Ok(title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn adresses() {
        let u = |s: &str| url::Url::parse(s).unwrap();
        assert_eq!(youtube_page(&u("https://www.youtube.com/@Ma.Chaine/streams")), "https://www.youtube.com/@Ma.Chaine/live");
        assert_eq!(youtube_page(&u("https://www.youtube.com/channel/UCx")), "https://www.youtube.com/channel/UCx/live");
        assert_eq!(youtube_page(&u("https://youtu.be/abcdefghijk")), "https://youtu.be/abcdefghijk");
        assert!(is_site("m.youtube.com", &["youtube.com"]) && !is_site("fauxyoutube.com", &["youtube.com"]));
        let f = |s: &str| facebook_target(&u(s)).unwrap();
        assert_eq!(f("https://www.facebook.com/page/videos/un-titre/1234567890/"), Facebook::Video("1234567890".into()));
        assert_eq!(f("https://www.facebook.com/watch/live/?v=1234567890"), Facebook::Video("1234567890".into()));
        assert_eq!(f("https://www.facebook.com/MaRadio/"), Facebook::Page("https://www.facebook.com/MaRadio/live".into()));
        assert_eq!(f("https://www.facebook.com/profile.php?id=1000"), Facebook::Page("https://www.facebook.com/1000/live".into()));
    }

    #[test]
    fn page_facebook() {
        assert_eq!(facebook_live_id(r#"x"currently_live_video":{"id":"1234567890","a":1}"#).as_deref(), Some("1234567890"));
        assert_eq!(facebook_live_id(r#""owner":{"id":"99999999"},"id":"1234567890","is_live_streaming":true"#).as_deref(), Some("1234567890"));
        assert_eq!(facebook_live_id(r#""id":"1234567890","is_live_streaming":false"#), None);
        let m = facebook_manifest(r#""hd_src":"https:\/\/v.test\/a\/1.mpd?x=1\u0026y=2","sd_src":null"#);
        assert_eq!(m.as_deref(), Some("https://v.test/a/1.mpd?x=1&y=2"));
        assert_eq!(facebook_manifest(r#""hd_src":"https:\/\/v.test\/a.mp4?x""#), None);
    }

    /// Petit serveur : sert `reply(chemin)` puis coupe.
    fn serve(reply: impl Fn(&str) -> (&'static str, Vec<u8>) + Send + 'static) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut b = [0u8; 2048];
                let n = s.read(&mut b).unwrap_or(0);
                let path = String::from_utf8_lossy(&b[..n]).split(' ').nth(1).unwrap_or("/").to_string();
                let (kind, body) = reply(&path);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        at
    }

    fn wav(secs: usize) -> Vec<u8> {
        let n = (8000 * 2 * secs) as u32;
        let mut v = b"RIFF".to_vec();
        v.extend((36 + n).to_le_bytes());
        v.extend(b"WAVEfmt ");
        v.extend(16u32.to_le_bytes());
        v.extend([1, 0, 1, 0]);
        v.extend(8000u32.to_le_bytes());
        v.extend(16000u32.to_le_bytes());
        v.extend([2, 0, 16, 0]);
        v.extend(b"data");
        v.extend(n.to_le_bytes());
        v.extend((0..n / 2).flat_map(|i| (if i % 20 < 10 { 9000i16 } else { -9000 }).to_le_bytes()));
        v
    }

    /// Un flux qui se coupe sans cesse est repris ; muet trop longtemps, il rend l'antenne.
    #[test]
    fn coupures() {
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        let at = serve(move |_| if h.fetch_add(1, Relaxed) < 2 { ("audio/wav", wav(3)) } else { ("audio/wav", vec![]) });
        let mut d = LiveDecoder::start(format!("{at}/direct.wav"), 8000);
        assert!(d.wait_ready(Duration::from_secs(5), &|| false));
        std::thread::sleep(Duration::from_millis(2500)); // coupure et reconnexion
        assert!(hits.load(Relaxed) >= 2);
        let mut buf = vec![0f32; 8000 * 2];
        let mut secs = 0;
        while d.read(&mut buf) == 8000 {
            secs += 1;
            assert!(secs < 40, "le direct muet garde l'antenne");
        }
        assert!((6 + 14..=6 + 16).contains(&secs), "{secs}");
        assert!(d.feed.lost.load(Relaxed));
    }

    #[test]
    fn listes_simples() {
        let inner = serve(|_| ("audio/wav", wav(2)));
        let at = serve(move |_| ("audio/x-scpls", format!("[playlist]\nFile1={inner}/b.wav\n").into_bytes()));
        assert!(test(&format!("{at}/a.pls")).is_ok());
    }
}
