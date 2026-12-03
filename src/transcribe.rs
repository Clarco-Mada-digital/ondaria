//! Retranscription des émissions (fonction optionnelle) : la parole des
//! enregistrements devient du texte, qu'on peut ensuite chercher par mot-clé
//! (« où avons-nous parlé de la route nationale ? »). Hors ligne, avec Whisper
//! (whisperfile, portable), une émission à la fois, en tâche de fond.

use crate::app::App;
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct TranscriptionFeature {
    pub enabled: bool,
    /// « tiny », « base », « small »
    pub model: String,
    /// « fr », « mg » (malgache), « en », « auto »
    pub language: String,
    /// Retranscrire automatiquement les directs enregistrés (rediffusion)
    pub auto_replay: bool,
}

impl Default for TranscriptionFeature {
    fn default() -> Self {
        Self { enabled: false, model: "base".into(), language: "fr".into(), auto_replay: false }
    }
}

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS transcripts (path TEXT PRIMARY KEY, at TEXT NOT NULL, text TEXT NOT NULL);";

#[derive(Serialize, Clone, Default, Debug)]
pub struct QueueState {
    pub running: Option<String>,
    pub waiting: Vec<String>,
    pub last_error: String,
}

fn queue() -> &'static Mutex<(VecDeque<PathBuf>, QueueState)> {
    static Q: OnceLock<Mutex<(VecDeque<PathBuf>, QueueState)>> = OnceLock::new();
    Q.get_or_init(|| Mutex::new((VecDeque::new(), QueueState::default())))
}

pub fn state() -> QueueState {
    let q = queue().lock();
    let mut s = q.1.clone();
    s.waiting = q.0.iter().map(|p| p.to_string_lossy().to_string()).collect();
    s
}

/// Met un fichier dans la file d'attente.
pub fn enqueue(p: PathBuf) {
    let mut q = queue().lock();
    if !q.0.contains(&p) && q.1.running.as_deref() != Some(&*p.to_string_lossy()) {
        q.0.push_back(p);
    }
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-retranscription".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(3));
            if !app.settings().features.transcription.enabled {
                continue;
            }
            let next = {
                let mut q = queue().lock();
                let n = q.0.pop_front();
                q.1.running = n.as_ref().map(|p| p.to_string_lossy().to_string());
                n
            };
            let Some(p) = next else { continue };
            let r = transcribe(&app, &p);
            let mut q = queue().lock();
            q.1.running = None;
            match r {
                Ok(_) => q.1.last_error.clear(),
                Err(e) => {
                    q.1.last_error = format!("{} : {e:#}", p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                    drop(q);
                    app.alert(format!("⚠️ Retranscription impossible : {e:#}"), false);
                }
            }
        })
        .ok();
}

/// Retranscrit un fichier (bloquant : appelé par le fil de la file d'attente).
pub fn transcribe(app: &App, p: &Path) -> Result<String> {
    let f = app.settings().features.transcription;
    let bin = crate::tools::whisper(&app.data_dir, false)?;
    let model = crate::tools::whisper_model(&app.data_dir, &f.model)?;
    // Whisper lit du WAV 16 kHz mono : on le prépare avec notre décodeur
    let work = app.data_dir.join("outils").join("whisper").join("travail");
    std::fs::create_dir_all(&work)?;
    let wav = work.join("entree.wav");
    to_wav16k(p, &wav)?;
    let out_base = work.join("sortie");
    let _ = std::fs::remove_file(out_base.with_extension("txt"));
    let threads = std::thread::available_parallelism().map(|n| (n.get() / 2).max(1)).unwrap_or(2).to_string();
    let args = |c: &mut std::process::Command| {
        c.arg("-m").arg(&model).arg("-f").arg(&wav).args(["-l", if f.language.is_empty() { "auto" } else { &f.language }]).args(["-t", &threads]).arg("-otxt").arg("-of").arg(&out_base).arg("-np");
    };
    let mut cmd = std::process::Command::new(&bin);
    args(&mut cmd);
    let mut out = crate::tools::quiet(&mut cmd).output();
    // Certains Linux ne lancent pas directement ce format d'exécutable : on passe par sh
    if cfg!(unix) && !matches!(&out, Ok(o) if o.status.success()) {
        let mut c = std::process::Command::new("sh");
        c.arg(&bin);
        args(&mut c);
        out = c.output();
    }
    let out = out.context("lancement de la retranscription")?;
    let txt = std::fs::read_to_string(out_base.with_extension("txt")).ok();
    let _ = std::fs::remove_file(&wav);
    let text = match txt {
        Some(t) => t.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"),
        None => anyhow::bail!("{}", String::from_utf8_lossy(&out.stderr).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("échec")),
    };
    let ps = p.to_string_lossy().to_string();
    app.db.with(|c| {
        c.execute_batch(SCHEMA)?;
        c.execute("INSERT OR REPLACE INTO transcripts(path, at, text) VALUES(?1, ?2, ?3)", params![ps, crate::db::now_str(), text])?;
        Ok(())
    })?;
    tracing::info!("retranscription : {} ({} caractères)", p.display(), text.len());
    Ok(text)
}

