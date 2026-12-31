//! Le programmateur : il remplit l'antenne selon la grille hebdomadaire et les
//! horloges, déclenche les émissions à l'heure, gère les écrans publicitaires,
//! le secours en cas de blanc, et vérifie la programmation à l'avance.

use crate::app::App;
use crate::audio::engine::{next_uid, Cmd, QueueItem};
use crate::library::{self, gain_for, Track};
use crate::models::*;
use crate::rules;
use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

pub fn weekday(d: NaiveDate) -> u8 {
    d.weekday().num_days_from_monday() as u8
}

/// Construit un élément de file d'attente à partir d'un fichier (indexé au besoin).
pub fn item_from_path(app: &App, path: &str, kind: ItemKind, origin: &str, s: &Settings) -> Option<QueueItem> {
    let p = Path::new(path);
    if !p.exists() {
        return None;
    }
    let t = match library::get_track_by_path(&app.db, path) {
        Some(t) => t,
        None => {
            let id = library::ensure_file(&app.db, p, None).ok()?;
            app.wake_analyzer();
            library::get_track(&app.db, id)?
        }
    };
    Some(item_from_track(&t, kind, origin, s))
}

pub fn kind_of_category(app: &App, cat: &str) -> ItemKind {
    let cats: Vec<Category> = app.db.doc_list_typed(K_CATEGORIES);
    cats.into_iter().find(|c| c.name.eq_ignore_ascii_case(cat)).map(|c| c.kind).unwrap_or_default()
}

pub fn color_of_category(app: &App, cat: &str) -> String {
    let cats: Vec<Category> = app.db.doc_list_typed(K_CATEGORIES);
    cats.into_iter().find(|c| c.name.eq_ignore_ascii_case(cat)).map(|c| c.color).unwrap_or_default()
}

pub fn item_from_track(t: &Track, kind: ItemKind, origin: &str, s: &Settings) -> QueueItem {
    QueueItem {
        uid: next_uid(),
        track_id: Some(t.id),
        path: t.path.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        no_crossfade: matches!(kind, ItemKind::Show | ItemKind::Spot),
        kind,
        duration: t.duration,
        cue_in: t.cue_in,
        cue_out: if t.cue_out > 0.0 { t.cue_out } else { t.duration },
        mix_point: t.mix_point,
        gain_db: gain_for(t.loudness, s),
        origin: origin.into(),
        campaign_id: None,
        color: String::new(),
        eta: 0,
        estimated: !t.analyzed,
    }
}

pub struct Planner {
    app: Arc<App>,
    cursors: HashMap<String, usize>,
    current_block: Option<String>,
    clock_override: Option<(String, NaiveDateTime)>,
    fired: HashSet<String>,
    fired_day: Option<NaiveDate>,
    last_backup_check: Option<NaiveDateTime>,
    last_studio_day: Option<NaiveDate>,
    last_forecast_alert: Option<NaiveDate>,
    dead_air_handled: bool,
    /// Dernier moment où l'antenne était arrêtée (le silence voulu n'est pas un « blanc »)
    off_at: Option<NaiveDateTime>,
    /// Coupure d'antenne différée, le temps de jouer le jingle de fermeture.
    stop_after: Option<NaiveDateTime>,
    /// Éteindre l'ordinateur après cette coupure différée.
    shutdown_after: bool,
    last_step_alert: Option<NaiveDateTime>,
    engine_stuck: bool,
    engine_stale: u32,
}

impl Planner {
    pub fn new(app: Arc<App>) -> Self {
        let cursors = app.db.kv_get("planner.cursors").and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        Self {
            app,
            cursors,
            current_block: None,
            clock_override: None,
            fired: HashSet::new(),
            fired_day: None,
            last_backup_check: None,
            last_studio_day: None,
            last_forecast_alert: None,
            dead_air_handled: false,
            off_at: None,
            stop_after: None,
            shutdown_after: false,
            last_step_alert: None,
            engine_stuck: false,
            engine_stale: 0,
        }
    }

