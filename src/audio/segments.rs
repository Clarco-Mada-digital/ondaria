//! Directs découpés en petits fichiers : HLS (YouTube, beaucoup de radios) et
//! DASH (Facebook). On suit la liste, on télécharge les morceaux à mesure, et on
//! rend une suite d'octets que le décodeur lit comme un fichier. Aucun outil
//! extérieur : cela marche pareil sous Windows, Mac et Linux.

use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::io::Read;
use std::time::{Duration, Instant};

/// On démarre un peu avant le direct : de quoi absorber une lenteur du réseau.
const START_SEGMENTS: usize = 3;
/// La liste n'avance plus depuis ce temps : le direct est coupé.
const STALLED: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    key: u64,
    url: String,
    /// En-tête commun (fMP4), à envoyer une fois avant les morceaux.
    init: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
struct Playlist {
    segments: Vec<Segment>,
    target: f64,
    /// Rien ne s'ajoutera plus.
    ended: bool,
}

#[derive(Debug, PartialEq)]
enum Hls {
    /// Plusieurs qualités : l'adresse de celle à prendre.
    Master(String),
    Media(Playlist),
}

fn join(base: &str, rel: &str) -> Result<String> {
    Ok(url::Url::parse(base)?.join(rel)?.to_string())
}

/// Valeur d'un attribut « NOM=valeur » ou « nom="valeur" » (listes HLS, balises DASH).
fn attr<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = s[from..].find(name) {
        let at = from + i;
        let rest = &s[at + name.len()..];
        let start_ok = at == 0 || s[..at].ends_with([',', ':', ' ', '\n', '\t', '\r']);
        if let (true, Some(v)) = (start_ok, rest.strip_prefix('=')) {
            return Some(match v.strip_prefix('"') {
                Some(q) => q.split('"').next().unwrap_or(""),
                None => v.split([',', ' ', '\n', '>']).next().unwrap_or(""),
            });
        }
        from = at + name.len();
    }
    None
}

fn parse_hls(text: &str, base: &str) -> Result<Hls> {
    if text.contains("#EXT-X-STREAM-INF") {
        // Son seul de préférence ; sinon la vidéo la plus légère qui a un son
        // complet (AAC-LC : les autres AAC perdent leurs aigus au décodage).
        let mut best: Option<((bool, bool, i64), String)> = None;
        let mut consider = |audio_only: bool, codecs: &str, bw: i64, uri: &str| -> Result<()> {
            let full = codecs.is_empty() || codecs.contains("mp4a.40.2");
            let score = (audio_only, full, if audio_only { bw } else { -bw });
            if best.as_ref().map(|(b, _)| score > *b).unwrap_or(true) {
                best = Some((score, join(base, uri)?));
            }
            Ok(())
        };
        let mut info: Option<&str> = None;
        for l in text.lines().map(str::trim) {
            if let Some(m) = l.strip_prefix("#EXT-X-MEDIA:") {
                if attr(m, "TYPE") == Some("AUDIO") {
                    if let Some(u) = attr(m, "URI") {
                        consider(true, "", if attr(m, "DEFAULT") == Some("YES") { 1 } else { 0 }, u)?;
                    }
                }
            } else if let Some(i) = l.strip_prefix("#EXT-X-STREAM-INF:") {
                info = Some(i);
            } else if !l.is_empty() && !l.starts_with('#') {
                if let Some(i) = info.take() {
                    let codecs = attr(i, "CODECS").unwrap_or("");
                    let video = attr(i, "RESOLUTION").is_some() || ["avc", "hvc", "hev", "vp0", "av01"].iter().any(|c| codecs.contains(c));
                    if codecs.is_empty() || codecs.contains("mp4a") {
                        consider(!video, codecs, attr(i, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0), l)?;
                    }
                }
            }
        }
        return Ok(Hls::Master(best.context("aucune piste audio lisible dans ce direct")?.1));
    }
    let mut p = Playlist { target: 6.0, ..Default::default() };
    let mut seq = 0u64;
    let mut init = None;
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(v) = l.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("#EXT-X-TARGETDURATION:") {
            p.target = v.trim().parse().unwrap_or(6.0);
        } else if let Some(v) = l.strip_prefix("#EXT-X-KEY:") {
            if attr(v, "METHOD").is_some_and(|m| m != "NONE") {
                bail!("direct protégé (chiffré) : il ne peut pas être relayé");
            }
        } else if l.starts_with("#EXT-X-BYTERANGE") {
            bail!("format de direct non pris en charge (morceaux dans un seul fichier)");
        } else if let Some(v) = l.strip_prefix("#EXT-X-MAP:") {
            init = attr(v, "URI").map(|u| join(base, u)).transpose()?;
        } else if l == "#EXT-X-ENDLIST" {
            p.ended = true;
        } else if !l.starts_with('#') {
            p.segments.push(Segment { key: seq, url: join(base, l)?, init: init.clone() });
            seq += 1;
        }
    }
    Ok(Hls::Media(p))
}

