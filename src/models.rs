//! Modèles de configuration. Tous les champs ont des valeurs par défaut :
//! une ancienne sauvegarde reste toujours lisible par une version plus récente.

use serde::{Deserialize, Serialize};

// Noms des collections de documents
pub const K_SETTINGS: &str = "settings";
pub const K_FOLDERS: &str = "folders";
pub const K_CATEGORIES: &str = "categories";
pub const K_SOURCES: &str = "sources";
pub const K_CLOCKS: &str = "clocks";
pub const K_GRID: &str = "grid";
pub const K_EVENTS: &str = "events";
pub const K_CAMPAIGNS: &str = "campaigns";
pub const K_STREAMS: &str = "streams";
pub const K_CARTWALL: &str = "cartwall";
pub const K_CREATIONS: &str = "creations";
pub const K_RUNDOWNS: &str = "rundowns";

pub const ALL_KINDS: &[&str] =
    &[K_SETTINGS, K_FOLDERS, K_CATEGORIES, K_SOURCES, K_CLOCKS, K_GRID, K_EVENTS, K_CAMPAIGNS, K_STREAMS, K_CARTWALL, K_CREATIONS, K_RUNDOWNS];

// ------------------------------------------------------------------ Réglages

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub station_name: String,
    pub station_slogan: String,
    pub station_url: String,
    pub station_genre: String,
    pub sample_rate: u32,
    /// Durée du fondu enchaîné, en secondes.
    pub crossfade: f32,
    /// Seuil de détection des silences de début/fin (dBFS).
    pub silence_threshold_db: f32,
    /// Normalisation du volume perçu (LUFS cible), None = désactivé.
    pub loudness_target: Option<f32>,
    pub master_gain_db: f32,
    /// Coupure maximale autorisée par la règle de normalisation (dB).
    pub max_gain_db: f32,
    pub artist_separation_min: u32,
    pub title_separation_min: u32,
    /// Basculement sur la playlist de secours après N secondes de silence.
    pub dead_air_seconds: u32,
    pub fallback_category: String,
    pub default_clock: Option<String>,
    /// Antenne en marche. Arrêtée : rien ne joue, aucune émission ne se déclenche.
    pub on_air: bool,
    pub automation: bool,
    pub local_output: bool,
    pub output_device: Option<String>,
    /// Carte son de pré-écoute (essais du Studio…) : vide = pas de pré-écoute séparée.
    pub cue_device: Option<String>,
    pub scan_interval_min: u32,
    pub backup_keep_days: u32,
    /// Rythme par défaut des sources distantes, en minutes (0 = automatique,
    /// d'après le rythme de publication observé).
    pub remote_refresh_min: u32,
    /// Recherche en ligne : jours de conservation des fichiers téléchargés.
    pub online_keep_days: u32,
    pub alerts: Alerts,
    pub time_announce: TimeAnnounce,
    pub mic: MicSettings,
    pub server: ServerSettings,
    pub updates: UpdateSettings,
    /// Fonctions optionnelles : toutes désactivées tant qu'on ne les active pas.
    pub features: Features,
    /// Apparence : stockée ici pour suivre l'utilisateur sur tous ses appareils.
    pub appearance: serde_json::Value,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            station_name: "Ma Radio".into(),
            station_slogan: String::new(),
            station_url: String::new(),
            station_genre: "Variété".into(),
            sample_rate: 44100,
            crossfade: 4.0,
            silence_threshold_db: -45.0,
            loudness_target: Some(-16.0),
            master_gain_db: 0.0,
            max_gain_db: 9.0,
            artist_separation_min: 45,
            title_separation_min: 180,
            dead_air_seconds: 8,
            fallback_category: String::new(),
            default_clock: None,
            on_air: true,
            automation: true,
            local_output: true,
            output_device: None,
            cue_device: None,
            scan_interval_min: 10,
            backup_keep_days: 14,
            remote_refresh_min: 0,
            online_keep_days: 7,
            alerts: Alerts::default(),
            time_announce: TimeAnnounce::default(),
            mic: MicSettings::default(),
            server: ServerSettings::default(),
            updates: UpdateSettings::default(),
            features: Features::default(),
            appearance: serde_json::json!({}),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Alerts {
    pub telegram_bot_token: String,
    pub telegram_chat_id: String,
    pub webhook_url: String,
    pub on_stream_down: bool,
    pub on_dead_air: bool,
    pub on_missing_show: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnnounceMode {
    /// Entre deux titres si une fin de titre tombe près de l'heure, sinon sur la musique.
    #[default]
    Between,
    /// Pile à l'heure, par-dessus la musique (qui baisse).
    Overlay,
}

/// Annonce de l'heure (« Ma Radio, il est 14 heures »).
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct TimeAnnounce {
    pub enabled: bool,
    /// Minutes d'annonce : [0] = heure pile, [0, 30] = toutes les demi-heures…
    pub minutes: Vec<u8>,
    /// Heures concernées (vide = toutes).
    pub hours: Vec<u8>,
    /// Jours concernés, 0 = lundi (vide = tous).
    pub days: Vec<u8>,
    pub mode: AnnounceMode,
    /// Écart toléré (s) pour placer l'annonce entre deux titres.
    pub window_s: u32,
    /// Baisse de la musique pendant une annonce par-dessus (dB).
    pub duck_db: f32,
    /// Jingle joué juste avant (mode « entre deux titres »).
    pub jingle_before: String,
    /// Texte dit par la voix de synthèse.
    pub voice_text: String,
    /// Utiliser la voix de synthèse quand aucun fichier personnel n'existe.
    pub use_voice: bool,
    /// Dossier de fichiers personnels (14h.mp3, 14h30.mp3, 1430.mp3…).
    pub folder: String,
    /// Fichier précis par horaire « HH:MM ».
    pub custom: std::collections::BTreeMap<String, String>,
    /// Voix de synthèse (vide = voix française par défaut), locuteur, vitesse.
    pub voice: String,
    pub speaker: Option<u32>,
    pub speed: f32,
    /// Effet joué juste avant la voix (« bip », « carillon »… vide = aucun).
    pub chime: String,
    /// Fond musical généré sous la voix (« synth:douce »… vide = aucun).
    pub bed: String,
    pub bed_variation: u32,
    /// Catégorie des annonces dans la bibliothèque (vide = « voix »).
    pub category: String,
}

impl Default for TimeAnnounce {
    fn default() -> Self {
        Self {
            enabled: false,
            minutes: vec![0],
            hours: vec![],
            days: vec![],
            mode: AnnounceMode::Between,
            window_s: 30,
            duck_db: -12.0,
            jingle_before: String::new(),
            voice_text: "{station}, il est {heure}.".into(),
            use_voice: true,
            folder: String::new(),
            custom: Default::default(),
            voice: String::new(),
            speaker: None,
            speed: 1.0,
            chime: String::new(),
            bed: String::new(),
            bed_variation: 0,
            category: String::new(),
        }
    }
}

/// Micro de l'animateur.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct MicSettings {
    pub device: Option<String>,
    /// Gain du micro (dB).
    pub gain_db: f32,
    /// Baisse de la musique micro ouvert (dB).
    pub duck_db: f32,
    /// Durée du fondu d'ouverture/fermeture (s).
    pub fade_s: f32,
}