    pub async fn run(mut self) {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(500));
        loop {
            tick.tick().await;
            let app = self.app.clone();
            // le travail (disque, base) se fait hors du fil réseau
            let me = &mut self;
            let res = tokio::task::block_in_place(|| me.tick());
            if let Err(e) = res {
                tracing::warn!("programmateur : {e}");
            }
            let _ = app;
        }
    }

    /// Une étape du programmateur. Une erreur fatale dans l'une d'elles (donnée
    /// inattendue, fichier étrange…) est notée et n'arrête ni les autres, ni les
    /// tours suivants : sans cela, l'antenne resterait muette jusqu'au redémarrage.
    fn step(&mut self, name: &str, f: impl FnOnce(&mut Self)) {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self))).is_err() {
            tracing::error!("programmateur : erreur dans l'étape « {name} », on continue");
            let now = Local::now().naive_local();
            if self.last_step_alert.map(|t| (now - t).num_minutes() >= 10).unwrap_or(true) {
                self.last_step_alert = Some(now);
                self.app.alert(format!("⚠️ Programmateur : erreur interne (« {name} »). L'antenne continue ; détails dans ondaria.log."), true);
            }
        }
    }

    fn tick(&mut self) -> anyhow::Result<()> {
        let now = Local::now().naive_local();
        // Coupure d'antenne différée : on laisse le jingle de fermeture se terminer.
        if let Some(at) = self.stop_after {
            if now >= at {
                self.stop_after = None;
                self.app.set_on_air(false, "Automatisation · fermeture");
                self.app.alert("⏹️ Antenne coupée · jingle de fermeture terminé".into(), false);
                if self.shutdown_after {
                    self.shutdown_after = false;
                    crate::power::schedule_shutdown(self.app.clone());
                }
            }
        }
        let s = self.app.settings();
        self.watch_engine(&s);
        if !s.on_air {
            self.off_at = Some(now);
            // Antenne arrêtée : rien ne joue, mais les automatisations d'ouverture
            // (et l'entretien) continuent de tourner.
            self.step("automatisations", |p| p.fire_events(&s, now));
            self.step("entretien", |p| p.housekeeping(&s, now));
            return Ok(());
        }
        self.step("automatisations", |p| p.fire_events(&s, now));
        self.step("annonce de l'heure", |p| p.time_announce(&s, now));
        if s.automation {
            self.step("horloge", |p| p.fill(&s, now));
            let just_restarted = self.off_at.map(|t| (now - t).num_seconds() < s.dead_air_seconds as i64 + 5).unwrap_or(false);
            if !just_restarted {
                self.step("secours anti-blanc", |p| p.dead_air(&s));
            }
        }
        self.step("entretien", |p| p.housekeeping(&s, now));
        Ok(())
    }

    /// Le moteur audio met son état à jour 10 fois par seconde. S'il ne le fait
    /// plus, il est bloqué : on prévient tout de suite (rien d'autre ne le verrait).
    fn watch_engine(&mut self, s: &Settings) {
        let at = self.app.engine.snapshot.read().at;
        let age = chrono::Utc::now().timestamp_millis() - at;
        // (plusieurs tours de suite : au réveil d'une mise en veille, le moteur se recale)
        self.engine_stale = if at > 0 && age > 10_000 { self.engine_stale + 1 } else { 0 };
        if self.engine_stale >= 8 {
            if !self.engine_stuck {
                self.engine_stuck = true;
                tracing::error!("moteur audio : plus de nouvelles depuis {} s", age / 1000);
                self.app.alert("🛑 Le moteur audio ne répond plus : rien ne part à l'antenne. Redémarrez Ondaria (détails dans ondaria.log).".into(), s.alerts.on_dead_air);
            }
        } else if self.engine_stuck && age < 2_000 {
            self.engine_stuck = false;
            self.app.alert("✅ Le moteur audio répond de nouveau".into(), false);
        }
    }

    // ------------------------------------------------------------ Émissions à heure fixe

    fn load_fired(&mut self, day: NaiveDate) {
        if self.fired_day != Some(day) {
            self.fired_day = Some(day);
            self.fired = self
                .app
                .db
                .kv_get(&format!("events.fired.{day}"))
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default();
        }
    }

    fn mark_fired(&mut self, key: String, day: NaiveDate) {
        self.fired.insert(key);
        self.app.db.kv_set(&format!("events.fired.{day}"), &serde_json::to_string(&self.fired).unwrap_or_default());
    }

    fn fire_events(&mut self, s: &Settings, now: NaiveDateTime) {
        let today = now.date();
        self.load_fired(today);
        let events: Vec<Event> = self.app.db.doc_list_typed(K_EVENTS);
        for ev in events.iter().filter(|e| e.enabled && occurs_on(e, today)) {
            // Antenne coupée : seule l'ouverture planifiée peut se déclencher.
            if !s.on_air && !matches!(ev.action, EventAction::StationOn) {
                continue;
            }
            for t in ev.times_on(today) {
                let Ok(tm) = NaiveTime::parse_from_str(t.trim(), "%H:%M") else { continue };
                let at = today.and_time(tm);
                let late = (now - at).num_milliseconds();
                // Fenêtre de 3 minutes : un redémarrage juste après l'heure ne fait pas rater l'émission
                if !(0..=180_000).contains(&late) {
                    continue;
                }
                let key = format!("{}@{}", ev.id, t.trim());
                if self.fired.contains(&key) {
                    continue;
                }
                self.mark_fired(key, today);
                tracing::info!("émission « {} » ({t})", ev.name);
                self.trigger(ev, s, today, now);
            }
        }
    }

    fn trigger(&mut self, ev: &Event, s: &Settings, day: NaiveDate, now: NaiveDateTime) {
        let origin = format!("Émission · {}", ev.name);
        let mut items = vec![];
        match &ev.action {
            EventAction::Source { source, rerun_days } => {
                if let Some(src) = self.app.db.doc_get_typed::<Source>(K_SOURCES, source) {
                    let r = rules::resolve_for(&self.app.db, &self.app.data_dir, &src, day, true, *rerun_days);
                    if !r.ok {
                        self.app.alert(format!("⚠️ « {} » : {}", ev.name, r.reason), s.alerts.on_missing_show);
                    }
                    for f in r.files {
                        if let Some(mut it) = item_from_path(&self.app, &f, src.kind.clone(), &origin, s) {
                            it.color = ev.color.clone();
                            items.push(it);
                        }
                    }
                }
            }
            EventAction::File { path } => {
                if let Some(mut it) = item_from_path(&self.app, path, ItemKind::Show, &origin, s) {
                    it.color = ev.color.clone();
                    items.push(it);
                } else {
                    self.app.alert(format!("⚠️ « {} » : fichier introuvable {path}", ev.name), s.alerts.on_missing_show);
                }
            }
            EventAction::Category { category, count } => {
                for _ in 0..(*count).max(1) {
                    if let Some(it) = self.pick_category_ex(category, s, &origin, &items) {
                        items.push(it);
                    }
                }
            }
            EventAction::SpotBreak => items.extend(self.spot_break(s, "", "", 4, now, &origin)),
            EventAction::Clock { clock } => {
                self.clock_override = Some((clock.clone(), now + chrono::Duration::hours(1)));
                self.cursors.insert(clock.clone(), 0);
                return;
            }
            EventAction::StopAutomation => {
                self.app.update_settings(|st| st.automation = false);
                return;
            }
            EventAction::StartAutomation => {
                self.app.update_settings(|st| st.automation = true);
                return;
            }
            EventAction::StationOn => {
                self.stop_after = None;
                self.shutdown_after = false;
                crate::power::cancel_shutdown(&self.app);
                self.app.set_on_air(true, &origin);
                self.app.alert(format!("📻 Antenne en marche · {}", ev.name), false);
                // Jingle d'ouverture, puis l'automate prend le relais.
                if !ev.intro.is_empty() {
                    if let Some(mut it) = item_from_path(&self.app, &ev.intro, ItemKind::Jingle, &origin, s) {
                        it.color = ev.color.clone();
                        self.app.engine.send(Cmd::PlayNow { items: vec![it], fade: 0.4 });
                    }
                }
                return;
            }
            EventAction::Relay { url, minutes } => {
                // Il n'entre à l'antenne que lorsque le son arrive (voir live.rs).
                let jingle = |p: &str| if p.is_empty() { None } else { item_from_path(&self.app, p, ItemKind::Jingle, &origin, s) };
                let req = crate::live::Request {
                    url: url.trim().to_string(),
                    title: ev.name.clone(),
                    origin: origin.clone(),
                    color: ev.color.clone(),
                    minutes: *minutes,
                    start: ev.start.clone(),
                    intro: jingle(&ev.intro),
                    outro: jingle(&ev.outro),
                    event: Some(ev.id.clone()),
                };
                if let Err(e) = crate::live::follow(self.app.clone(), req) {
                    self.app.alert(format!("⚠️ « {} » : {e:#}", ev.name), s.alerts.on_missing_show);
                }
                return;
            }
            EventAction::Record { minutes, folder } => {
                if let Err(e) = crate::recorder::record(&self.app, &ev.name, *minutes, folder) {
                    self.app.alert(format!("⚠️ « {} » : enregistrement impossible : {e:#}", ev.name), s.alerts.on_missing_show);
                }
                return;
            }
            EventAction::StationOff { shutdown } => {
                // Jingle de fermeture : la coupure attend sa fin.
                if !ev.outro.is_empty() {
                    if let Some(mut it) = item_from_path(&self.app, &ev.outro, ItemKind::Jingle, &origin, s) {
                        it.color = ev.color.clone();
                        let wait = if it.length() > 0.5 { it.length() + 0.8 } else { 4.0 };
                        self.app.engine.send(Cmd::PlayNow { items: vec![it], fade: 0.4 });
                        self.stop_after = Some(now + chrono::Duration::milliseconds((wait * 1000.0) as i64));
                        self.shutdown_after = *shutdown;
                        self.app.alert(format!("⏹️ Fermeture · jingle de fermeture puis coupure · {}", ev.name), false);
                        return;
                    }
                }
                self.app.set_on_air(false, &origin);
                self.app.alert(format!("⏹️ Antenne coupée · {}", ev.name), false);
                // Extinction après un compte à rebours annulable.
                if *shutdown {
                    crate::power::schedule_shutdown(self.app.clone());
                }
                return;
            }
        }
        if items.is_empty() {
            return;
        }
        if !ev.intro.is_empty() {
            if let Some(it) = item_from_path(&self.app, &ev.intro, ItemKind::Jingle, &origin, s) {
                items.insert(0, it);
            }
        }
        if !ev.outro.is_empty() {
            if let Some(it) = item_from_path(&self.app, &ev.outro, ItemKind::Jingle, &origin, s) {
                items.push(it);
            }
        }
        match ev.start {
            StartMode::Hard => self.app.engine.send(Cmd::PlayNow { items, fade: 2.0 }),
            StartMode::Soft => self.app.engine.send(Cmd::InsertNext(items)),
            StartMode::Queue => self.app.engine.send(Cmd::Enqueue(items)),
        }
    }

    // ------------------------------------------------------------ Annonce de l'heure

    fn time_announce(&mut self, s: &Settings, now: NaiveDateTime) {
        let t = &s.time_announce;
        if !t.enabled {
            return;
        }
        let today = now.date();
        self.load_fired(today);
        let (cur_kind, cur_left) = {
            let snap = self.app.engine.snapshot.read();
            match &snap.current {
                Some(c) => (Some(c.item.kind.clone()), c.item.mix_at() - c.pos),
                None => (None, 0.0),
            }
        };
        let window = t.window_s.clamp(5, 300) as i64;
        for (h, m) in crate::voice::slots(t) {
            for day in [today, today + chrono::Duration::days(1)] {
                if !t.days.is_empty() && !t.days.contains(&weekday(day)) {
                    continue;
                }
                let Some(at) = day.and_hms_opt(h as u32, m as u32, 0) else { continue };
                let diff = (at - now).num_milliseconds() as f64 / 1000.0; // > 0 : à venir
                if diff > (window + 5) as f64 || diff < -90.0 {
                    continue;
                }
                let key = format!("heure@{at}");
                if self.fired.contains(&key) {
                    continue;
                }
                // Jamais par-dessus une émission ou une pub : on saute cette annonce
                if matches!(cur_kind, Some(ItemKind::Show) | Some(ItemKind::Spot)) && diff <= 0.0 {
                    self.mark_fired(key, today);
                    continue;
                }
                let info = crate::voice::resolve_slot(&self.app, t, &s.station_name, h, m);
                let Some(file) = info.file else {
                    if diff <= 0.0 {
                        self.mark_fired(key, today);
                    }
                    continue;
                };
                let between = t.mode == AnnounceMode::Between && cur_kind.is_some() && diff > 0.0 && (cur_left - diff).abs() <= window as f64;
                if between {
                    // Une fin de titre tombe près de l'heure : l'annonce s'y glisse
                    let mut items = vec![];
                    if !t.jingle_before.is_empty() {
                        if let Some(mut j) = item_from_path(&self.app, &t.jingle_before, ItemKind::Jingle, "Annonce de l'heure", s) {
                            j.no_crossfade = true;
                            items.push(j);
                        }
                    }
                    if let Some(mut it) = item_from_path(&self.app, &file, ItemKind::Voice, "Annonce de l'heure", s) {
                        it.no_crossfade = true;
                        items.push(it);
                    }
                    self.app.engine.send(Cmd::InsertNext(items));
                    self.mark_fired(key, today);
                } else if diff <= 0.0 {
                    // L'heure est là : par-dessus la musique, qui baisse
                    if let Some(it) = item_from_path(&self.app, &file, ItemKind::Voice, "Annonce de l'heure", s) {
                        self.app.engine.send(Cmd::Overlay { item: it, duck_db: t.duck_db.min(0.0) });
                    }
                    self.mark_fired(key, today);
                }
            }
        }
    }

    // ------------------------------------------------------------ Remplissage par horloge

    fn active_clock(&mut self, s: &Settings, at: NaiveDateTime) -> Option<(Clock, String)> {
        if let Some((id, until)) = &self.clock_override {
            if at < *until {
                if let Some(c) = self.app.db.doc_get_typed::<Clock>(K_CLOCKS, id) {
                    return Some((c, format!("override:{id}")));
                }
            } else {
                self.clock_override = None;
            }
        }
        let grid: Vec<GridBlock> = self.app.db.doc_list_typed(K_GRID);
        let day = weekday(at.date());
        let min = at.hour() * 60 + at.minute();
        let block = grid.iter().find(|b| b.day == day && b.start <= min && min < b.end.max(b.start + 1));
        if let Some(b) = block {
            if let Some(c) = self.app.db.doc_get_typed::<Clock>(K_CLOCKS, &b.clock) {
                return Some((c, format!("{}:{}", b.id, at.date())));
            }
        }
        let id = s.default_clock.clone()?;
        let c = self.app.db.doc_get_typed::<Clock>(K_CLOCKS, &id)?;
        Some((c, "défaut".into()))
    }

    fn fill(&mut self, s: &Settings, now: NaiveDateTime) {
        let snap_q = self.app.engine.queue_len();
        let remaining = self.app.engine.remaining_secs();
        if snap_q >= 2 && remaining > 45.0 {
            return;
        }
        // On planifie pour l'heure à laquelle l'élément passera réellement
        let at = now + chrono::Duration::milliseconds((remaining * 1000.0) as i64);
        let mut guard = 0;
        let mut skipped = 0;
        let mut items = vec![];
        while items.is_empty() && guard < 40 {
            guard += 1;
            let Some((clock, block_key)) = self.active_clock(s, at) else {
                // Pas de grille : musique de la catégorie de secours, ou tout le catalogue
                if let Some(it) = self.pick_category(&s.fallback_category, s, "Rotation libre") {
                    items.push(it);
                }
                break;
            };
            if clock.items.is_empty() {
                break;
            }
            if self.current_block.as_deref() != Some(&block_key) {
                self.current_block = Some(block_key);
                self.cursors.insert(clock.id.clone(), 0);
            }
            let cur = self.cursors.entry(clock.id.clone()).or_insert(0);
            let idx = *cur % clock.items.len();
            *cur = idx + 1;
            let origin = format!("Horloge · {}", clock.name);
            // Élément réservé à d'autres jours / heures : on passe au suivant
            if !clock.items[idx].when.allows(at) {
                skipped += 1;
                if skipped >= clock.items.len() {
                    // aucun élément autorisé maintenant : pas de blanc, rotation libre
                    if let Some(it) = self.pick_category(&s.fallback_category, s, &origin) {
                        items.push(it);
                    }
                    break;
                }
                continue;
            }
            match &clock.items[idx].item {
                ClockItem::Category { category, count } => {
                    for _ in 0..(*count).max(1) {
                        if let Some(mut it) = self.pick_category_ex(category, s, &origin, &items) {
                            if it.color.is_empty() {
                                it.color = clock.color.clone();
                            }
                            items.push(it);
                        }
                    }
                }
                ClockItem::Source { source } => {
                    if let Some(src) = self.app.db.doc_get_typed::<Source>(K_SOURCES, source) {
                        let r = rules::resolve(&self.app.db, &self.app.data_dir, &src, at.date(), true);
                        for f in r.files {
                            if let Some(mut it) = item_from_path(&self.app, &f, src.kind.clone(), &origin, s) {
                                it.color = src.color.clone();
                                items.push(it);
                            }
                        }
                    }
                }
                ClockItem::File { path } => {
                    if let Some(it) = item_from_path(&self.app, path, ItemKind::Other, &origin, s) {
                        items.push(it);
                    }
                }
                ClockItem::SpotBreak { intro, outro, max_spots } => {
                    items.extend(self.spot_break(s, intro, outro, *max_spots, at, &origin));
                }
            }
        }
        self.app.db.kv_set("planner.cursors", &serde_json::to_string(&self.cursors).unwrap_or_default());
        if !items.is_empty() {
            self.app.engine.send(Cmd::Enqueue(items));
        }
    }

    /// Choisit un titre selon les règles de rotation (séparation artiste/titre,
    /// le moins récemment diffusé en priorité, une part de hasard).
    pub fn pick_category(&self, category: &str, s: &Settings, origin: &str) -> Option<QueueItem> {
        self.pick_category_ex(category, s, origin, &[])
    }

    /// Comme `pick_category`, en tenant compte des titres déjà choisis dans le même lot.
    pub fn pick_category_ex(&self, category: &str, s: &Settings, origin: &str, chosen: &[QueueItem]) -> Option<QueueItem> {
        let db = &self.app.db;
        let snap = self.app.engine.snapshot.read().clone();
        // Ce qui est déjà à l'antenne ou en file : jamais deux fois
        let mut local_artists: HashSet<String> = HashSet::new();
        let mut local_tracks: HashSet<i64> = HashSet::new();
        for q in snap.queue.iter().chain(snap.current.iter().map(|c| &c.item)).chain(chosen.iter()) {
            if !q.artist.is_empty() {
                local_artists.insert(q.artist.to_lowercase());
            }
            if let Some(id) = q.track_id {
                local_tracks.insert(id);
            }
        }
        let since_a = (Local::now() - chrono::Duration::minutes(s.artist_separation_min as i64))
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string();
        let since_t = (Local::now() - chrono::Duration::minutes(s.title_separation_min as i64))
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string();
        let (recent_a, recent_t): (Vec<String>, Vec<i64>) = db
            .with(|c| {
                let mut st = c.prepare("SELECT lower(artist) FROM play_log WHERE started_at>=?1")?;
                let a = st.query_map([&since_a], |r| r.get(0))?.filter_map(|x| x.ok()).collect();
                let mut st = c.prepare("SELECT track_id FROM play_log WHERE started_at>=?1 AND track_id IS NOT NULL")?;
                let t = st.query_map([&since_t], |r| r.get(0))?.filter_map(|x| x.ok()).collect();
                Ok((a, t))
            })
            .unwrap_or_default();
        let recent_artists: HashSet<String> = recent_a.into_iter().filter(|a| !a.is_empty()).collect();
        let recent_tracks: HashSet<i64> = recent_t.into_iter().collect();

        let sql = format!(
            "SELECT {} FROM tracks WHERE enabled=1 AND missing=0 AND removed=0 AND (?1='' OR lower(category)=lower(?1))
             ORDER BY COALESCE(last_played,'') ASC LIMIT 400",
            library::TRACK_COLS
        );
        let all: Vec<Track> = db
            .with(|c| {
                let mut st = c.prepare(&sql)?;
                let v = st.query_map(params![category], library::row_track)?.filter_map(|x| x.ok()).collect();
                Ok(v)
            })
            .unwrap_or_default();
        // Rotation libre / secours : uniquement de la musique (jamais une pub, un jingle, une émission…)
        let all: Vec<Track> = if category.is_empty() {
            let cats: Vec<Category> = self.app.db.doc_list_typed(K_CATEGORIES);
            let not_music: HashSet<String> = cats
                .into_iter()
                .filter(|c| !matches!(c.kind, ItemKind::Music | ItemKind::Other))
                .map(|c| c.name.to_lowercase())
                .collect();
            all.into_iter().filter(|t| !not_music.contains(&t.category.to_lowercase())).collect()
        } else {
            all
        };
        if all.is_empty() {
            return None;
        }
        let artist_ok = |t: &Track, set: &HashSet<String>| t.artist.is_empty() || !set.contains(&t.artist.to_lowercase());
        // Paliers : on assouplit les règles une à une si la catégorie est trop petite,
        // mais un titre déjà en file n'est repris qu'en tout dernier recours.
        let tiers: [Box<dyn Fn(&Track) -> bool>; 4] = [
            Box::new(|t| !local_tracks.contains(&t.id) && !recent_tracks.contains(&t.id) && artist_ok(t, &local_artists) && artist_ok(t, &recent_artists)),
            Box::new(|t| !local_tracks.contains(&t.id) && !recent_tracks.contains(&t.id) && artist_ok(t, &local_artists)),
            Box::new(|t| !local_tracks.contains(&t.id) && artist_ok(t, &local_artists)),
            Box::new(|t| !local_tracks.contains(&t.id)),
        ];
        let mut pool: Vec<&Track> = vec![];
        for f in tiers.iter() {
            pool = all.iter().filter(|t| f(t)).collect();
            if !pool.is_empty() {
                break;
            }
        }
        if pool.is_empty() {
            pool = all.iter().collect();
        }
        // les 30 % les moins récemment joués, puis hasard
        let n = ((pool.len() as f64 * 0.3).ceil() as usize).max(1).min(pool.len());
        let t = pool[rules::pick_index(n)];
        let kind = if category.is_empty() { ItemKind::Music } else { kind_of_category(&self.app, category) };
        let mut it = item_from_track(t, kind, origin, s);
        it.color = color_of_category(&self.app, &t.category);
        Some(it)
    }

    // ------------------------------------------------------------ Publicité

    pub fn spot_break(&self, s: &Settings, intro: &str, outro: &str, max: u32, at: NaiveDateTime, origin: &str) -> Vec<QueueItem> {
        let day = at.date();
        let ds = day.format("%Y-%m-%d").to_string();
        let camps: Vec<Campaign> = self.app.db.doc_list_typed(K_CAMPAIGNS);
        let mut active: Vec<(Campaign, i64, i64)> = camps
            .into_iter()
            .filter(|c| {
                c.enabled
                    && !c.files.is_empty()
                    && (c.from.is_empty() || c.from.as_str() <= ds.as_str())
                    && (c.until.is_empty() || c.until.as_str() >= ds.as_str())
                    && (c.days.is_empty() || c.days.contains(&weekday(day)))
                    && (c.hours.is_empty() || c.hours.contains(&(at.hour() as u8)))
            })
            .filter_map(|c| {
                let (today, total): (i64, i64) = self
                    .app
                    .db
                    .with(|db| {
                        db.query_row(
                            "SELECT SUM(started_at>=?2), COUNT(*) FROM play_log WHERE campaign_id=?1",
                            params![c.id, ds],
                            |r| Ok((r.get::<_, Option<i64>>(0)?.unwrap_or(0), r.get(1)?)),
                        )
                    })
                    .unwrap_or((0, 0));
                (c.max_per_day == 0 || today < c.max_per_day as i64).then_some((c, today, total))
            })
            .collect();
        if active.is_empty() {
            return vec![];
        }
        active.sort_by(|a, b| b.0.priority.cmp(&a.0.priority).then(a.1.cmp(&b.1)));
        let mut out = vec![];
        for (c, _, total) in active.into_iter().take(max.max(1) as usize) {
            let f = &c.files[(total as usize) % c.files.len()];
            if let Some(mut it) = item_from_path(&self.app, f, ItemKind::Spot, origin, s) {
                it.campaign_id = Some(c.id.clone());
                it.origin = format!("Pub · {}", c.name);
                it.color = "#d0574f".into();
                out.push(it);
            }
        }
        if out.is_empty() {
            return out;
        }
        if !intro.is_empty() {
            if let Some(it) = item_from_path(&self.app, intro, ItemKind::Jingle, origin, s) {
                out.insert(0, it);
            }
        }
        if !outro.is_empty() {
            if let Some(it) = item_from_path(&self.app, outro, ItemKind::Jingle, origin, s) {
                out.push(it);
            }
        }
        out
    }

    // ------------------------------------------------------------ Secours & entretien

    fn dead_air(&mut self, s: &Settings) {
        let (silent, idle) = {
            let snap = self.app.engine.snapshot.read();
            (snap.silent_for, snap.current.is_none() && snap.queue.is_empty() && !snap.paused)
        };
        if silent >= s.dead_air_seconds as f32 && idle {
            if !self.dead_air_handled {
                self.dead_air_handled = true;
                tracing::warn!("blanc d'antenne : playlist de secours");
                self.app.alert("🔇 Blanc d'antenne détecté : playlist de secours lancée".into(), s.alerts.on_dead_air);
            }
            if let Some(it) = self.pick_category(&s.fallback_category, s, "Secours") {
                self.app.engine.send(Cmd::Enqueue(vec![it]));
            } else if let Some(it) = self.pick_category("", s, "Secours") {
                self.app.engine.send(Cmd::Enqueue(vec![it]));
            }
        } else if silent < 1.0 {
            self.dead_air_handled = false;
        }
    }

    fn housekeeping(&mut self, s: &Settings, now: NaiveDateTime) {
        // Toutes les 10 minutes : sauvegarde quotidienne + vérification du lendemain
        if self.last_backup_check.map(|t| (now - t).num_minutes() < 10).unwrap_or(false) {
            return;
        }
        self.last_backup_check = Some(now);
        self.app.daily_backup(s.backup_keep_days);
        // Studio : créations « du jour » (date dans le texte), en tâche de fond
        if self.last_studio_day != Some(now.date()) {
            self.last_studio_day = Some(now.date());
            let a = self.app.clone();
            std::thread::spawn(move || crate::studio::daily(&a));
        }
        if now.hour() >= 18 && self.last_forecast_alert != Some(now.date()) && s.alerts.on_missing_show {
            self.last_forecast_alert = Some(now.date());
            let problems: Vec<String> = forecast(&self.app, 2)
                .into_iter()
                .filter(|f| !f.ok && f.date > now.date().to_string())
                .map(|f| format!("• {} {} « {} » : {}", f.date, f.time, f.name, f.reason))
                .collect();
            if !problems.is_empty() {
                self.app.alert(format!("📅 À vérifier pour demain :\n{}", problems.join("\n")), true);
            }
        }
    }
}

