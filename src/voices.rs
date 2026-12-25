//! Autres voix que Piper : malgache et plus de mille langues, hors ligne.
//!
//! - « mgvoca » : voix malgache libre (homme et femme), qui lit nombres,
//!   heures et montants en Ariary ;
//! - « mms-xxx » : voix MMS de Meta, une par langue (usage non commercial) ;
//! - « sherpa-… » : paquets publiés par le projet sherpa-onnx (Kokoro,
//!   Supertonic, Kitten, Coqui, Mimic 3, voix Piper supplémentaires).
//!
//! Les deux premières sont calculées par Ondaria dans un programme à part
//! (`run_child`) : la bibliothèque ONNX n'est jamais chargée dans celui qui
//! tient l'antenne. Les listes viennent des sites d'origine et sont relues
//! chaque jour : une voix publiée apparaît toute seule.

use crate::tools::{self, VoiceInfo};
use crate::voice::VoiceOpts;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const MMS_BASE: &str = "https://huggingface.co/willwade/mms-tts-multilingual-models-onnx/resolve/main/";
const MGVOCA_BASE: &str = "https://huggingface.co/darioooooo0o/malagasy-tts-mgvoca/resolve/main/onnx/";
const PACKS_LIST: &str = "https://api.github.com/repos/k2-fsa/sherpa-onnx/releases/tags/tts-models";
const PACKS_BASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/";
/// Une même voix à plusieurs langues : locuteur = langue × 1000 + voix.
const LANG_STEP: u32 = 1000;
const SUPERTONIC_LANGS: [(&str, &str); 8] = [
    ("fr", "français"), ("en", "anglais"), ("es", "espagnol"), ("pt", "portugais"), ("it", "italien"), ("de", "allemand"), ("ar", "arabe"), ("hi", "hindi"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Engine {
    MgVoca,
    Mms,
    Pack,
}

fn engine(key: &str) -> Option<Engine> {
    match key {
        "mgvoca" => Some(Engine::MgVoca),
        k if k.starts_with("mms-") => Some(Engine::Mms),
        k if k.starts_with("sherpa-") => Some(Engine::Pack),
        _ => None,
    }
}

/// Cette voix est-elle gérée ici (et non par Piper) ?
pub fn handles(key: &str) -> bool {
    engine(key).is_some()
}

pub fn is_malagasy(key: &str) -> bool {
    key == "mgvoca" || key == "mms-mlg" || key.starts_with("mg_")
}

/// Fiche écrite en dernier dans le dossier de la voix : sa présence = installée.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Sheet {
    label: String,
    speakers: Vec<(String, u32)>,
}

fn voice_dir(data_dir: &Path, key: &str) -> PathBuf {
    tools::voices_dir(data_dir).join(key)
}

fn sheet(data_dir: &Path, key: &str) -> Option<Sheet> {
    serde_json::from_str(&std::fs::read_to_string(voice_dir(data_dir, key).join("voix.json")).ok()?).ok()
}

pub fn installed(data_dir: &Path, key: &str) -> bool {
    voice_dir(data_dir, key).join("voix.json").is_file()
}

pub fn speakers(data_dir: &Path, key: &str) -> Vec<(String, u32)> {
    sheet(data_dir, key).map(|s| s.speakers).unwrap_or_default()
}

/// Voix installées : (clé, nom à afficher).
pub fn list_installed(data_dir: &Path) -> Vec<(String, String)> {
    let Ok(rd) = std::fs::read_dir(tools::voices_dir(data_dir)) else { return vec![] };
    rd.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|k| handles(k))
        .filter_map(|k| sheet(data_dir, &k).map(|s| (k, s.label)))
        .collect()
}

pub fn remove(data_dir: &Path, key: &str) -> Result<()> {
    anyhow::ensure!(handles(key) && tools::valid_key(key), "nom de voix invalide");
    let d = voice_dir(data_dir, key);
    if d.is_dir() {
        std::fs::remove_dir_all(d)?;
    }
    Ok(())
}

// ------------------------------------------------------------------ Installation