impl Default for MicSettings {
    fn default() -> Self {
        Self { device: None, gain_db: 0.0, duck_db: -15.0, fade_s: 0.4 }
    }
}

/// Conducteur d'émission : le déroulé préparé, suivi pendant le direct.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Rundown {
    pub id: String,
    pub name: String,
    pub color: String,
    /// Heure de début prévue « HH:MM » (pour calculer avance / retard)
    pub start: String,
    pub items: Vec<RundownItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct RundownItem {
    /// « rubrique », « titre », « jingle », « pub », « intervention », « invite », « note »
    pub kind: String,
    pub label: String,
    /// Durée prévue (s)
    pub seconds: u32,
    /// Fichier à lancer (facultatif)
    pub path: String,
    /// Notes pour l'animateur
    pub notes: String,
}

/// Fonctions optionnelles. Rien n'est actif par défaut : chacun choisit
/// ce qu'il veut dans Réglages → Fonctions.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Features {
    pub logger: LoggerFeature,
    /// Action d'automatisation « Enregistrer l'antenne » (pour rediffuser).
    pub replay: bool,
    pub telegram: TelegramFeature,
    pub weather: crate::weather::WeatherFeature,
    /// Journal parlé : heure, météo et messages lus à heures fixes.
    pub bulletin: crate::bulletin::BulletinFeature,
    pub messages: crate::messages::MessagesFeature,
    /// Action d'automatisation « Relayer un direct extérieur ».
    pub relay: bool,
    pub battery: crate::safety::BatteryFeature,
    pub backup: crate::safety::BackupFeature,
    /// Tableau de bord (statistiques d'écoute et de diffusion).
    pub dashboard: bool,
    pub invoicing: crate::dashboard::InvoicingFeature,
    /// Rapports PDF des annonceurs, chaque début de mois.
    pub reports: crate::reports::ReportsFeature,
    /// Interventions préparées à l'avance (voice tracking).
    pub voice_tracking: bool,
    /// Conducteur d'émission (déroulé guidé pendant le direct).
    pub rundown: bool,
    pub podcast: crate::podcast::PodcastFeature,
    pub rds: crate::rds::RdsFeature,
    pub transcription: crate::transcribe::TranscriptionFeature,
    /// Horloge de studio plein écran (second écran, tablette).
    pub studio_clock: bool,
}