/// Manifeste DASH à liste de morceaux (`SegmentTimeline`), comme chez Facebook.
fn parse_dash(text: &str, base: &str) -> Result<Playlist> {
    #[derive(Default, Clone)]
    struct Template {
        init: String,
        media: String,
        timescale: f64,
        number: u64,
    }
    let unescape = |s: &str| s.replace("&amp;", "&");
    let mut best: Option<(u64, Playlist)> = None;
    let mut ended = false;
    let mut set_audio = false;
    let mut in_rep = false;
    let (mut rep_audio, mut rep_id, mut bw) = (false, String::new(), 0u64);
    let mut set_tpl = Template::default();
    let mut tpl = Template::default();
    let mut times: Vec<(u64, u64)> = vec![]; // (début, durée)
    for tag in text.split('<').skip(1) {
        let is = |n: &str| tag.strip_prefix(n).is_some_and(|r| r.starts_with([' ', '\n', '\r', '\t', '>', '/']));
        let audio = || attr(tag, "mimeType").or(attr(tag, "contentType")).is_some_and(|m| m.starts_with("audio"));
        if is("MPD") {
            ended = attr(tag, "type") != Some("dynamic");
        } else if is("AdaptationSet") {
            (set_audio, set_tpl, in_rep) = (audio(), Template::default(), false);
            times.clear();
        } else if is("Representation") {
            (in_rep, rep_audio) = (true, set_audio || audio());
            rep_id = attr(tag, "id").unwrap_or("").to_string();
            bw = attr(tag, "bandwidth").and_then(|b| b.parse().ok()).unwrap_or(0);
            tpl = set_tpl.clone();
        } else if is("SegmentTemplate") {
            let t = Template {
                init: unescape(attr(tag, "initialization").unwrap_or("")),
                media: unescape(attr(tag, "media").unwrap_or("")),
                timescale: attr(tag, "timescale").and_then(|x| x.parse().ok()).unwrap_or(1.0),
                number: attr(tag, "startNumber").and_then(|x| x.parse().ok()).unwrap_or(1),
            };
            times.clear();
            if in_rep {
                tpl = t;
            } else {
                set_tpl = t;
            }
        } else if is("S") {
            let d: u64 = attr(tag, "d").and_then(|x| x.parse().ok()).unwrap_or(0);
            let mut t = attr(tag, "t").and_then(|x| x.parse().ok()).unwrap_or_else(|| times.last().map(|(t, d)| t + d).unwrap_or(0));
            let more: i64 = attr(tag, "r").and_then(|x| x.parse().ok()).unwrap_or(0);
            for _ in 0..=more.clamp(0, 5000) {
                times.push((t, d));
                t += d;
            }
        } else if is("/Representation") {
            in_rep = false;
            if !rep_audio || tpl.media.is_empty() || times.is_empty() || best.as_ref().is_some_and(|(b, _)| *b >= bw) {
                continue;
            }
            let fill = |s: &str, t: u64, n: u64| {
                s.replace("$RepresentationID$", &rep_id).replace("$Bandwidth$", &bw.to_string()).replace("$Time$", &t.to_string()).replace("$Number$", &n.to_string())
            };
            let init = join(base, &fill(&tpl.init, 0, 0))?;
            let mut p = Playlist { target: times[0].1 as f64 / tpl.timescale.max(1.0), ..Default::default() };
            for (i, (t, _)) in times.iter().enumerate() {
                p.segments.push(Segment { key: *t, url: join(base, &fill(&tpl.media, *t, tpl.number + i as u64))?, init: Some(init.clone()) });
            }
            best = Some((bw, p));
        }
    }
    let (_, mut p) = best.context("aucune piste audio lisible dans ce direct")?;
    p.ended = ended;
    Ok(p)
}