pub fn install(data_dir: &Path, key: &str) -> Result<()> {
    let eng = engine(key).filter(|_| tools::valid_key(key)).context("nom de voix invalide")?;
    if installed(data_dir, key) {
        return Ok(());
    }
    let d = voice_dir(data_dir, key);
    let tmp = tools::voices_dir(data_dir).join(format!("{key}.nouveau"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let r = (|| -> Result<()> {
        let fetch = |url: String, name: &str| crate::remote::download(&url, &tmp.join(name)).with_context(|| format!("téléchargement de la voix {key}"));
        match eng {
            Engine::MgVoca => {
                fetch(format!("{MGVOCA_BASE}mgvoca.json"), "mgvoca.json")?;
                let v: Value = serde_json::from_str(&std::fs::read_to_string(tmp.join("mgvoca.json"))?)?;
                // une future version du modèle avec d'autres symboles dirait n'importe quoi
                let same = v["symbols"].as_array().is_some_and(|a| a.iter().map(|x| x.as_str()).eq(crate::malagasy::SYMBOLS.iter().map(|s| Some(*s))));
                anyhow::ensure!(same, "cette version de la voix malgache demande une mise à jour d'Ondaria");
                fetch(format!("{MGVOCA_BASE}mgvoca.onnx"), "model.onnx")?;
            }
            Engine::Mms => {
                let iso = &key[4..];
                fetch(format!("{MMS_BASE}{iso}/tokens.txt"), "tokens.txt")?;
                fetch(format!("{MMS_BASE}{iso}/model.onnx"), "model.onnx")?;
            }
            Engine::Pack => {
                // ouvert au fil du téléchargement : pas besoin de deux fois la place
                let resp = tools::long_get(&format!("{PACKS_BASE}{}.tar.bz2", &key[7..]))?;
                tools::untar(bzip2::read::BzDecoder::new(resp.into_reader()), &tmp, &|_| true).with_context(|| format!("téléchargement de la voix {key}"))?;
                pack_args(&tmp, None)?; // (paquet reconnu ?)
            }
        }
        let label = catalogue_cached(data_dir).into_iter().find(|v| v.key == key).map(|v| v.label).filter(|l| !l.is_empty());
        let s = Sheet { label: label.unwrap_or_else(|| key.to_string()), speakers: pack_speakers(eng, key, &tmp) };
        std::fs::write(tmp.join("voix.json"), serde_json::to_string(&s)?)?;
        let _ = std::fs::remove_dir_all(&d);
        std::fs::rename(&tmp, &d)?;
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_dir_all(&tmp);
    }
    r
}

const KOKORO: [&str; 53] = [
    "af_alloy", "af_aoede", "af_bella", "af_heart", "af_jessica", "af_kore", "af_nicole", "af_nova", "af_river", "af_sarah", "af_sky", "am_adam",
    "am_echo", "am_eric", "am_fenrir", "am_liam", "am_michael", "am_onyx", "am_puck", "am_santa", "bf_alice", "bf_emma", "bf_isabella", "bf_lily",
    "bm_daniel", "bm_fable", "bm_george", "bm_lewis", "ef_dora", "em_alex", "ff_siwis", "hf_alpha", "hf_beta", "hm_omega", "hm_psi", "if_sara",
    "im_nicola", "jf_alpha", "jf_gongitsune", "jf_nezumi", "jf_tebukuro", "jm_kumo", "pf_dora", "pm_alex", "pm_santa", "zf_xiaobei", "zf_xiaoni",
    "zf_xiaoxiao", "zf_xiaoyi", "zm_yunjian", "zm_yunxi", "zm_yunxia", "zm_yunyang",
];

/// Langue d'une voix Kokoro d'après la première lettre de son nom.
fn kokoro_lang(sid: u32) -> Option<(&'static str, &'static str)> {
    Some(match KOKORO.get(sid as usize)?.as_bytes()[0] {
        b'a' => ("en-us", "anglais US"),
        b'b' => ("en", "anglais GB"),
        b'e' => ("es", "espagnol"),
        b'f' => ("fr", "français"),
        b'h' => ("hi", "hindi"),
        b'i' => ("it", "italien"),
        b'p' => ("pt-br", "portugais"),
        b'j' => ("ja", "japonais"),
        _ => ("zh", "chinois"),
    })
}

fn pack_speakers(eng: Engine, key: &str, dir: &Path) -> Vec<(String, u32)> {
    match eng {
        Engine::MgVoca => vec![("Femme".into(), 0), ("Homme".into(), 1)],
        Engine::Mms => vec![],
        Engine::Pack if key.contains("kokoro") && key.contains("multi-lang-v1_0") => {
            // (japonais et chinois : prononciation non prise en charge ici)
            let mut v: Vec<(String, u32)> = (0..KOKORO.len() as u32)
                .filter_map(|i| {
                    let (code, name) = kokoro_lang(i)?;
                    let k = KOKORO[i as usize];
                    let who = if k.as_bytes()[1] == b'f' { "femme" } else { "homme" };
                    (!["ja", "zh"].contains(&code)).then(|| (format!("{name} · {who} · {}", &k[3..]), i))
                })
                .collect();
            v.sort_by_key(|(n, i)| (!n.starts_with("français"), *i));
            v
        }
        Engine::Pack if key.contains("supertonic") => SUPERTONIC_LANGS
            .iter()
            .enumerate()
            .flat_map(|(l, (_, name))| (0..10).map(move |i| (format!("{name} · voix {}", i + 1), l as u32 * LANG_STEP + i)))
            .collect(),
        Engine::Pack if key.contains("kitten") => (0..8).map(|i| (format!("voix {}", i + 1), i)).collect(),
        Engine::Pack => {
            // Paquet Piper : les locuteurs sont dans sa fiche
            let Some(p) = find(dir, &|n| n.ends_with(".onnx.json")) else { return vec![] };
            let v: Value = std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            let mut out: Vec<(String, u32)> =
                v["speaker_id_map"].as_object().map(|m| m.iter().filter_map(|(k, x)| Some((k.clone(), x.as_u64()? as u32))).collect()).unwrap_or_default();
            out.sort_by_key(|x| x.1);
            out
        }
    }
}

/// Premier fichier (ou dossier) dont le nom convient, en largeur d'abord.
fn find(root: &Path, ok: &dyn Fn(&str) -> bool) -> Option<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(root).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let hit = entries.iter().find(|p| p.file_name().is_some_and(|n| ok(&n.to_string_lossy())));
    hit.cloned().or_else(|| entries.iter().filter(|p| p.is_dir()).find_map(|d| find(d, ok)))
}

/// Options du moteur sherpa-onnx pour ce paquet, d'après ses fichiers.
fn pack_args(dir: &Path, speaker: Option<u32>) -> Result<Vec<String>> {
    let need = |name: &str| find(dir, &|n| n == name).with_context(|| format!("paquet de voix incomplet : {name}"));
    let opt = |flag: &str, p: &Path| format!("--{flag}={}", p.display());
    let onnx = |start: &str| find(dir, &|n| n.starts_with(start) && n.ends_with(".onnx")).with_context(|| format!("paquet de voix incomplet : {start}"));
    let mut a = vec![];
    let sp = speaker.unwrap_or(0);
    if let Ok(p) = onnx("duration_predictor") {
        a.extend([
            opt("supertonic-duration-predictor", &p),
            opt("supertonic-text-encoder", &onnx("text_encoder")?),
            opt("supertonic-vector-estimator", &onnx("vector_estimator")?),
            opt("supertonic-vocoder", &onnx("vocoder")?),
            opt("supertonic-tts-json", &need("tts.json")?),
            opt("supertonic-unicode-indexer", &need("unicode_indexer.bin")?),
            opt("supertonic-voice-style", &need("voice.bin")?),
            format!("--lang={}", SUPERTONIC_LANGS.get((sp / LANG_STEP) as usize).map(|l| l.0).unwrap_or("fr")),
            format!("--sid={}", sp % LANG_STEP),
        ]);
        return Ok(a);
    }
    let family = match find(dir, &|n| n == "voices.bin") {
        Some(_) if find(dir, &|n| n.starts_with("kitten")).is_some() => "kitten",
        Some(_) => "kokoro",
        None => "vits",
    };
    a.push(opt(&format!("{family}-model"), &find(dir, &|n| n.ends_with(".onnx")).context("paquet de voix incomplet : modèle")?));
    a.push(opt(&format!("{family}-tokens"), &need("tokens.txt")?));
    if let Some(p) = find(dir, &|n| n == "espeak-ng-data") {
        a.push(opt(&format!("{family}-data-dir"), &p));
    }
    if family != "vits" {
        a.push(opt(&format!("{family}-voices"), &need("voices.bin")?));
    }
    if family == "kokoro" && find(dir, &|n| n.starts_with("lexicon")).is_some() {
        // sans choix : la voix française
        let sp = speaker.unwrap_or(30);
        let (code, _) = kokoro_lang(sp).unwrap_or(("fr", ""));
        // l'anglais se lit avec un dictionnaire, les autres langues avec espeak
        let lex = if code == "en-us" { "lexicon-us-en.txt" } else { "lexicon-gb-en.txt" };
        if let Some(p) = find(dir, &|n| n == lex) {
            a.push(opt("kokoro-lexicon", &p));
        }
        if !code.starts_with("en") {
            a.push(format!("--kokoro-lang={code}"));
        }
        a.push(format!("--sid={sp}"));
    } else {
        a.push(format!("--sid={sp}"));
    }
    Ok(a)
}

// ------------------------------------------------------------------ Synthèse

#[derive(Serialize, Deserialize)]
struct Task {
    lib: PathBuf,
    model: PathBuf,
    /// Table des lettres (MMS) ; absente pour mg-voca.
    tokens: Option<PathBuf>,
    malagasy: bool,
    speaker: i64,
    speed: f32,
    pause: f32,
    jobs: Vec<(PathBuf, String)>,
}

/// Calcul en priorité basse : l'antenne passe d'abord.
fn background(bin: &Path) -> std::process::Command {
    if cfg!(unix) {
        if let Some(n) = tools::which("nice") {
            let mut c = std::process::Command::new(n);
            c.args(["-n", "10"]).arg(bin);
            return c;
        }
    }
    std::process::Command::new(bin)
}

fn threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 4)
}

