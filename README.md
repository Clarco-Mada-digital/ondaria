# Ondaria

**Automate de diffusion radio, léger, fiable et pilotable à distance.**

Ondaria fait tourner votre radio toute seule, jour et nuit : grille hebdomadaire, émissions à heure fixe, jingles, pubs et diffusion Internet. Il a été conçu autour d'une règle simple : **rien ne se perd, jamais**.

## Pourquoi Ondaria

| Problème courant | Ce que fait Ondaria |
|---|---|
| La programmation disparaît | Tout est enregistré immédiatement dans une base SQLite résistante aux coupures, et **chaque modification est archivée** : vous pouvez revenir à n'importe quelle version. |
| Les paramètres du stream s'effacent | Les serveurs de diffusion sont des réglages versionnés, jamais réécrits par un plantage. |
| La connexion coupe | Reconnexion automatique illimitée. L'antenne locale ne s'arrête jamais. |
| L'appli plante | Le moteur est séparé de l'interface : fermer le navigateur ne coupe rien. Après un redémarrage, la lecture reprend au titre et à la seconde où elle s'était arrêtée. |
| Internet capricieux | **Hors ligne d'abord** : les fichiers par lien et les podcasts sont téléchargés à l'avance et diffusés depuis le disque. |

## Fonctionnalités

- **La bande magnétique** : l'antenne défile devant une tête de lecture, avec le passé à gauche, l'avenir à droite et les vraies formes d'onde. Molette pour zoomer, glisser pour regarder plus loin.
- **Sources intelligentes** : le fichier à diffuser est choisi dans un dossier
  - **par date dans le nom** (`journal_2026-12-01.mp3`, `01122026.mp3`… formats détectés automatiquement, avec décalage possible pour les rediffusions) ;
  - **par numéro d'épisode** (la position est mémorisée) ;
  - **au hasard sans répétition** ;
  - le plus récent, le plus ancien, ou par ordre alphabétique ;
  - toujours le même fichier ;
  - **depuis des liens** : fichiers directs, mais aussi **YouTube** (vidéos et playlists), **Facebook**, SoundCloud, Vimeo, Mixcloud, TikTok… Plus de 1000 sites sont gérés grâce à yt-dlp (et Deno pour YouTube), embarqués et mis à jour automatiquement ;
  - **depuis un podcast RSS**, dont les épisodes sont téléchargés et renommés avec leur date.
  - **Répétitions** : un nouveau fichier à chaque passage, le même toute la journée, ou le même N fois. Chaque fichier peut aussi passer plusieurs fois d'affilée. Le hasard peut être avec ou sans répétition.
  - Si le fichier manque : rien diffuser, prendre le plus récent, en prendre un au hasard, ou passer un fichier de secours.