/// Extrait le son d'un morceau « MPEG-TS » (vidéo et son mêlés).
#[derive(Default)]
struct Ts {
    pmt: Option<u16>,
    audio: Option<u16>,
    mp3: bool,
}

impl Ts {
    fn demux(&mut self, data: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        for p in data.chunks_exact(188).filter(|p| p[0] == 0x47) {
            let start = p[1] & 0x40 != 0;
            let pid = u16::from_be_bytes([p[1] & 0x1f, p[2]]);
            let mut at = 4;
            if p[3] & 0x20 != 0 {
                at += 1 + p[4] as usize;
            }
            if p[3] & 0x10 == 0 || at >= 188 {
                continue;
            }
            let body = &p[at..];
            if pid == 0 && start {
                // table des programmes : le premier suffit
                let t = body.get(1 + body[0] as usize..).unwrap_or(&[]);
                if t.len() >= 12 {
                    self.pmt = Some(u16::from_be_bytes([t[10] & 0x1f, t[11]]));
                }
            } else if Some(pid) == self.pmt && start {
                let t = body.get(1 + body[0] as usize..).unwrap_or(&[]);
                if t.len() < 12 {
                    continue;
                }
                let end = (3 + (u16::from_be_bytes([t[1] & 0x0f, t[2]]) as usize)).saturating_sub(4).min(t.len());
                let mut i = 12 + u16::from_be_bytes([t[10] & 0x0f, t[11]]) as usize;
                while i + 5 <= end {
                    if matches!(t[i], 0x0f | 0x03 | 0x04) {
                        self.audio = Some(u16::from_be_bytes([t[i + 1] & 0x1f, t[i + 2]]));
                        self.mp3 = t[i] != 0x0f;
                        break;
                    }
                    i += 5 + u16::from_be_bytes([t[i + 3] & 0x0f, t[i + 4]]) as usize;
                }
            } else if Some(pid) == self.audio {
                if start && body.starts_with(&[0, 0, 1]) && body.len() > 9 {
                    out.extend_from_slice(body.get(9 + body[8] as usize..).unwrap_or(&[]));
                } else {
                    out.extend_from_slice(body);
                }
            }
        }
        out
    }
}

/// Étiquette ID3 en tête d'un morceau « son seul » : à retirer.
fn skip_id3(d: &[u8]) -> &[u8] {
    if d.len() > 10 && d.starts_with(b"ID3") {
        let n = d[6..10].iter().fold(0usize, |a, b| (a << 7) | (*b & 0x7f) as usize);
        return d.get(10 + n..).unwrap_or(&[]);
    }
    d
}

pub struct Segments {
    agent: ureq::Agent,
    list: String,
    dash: bool,
    todo: VecDeque<Segment>,
    last: Option<u64>,
    init: Option<String>,
    ts: Ts,
    target: f64,
    ended: bool,
    refreshed: Instant,
    advanced: Instant,
    failures: u32,
    out: std::io::Cursor<Vec<u8>>,
}