fn last_line(err: &[u8]) -> String {
    String::from_utf8_lossy(err).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("erreur inconnue").trim().to_string()
}

pub fn synthesize(data_dir: &Path, key: &str, jobs: &[(PathBuf, String)], opts: &VoiceOpts, status: &dyn Fn(&str)) -> Result<()> {
    let eng = engine(key).context("voix inconnue")?;
    if !installed(data_dir, key) {
        status(&format!("téléchargement de la voix {key}…"));
        install(data_dir, key)?;
    }
    if tools::sherpa_path(data_dir).is_none() {
        status("installation du moteur de voix (une seule fois)…");
    }
    let bin = tools::sherpa(data_dir, false)?;
    status(&format!("synthèse de {} texte(s)…", jobs.len()));
    for (p, _) in jobs {
        let _ = std::fs::remove_file(p);
    }
    let d = voice_dir(data_dir, key);
    if eng == Engine::Pack {
        let args = pack_args(&d, opts.speaker)?;
        for (i, (out, text)) in jobs.iter().enumerate() {
            if jobs.len() > 1 {
                status(&format!("synthèse du texte {} sur {}…", i + 1, jobs.len()));
            }
            // (un texte qui commence par un tiret serait pris pour une option)
            let text = text.replace('\n', " ");
            let text = text.trim_start_matches(|c: char| c == '-' || c.is_whitespace());
            let mut c = background(&bin);
            c.args(&args)
                .arg(format!("--num-threads={}", threads()))
                .arg(format!("--speed={:.2}", opts.speed.clamp(0.5, 2.0)))
                .arg(format!("--output-filename={}", out.display()))
                .arg(text);
            tools::library_path(&mut c, &bin);
            let r = tools::quiet(&mut c).output().context("lancement du moteur de voix")?;
            if !r.status.success() || !out.exists() {
                bail!("synthèse vocale : {}", last_line(&r.stderr));
            }
        }
        return Ok(());
    }
    let task = Task {
        lib: tools::onnx_library(data_dir).context("moteur de voix incomplet : réinstallez-le dans Studio › Outils")?,
        model: d.join("model.onnx"),
        tokens: (eng == Engine::Mms).then(|| d.join("tokens.txt")),
        malagasy: is_malagasy(key),
        speaker: opts.speaker.unwrap_or(0) as i64,
        speed: opts.speed.clamp(0.5, 2.0),
        pause: opts.pause.clamp(0.0, 3.0),
        jobs: jobs.to_vec(),
    };
    let file = tools::dir(data_dir).join(format!("voix-{}.json", crate::rules::rand_u64()));
    std::fs::write(&file, serde_json::to_string(&task)?)?;
    let mut c = background(&std::env::current_exe()?);
    c.arg("--synthese").arg(&file);
    let r = tools::quiet(&mut c).output();
    let _ = std::fs::remove_file(&file);
    let r = r.context("lancement de la synthèse")?;
    let missing = jobs.iter().filter(|(p, _)| !p.exists()).count();
    if !r.status.success() || missing > 0 {
        bail!("synthèse vocale : {}", last_line(&r.stderr));
    }
    Ok(())
}