pub fn occurs_on(e: &Event, d: NaiveDate) -> bool {
    let ds = d.format("%Y-%m-%d").to_string();
    if let Some(f) = &e.from {
        if !f.is_empty() && ds.as_str() < f.as_str() {
            return false;
        }
    }
    if let Some(u) = &e.until {
        if !u.is_empty() && ds.as_str() > u.as_str() {
            return false;
        }
    }
    if e.dates.iter().any(|x| x == &ds) {
        return true;
    }
    if !e.dates.is_empty() && e.days.is_empty() {
        return false; // événement uniquement à dates précises
    }
    e.days.is_empty() || e.days.contains(&weekday(d))
}

#[derive(Serialize, Debug, Clone)]
pub struct ForecastEntry {
    pub date: String,
    pub time: String,
    pub event_id: String,
    pub name: String,
    pub color: String,
    pub ok: bool,
    pub reason: String,
    pub files: Vec<String>,
}

/// Simulation des N prochains jours : ce qui passera, et ce qui manque.
pub fn forecast(app: &App, days: u32) -> Vec<ForecastEntry> {
    let events: Vec<Event> = app.db.doc_list_typed(K_EVENTS);
    let now = Local::now().naive_local();
    let today = now.date();
    let hm = now.format("%H:%M").to_string();
    // Mémoire de simulation : les épisodes avancent d'une diffusion à l'autre,
    // comme à l'antenne, sans rien changer à la vraie position.
    let sim = rules::Sim::new(&app.db);
    let mut out = vec![];
    for k in 0..days.max(1) {
        let d = today + chrono::Duration::days(k as i64);
        let mut slots: Vec<(&String, &Event)> =
            events.iter().filter(|e| e.enabled && occurs_on(e, d)).flat_map(|e| e.times_on(d).iter().map(move |t| (t, e))).collect();
        slots.sort_by(|a, b| a.0.cmp(b.0));
        for (t, ev) in slots {
            {
                let (ok, reason, files) = match &ev.action {
                    EventAction::Source { source, rerun_days } => match app.db.doc_get_typed::<Source>(K_SOURCES, source) {
                        Some(src) => {
                            let past = d == today && t.as_str() < hm.as_str();
                            let r = rules::resolve_for(&sim, &app.data_dir, &src, d, !past, *rerun_days);
                            (r.ok, r.reason, r.files)
                        }
                        None => (false, "source supprimée ou introuvable".into(), vec![]),
                    },
                    EventAction::File { path } => {
                        let e = Path::new(path).exists();
                        (e, if e { "fichier présent".into() } else { format!("fichier absent : {path}") }, vec![path.clone()])
                    }
                    EventAction::Category { category, .. } => (true, format!("catégorie « {category} »"), vec![]),
                    EventAction::SpotBreak => (true, "écran publicitaire".into(), vec![]),
                    EventAction::Clock { .. } => (true, "changement d'horloge".into(), vec![]),
                    EventAction::StopAutomation => (true, "arrêt de l'automate".into(), vec![]),
                    EventAction::StartAutomation => (true, "reprise de l'automate".into(), vec![]),
                    EventAction::StationOn => (true, "ouverture de l'antenne".into(), vec![]),
                    EventAction::Record { minutes, .. } => (true, format!("enregistrement de l'antenne ({minutes} min)"), vec![]),
                    EventAction::Relay { url, minutes } => (
                        url.starts_with("http://") || url.starts_with("https://"),
                        if url.starts_with("http") { format!("relais du direct ({minutes} min)") } else { "adresse du flux à relayer manquante".into() },
                        vec![],
                    ),
                    EventAction::StationOff { shutdown } => (
                        true,
                        if *shutdown {
                            "fermeture de l'antenne puis extinction de l'ordinateur".into()
                        } else {
                            "fermeture de l'antenne".into()
                        },
                        vec![],
                    ),
                };
                out.push(ForecastEntry {
                    date: d.to_string(),
                    time: t.clone(),
                    event_id: ev.id.clone(),
                    name: ev.name.clone(),
                    color: ev.color.clone(),
                    ok,
                    reason,
                    files,
                });
            }
        }
    }
    out.sort_by(|a, b| (&a.date, &a.time).cmp(&(&b.date, &b.time)));
    out
}