/// Décode n'importe quel format en WAV 16 kHz mono 16 bits.
fn to_wav16k(src: &Path, dst: &Path) -> Result<()> {
    use std::io::Write;
    let mut d = crate::audio::decoder::Decoder::open(src, 16000)?;
    let mut f = std::io::BufWriter::new(std::fs::File::create(dst)?);
    let mut mono: Vec<i16> = Vec::new();
    let mut buf = vec![0f32; 8192];
    loop {
        let n = d.read(&mut buf);
        if n == 0 {
            break;
        }
        mono.extend(buf[..n * 2].chunks(2).map(|c| (((c[0] + c[1]) * 0.5).clamp(-1.0, 1.0) * 32767.0) as i16));
    }
    let len = (mono.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&16000u32.to_le_bytes())?;
    f.write_all(&32000u32.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&len.to_le_bytes())?;
    for s in mono {
        f.write_all(&s.to_le_bytes())?;
    }
    f.flush()?;
    Ok(())
}

#[derive(Serialize)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub at: String,
    pub snippet: String,
}

/// Recherche dans les retranscriptions (mots-clés, accents et majuscules ignorés).
pub fn search(app: &App, q: &str) -> Result<Vec<Hit>> {
    let fold = |s: &str| -> String {
        s.chars()
            .flat_map(|c| c.to_lowercase())
            .map(|c| match c {
                'à' | 'â' | 'ä' => 'a',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'î' | 'ï' => 'i',
                'ô' | 'ö' => 'o',
                'ù' | 'û' | 'ü' => 'u',
                'ç' => 'c',
                c => c,
            })
            .collect()
    };
    let words: Vec<String> = q.split_whitespace().map(fold).filter(|w| w.len() >= 2).collect();
    let rows: Vec<(String, String, String)> = app.db.with(|c| {
        c.execute_batch(SCHEMA)?;
        let mut st = c.prepare("SELECT path, at, text FROM transcripts ORDER BY path DESC")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.filter_map(|x| x.ok()).collect();
        Ok(v)
    })?;
    let mut out = vec![];
    for (path, at, text) in rows {
        let ft = fold(&text);
        if !words.is_empty() && !words.iter().all(|w| ft.contains(w.as_str())) {
            continue;
        }
        // extrait autour du premier mot trouvé
        let snippet = match words.first().and_then(|w| ft.find(w.as_str())) {
            Some(i) => {
                let chars: Vec<char> = text.chars().collect();
                let ci = ft[..i].chars().count();
                let (a, b) = (ci.saturating_sub(80), (ci + 160).min(chars.len()));
                format!("{}{}{}", if a > 0 { "…" } else { "" }, chars[a..b].iter().collect::<String>(), if b < chars.len() { "…" } else { "" })
            }
            None => text.chars().take(200).collect(),
        };
        let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        out.push(Hit { path, name, at, snippet: snippet.replace('\n', " ") });
        if out.len() >= 100 {
            break;
        }
    }
    Ok(out)
}

pub fn get(app: &App, path: &str) -> Option<String> {
    app.db
        .with(|c| {
            c.execute_batch(SCHEMA)?;
            c.query_row("SELECT text FROM transcripts WHERE path=?1", [path], |r| r.get::<_, String>(0))
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conversion_16k() {
        let d = std::env::temp_dir().join(format!("ondaria-w16-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(&d).unwrap();
        let src = d.join("a.wav");
        let tone: Vec<f32> = (0..44100 * 2).map(|i| ((i / 2) as f32 * 0.05).sin() * 0.3).collect();
        crate::studio::write_wav(&src, &tone).unwrap();
        let dst = d.join("b.wav");
        to_wav16k(&src, &dst).unwrap();
        let len = std::fs::metadata(&dst).unwrap().len();
        // 1 s à 16 kHz mono 16 bits ≈ 32 000 octets + en-tête
        assert!((31_000..34_000).contains(&len), "{len}");
        let _ = std::fs::remove_dir_all(d);
    }
}