/// `ondaria --synthese <tâche.json>` : le programme à part qui calcule la voix.
pub fn run_child(file: &Path) -> Result<()> {
    let t: Task = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    let err = |e: &dyn std::fmt::Display| anyhow::anyhow!("{e}");
    let env = ort::init_from(&t.lib).map_err(|e| err(&e))?.build().map_err(|e| err(&e))?;
    let mut session = ort::session::Session::builder(&env)
        .map_err(|e| err(&e))?
        .with_intra_threads(threads())
        .map_err(|e| err(&e))?
        .commit_from_file(&t.model)
        .map_err(|e| err(&e))?;
    let tokens = t.tokens.as_deref().map(read_tokens).transpose()?;
    let rate = match &tokens {
        Some(_) => session.metadata().ok().and_then(|m| m.custom("sample_rate")).and_then(|v| v.parse().ok()).unwrap_or(16_000),
        None => 24_000,
    };
    for (out, text) in &t.jobs {
        let text = if t.malagasy { crate::malagasy::normalize(text) } else { text.clone() };
        let mut audio: Vec<f32> = vec![];
        for phrase in sentences(&text, 300) {
            use ort::value::Tensor;
            let vec_i = |v: Vec<i64>| Tensor::from_array(([v.len()], v)).map_err(|e| err(&e));
            let row = |v: Vec<i64>| Tensor::from_array(([1, v.len()], v)).map_err(|e| err(&e));
            let vec_f = |x: f32| Tensor::from_array(([1usize], vec![x])).map_err(|e| err(&e));
            let result = match &tokens {
                None => {
                    let Some((ids, stress)) = crate::malagasy::symbols(&phrase) else { continue };
                    session.run(ort::inputs![
                        "tokens" => row(ids)?, "stress" => row(stress)?, "voice" => vec_i(vec![t.speaker.clamp(0, 1)])?,
                        "speed" => vec_f(t.speed)?, "pitch_shift" => vec_f(0.0)?, "pitch_range" => vec_f(1.0)?,
                    ])
                }
                Some(table) => {
                    let ids = mms_ids(table, &phrase);
                    if ids.len() < 3 {
                        continue;
                    }
                    let n = ids.len() as i64;
                    session.run(ort::inputs![
                        "x" => row(ids)?, "x_length" => vec_i(vec![n])?, "noise_scale" => vec_f(0.667)?,
                        "length_scale" => vec_f(1.0 / t.speed)?, "noise_scale_w" => vec_f(0.8)?,
                    ])
                }
            }
            .map_err(|e| err(&e))?;
            let (_, samples) = result[0].try_extract_tensor::<f32>().map_err(|e| err(&e))?;
            if !audio.is_empty() {
                audio.extend(std::iter::repeat_n(0.0, (t.pause * rate as f32) as usize));
            }
            audio.extend_from_slice(samples);
        }
        anyhow::ensure!(!audio.is_empty(), "rien à prononcer dans « {text} » avec cette voix");
        write_mono(out, &audio, rate)?;
    }
    Ok(())
}