- **Grille hebdomadaire** et **horloges** (le déroulé type d'une heure : jingle, 3 titres, écran pub…).
- **Émissions à heure fixe** : démarrage à l'heure pile (avec fondu), après le titre en cours, ou dans la file. Jingles d'ouverture et de fermeture, dates précises, période de validité.
- **Vérification des 7 prochains jours** : ce qui va passer, et ce qui manque. Une alerte est envoyée chaque soir pour le lendemain.
- **Pub** : campagnes avec période, quota par jour, heures et jours autorisés, priorité et rotation des spots. **Rapport de diffusion** en CSV pour l'annonceur.
- **Cartwall** : jingles instantanés au clic ou au clavier (F1–F12 ou n'importe quelle touche), avec baisse automatique de la musique. Mode **fond d'antenne** : le programme se met en pause en fondu, un son tourne en boucle pendant que l'animateur parle, et le programme reprend là où il était (réappui ou Échap). Aussi « lancer maintenant » et « juste après ».
- **Studio voix** : jingles, promos, messages, dédicaces fabriqués à partir d'un texte. Voix de synthèse hors ligne (Piper, voix **malgache** homme et femme, Kokoro, Supertonic, et MMS pour plus de 1000 langues ; les listes sont relues chaque jour), fond musical **composé par Ondaria** (8 styles, variantes infinies, libre de droits), effets (whoosh, carillon, signature…), musique qui baisse sous la voix. Textes avec la date refaits chaque jour. **Annonce express** : on tape, la voix le dit à l'antenne.
- **Crédits des voix** : voix malgache [mg-voca](https://huggingface.co/darioooooo0o/malagasy-tts-mgvoca) (Apache 2.0), apprise sur Afrivoice Malagasy de Digital Umuganda (CC BY 4.0). Les voix MMS de Meta sont en CC BY-NC 4.0 : **pas d'usage commercial**.
- **Outils embarqués** : yt-dlp, Deno et Piper sont des copies portables rangées dans le dossier des données (« outils »), tenues à jour. Rien à installer dans le système, ni Python ni pip.
- **Micro de l'animateur** : bouton Micro, ou touche M maintenue comme un talkie-walkie. La musique baisse toute seule pendant qu'il parle (dosage réglable), et le micro s'ouvre et se ferme en fondu. Il n'est **jamais** ouvert sans action de l'animateur.
- **Annonce de l'heure** : par défaut, une voix de synthèse française, libre et hors ligne, dit « Ma Radio, il est 14 heures » à l'heure pile, aux demies ou aux quarts, selon les heures et les jours choisis. L'annonce se glisse entre deux titres ou passe par-dessus la musique, avec un jingle avant si on le souhaite. On peut aussi utiliser **ses propres enregistrements** : un dossier (14h.mp3, 14h30.mp3…) ou un fichier par horaire.
- **Arrêt de l'antenne** sans fermer l'application, avec un vrai mode pause (la bande se fige).
- **Raccourcis clavier** personnalisables : N = suivant, P = pause, M = micro, H = l'heure, ? = aide…
- **Guide de prise en main** au premier lancement, toujours accessible depuis le menu.
- **Son** : fondus enchaînés, volume homogène entre les titres (normalisation EBU R128), détection automatique des silences de début et de fin, limiteur, vumètres, et playlist de secours en cas de blanc.
- **Diffusion** : Icecast 2 (PUT et SOURCE), Icecast 1, Shoutcast v1 et v2. MP3 ou Ogg Vorbis, de 32 à 320 kb/s, en mono ou en stéréo, plusieurs serveurs en parallèle, titre en cours envoyé aux auditeurs.
- **Écoute intégrée** : Ondaria diffuse lui-même l'antenne en MP3 sur `/ecoute.mp3`, sans serveur Icecast. Le bouton 🎧 permet d'écouter depuis le PC ou le téléphone, et un lien avec QR code se partage avec quelques auditeurs, ce qui dépanne si le serveur principal tombe.
- **Pilotage à distance** : un lien et un QR code par personne, avec quatre rôles (lecture, animateur, programmateur, admin), révocables à tout moment. Vous pouvez déposer l'émission de demain depuis votre téléphone.
- **Alertes** Telegram ou webhook : flux coupé, blanc d'antenne, émission manquante.
- **Huit thèmes** et une apparence entièrement réglable : accent, police, taille, densité, arrondis, grain analogique.
- **Palette de commandes** `Ctrl+K`, raccourcis `Alt+1…8`.
- **Widget « titre en cours »** pour votre site : `/public/nowplaying.json`.
- **Sauvegarde quotidienne automatique** et export complet en un fichier.

## Fonctions optionnelles

Rien de ce qui suit n'est actif d'office : chaque fonction s'active et se règle dans **Réglages → Fonctions**.

- **Enregistreur d'antenne** : un MP3 par heure, gardé N jours, réécoute et téléchargement dans le Journal.
- **Rediffusion des directs** : action « Enregistrer l'antenne », puis source « Par date » créée en un clic.
- **Relais d'un direct extérieur** : journal national, messe, match… depuis un flux radio, une chaîne YouTube ou une page Facebook, à heure fixe (automatisation) ou tout de suite (Antenne → En ligne, coller le lien). La programmation continue en attendant le direct et reprend s'il tombe.
- **Messages des auditeurs** : formulaire public (lien + QR code) pour communiqués, annonces, dédicaces, avis de décès ; validation, lecture par l'animateur ou voix de synthèse programmée ; tarif par passage.
- **Bulletin météo automatique** : prévisions Open-Meteo lues par la voix de synthèse chaque matin.
- **Journal parlé automatique** : à heures fixes, l'heure, la météo et les messages acceptés des auditeurs, lus en malgache ou en français.
- **Pilotage par Telegram** : /etat, /verifier, /suivant, /pause, /annonce…
- **Interventions préparées (voice tracking)** et **conducteur d'émission** guidé pendant le direct.
- **Horloge de studio** plein écran avec voyant « À L'ANTENNE ».
- **Tableau de bord** (écoute, titres, pubs, recettes, incidents) et **facturation** des annonceurs avec attestation de diffusion, **rapport mensuel PDF** par annonceur, auditeurs par émission et par heure.
- **Surveillance de la batterie** (coupure de courant) et **sauvegarde** vers une clé USB ou un dossier synchronisé.
- **Podcasts automatiques** (flux RSS) et **page publique** de la radio.
- **RDS** : titre en cours sur les autoradios (TCP, UDP, HTTP ou fichier).
- **Retranscription** des émissions (Whisper, hors ligne) et recherche par mot-clé.

## Comment ça marche

Ondaria est **une application de bureau** : on la lance, une fenêtre s'ouvre. Elle est faite de deux parties :

```
┌──────────────────────────── Ondaria ─────────────────────────────┐
│  LE MOTEUR (Rust)                     L'INTERFACE (la fenêtre)  │
│  lit les fichiers, mixe, encode,  ◄──►  affiche et commande le    │
│  diffuse, suit la grille, enregistre    moteur. Elle ne fait      │
│  tout. Ne s'arrête jamais.              aucun calcul audio.       │
└──────────────────────────────────▲───────────────────────────────┘
                                   │ la même interface, à distance
                          téléphone · tablette · autre PC
                          (avec un lien d'accès personnel)
```

- **Le son ne passe jamais par l'interface.** Fermer ou recharger la fenêtre ne coupe pas la radio.
- **La fenêtre utilise le moteur web du système** (WebView2 sous Windows, WebKit sous Linux et macOS). Elle ne lance pas un navigateur entier comme le ferait Electron : elle ajoute environ 60 à 100 Mo de mémoire, et zéro quand elle est fermée.
- **En fermant la fenêtre**, Ondaria demande s'il faut laisser la radio tourner en arrière-plan ou l'arrêter. Pour retrouver la fenêtre, il suffit de relancer Ondaria.
- **Sur l'ordinateur de la radio, aucun jeton n'est demandé.** Les jetons servent uniquement aux autres appareils (*Accès distant*).

```sh
ondaria                # fenêtre d'application (normal)
ondaria --navigateur   # interface dans le navigateur
ondaria --serveur      # sans écran (serveur, service système) ; le pilotage se fait à distance
ondaria --token        # affiche aussi le lien d'accès administrateur
ondaria --data <dir>   # dossier de données personnalisé
ondaria --port 7380
```

Le journal technique est écrit dans `ondaria.log`, dans le dossier des données.

**Mode portable** : placez un fichier vide `ondaria.portable` à côté du programme. Toutes les données iront alors dans `ondaria-data/`, à côté de l'exécutable (pratique sur une clé USB).

**Démarrage automatique (Linux)** : `systemctl --user enable --now ondaria` (le service est fourni avec les paquets `.deb` et `.rpm`).

## Accès depuis Internet

Le plus simple, sans ouvrir de port sur votre box :

- **Tailscale** sur l'ordinateur de la radio et sur votre téléphone ;
- ou **Cloudflare Tunnel** : `cloudflared tunnel --url http://localhost:7380`.

Indiquez ensuite l'adresse publique dans *Accès distant* : elle sera utilisée dans les liens et les QR codes.

## Tester en développement

Tout passe par `./dev.sh` (Linux et macOS ; sous Windows, utilisez Git Bash ou WSL) :

```sh
./dev.sh demo      # 1. crée une radio de démo 100 % libre (voir ci-dessous)
./dev.sh           # 2. compile et lance Ondaria → sa fenêtre s'ouvre
./dev.sh icecast   # 3. (autre terminal) faux serveur Icecast pour tester la diffusion
```

`./dev.sh demo` télécharge **12 vrais morceaux de Kevin MacLeod** (incompetech.com, licence CC BY 4.0). Il fabrique aussi, avec une voix française libre, **4 jingles**, **3 pubs** pour des annonceurs fictifs, **un journal par jour** (nommé avec sa date) et **un feuilleton en 4 épisodes**. Les crédits sont dans `.dev-data/demo/CREDITS.txt`. Pour mettre le nom de votre radio dans les jingles : `./dev.sh demo "Radio Soleil"`. Il faut Python 3, ffmpeg et Internet la première fois.

Ensuite, dans l'interface (le guide s'ouvre tout seul et vous accompagne) :

1. **Bibliothèque › Ajouter** : ajoutez `.dev-data/demo/musique`, `…/jingles` (catégorie Jingles) et `…/pubs` (catégorie Pubs). La musique démarre toute seule.
   Les pubs passent ensuite dans les écrans publicitaires de vos horloges, via une campagne (*Pub & spots*).
2. **Programmation › Sources** : créez une source sur `.dev-data/demo/journal` en mode *Par date*, puis une autre sur `…/feuilleton` en mode *Par numéro*. L'aperçu montre ce qui passera les 7 prochains jours.
3. **Programmation › Émissions** : programmez « Le Journal » dans 2 minutes et regardez-le arriver sur la bande.
4. **Diffusion › Ajouter un serveur** : hôte `127.0.0.1`, port `8000`, montage `/live`, utilisateur `source`, mot de passe `hackme`. Coupez le faux serveur (Ctrl+C) puis relancez-le pour voir la reconnexion automatique.
5. **Accès distant** : créez un accès « Téléphone » et scannez le QR code (le téléphone doit être sur le même Wi-Fi).
6. **Programmation › Heure** : activez l'annonce, cliquez sur « Générer les annonces », puis appuyez sur **H** pour l'entendre.
7. **Micro** : maintenez **M** et parlez. La musique baisse pendant que vous parlez.

Autres commandes :

| Commande | Rôle |
|---|---|
| `./dev.sh ui` | interface avec rechargement à chaud sur http://localhost:5173 (à lancer **en plus** de `./dev.sh`) |
| `./dev.sh test` | tests automatiques |
| `./dev.sh reset` | efface les données de développement (`.dev-data/`) |
| `PORT=8080 ./dev.sh` | changer de port |
| `RUST_LOG=ondaria=debug ./dev.sh` | journal détaillé |

Sur votre ordinateur, aucun jeton n'est demandé. Pour tester l'accès à distance depuis votre téléphone, créez un lien dans *Accès distant* : le téléphone doit être sur le même Wi-Fi. `./dev.sh --navigateur` ouvre l'interface dans le navigateur au lieu de la fenêtre.

## Compiler

```sh
cd ui && npm ci && npm run build && cd ..
cargo build --release
```

**Le son sur chaque système.** Sous Windows (WASAPI) et macOS (CoreAudio), le son passe par le système lui-même : il n'y a rien à installer. Sous Linux, il faut `libasound2-dev` **uniquement pour compiler**. Les utilisateurs n'installent rien : la bibliothèque ALSA est présente sur tous les Linux de bureau, et le paquet `.deb` la déclare automatiquement. Il en va de même pour la fenêtre : WebView2 est intégré à Windows 10 et 11, WebKit à macOS, et `libwebkit2gtk-4.1` est déclarée par le `.deb`.

Sous Linux, pour compiler, il faut `libasound2-dev` (sortie carte son) et `libwebkit2gtk-4.1-dev` (fenêtre). `./dev.sh` détecte ce qui est installé et désactive le reste automatiquement.

## Fabriquer les installateurs

```sh
./dev.sh pack            # tout ce que la machine permet
./dev.sh pack deb tar    # seulement ces formats
```

Les fichiers arrivent dans `target/dist/`. Le script ne fabrique que les formats réalisables sur la machine et indique la commande à installer pour les autres :

| Format | Système | Outil |
|---|---|---|
| `.deb` | Linux | `cargo-deb` (installé automatiquement) |
| `.rpm` | Linux | `cargo-generate-rpm` + `rpmbuild` (`apt install rpm` / `dnf install rpm-build`) |
| `.AppImage` | Linux | `linuxdeploy` + greffon GTK (téléchargés automatiquement) |
| `.flatpak` | Linux | `flatpak-builder` (`apt install flatpak-builder`) |
| `.tar.gz` | Linux, macOS | `tar` |
| `.dmg` | macOS | `hdiutil` (fourni par macOS) |
| `.zip` portable | Windows | `zip` |
| `.msi` | Windows | WiX Toolset 3.x (`choco install wixtoolset`) |

L'AppImage embarque GTK, WebKitGTK et les processus WebKit : elle fonctionne sur une distribution qui n'a rien de tout cela. Le `.flatpak` est autonome de la même façon (environnement GNOME).

En local, on n'obtient donc que les paquets de son propre système. Sur GitHub, le workflow appelle exactement le même script sur Linux, Windows et macOS : la release contient **tous** les formats.

## Publier une version

Un push ne publie **rien** : il lance seulement la vérification (compilation et tests sur les trois systèmes). Pour publier une version, quand vous le décidez :

```sh
./dev.sh release 0.2.0
```

La commande vérifie que tout est commité, montre les changements depuis la dernière version et demande confirmation. Elle met ensuite le numéro de version à jour, puis crée et envoie l'étiquette `v0.2.0`. GitHub Actions compile alors pour **Linux** (x86_64 et ARM64 : `.deb`, `.rpm`, `.tar.gz`, et `.AppImage`/`.flatpak` en x86_64), **Windows** (`.zip` et `.msi`) et **macOS** (Apple Silicon et Intel : `.tar.gz` et `.dmg`), puis publie la release.

## Architecture

```
src/
  audio/      décodage (Symphonia), moteur de mixage, sortie carte son (cpal)
  stream/     encodeurs MP3/Vorbis, protocoles Icecast/Shoutcast, reconnexion
  planner.rs  grille, horloges, émissions, pubs, secours, vérification
  rules.rs    sources intelligentes (date, numéro, hasard…)
  remote.rs   téléchargement anticipé (liens, RSS)
  library.rs  indexation et analyse (EBU R128, silences, forme d'onde)
  db.rs       SQLite, documents versionnés, historique, sauvegardes
  server.rs   API REST + WebSocket, interface embarquée
  auth.rs     jetons d'accès hachés et rôles
ui/           interface Svelte 5, embarquée dans le binaire
```