/// Pilotage par Telegram (le bot des alertes devient une télécommande).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct TelegramFeature {
    pub enabled: bool,
    /// Conversations autorisées (en plus de celle des alertes)
    pub chats: Vec<String>,
    /// Autoriser les commandes qui agissent sur l'antenne (sinon : consultation seulement)
    pub actions: bool,
}

/// Enregistreur d'antenne : un fichier MP3 par heure, gardé N jours.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct LoggerFeature {
    pub enabled: bool,
    pub keep_days: u32,
    /// kb/s (64 = environ 28 Mo par heure)
    pub bitrate: u32,
    /// Dossier (vide = dans les données d'Ondaria)
    pub folder: String,
}

impl Default for LoggerFeature {
    fn default() -> Self {
        Self { enabled: false, keep_days: 31, bitrate: 64, folder: String::new() }
    }
}

/// Mises à jour d'Ondaria.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct UpdateSettings {
    /// Regarder s'il existe une nouvelle version (toutes les 6 heures).
    pub auto_check: bool,
    /// L'installer toute seule, à l'heure creuse choisie.
    pub auto_install: bool,
    /// « HH:MM » : début de la plage d'installation (30 minutes).
    pub install_at: String,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { auto_check: true, auto_install: false, install_at: "04:00".into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct ServerSettings {
    pub port: u16,
    /// Écoute sur toutes les interfaces (accès depuis le réseau / Internet).
    pub listen_all: bool,
    /// Adresse publique (tunnel, nom de domaine…) utilisée dans les liens partagés.
    pub public_url: String,
    /// Sur l'ordinateur de la radio lui-même, l'interface s'ouvre sans jeton.
    pub trust_local: bool,
    /// Écoute intégrée (/ecoute.mp3) ouverte à tous, sans jeton.
    pub public_listen: bool,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self { port: 7380, listen_all: true, public_url: String::new(), trust_local: true, public_listen: true }
    }
}

// ------------------------------------------------------------------ Bibliothèque

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Folder {
    pub id: String,
    pub path: String,
    pub category: String,
    pub recursive: bool,
    pub enabled: bool,
}