/// Phrases, coupées aux ponctuations fortes (et aux virgules si trop longues).
fn sentences(text: &str, max: usize) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let c: Vec<char> = text.chars().collect();
    for (i, x) in c.iter().enumerate() {
        cur.push(if *x == '\n' { '.' } else { *x });
        let next_space = c.get(i + 1).is_none_or(|n| n.is_whitespace());
        let n = cur.chars().count();
        let strong = *x == '\n' || (".!?…".contains(*x) && next_space);
        if strong || (n > max / 2 && ",;:—".contains(*x)) || (n > max && x.is_whitespace()) {
            out.push(std::mem::take(&mut cur));
        }
    }
    out.push(cur);
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| s.chars().any(|x| x.is_alphanumeric()))
        // une ponctuation finale : sinon la dernière syllabe reste en l'air
        .map(|s| if s.ends_with(['.', '!', '?', '…']) { s } else { format!("{s}.") })
        .collect()
}

type Tokens = BTreeMap<char, i64>;

fn read_tokens(p: &Path) -> Result<Tokens> {
    let s = std::fs::read_to_string(p).context("lettres de la voix introuvables")?;
    Ok(s.lines()
        .filter_map(|l| {
            let (sym, id) = l.rsplit_once(' ')?;
            let mut c = sym.chars();
            // (l'espace est écrit « ␣ » tel quel : la ligne commence par un espace)
            let ch = c.next().unwrap_or(' ');
            c.next().is_none().then_some((ch, id.trim().parse().ok()?))
        })
        .collect())
}

