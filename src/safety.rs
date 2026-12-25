//! Fiabilité (fonctions optionnelles) :
//! - surveillance de la batterie (portable ou onduleur que le système voit) :
//!   alerte à la coupure de courant, au niveau bas, puis arrêt propre si demandé ;
//! - sauvegarde automatique vers un dossier externe (clé USB, disque, dossier
//!   synchronisé Google Drive / Nextcloud…), en plus de la sauvegarde locale ;
//! - place libre sur les disques où Ondaria écrit (toujours surveillée : un
//!   disque plein arrête les enregistrements, les téléchargements et la base).

use crate::app::App;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct BatteryFeature {
    pub enabled: bool,
    /// Alerte urgente sous ce niveau (%)
    pub warn_percent: u8,
    /// Arrêt propre de l'ordinateur sous ce niveau (0 = jamais)
    pub shutdown_percent: u8,
}

impl Default for BatteryFeature {
    fn default() -> Self {
        Self { enabled: false, warn_percent: 30, shutdown_percent: 0 }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct BackupFeature {
    pub enabled: bool,
    pub folder: String,
    pub keep: u32,
    /// Heure de la copie « HH:MM »
    pub at: String,
}

impl Default for BackupFeature {
    fn default() -> Self {
        Self { enabled: false, folder: String::new(), keep: 14, at: "03:00".into() }
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Power {
    /// Une batterie est visible
    pub present: bool,
    /// Sur secteur
    pub on_ac: bool,
    pub percent: u8,
    /// Minutes restantes estimées (sur batterie)
    pub minutes_left: Option<u32>,
}

/// Lecture Linux : /sys/class/power_supply (paramètre pour les tests).
pub fn read_sysfs(root: &Path) -> Power {
    let mut p = Power { on_ac: true, ..Default::default() };
    let Ok(rd) = std::fs::read_dir(root) else { return p };
    let read = |d: &Path, f: &str| std::fs::read_to_string(d.join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
    let mut ac_seen = None;
    for e in rd.flatten() {
        let d = e.path();
        match read(&d, "type").as_str() {
            "Mains" | "USB" => {
                if read(&d, "online") == "1" {
                    ac_seen = Some(true);
                } else if ac_seen.is_none() {
                    ac_seen = Some(false);
                }
            }
            "Battery" | "UPS" => {
                if read(&d, "scope") == "Device" {
                    continue; // souris, casque… : pas l'alimentation de l'ordinateur
                }
                p.present = true;
                p.percent = read(&d, "capacity").parse().unwrap_or(0);
                let status = read(&d, "status");
                if status == "Discharging" {
                    ac_seen = Some(false);
                }
                let num = |f: &str| read(&d, f).parse::<f64>().ok().filter(|v| *v > 0.0);
                let left = num("energy_now").zip(num("power_now")).or(num("charge_now").zip(num("current_now")));
                if let Some((now, rate)) = left {
                    p.minutes_left = Some((now / rate * 60.0) as u32);
                }
            }
            _ => {}
        }
    }
    p.on_ac = ac_seen.unwrap_or(true);
    if p.on_ac {
        p.minutes_left = None;
    }
    p
}

#[cfg(target_os = "linux")]
pub fn read_power() -> Power {
    read_sysfs(Path::new("/sys/class/power_supply"))
}

#[cfg(target_os = "windows")]
pub fn read_power() -> Power {
    // BatteryStatus : 1 = sur batterie ; EstimatedRunTime en minutes
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-Command", "$b=Get-CimInstance Win32_Battery; if($b){\"$($b.EstimatedChargeRemaining);$($b.BatteryStatus);$($b.EstimatedRunTime)\"}"]);
    let out = crate::tools::quiet(&mut cmd).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let parts: Vec<&str> = out.split(';').collect();
    if parts.len() < 2 {
        return Power { on_ac: true, ..Default::default() };
    }
    let on_ac = parts[1] != "1";
    let run = parts.get(2).and_then(|v| v.parse::<u32>().ok()).filter(|v| *v < 10_000);
    Power { present: true, on_ac, percent: parts[0].parse().unwrap_or(0), minutes_left: if on_ac { None } else { run } }
}

#[cfg(target_os = "macos")]
pub fn read_power() -> Power {
    // « Now drawing from 'Battery Power' … 85%; discharging; 2:15 remaining »
    let out = std::process::Command::new("pmset").args(["-g", "batt"]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    if !out.contains('%') {
        return Power { on_ac: true, ..Default::default() };
    }
    let percent = out.split('%').next().and_then(|s| s.rsplit(|c: char| !c.is_ascii_digit()).next()).and_then(|s| s.parse().ok()).unwrap_or(0);
    let on_ac = out.contains("AC Power");
    let minutes_left = out.split_whitespace().find(|w| w.contains(':') && w.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)).and_then(|w| {
        let (h, m) = w.split_once(':')?;
        Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
    });
    Power { present: true, on_ac, percent, minutes_left: if on_ac { None } else { minutes_left } }
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn read_power() -> Power {
    Power { on_ac: true, ..Default::default() }
}

// ------------------------------------------------------------------ Place libre

/// Sous ces seuils (octets) : prévenir, puis urgence.
const DISK_WARN: u64 = 2_000_000_000;
const DISK_CRITICAL: u64 = 500_000_000;

/// Octets encore libres sur le disque qui contient `p` (`None` : dossier absent).
#[cfg(unix)]
pub fn free_bytes(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY : chemin terminé par un zéro, et structure remplie par l'appel s'il réussit
    let st = unsafe {
        if libc::statvfs(c.as_ptr(), st.as_mut_ptr()) != 0 {
            return None;
        }
        st.assume_init()
    };
    #[allow(clippy::unnecessary_cast)] // la taille de ces nombres change selon le système
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(windows)]
pub fn free_bytes(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let w: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut n = 0u64;
    // SAFETY : chemin terminé par un zéro ; les deux derniers résultats sont facultatifs
    let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut n, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(n)
}

#[derive(Clone, Debug, PartialEq)]
pub struct LowDisk {
    pub what: &'static str,
    pub free: u64,
    pub critical: bool,
}

impl LowDisk {
    pub fn text(&self) -> String {
        let size = if self.free >= 1_000_000_000 { format!("{:.1} Go", self.free as f64 / 1e9).replace('.', ",") } else { format!("{} Mo", self.free / 1_000_000) };
        format!("Disque {} plein ({}) : il reste {size}", if self.critical { "presque" } else { "bientôt" }, self.what)
    }
}

fn low_disk(what: &'static str, free: u64) -> Option<LowDisk> {
    (free < DISK_WARN).then_some(LowDisk { what, free, critical: free < DISK_CRITICAL })
}

/// Les disques presque pleins parmi ceux où Ondaria écrit.
pub fn low_disks(app: &App) -> Vec<LowDisk> {
    let f = app.settings().features;
    let mut places = vec![("données d'Ondaria", app.data_dir.clone())];
    if f.logger.enabled && !f.logger.folder.trim().is_empty() {
        places.push(("enregistrements", f.logger.folder.trim().into()));
    }
    if f.backup.enabled && !f.backup.folder.trim().is_empty() {
        places.push(("sauvegarde externe", f.backup.folder.trim().into()));
    }
    let mut out: Vec<LowDisk> = vec![];
    for (what, p) in places {
        // même place libre : c'est le même disque, une seule alerte
        if let Some(d) = free_bytes(&p).and_then(|n| low_disk(what, n)).filter(|d| !out.iter().any(|o| o.free.abs_diff(d.free) < 10_000_000)) {
            out.push(d);
        }
    }
    out
}

fn left_text(p: &Power) -> String {
    match p.minutes_left {
        Some(m) if m >= 60 => format!(", environ {} h {:02} restantes", m / 60, m % 60),
        Some(m) => format!(", environ {m} min restantes"),
        None => String::new(),
    }
}

/// État de l'alimentation pour l'interface et la liste « à vérifier ».
pub fn power_now() -> Power {
    read_power()
}

pub fn spawn(app: Arc<App>) {
    std::thread::Builder::new()
        .name("ondaria-alimentation".into())
        .spawn(move || {
            let mut was_on_ac = true;
            let mut warned = false;
            let mut shut = false;
            let mut last_backup = String::new();
            // disques déjà signalés, et s'ils l'étaient comme urgents
            let mut told: std::collections::HashMap<&'static str, bool> = Default::default();
            loop {
                std::thread::sleep(Duration::from_secs(30));
                let f = app.settings().features;
                // --- place libre : une alerte par palier, pas une toutes les 30 s
                let low = low_disks(&app);
                for d in &low {
                    if told.get(d.what).is_none_or(|was| d.critical && !was) {
                        told.insert(d.what, d.critical);
                        app.alert(format!("💾 {} — supprimez des fichiers inutiles ou choisissez un autre disque", d.text()), true);
                    }
                }
                told.retain(|w, _| low.iter().any(|d| d.what == *w));
                // --- batterie
                if f.battery.enabled {
                    let p = read_power();
                    if p.present {
                        if !p.on_ac && was_on_ac {
                            app.alert(format!("🔋 Coupure de courant ? L'ordinateur est sur batterie : {} %{}", p.percent, left_text(&p)), true);
                        }
                        if p.on_ac && !was_on_ac {
                            app.alert(format!("🔌 Courant rétabli (batterie à {} %)", p.percent), false);
                            warned = false;
                            shut = false;
                        }
                        if !p.on_ac && !warned && p.percent <= f.battery.warn_percent {
                            warned = true;
                            app.alert(format!("🔇 Batterie faible : {} %{} — l'antenne va s'arrêter si le courant ne revient pas", p.percent, left_text(&p)), true);
                        }
                        if !p.on_ac && !shut && f.battery.shutdown_percent > 0 && p.percent <= f.battery.shutdown_percent {
                            shut = true;
                            app.alert(format!("🌙 Batterie à {} % : arrêt propre de l'ordinateur (annulable)", p.percent), true);
                            crate::power::schedule_shutdown(app.clone());
                        }
                        was_on_ac = p.on_ac;
                    }
                }
                // --- sauvegarde externe
                if f.backup.enabled && !f.backup.folder.trim().is_empty() {
                    let now = chrono::Local::now();
                    let today = now.format("%Y-%m-%d").to_string();
                    let due = chrono::NaiveTime::parse_from_str(&f.backup.at, "%H:%M").map(|t| now.time() >= t).unwrap_or(true);
                    if due && last_backup != today && app.db.kv_get("sauvegarde-externe.jour").as_deref() != Some(today.as_str()) {
                        last_backup = today.clone();
                        match backup_now(&app) {
                            Ok(p) => {
                                app.db.kv_set("sauvegarde-externe.jour", &today);
                                tracing::info!("sauvegarde externe : {}", p);
                            }
                            Err(e) => app.alert(format!("⚠️ Sauvegarde externe impossible : {e:#} (clé ou disque débranché ?)"), true),
                        }
                    }
                }
            }
        })
        .ok();
}

/// Copie la base (toute la station) vers le dossier externe, garde les N dernières.
pub fn backup_now(app: &App) -> anyhow::Result<String> {
    let f = app.settings().features.backup;
    let dir = Path::new(f.folder.trim());
    anyhow::ensure!(dir.is_dir(), "dossier « {} » introuvable", dir.display());
    let name = format!("ondaria-{}.db", chrono::Local::now().format("%Y-%m-%d_%Hh%M"));
    let tmp = dir.join(format!(".{name}.part"));
    app.db.backup_to(&tmp)?;
    std::fs::rename(&tmp, dir.join(&name))?;
    // ménage : les plus anciennes au-delà de `keep`
    let mut old: Vec<_> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with("ondaria-") && n.ends_with(".db"))
        .collect();
    old.sort();
    let extra = old.len().saturating_sub(f.keep.max(1) as usize);
    for n in old.into_iter().take(extra) {
        let _ = std::fs::remove_file(dir.join(n));
    }
    Ok(dir.join(name).to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fake(dir: &Path, name: &str, files: &[(&str, &str)]) {
        let d = dir.join(name);
        std::fs::create_dir_all(&d).unwrap();
        for (f, v) in files {
            std::fs::write(d.join(f), v).unwrap();
        }
    }
    #[test]
    fn place_libre() {
        assert!(free_bytes(&std::env::temp_dir()).is_some_and(|n| n > 0));
        assert_eq!(free_bytes(Path::new("/dossier/qui/n'existe/pas")), None);
        assert_eq!(low_disk("x", 5_000_000_000), None);
        let d = low_disk("données", 1_340_000_000).unwrap();
        assert!(!d.critical && d.text().ends_with("il reste 1,3 Go"), "{}", d.text());
        assert!(low_disk("x", 120_000_000).unwrap().critical);
    }
    #[test]
    fn batterie() {
        let root = std::env::temp_dir().join(format!("ondaria-bat-{}", crate::rules::rand_u64()));
        // sur secteur
        fake(&root, "AC", &[("type", "Mains"), ("online", "1")]);
        fake(&root, "BAT0", &[("type", "Battery"), ("capacity", "85"), ("status", "Charging")]);
        let p = read_sysfs(&root);
        assert!(p.present && p.on_ac && p.percent == 85 && p.minutes_left.is_none());
        // coupure : sur batterie, 40 Wh restants à 20 W = 2 h
        fake(&root, "AC", &[("online", "0")]);
        fake(&root, "BAT0", &[("capacity", "60"), ("status", "Discharging"), ("energy_now", "40000000"), ("power_now", "20000000")]);
        let p = read_sysfs(&root);
        assert!(!p.on_ac && p.percent == 60 && p.minutes_left == Some(120), "{p:?}");
        // une souris sans fil n'est pas l'alimentation
        let root2 = root.join("autre");
        fake(&root2, "hid-souris", &[("type", "Battery"), ("scope", "Device"), ("capacity", "5")]);
        assert!(!read_sysfs(&root2).present);
        let _ = std::fs::remove_dir_all(root);
    }
}