impl Default for Folder {
    fn default() -> Self {
        Self { id: String::new(), path: String::new(), category: "Musique".into(), recursive: true, enabled: true }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    #[default]
    Music,
    Jingle,
    Spot,
    Show,
    Voice,
    Other,
}

impl ItemKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ItemKind::Music => "music",
            ItemKind::Jingle => "jingle",
            ItemKind::Spot => "spot",
            ItemKind::Show => "show",
            ItemKind::Voice => "voice",
            ItemKind::Other => "other",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub color: String,
    pub kind: ItemKind,
}

// ------------------------------------------------------------------ Sources (dossiers à règles)

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum PickMode {
    /// La date de diffusion est dans le nom du fichier.
    #[default]
    Date,
    /// Numéro d'épisode : 1, 2, 3… (position mémorisée).
    Sequence,
    /// Aléatoire sans répétition jusqu'à épuisement du dossier.
    Random,
    /// Tous les fichiers du dossier, dans l'ordre, à chaque déclenchement.
    All,
    Newest,
    Oldest,
    Alphabetical,
    /// Toujours le même fichier (choisi, ou le premier du dossier).
    Fixed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Advance {
    /// Un nouveau fichier à chaque diffusion.
    #[default]
    EachPlay,
    /// Le même fichier toute la journée, le suivant le lendemain.
    Daily,
    /// Le même fichier pendant N diffusions, puis le suivant.
    EveryN,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MissingPolicy {
    /// Ne rien diffuser : la grille continue normalement.
    #[default]
    Skip,
    /// Diffuser le fichier le plus récent du dossier.
    Newest,
    /// Un fichier au hasard du dossier.
    Random,
    /// Un fichier de remplacement précis.
    Fallback,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SourceOrigin {
    #[default]
    Folder,
    /// Fichier(s) distant(s) : téléchargés à l'avance, diffusés depuis le disque.
    Urls,
    /// Flux RSS de podcast : les épisodes sont téléchargés automatiquement.
    Rss,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub color: String,
    pub origin: SourceOrigin,
    pub folder: String,
    pub urls: Vec<String>,
    pub rss_url: String,
    pub rss_keep: u32,
    pub recursive: bool,
    pub mode: PickMode,
    /// Formats de date (ex. « AAAA-MM-JJ »). Vide = détection automatique.
    pub date_patterns: Vec<String>,
    /// Décalage en jours (ex. -1 : rediffusion de la veille).
    pub date_offset: i32,
    pub missing: MissingPolicy,
    pub fallback_path: String,
    pub sequence_loop: bool,
    pub kind: ItemKind,
    /// Nombre de fichiers différents à enchaîner à chaque déclenchement.
    pub count: u32,
    /// Quand passer au fichier suivant (numéro, hasard, récent…).
    pub advance: Advance,
    pub advance_every: u32,
    /// Jouer chaque fichier N fois d'affilée.
    pub repeat_each: u32,
    /// Hasard : ne rien répéter avant d'avoir tout diffusé.
    pub random_no_repeat: bool,
    /// Mode « Toujours le même » : le fichier choisi (vide = premier du dossier).
    pub fixed_file: String,
    /// Liens surveillés : mots-clés à trouver / à exclure (séparés par des virgules).
    pub link_include: String,
    pub link_exclude: String,
    /// Où chercher : « title », « title_desc », « all » (titre, description, tags).
    pub link_search_in: String,
    /// Âge maximum des vidéos en jours (0 = pas de limite, 1 = aujourd'hui seulement).
    pub link_max_age_days: u32,
    /// Nombre de vidéos récentes examinées à chaque vérification.
    pub link_scan: u32,
    /// Vérifier toutes les N minutes (0 = réglage général). Peut valoir
    /// plusieurs jours ou semaines (ex. 10080 = une fois par semaine).
    pub check_every_min: u32,
    /// Jours de vérification, 1 = lundi … 7 = dimanche (vide = tous les jours).
    pub check_days: Vec<u8>,
    /// Dossier où garder une copie de chaque fichier téléchargé : le cache est
    /// nettoyé automatiquement, cette copie jamais (vide = pas de copie).
    pub archive_dir: String,
    /// Plage horaire des vérifications « HH:MM » (vide = toute la journée).
    pub check_from: String,
    pub check_until: String,
    /// Une seule publication par jour : dès qu'elle est là, plus de vérification avant demain.
    pub one_per_day: bool,
    /// Où chercher dans la liste d'un lien : « recent » (les premières de la
    /// page), « walk » (toute la liste, les suivantes pas encore prises),
    /// « random » (n'importe où), « oldest » (depuis la fin). Vide = automatique :
    /// « walk » pour une playlist, « recent » sinon.
    pub link_order: String,
    /// Toute la liste a été prise : on recommence (sinon, plus rien de neuf).
    pub link_loop: bool,
    /// Plusieurs liens : dans l'ordre (le deuxième seulement si le premier n'a
    /// rien) au lieu de prendre dans tous.
    pub link_first: bool,
    /// Dossier local : s'il n'a rien à diffuser, chercher dans les liens.
    pub folder_links: bool,
    /// Catégorie des fichiers de la source dans la bibliothèque (vide = selon le type).
    pub category: String,
}

impl Source {
    fn has_urls(&self) -> bool {
        self.urls.iter().any(|u| !u.trim().is_empty())
    }
    /// Dossier local avec des liens de secours.
    pub fn folder_backup(&self) -> bool {
        self.origin == SourceOrigin::Folder && self.folder_links && self.has_urls()
    }
    /// Cette source télécharge-t-elle quelque chose ?
    pub fn is_remote(&self) -> bool {
        self.origin != SourceOrigin::Folder || self.folder_backup()
    }
    /// Liens essayés dans l'ordre ?
    pub fn ordered_links(&self) -> bool {
        self.link_first && self.origin != SourceOrigin::Rss
    }
}

impl Default for Source {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Nouvelle source".into(),
            color: "#e8a33d".into(),
            origin: SourceOrigin::Folder,
            folder: String::new(),
            urls: vec![],
            rss_url: String::new(),
            rss_keep: 5,
            recursive: false,
            mode: PickMode::Date,
            date_patterns: vec![],
            date_offset: 0,
            missing: MissingPolicy::Skip,
            fallback_path: String::new(),
            sequence_loop: true,
            kind: ItemKind::Show,
            count: 1,
            advance: Advance::EachPlay,
            advance_every: 3,
            repeat_each: 1,
            random_no_repeat: true,
            fixed_file: String::new(),
            link_include: String::new(),
            link_exclude: String::new(),
            link_search_in: "title".into(),
            link_max_age_days: 0,
            link_scan: 15,
            check_every_min: 0,
            check_days: vec![],
            archive_dir: String::new(),
            check_from: String::new(),
            check_until: String::new(),
            one_per_day: false,
            link_order: String::new(),
            link_loop: true,
            link_first: false,
            folder_links: false,
            category: String::new(),
        }
    }
}

// ------------------------------------------------------------------ Horloges & grille

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClockItem {
    /// Un titre pris dans une catégorie, selon les règles de rotation.
    Category { category: String, #[serde(default = "one")] count: u32 },
    /// Le résultat d'une source à règles (émission, chronique…).
    Source { source: String },
    /// Un fichier précis.
    File { path: String },
    /// Un écran publicitaire : spots des campagnes actives.
    SpotBreak {
        #[serde(default)]
        intro: String,
        #[serde(default)]
        outro: String,
        #[serde(default = "three")]
        max_spots: u32,
    },
}

fn one() -> u32 {
    1
}
fn three() -> u32 {
    3
}

/// Quand un élément d'horloge a le droit de passer (tout vide = toujours).
/// Ex. le jingle « Bonne journée » : seulement de 6:00 à 12:00.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ItemWhen {
    /// Jours autorisés, 0 = lundi … 6 = dimanche (vide = tous)
    pub days: Vec<u8>,
    /// Plage horaire « HH:MM » (peut passer minuit : 22:00 → 02:00)
    pub from: String,
    pub until: String,
    /// Période « AAAA-MM-JJ » (incluse)
    pub date_from: String,
    pub date_until: String,
}

impl ItemWhen {
    pub fn allows(&self, at: chrono::NaiveDateTime) -> bool {
        use chrono::{Datelike, NaiveDate, NaiveTime};
        if !self.days.is_empty() && !self.days.contains(&(at.date().weekday().num_days_from_monday() as u8)) {
            return false;
        }
        let d = |s: &str| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok();
        if d(&self.date_from).is_some_and(|f| at.date() < f) || d(&self.date_until).is_some_and(|u| at.date() > u) {
            return false;
        }
        let t = |s: &str| NaiveTime::parse_from_str(s.trim(), "%H:%M").ok();
        let now = at.time();
        match (t(&self.from), t(&self.until)) {
            (Some(f), Some(u)) if f <= u => f <= now && now < u,
            (Some(f), Some(u)) => now >= f || now < u, // passe minuit
            (Some(f), None) => now >= f,
            (None, Some(u)) => now < u,
            (None, None) => true,
        }
    }
}

/// Un élément d'horloge et ses conditions de passage.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ClockEntry {
    #[serde(flatten)]
    pub item: ClockItem,
    #[serde(default, skip_serializing_if = "is_default_when")]
    pub when: ItemWhen,
}