/// Numéros des lettres, séparés par le « blanc » (0) comme à l'entraînement.
/// Les signes inconnus de la voix (ponctuation, chiffres) sont sautés.
fn mms_ids(table: &Tokens, text: &str) -> Vec<i64> {
    let mut ids = vec![0];
    for ch in text.to_lowercase().chars() {
        let ch = if ch == '’' { '\'' } else { ch };
        if let Some(id) = table.get(&ch) {
            ids.extend([*id, 0]);
        }
    }
    ids
}

/// WAV 16 bits mono, sans saturation.
fn write_mono(p: &Path, x: &[f32], rate: u32) -> Result<()> {
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
    let gain = if peak > 0.99 { 0.99 / peak } else { 1.0 };
    let len = x.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    for v in [1u16, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * 2).to_le_bytes());
    for v in [2u16, 16] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&len.to_le_bytes());
    for v in x {
        b.extend_from_slice(&((v * gain * 32767.0) as i16).to_le_bytes());
    }
    let tmp = p.with_extension("wav.part");
    std::fs::write(&tmp, b)?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}

// ------------------------------------------------------------------ Catalogue

const NC: &str = "CC BY-NC 4.0";

fn info(data_dir: &Path, key: String, label: String, language: String, code: &str, size_mb: f64) -> VoiceInfo {
    VoiceInfo {
        installed: installed(data_dir, &key),
        key,
        label,
        language,
        code: code.into(),
        quality: String::new(),
        speakers: vec![],
        size_mb,
        license: String::new(),
        non_commercial: false,
        is_new: false,
    }
}