impl Segments {
    /// `text` : la liste déjà téléchargée depuis `url`. Rend aussi le format du son.
    pub fn open(agent: ureq::Agent, url: &str, text: &str) -> Result<(Self, &'static str)> {
        let dash = text.contains("<MPD");
        let mut s = Self {
            agent,
            list: url.to_string(),
            dash,
            todo: VecDeque::new(),
            last: None,
            init: None,
            ts: Ts::default(),
            target: 6.0,
            ended: false,
            refreshed: Instant::now(),
            advanced: Instant::now(),
            failures: 0,
            out: Default::default(),
        };
        let first = if dash {
            parse_dash(text, url)?
        } else {
            match parse_hls(text, url)? {
                Hls::Media(p) => p,
                Hls::Master(u) => {
                    let (at, t) = s.text(&u)?;
                    s.list = at;
                    match parse_hls(&t, &s.list)? {
                        Hls::Media(p) => p,
                        Hls::Master(_) => bail!("liste de direct illisible"),
                    }
                }
            }
        };
        s.add_new(first);
        anyhow::ensure!(s.advance()?, "ce direct est vide");
        let d = s.out.get_ref();
        let kind = if s.init.is_some() || d.get(4..8) == Some(b"ftyp") {
            "mp4"
        } else if s.ts.mp3 || (s.ts.audio.is_none() && d.len() > 1 && d[0] == 0xff && d[1] & 0x06 != 0) {
            "mp3"
        } else {
            "aac"
        };
        Ok((s, kind))
    }

    fn text(&self, url: &str) -> Result<(String, String)> {
        let r = self.agent.get(url).call().context("liste du direct injoignable")?;
        let at = r.get_url().to_string();
        Ok((at, r.into_string()?))
    }

    /// Ajoute les morceaux nouveaux.
    fn add_new(&mut self, p: Playlist) {
        self.target = p.target.clamp(1.0, 20.0);
        self.ended = p.ended;
        self.refreshed = Instant::now();
        let mut new: Vec<Segment> = p.segments.into_iter().filter(|s| self.last.is_none_or(|l| s.key > l)).collect();
        // Au début, on part près du direct (un enregistrement, lui, se lit en entier).
        if self.last.is_none() && !p.ended && new.len() > START_SEGMENTS {
            new.drain(..new.len() - START_SEGMENTS);
        }
        if let Some(s) = new.last() {
            self.last = Some(s.key);
            self.advanced = Instant::now();
        }
        self.todo.extend(new);
        // Trop de retard (réseau lent, pause) : on revient au direct.
        if !self.ended && self.todo.len() > START_SEGMENTS * 4 {
            self.todo.drain(..self.todo.len() - START_SEGMENTS);
        }
    }

    fn fetch(&self, url: &str) -> Result<Vec<u8>> {
        let mut v = vec![];
        self.agent.get(url).call()?.into_reader().take(64 << 20).read_to_end(&mut v)?;
        Ok(v)
    }

    /// Prépare le morceau suivant. Faux : le direct est terminé.
    fn advance(&mut self) -> Result<bool> {
        loop {
            let Some(seg) = self.todo.pop_front() else {
                if self.ended {
                    return Ok(false);
                }
                if self.advanced.elapsed() > STALLED {
                    bail!("le direct n'avance plus");
                }
                let wait = Duration::from_secs_f64(self.target / 2.0).saturating_sub(self.refreshed.elapsed());
                std::thread::sleep(wait);
                self.refreshed = Instant::now();
                match self.text(&self.list) {
                    Ok((at, t)) => {
                        self.failures = 0;
                        let p = if self.dash { parse_dash(&t, &at)? } else { match parse_hls(&t, &at)? { Hls::Media(p) => p, Hls::Master(_) => bail!("liste de direct illisible") } };
                        self.add_new(p);
                    }
                    Err(e) => self.failed(e)?,
                }
                continue;
            };
            let mut out = vec![];
            if seg.init.is_some() && seg.init != self.init {
                out = self.fetch(seg.init.as_deref().unwrap_or(""))?;
                self.init = seg.init.clone();
            }
            match self.fetch(&seg.url) {
                Ok(d) => {
                    self.failures = 0;
                    if d.first() == Some(&0x47) && d.len() >= 188 {
                        out.extend(self.ts.demux(&d));
                        anyhow::ensure!(self.ts.audio.is_some(), "son de ce direct non pris en charge");
                    } else {
                        out.extend_from_slice(skip_id3(&d));
                    }
                }
                Err(e) => self.failed(e)?, // un morceau manquant : on passe au suivant
            }
            if !out.is_empty() {
                self.out = std::io::Cursor::new(out);
                return Ok(true);
            }
        }
    }