fn is_default_when(w: &ItemWhen) -> bool {
    *w == ItemWhen::default()
}

impl From<ClockItem> for ClockEntry {
    fn from(item: ClockItem) -> Self {
        Self { item, when: ItemWhen::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Clock {
    pub id: String,
    pub name: String,
    pub color: String,
    pub items: Vec<ClockEntry>,
}

/// Une plage de la grille hebdomadaire : de `start` à `end` (minutes), tel jour → telle horloge.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct GridBlock {
    pub id: String,
    /// 0 = lundi … 6 = dimanche
    pub day: u8,
    pub start: u32,
    pub end: u32,
    pub clock: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum StartMode {
    /// À l'heure pile : fondu sur ce qui joue.
    #[default]
    Hard,
    /// Dès la fin du titre en cours.
    Soft,
    /// Ajouté à la file d'attente.
    Queue,
}

/// Une émission/événement programmé(e) à heure fixe.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Event {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub color: String,
    /// Jours de la semaine (0 = lundi). Vide = tous les jours.
    pub days: Vec<u8>,
    /// Dates précises (AAAA-MM-JJ), en plus des jours.
    pub dates: Vec<String>,
    /// Période de validité.
    pub from: Option<String>,
    pub until: Option<String>,
    /// Heures de déclenchement « HH:MM ».
    pub times: Vec<String>,
    /// Heures différentes selon le jour (0 = lundi) : si rempli, remplace `times`.
    /// Un jour absent (ou sans heure) : pas de diffusion ce jour-là.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub day_times: std::collections::BTreeMap<u8, Vec<String>>,
    pub start: StartMode,
    pub action: EventAction,
    /// Jingle d'habillage avant/après.
    pub intro: String,
    pub outro: String,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Nouvelle émission".into(),
            enabled: true,
            color: "#e8a33d".into(),
            days: vec![],
            dates: vec![],
            from: None,
            until: None,
            times: vec!["18:00".into()],
            day_times: Default::default(),
            start: StartMode::Hard,
            action: EventAction::Source { source: String::new(), rerun_days: 0 },
            intro: String::new(),
            outro: String::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventAction {
    Source {
        source: String,
        /// Rediffusion : rejoue le dernier épisode (fichier daté des N derniers
        /// jours, ou dernier fichier diffusé) sans avancer. 0 = première diffusion.
        #[serde(default, skip_serializing_if = "is_zero")]
        rerun_days: u32,
    },
    File { path: String },
    Category { category: String, #[serde(default = "one")] count: u32 },
    SpotBreak,
    /// Change l'horloge active jusqu'à la prochaine plage.
    Clock { clock: String },
    StopAutomation,
    StartAutomation,
    /// Met l'antenne en marche (ouverture de la station à l'heure dite).
    StationOn,
    /// Coupe l'antenne (fermeture de la station).
    StationOff {
        /// Éteindre l'ordinateur une fois la fermeture terminée.
        #[serde(default)]
        shutdown: bool,
    },
    /// Enregistre l'antenne pendant N minutes (« AAAA-MM-JJ - Nom.mp3 »), pour la rediffuser.
    /// Relaie un direct extérieur (flux Internet) pendant N minutes.
    Relay {
        url: String,
        #[serde(default = "sixty")]
        minutes: u32,
    },
    Record {
        #[serde(default = "sixty")]
        minutes: u32,
        /// Dossier (vide = « rediffusions/Nom » dans les données)
        #[serde(default)]
        folder: String,
    },
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Event {
    /// Heures de diffusion de ce jour-là.
    pub fn times_on(&self, d: chrono::NaiveDate) -> &[String] {
        use chrono::Datelike;
        if self.day_times.is_empty() {
            return &self.times;
        }
        self.day_times.get(&(d.weekday().num_days_from_monday() as u8)).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

fn sixty() -> u32 {
    60
}

// ------------------------------------------------------------------ Publicité

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub advertiser: String,
    pub enabled: bool,
    pub from: String,
    pub until: String,
    /// Fichiers des spots (alternés).
    pub files: Vec<String>,
    pub max_per_day: u32,
    /// Heures autorisées (0-23). Vide = toute la journée.
    pub hours: Vec<u8>,
    pub days: Vec<u8>,
    /// Priorité (plus haut = passe en premier dans l'écran).
    pub priority: i32,
    /// Facturation : prix par passage, ou forfait pour la campagne (0 = non renseigné).
    pub unit_price: u32,
    pub flat_price: u32,
}

impl Default for Campaign {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Nouvelle campagne".into(),
            advertiser: String::new(),
            enabled: true,
            from: String::new(),
            until: String::new(),
            files: vec![],
            max_per_day: 6,
            hours: vec![],
            days: vec![],
            priority: 0,
            unit_price: 0,
            flat_price: 0,
        }
    }
}

// ------------------------------------------------------------------ Diffusion

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    /// Icecast 2.4+ (HTTP PUT)
    #[default]
    Icecast2,
    /// Icecast 2.0–2.3 (méthode SOURCE)
    IcecastLegacy,
    /// Icecast 1.x / x-audiocast
    Icecast1,
    /// Shoutcast v1 (mot de passe seul)
    Shoutcast1,
    /// Shoutcast v2 / DNAS 2 (mot de passe + identifiant de flux)
    Shoutcast2,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    #[default]
    Mp3,
    Vorbis,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct StreamOutput {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub mount: String,
    pub user: String,
    pub password: String,
    pub stream_id: u32,
    pub codec: Codec,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub channels: u8,
    /// Qualité de l'encodeur MP3 (0 = meilleur, 9 = plus rapide).
    pub quality: u8,
    pub public: bool,
    pub name_override: String,
    pub description: String,
    pub genre: String,
    pub url: String,
    pub send_metadata: bool,
    /// Modèle du titre envoyé aux auditeurs.
    pub metadata_template: String,
    pub reconnect_delay: u32,
}

impl Default for StreamOutput {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Serveur principal".into(),
            enabled: true,
            protocol: Protocol::Icecast2,
            host: String::new(),
            port: 8000,
            mount: "/live".into(),
            user: "source".into(),
            password: String::new(),
            stream_id: 1,
            codec: Codec::Mp3,
            bitrate: 128,
            sample_rate: 44100,
            channels: 2,
            quality: 2,
            public: false,
            name_override: String::new(),
            description: String::new(),
            genre: String::new(),
            url: String::new(),
            send_metadata: true,
            metadata_template: "{artist} - {title}".into(),
            reconnect_delay: 3,
        }
    }
}

// ------------------------------------------------------------------ Cartwall

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct CartPage {
    pub id: String,
    pub name: String,
    pub carts: Vec<Cart>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Cart {
    pub label: String,
    pub path: String,
    pub color: String,
    pub key: String,
    /// Baisse la musique pendant la lecture (dB, 0 = non).
    pub duck_db: f32,
    /// « jingle » (par-dessus), « fond » (en boucle pendant qu'on parle),
    /// « maintenant » (coupe le programme), « suivant » (après le titre en cours).
    pub mode: String,
    /// Fond : mettre le programme en pause (sinon il continue, baissé).
    pub pause_program: bool,
    /// Fond : ouvrir le micro automatiquement.
    pub mic: bool,
    /// Fondus d'entrée / de sortie (s).
    pub fade_in: f32,
    pub fade_out: f32,
    /// Jingle : rejouer en boucle jusqu'au prochain appui.
    pub looping: bool,
}

#[cfg(test)]
mod tests_clock {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn conditions_des_elements_d_horloge() {
        // les horloges déjà enregistrées (sans conditions) se lisent toujours
        let c: Clock = serde_json::from_str(r#"{"id":"a","items":[{"type":"category","category":"Jingles","count":1},{"type":"spot_break"}]}"#).unwrap();
        assert_eq!(c.items.len(), 2);
        assert!(matches!(c.items[0].item, ClockItem::Category { .. }));
        assert_eq!(c.items[0].when, ItemWhen::default());
        // et sont réécrites à l'identique
        assert!(!serde_json::to_string(&c).unwrap().contains("when"));

        let at = |d: u32, h: u32| NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, 0, 0).unwrap(); // 1er déc. 2026 = mardi
        let matin = ItemWhen { from: "06:00".into(), until: "12:00".into(), ..Default::default() };
        assert!(matin.allows(at(1, 8)));
        assert!(!matin.allows(at(1, 20)));
        let nuit = ItemWhen { from: "22:00".into(), until: "02:00".into(), ..Default::default() };
        assert!(nuit.allows(at(1, 23)) && nuit.allows(at(1, 1)) && !nuit.allows(at(1, 12)));
        let weekend = ItemWhen { days: vec![5, 6], ..Default::default() };
        assert!(!weekend.allows(at(1, 9)) && weekend.allows(at(5, 9)));
        let noel = ItemWhen { date_from: "2026-12-20".into(), date_until: "2026-12-26".into(), ..Default::default() };
        assert!(!noel.allows(at(1, 9)) && noel.allows(at(24, 9)) && noel.allows(at(26, 23)));
    }

    #[test]
    fn heures_selon_le_jour() {
        // ancienne automatisation : mêmes heures tous les jours, relue et réécrite à l'identique
        let e: Event = serde_json::from_str(r#"{"id":"e","times":["07:00"],"action":{"type":"source","source":"s"}}"#).unwrap();
        let mardi = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(e.times_on(mardi), ["07:00"]);
        let js = serde_json::to_string(&e).unwrap();
        assert!(!js.contains("day_times") && !js.contains("rerun_days"));
        // lundi 18:00, jeudi 10:00 et 20:00
        let e: Event = serde_json::from_str(r#"{"id":"e","times":[],"day_times":{"0":["18:00"],"3":["10:00","20:00"]}}"#).unwrap();
        let lundi = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        let jeudi = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        assert_eq!(e.times_on(lundi), ["18:00"]);
        assert_eq!(e.times_on(jeudi), ["10:00", "20:00"]);
        assert!(e.times_on(mardi).is_empty());
    }
}