/// Codes à 3 lettres (MMS) → 2 lettres, pour ranger avec les autres voix.
fn short_code(iso: &str) -> &str {
    match iso {
        "mlg" => "mg", "fra" => "fr", "eng" => "en", "spa" => "es", "deu" => "de", "por" => "pt", "ita" => "it", "rus" => "ru", "swh" => "sw",
        "ara" => "ar", "hin" => "hi", "ben" => "bn", "tam" => "ta", "tel" => "te", "guj" => "gu", "kan" => "kn", "mal" => "ml", "mar" => "mr",
        "nld" => "nl", "pol" => "pl", "ukr" => "uk", "ron" => "ro", "hun" => "hu", "fin" => "fi", "swe" => "sv", "ell" => "el", "kor" => "ko",
        "cat" => "ca", "tha" => "th", "tur" => "tr", "vie" => "vi", "ind" => "id", "yor" => "yo", "hau" => "ha", "som" => "so", "amh" => "am",
        "lin" => "ln", "kin" => "rw", "sna" => "sn", "hat" => "ht", "fas" => "fa", "urd" => "ur", "eus" => "eu", "isl" => "is", "lav" => "lv",
        x => x,
    }
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

/// Ce que contiennent les listes déjà téléchargées (sans aller sur Internet).
fn catalogue_cached(data_dir: &Path) -> Vec<VoiceInfo> {
    let d = tools::voices_dir(data_dir);
    let mut out = vec![];
    let mut mg = info(data_dir, "mgvoca".into(), "Malgache (homme et femme)".into(), "Malagasy (Madagascar)".into(), "mg", 21.4);
    mg.speakers = vec!["Femme".into(), "Homme".into()];
    mg.license = "Apache 2.0 — voix : Afrivoice / Digital Umuganda (CC BY 4.0)".into();
    out.push(mg);
    let mms = read_json(&d.join("catalogue-mms.json")).unwrap_or_default();
    for x in mms.as_array().into_iter().flatten().filter(|x| x["ONNX Exists"] != json!(false)) {
        let (Some(iso), Some(name)) = (x["Iso Code"].as_str(), x["Language Name"].as_str()) else { continue };
        let key = format!("mms-{iso}");
        if !tools::valid_key(&key) {
            continue;
        }
        let mut v = info(data_dir, key, format!("{name} (MMS)"), format!("{name} ({})", x["Country"].as_str().unwrap_or("")), short_code(iso), 114.0);
        v.license = NC.into();
        v.non_commercial = true;
        out.push(v);
    }
    if !tools::has_sherpa_cli() {
        return out;
    }
    let piper: HashSet<String> =
        read_json(&d.join("catalogue.json")).and_then(|v| v.as_object().map(|o| o.keys().cloned().collect())).unwrap_or_default();
    let packs = read_json(&d.join("catalogue-sherpa.json")).unwrap_or_default();
    for x in packs["assets"].as_array().into_iter().flatten() {
        let Some(name) = x["name"].as_str().and_then(|n| n.strip_suffix(".tar.bz2")) else { continue };
        let Some((label, code)) = pack_label(name, &piper) else { continue };
        let key = format!("sherpa-{name}");
        if !tools::valid_key(&key) {
            continue;
        }
        let size = x["size"].as_u64().unwrap_or(0) as f64;
        let language = if code == "multi" { "Plusieurs langues, dont le français".into() } else { code.replace('_', "-") };
        let mut v = info(data_dir, key, label, language, &code, (size / 1e5).round() / 10.0);
        v.license = "voir la fiche du modèle".into();
        out.push(v);
    }
    out
}

/// Paquets utilisables, et comment les nommer. Une nouvelle voix d'une famille
/// connue est donc proposée dès sa publication.
fn pack_label(name: &str, piper: &HashSet<String>) -> Option<(String, String)> {
    let light = ["-int8", "-fp16"].iter().any(|s| name.ends_with(s));
    if let Some(k) = name.strip_prefix("vits-piper-") {
        // versions allégées et voix déjà dans le catalogue Piper : inutiles en double
        return (!light && !piper.contains(k)).then(|| (format!("{k} (Piper, autre)"), k.split('-').next().unwrap_or("").to_string()));
    }
    for (prefix, family) in [("vits-coqui-", "Coqui"), ("vits-mimic3-", "Mimic 3")] {
        if let Some(k) = name.strip_prefix(prefix) {
            return Some((format!("{k} ({family})"), k.split('-').next().unwrap_or("").to_string()));
        }
    }
    if let Some(k) = name.strip_prefix("kokoro-int8-multi-lang-") {
        return (k == "v1_0").then(|| ("Kokoro : 40 voix".into(), "multi".into()));
    }
    if name.contains("supertonic") && name.contains("int8") {
        let version = if name.contains("supertonic-3") { " 3" } else { "" };
        return (!version.is_empty()).then(|| (format!("Supertonic{version} : 10 voix, 8 langues"), "multi".into()));
    }
    if let Some(k) = name.strip_prefix("kitten-") {
        return Some((format!("Kitten {k}"), "en".into()));
    }
    None
}

/// Listes en ligne relues une fois par jour (ou tout de suite si `force`).
/// Une liste injoignable n'empêche pas les autres.
pub fn catalogue(data_dir: &Path, force: bool) -> Vec<VoiceInfo> {
    let d = tools::voices_dir(data_dir);
    for (file, url) in [("catalogue-mms.json", format!("{MMS_BASE}languages-supported.json")), ("catalogue-sherpa.json", PACKS_LIST.to_string())] {
        let p = d.join(file);
        if force || tools::older_than(&p, 86_400) {
            if let Err(e) = crate::remote::download(&url, &p) {
                tracing::warn!("catalogue des voix : {e:#}");
            }
        }
    }
    catalogue_cached(data_dir)
}

/// Marque « nouveau » les voix apparues depuis moins de 30 jours.
pub fn mark_new(data_dir: &Path, list: &mut [VoiceInfo]) {
    let p = tools::voices_dir(data_dir).join("catalogue-vu.json");
    let today = chrono::Local::now().date_naive();
    let known: Option<BTreeMap<String, String>> = std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok());
    let mut seen = known.clone().unwrap_or_default();
    // une famille vue pour la première fois (première ouverture) n'est pas « nouvelle »
    let family = |k: &str| k.split('-').next().filter(|f| ["mms", "sherpa", "mgvoca"].contains(f)).unwrap_or("piper").to_string();
    let families: HashSet<String> = seen.keys().map(|k| family(k)).collect();
    for v in list.iter_mut() {
        let first = families.contains(&family(&v.key));
        let date = seen.entry(v.key.clone()).or_insert_with(|| if first { today.to_string() } else { String::new() });
        v.is_new = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").is_ok_and(|d| (today - d).num_days() < 30);
    }
    if known.as_ref() != Some(&seen) {
        let _ = std::fs::write(&p, serde_json::to_string(&seen).unwrap_or_default());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn familles_de_voix() {
        assert!(handles("mms-mlg") && handles("mgvoca") && handles("sherpa-vits-coqui-fr-css10"));
        assert!(!handles("fr_FR-siwis-medium"));
        assert!(is_malagasy("mms-mlg") && !is_malagasy("mms-fra"));
        let piper = HashSet::from(["fr_FR-siwis-medium".to_string()]);
        assert!(pack_label("vits-piper-fr_FR-siwis-medium", &piper).is_none(), "déjà chez Piper");
        assert!(pack_label("vits-piper-fr_FR-miro-high-int8", &piper).is_none(), "version allégée");
        assert_eq!(pack_label("vits-piper-fr_FR-miro-high", &piper).unwrap().1, "fr_FR");
        assert_eq!(kokoro_lang(30).unwrap().0, "fr");
        assert!(pack_label("sherpa-onnx-zipvoice-zh-en-emilia", &piper).is_none());
    }

    #[test]
    fn phrases_et_lettres() {
        assert_eq!(sentences("Salama. Misaotra ! Veloma", 300), ["Salama.", "Misaotra !", "Veloma."]);
        assert_eq!(sentences("vidiny 3.5 monja", 300).len(), 1);
        assert!(sentences(&"teny ".repeat(200), 300).iter().all(|s| s.chars().count() < 310));
        let t: Tokens = [('a', 0), (' ', 1), ('n', 2)].into();
        assert_eq!(mms_ids(&t, "Na, 5a"), [0, 2, 0, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn nouvelles_voix() {
        let dir = std::env::temp_dir().join(format!("ondaria-nouv-{}", crate::rules::rand_u64()));
        std::fs::create_dir_all(tools::voices_dir(&dir)).unwrap();
        let v = |k: &str| info(&dir, k.into(), String::new(), String::new(), "x", 1.0);
        let mut l = vec![v("mms-aaa"), v("fr_FR-a-low")];
        mark_new(&dir, &mut l);
        assert!(l.iter().all(|x| !x.is_new), "première ouverture");
        l.push(v("mms-bbb"));
        l.push(v("sherpa-x"));
        mark_new(&dir, &mut l);
        assert_eq!(l.iter().filter(|x| x.is_new).map(|x| x.key.as_str()).collect::<Vec<_>>(), ["mms-bbb"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