    fn failed(&mut self, e: anyhow::Error) -> Result<()> {
        self.failures += 1;
        if self.failures >= 4 { Err(e) } else { Ok(()) }
    }
}

impl Read for Segments {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let n = self.out.read(buf)?;
            if n > 0 || buf.is_empty() {
                return Ok(n);
            }
            if !self.advance().map_err(std::io::Error::other)? {
                return Ok(0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listes_hls() {
        let m = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=300000,CODECS=\"avc1.4d,mp4a.40.5\",RESOLUTION=256x144\nbas.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900000,CODECS=\"avc1.4d,mp4a.40.2\",RESOLUTION=640x360\nmoyen.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,CODECS=\"avc1.4d,mp4a.40.2\",RESOLUTION=1280x720\nhaut.m3u8\n";
        assert_eq!(parse_hls(m, "https://a.test/x/liste.m3u8").unwrap(), Hls::Master("https://a.test/x/moyen.m3u8".into()));
        let m = format!("{m}#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.2\"\nson.m3u8\n");
        assert_eq!(parse_hls(&m, "https://a.test/x/liste.m3u8").unwrap(), Hls::Master("https://a.test/x/son.m3u8".into()));
        let Hls::Media(p) = parse_hls("#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:4,\na.ts\n#EXTINF:4,\n/b.ts?k=1\n", "https://a.test/x/l.m3u8").unwrap() else { panic!() };
        assert_eq!((p.target, p.ended), (4.0, false));
        assert_eq!(p.segments.iter().map(|s| (s.key, s.url.as_str())).collect::<Vec<_>>(), vec![(41, "https://a.test/x/a.ts"), (42, "https://a.test/b.ts?k=1")]);
        assert!(parse_hls("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:4,\na.ts\n", "https://a.test/").is_err());
    }

    #[test]
    fn manifeste_dash() {
        let m = r#"<MPD type="dynamic"><Period><AdaptationSet><Representation id="v" mimeType="video/mp4" bandwidth="900000"><SegmentTemplate timescale="1000" initialization="v" media="v-$Time$"><SegmentTimeline><S t="1" d="2"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet>
<AdaptationSet><Representation
 id="a1" mimeType="audio/mp4" bandwidth="64000"><SegmentTemplate timescale="1000" initialization="../a1/i.m4a?x=1&amp;y=2" media="../a1/$Time$.m4a?x=1&amp;y=2"><SegmentTimeline><S t="1000" d="2000" r="1"/><S t="5000" d="2000"/></SegmentTimeline></SegmentTemplate></Representation></AdaptationSet></Period></MPD>"#;
        let p = parse_dash(m, "https://a.test/live/ibr/1.mpd?s=1").unwrap();
        assert_eq!(p.segments.iter().map(|s| s.key).collect::<Vec<_>>(), vec![1000, 3000, 5000]);
        assert_eq!(p.segments[0].url, "https://a.test/live/a1/1000.m4a?x=1&y=2");
        assert_eq!(p.segments[0].init.as_deref(), Some("https://a.test/live/a1/i.m4a?x=1&y=2"));
        assert_eq!((p.target, p.ended), (2.0, false));
    }
}
