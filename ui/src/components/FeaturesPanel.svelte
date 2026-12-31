<script>
  import VoicePicker from './VoicePicker.svelte';
  // Réglages → Fonctions : tout ce qu'Ondaria sait faire en plus, désactivé par
  // défaut. Chacun active ce qui lui sert, et règle chaque fonction ici.
  import { onMount } from 'svelte';
  import { features, loadFeatures, saveFeature } from '../lib/features.svelte.js';
  import { session, get, post, act, toast, getToken } from '../lib/api.svelte.js';
  import { preview } from '../lib/cue.svelte.js';
  import { DAYS } from '../lib/util.js';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';

  const isAdmin = $derived(session.me?.role === 'admin');
  let picking = $state(null);
  let draft = $state({});

  // Chaque fonction : où elle apparaît une fois activée
  const GROUPS = [
    {
      title: 'Antenne et archives',
      items: [
        { key: 'logger', icon: 'mic', title: 'Enregistreur d’antenne', desc: 'Tout ce qui passe à l’antenne est enregistré, un fichier MP3 par heure, gardé le nombre de jours choisi. Preuve de diffusion pour les annonceurs, réécoute, réclamations.', where: 'Journal → Enregistrements' },
        { key: 'relay', icon: 'stream', title: 'Relais d’un direct extérieur', desc: 'Nouvelle action « Relayer un direct » dans les automatisations : un journal national, une messe, un match… depuis un flux radio, une chaîne YouTube ou une page Facebook, pendant la durée choisie. S’il tombe ou commence en retard, la programmation continue et il revient tout seul. Pour un direct ponctuel : Antenne → En ligne.', where: 'Programmation → Automatisations' },
        { key: 'transcription', icon: 'file', title: 'Retranscription des émissions', desc: 'La parole des enregistrements devient du texte, pour retrouver par mot-clé quand on a parlé d’un sujet. Hors ligne (Whisper), en tâche de fond, une émission à la fois. Le malgache est reconnu, mais moins bien que le français.', where: 'Journal → Chercher dans ce qui a été dit' },
        { key: 'replay', icon: 'history', title: 'Rediffusion des directs', desc: 'Nouvelle action « Enregistrer l’antenne » dans les automatisations : le direct est enregistré avec sa date, puis une source « Par date » le rediffuse quand vous voulez.', where: 'Programmation → Automatisations' },
      ],
    },
    {
      title: 'Contenus automatiques',
      items: [
        { key: 'weather', icon: 'sparkle', title: 'Bulletin météo automatique', desc: 'Chaque jour à l’heure choisie : les prévisions de vos villes (service gratuit Open-Meteo), un texte en français (ou en malgache avec une voix malgache) lu par la voix de synthèse sur un fond musical. Toujours le même fichier : programmez-le une fois.', where: 'Studio voix → Créations (« Météo du jour »)' },
        { key: 'bulletin', icon: 'clock', title: 'Journal parlé automatique', desc: 'Aux heures choisies, la voix de synthèse dit l’heure et la date, la météo de vos villes, puis les dédicaces et annonces des auditeurs que vous avez acceptées. En malgache ou en français, selon la voix. Fabriqué 10 minutes avant et diffusé tout seul après le titre en cours.', where: 'Programmation → Automatisations (« Journal parlé »)' },
      ],
    },
    {
      title: 'Auditeurs',
      items: [
        { key: 'podcast', icon: 'stream', title: 'Podcasts et page publique de la radio', desc: 'Vos émissions enregistrées publiées automatiquement en podcast (flux RSS pour toutes les applications de podcasts), et une page web de la station : écoute en direct, titre en cours, émissions à réécouter, lien pour envoyer un message.', where: '/radio et /podcast.xml (adresse publique de la station)' },
        { key: 'messages', icon: 'mail', title: 'Messages des auditeurs', desc: 'Un lien et un QR code pour que les auditeurs envoient communiqués, annonces, dédicaces, avis de décès… depuis leur téléphone. Vous validez, puis le message est lu par l’animateur ou par la voix de synthèse et programmé. Tarif par passage en option.', where: 'menu → Messages' },
      ],
    },
    {
      title: 'Studio',
      items: [
        { key: 'rds', icon: 'stream', title: 'RDS (titre sur les autoradios)', desc: 'Le titre en cours envoyé à l’encodeur RDS de votre émetteur FM : commande réseau (TCP/UDP), adresse web, ou fichier texte surveillé par l’encodeur. Le format de commande se règle selon votre modèle.', where: 'sur les autoradios de vos auditeurs' },
        { key: 'voice_tracking', icon: 'mic', title: 'Interventions préparées (voice tracking)', desc: 'Enregistrez vos interventions à l’avance, sans passer à l’antenne, rangées par série et numérotées. Une source « Par numéro » les diffuse ensuite entre les titres : une émission « comme en direct », préparée quand vous voulez.', where: 'menu → Interventions' },
        { key: 'rundown', icon: 'log', title: 'Conducteur d’émission', desc: 'Préparez le déroulé d’un direct (rubriques, titres, invités, pubs, notes), puis laissez-vous guider : temps restant de la rubrique en cours, avance ou retard sur l’horaire, fichiers à lancer d’un clic.', where: 'menu → Conducteur' },
        { key: 'studio_clock', icon: 'clock', title: 'Horloge de studio plein écran', desc: 'Pour un second écran ou une tablette posée sur la console : grande heure, voyant « À L’ANTENNE » quand le micro est ouvert, compte à rebours du titre et de la prochaine émission.', where: 'barre latérale → Horloge plein écran' },
      ],
    },
    {
      title: 'Gestion',
      items: [
        { key: 'dashboard', icon: 'chart', title: 'Tableau de bord', desc: 'Auditeurs Internet heure par heure, titres et artistes les plus diffusés, spots publicitaires et recettes, incidents (blancs, coupures de flux). Les relevés d’écoute commencent à l’activation.', where: 'menu → Tableau de bord' },
        { key: 'invoicing', icon: 'file', title: 'Facturation des annonceurs', desc: 'Prix par passage ou forfait sur chaque campagne, puis facture numérotée et attestation de diffusion (date et heure de chaque passage, d’après le journal), à imprimer ou enregistrer en PDF.', where: 'Pub & spots → une campagne' },
        { key: 'reports', icon: 'file', title: 'Rapports mensuels des annonceurs', desc: 'Au début de chaque mois, un PDF par annonceur avec le jour et l’heure de chaque passage de ses spots le mois précédent, prêt à envoyer. Le même rapport se télécharge à tout moment depuis « Pub & spots ».', where: 'dans le dossier choisi' },
      ],
    },
    {
      title: 'Fiabilité',
      items: [
        { key: 'battery', icon: 'power', title: 'Surveillance de la batterie', desc: 'Pour un portable ou un onduleur que l’ordinateur sait lire : alerte dès la coupure de courant (avec le temps restant), alerte urgente quand la batterie est faible, et arrêt propre de l’ordinateur avant qu’elle ne soit vide si vous le souhaitez.', where: 'notifications et liste « à vérifier »' },
        { key: 'backup', icon: 'download', title: 'Sauvegarde vers une clé USB ou un dossier synchronisé', desc: 'Chaque jour, une copie complète de la station (programmation, bibliothèque, réglages) dans le dossier de votre choix : clé USB, second disque, dossier Google Drive ou Nextcloud… En plus de la sauvegarde locale.', where: 'dans le dossier choisi' },
      ],
    },
    {
      title: 'À distance',
      items: [
        { key: 'telegram', icon: 'remote', title: 'Pilotage par Telegram', desc: 'Le bot qui vous envoie les alertes devient une télécommande : /etat, /verifier, /suivant, /pause, /annonce <texte> (dit à l’antenne par la voix de synthèse)… Seules les conversations autorisées sont écoutées.', where: 'dans Telegram, en écrivant à votre bot' },
      ],
    },
  ];

  onMount(async () => {
    await loadFeatures();
    draft = JSON.parse(JSON.stringify(features.value));
  });
  const isOn = (k) => { const v = draft[k]; return v === true || (v && v.enabled === true); };
  async function toggle(k, on) {
    const cur = draft[k];
    const val = cur && typeof cur === 'object' ? { ...cur, enabled: on } : on;
    draft[k] = val;
    await saveFeature(k, val, on ? 'Fonction activée' : 'Fonction désactivée');
  }
  async function saveSub(k) {
    await saveFeature(k, draft[k], 'Réglage enregistré');
  }
  // Météo
  let cityQ = $state('');
  let cityRes = $state([]);
  let meteo = $state(null);
  let studioMeta = $state(null);
  let schedAt = $state('06:30');
  onMount(() => get('/studio/meta').then((m) => (studioMeta = m)).catch(() => {}));
  async function searchCity() {
    if (!cityQ.trim()) return;
    cityRes = await act(() => get('/meteo/villes?q=' + encodeURIComponent(cityQ))) || [];
  }
  function addCity(c) {
    draft.weather.cities = [...(draft.weather.cities || []), { name: c.name, lat: c.lat, lon: c.lon }];
    cityRes = []; cityQ = '';
    saveSub('weather');
  }
  async function meteoNow() {
    meteo = await act(() => post('/meteo/generer'), 'Bulletin météo prêt');
  }
  // Journal parlé
  let jpTime = $state('');
  let jp = $state(null);
  let jpAudio = $state('');
  let jpBusy = $state(false);
  function jpAdd() {
    if (!jpTime || draft.bulletin.times.includes(jpTime)) return;
    draft.bulletin.times = [...draft.bulletin.times, jpTime].sort();
    jpTime = '';
    saveSub('bulletin');
  }
  function jpDay(i) {
    const d = draft.bulletin.days;
    draft.bulletin.days = d.includes(i) ? d.filter((x) => x !== i) : [...d, i].sort();
    saveSub('bulletin');
  }
  async function jpNow() {
    jpBusy = true;
    jpAudio = '';
    try {
      jp = await act(() => post('/journal-parle/generer'), 'Journal parlé prêt');
      // carte de pré-écoute si possible, jamais à l'antenne sans prévenir
      if ((await preview(jp.file)) === 'browser') jpAudio = `/api/studio/fichier?path=${encodeURIComponent(jp.file)}&token=${encodeURIComponent(getToken())}&t=${Date.now()}`;
    } catch {} finally { jpBusy = false; }
  }
  async function meteoSchedule() {
    const c = meteo || (await get('/c/creations').then((l) => l.find((x) => x.id === 'meteo-du-jour')).catch(() => null));
    if (!c?.file) return toast('Faites d’abord le bulletin une fois', 'warn');
    await act(() => post('/c/events', { name: 'Météo du jour', enabled: true, days: [], dates: [], times: [schedAt], start: 'soft', action: { type: 'file', path: c.file }, intro: '', outro: '' }),
      `Météo programmée chaque jour à ${schedAt} (Programmation → Automatisations)`);
  }
  let power = $state(null);
  onMount(() => get('/alimentation').then((p) => (power = p)).catch(() => {}));
  async function backupNow() {
    const r = await act(() => post('/sauvegarde-externe'));
    if (r) toast('Copie faite : ' + r.path);
  }
  let tgCmd = $state('/etat');
  let tgReply = $state('');
  async function tgTry() {
    const r = await act(() => post('/telegram/essai', { text: tgCmd }));
    tgReply = r?.reply || '';
  }
  let botOk = $state(false);
  onMount(() => get('/settings').then((s) => (botOk = !!(s.alerts?.telegram_bot_token && s.alerts?.telegram_chat_id))).catch(() => {}));
  const mb = (kbps) => Math.round((kbps * 1000 / 8) * 3600 / 1e6);
</script>

{#snippet citiesForm()}
  <div class="field"><span>Villes <small>(renommez-les comme elles doivent être dites)</small></span>
    {#each draft.weather.cities || [] as c, i}
      <div class="row">
        <input class="grow" bind:value={c.name} onchange={() => saveSub('weather')} />
        <span class="tiny muted mono">{c.lat.toFixed(2)}, {c.lon.toFixed(2)}</span>
        <button class="ghost icon" title="Retirer" onclick={() => { draft.weather.cities = draft.weather.cities.filter((_, k) => k !== i); saveSub('weather'); }}><Icon name="x" size={13} /></button>
      </div>
    {/each}
    <div class="row"><input class="grow" bind:value={cityQ} placeholder="Ajouter une ville (ex. Fianarantsoa)" onkeydown={(e) => e.key === 'Enter' && searchCity()} /><button class="small" onclick={searchCity}><Icon name="search" size={13} /> Chercher</button></div>
    {#each cityRes as c}<button class="small cityres" onclick={() => addCity(c)}>+ {c.name} <span class="muted tiny">{c.region || ''} · {c.country || ''}</span></button>{/each}
  </div>
{/snippet}

<div class="col">
  <div class="panel small muted intro">
    <Icon name="sparkle" size={16} />
    <span>Ondaria sait faire beaucoup plus que l’essentiel. <b>Rien n’est activé d’office</b> : activez ce qui vous sert, chaque fonction se règle ici et apparaît à l’endroit indiqué.</span>
  </div>

  {#each GROUPS as g}
    <div class="label">{g.title}</div>
    {#each g.items as f}
      <div class="panel feat" class:on={isOn(f.key)}>
        <div class="row" style="align-items:flex-start">
          <span class="ico"><Icon name={f.icon} size={18} /></span>
          <div class="grow" style="min-width:0">
            <b>{f.title}</b>
            <div class="small muted">{f.desc}</div>
            <div class="tiny" style="margin-top:4px">{isOn(f.key) ? '✓ Activée' : 'Une fois activée'} : <i>{f.where}</i></div>
          </div>
          <label class="switch-l"><input type="checkbox" checked={isOn(f.key)} disabled={!isAdmin} onchange={(e) => toggle(f.key, e.currentTarget.checked)} /></label>
        </div>

        {#if isOn(f.key) && f.key === 'invoicing' && draft.invoicing}
          <div class="sub col">
            <div class="grid2">
              <label class="field"><span>Nom de la société / radio</span><input bind:value={draft.invoicing.company} onchange={() => saveSub('invoicing')} placeholder="(nom de la station)" /></label>
              <label class="field"><span>Adresse</span><input bind:value={draft.invoicing.address} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>Téléphone</span><input bind:value={draft.invoicing.phone} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>E-mail</span><input bind:value={draft.invoicing.email} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>Identifiants (NIF, STAT, RCS…)</span><input bind:value={draft.invoicing.ids} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>Monnaie</span><input bind:value={draft.invoicing.currency} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>TVA (%) <small>(0 = sans TVA)</small></span><input type="number" min="0" max="50" step="0.5" bind:value={draft.invoicing.tax} onchange={() => saveSub('invoicing')} /></label>
              <label class="field"><span>Préfixe des numéros</span><input bind:value={draft.invoicing.prefix} onchange={() => saveSub('invoicing')} /><small>Ex. « F » → F-2026-0001, F-2026-0002…</small></label>
            </div>
            <label class="field"><span>Mention en bas de facture</span><input bind:value={draft.invoicing.footer} onchange={() => saveSub('invoicing')} /></label>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'battery' && draft.battery}
          <div class="sub col">
            {#if power}
              <div class="small">{power.present ? `Batterie détectée : ${power.percent} % · ${power.on_ac ? 'sur secteur' : 'sur batterie'}` : 'Aucune batterie détectée sur cet ordinateur (ordinateur fixe sans onduleur lisible) : rien ne sera surveillé.'}</div>
            {/if}
            <div class="grid2">
              <label class="field"><span>Alerte urgente sous {draft.battery.warn_percent} %</span><input type="range" min="5" max="80" step="5" bind:value={draft.battery.warn_percent} onchange={() => saveSub('battery')} /></label>
              <label class="field"><span>{draft.battery.shutdown_percent ? `Arrêt propre de l’ordinateur sous ${draft.battery.shutdown_percent} %` : 'Ne jamais éteindre l’ordinateur'}</span><input type="range" min="0" max="30" step="1" bind:value={draft.battery.shutdown_percent} onchange={() => saveSub('battery')} />
                <small>L’arrêt est annoncé et peut être annulé pendant le compte à rebours.</small></label>
            </div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'backup' && draft.backup}
          <div class="sub col">
            <div class="field"><span>Dossier de sauvegarde</span>
              <div class="row"><input class="grow mono small" value={draft.backup.folder} readonly placeholder="choisissez une clé USB, un disque ou un dossier synchronisé" />
                <button class="small" onclick={() => (picking = 'backup')}>Choisir</button></div></div>
            <div class="grid2">
              <label class="field"><span>Chaque jour à</span><input type="time" bind:value={draft.backup.at} onchange={() => saveSub('backup')} /></label>
              <label class="field"><span>Garder les {draft.backup.keep} dernières copies</span><input type="range" min="1" max="90" bind:value={draft.backup.keep} onchange={() => saveSub('backup')} /></label>
            </div>
            <div class="row"><button class="small" disabled={!draft.backup.folder} onclick={backupNow}><Icon name="download" size={13} /> Sauvegarder maintenant</button>
              <small class="muted">Clé débranchée au moment de la copie ? Vous êtes prévenu, et la copie se refait le lendemain.</small></div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'transcription' && draft.transcription}
          <div class="sub col">
            <div class="grid2">
              <label class="field"><span>Précision</span>
                <select bind:value={draft.transcription.model} onchange={() => saveSub('transcription')}>
                  <option value="tiny">Rapide (modèle de 75 Mo)</option>
                  <option value="base">Équilibrée (142 Mo)</option>
                  <option value="small">Précise (466 Mo, plus lente)</option>
                </select></label>
              <label class="field"><span>Langue parlée</span>
                <select bind:value={draft.transcription.language} onchange={() => saveSub('transcription')}>
                  <option value="fr">Français</option><option value="mg">Malagasy</option><option value="en">Anglais</option><option value="auto">Détection automatique</option>
                </select></label>
            </div>
            <label class="check"><input type="checkbox" bind:checked={draft.transcription.auto_replay} onchange={() => saveSub('transcription')} /> Retranscrire automatiquement les directs enregistrés (rediffusion)</label>
            <small class="muted">Le programme (Whisper, ≈ 5 Mo) et le modèle se téléchargent au premier usage. Compter quelques minutes de calcul par heure d’émission sur un ordinateur récent ; la diffusion n’est pas ralentie (une émission à la fois).</small>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'rds' && draft.rds}
          <div class="sub col">
            <div class="grid2">
              <label class="field"><span>Liaison avec l’encodeur</span>
                <select bind:value={draft.rds.mode} onchange={() => saveSub('rds')}>
                  <option value="tcp">Réseau TCP</option><option value="udp">Réseau UDP</option><option value="http">Adresse web (HTTP)</option><option value="fichier">Fichier texte</option>
                </select></label>
              {#if draft.rds.mode === 'tcp' || draft.rds.mode === 'udp'}
                <label class="field"><span>Adresse et port de l’encodeur</span>
                  <div class="row"><input class="grow mono" bind:value={draft.rds.host} onchange={() => saveSub('rds')} placeholder="192.168.1.50" /><input type="number" style="width:90px" bind:value={draft.rds.port} onchange={() => saveSub('rds')} /></div></label>
              {:else if draft.rds.mode === 'http'}
                <label class="field"><span>Adresse web <small>({'{text}'} = le texte)</small></span><input class="mono small" bind:value={draft.rds.url} onchange={() => saveSub('rds')} placeholder={'http://192.168.1.50/rds?rt={text}'} /></label>
              {:else}
                <label class="field"><span>Fichier lu par l’encodeur</span><input class="mono small" bind:value={draft.rds.file} onchange={() => saveSub('rds')} placeholder="/chemin/vers/rds.txt" /></label>
              {/if}
              {#if draft.rds.mode !== 'http'}
                <label class="field"><span>Commande <small>({'{text}'}, {'{title}'}, {'{artist}'}, {'{station}'} ; 
 = fin de ligne)</small></span><input class="mono small" bind:value={draft.rds.template} onchange={() => saveSub('rds')} /></label>
              {/if}
              <label class="field"><span>Pendant les jingles et pubs</span><input bind:value={draft.rds.idle_text} onchange={() => saveSub('rds')} placeholder="(rien)" /></label>
              <label class="field"><span>Longueur maximale : {draft.rds.max_len}</span><input type="range" min="8" max="128" bind:value={draft.rds.max_len} onchange={() => saveSub('rds')} /><small>64 pour le RadioText standard</small></label>
            </div>
            <label class="check"><input type="checkbox" bind:checked={draft.rds.ascii} onchange={() => saveSub('rds')} /> Retirer les accents (beaucoup d’autoradios ne les affichent pas)</label>
            <div class="row"><button class="small" onclick={async () => { const r = await act(() => post('/rds/essai')); if (r) toast('Envoyé : ' + r.sent); }}>Envoyer le titre en cours (essai)</button>
              <small class="muted">Consultez la notice de votre encodeur pour le format exact (ex. « RT= », « TEXT= », « DPS= »).</small></div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'podcast' && draft.podcast}
          <div class="sub col">
            <div class="field"><span>Dossiers publiés <small>(par ex. les directs enregistrés pour la rediffusion)</small></span>
              {#each draft.podcast.folders || [] as d, i}
                <div class="row"><span class="mono small grow ellipsis">{d}</span><button class="ghost icon" onclick={() => { draft.podcast.folders = draft.podcast.folders.filter((_, k) => k !== i); saveSub('podcast'); }}><Icon name="x" size={13} /></button></div>
              {/each}
              <button class="small" style="width:fit-content" onclick={() => (picking = 'podcast')}><Icon name="plus" size={13} /> Ajouter un dossier</button></div>
            <div class="grid2">
              <label class="field"><span>Titre du podcast</span><input bind:value={draft.podcast.title} onchange={() => saveSub('podcast')} placeholder="(nom de la station)" /></label>
              <label class="field"><span>Auteur</span><input bind:value={draft.podcast.author} onchange={() => saveSub('podcast')} placeholder="(nom de la station)" /></label>
              <label class="field"><span>Description</span><input bind:value={draft.podcast.description} onchange={() => saveSub('podcast')} placeholder="(slogan)" /></label>
              <label class="field"><span>Épisodes publiés : {draft.podcast.max_items}</span><input type="range" min="5" max="200" step="5" bind:value={draft.podcast.max_items} onchange={() => saveSub('podcast')} /></label>
            </div>
            <label class="check"><input type="checkbox" bind:checked={draft.podcast.page} onchange={() => saveSub('podcast')} /> Page publique de la radio (/radio)</label>
            <div class="small">Adresses : <a href="/radio" target="_blank" rel="noopener" class="mono">/radio</a> · <a href="/podcast.xml" target="_blank" rel="noopener" class="mono">/podcast.xml</a>
              <span class="muted">— joignables depuis Internet seulement avec une adresse publique (Accès distant). L’écoute en direct n’y apparaît que si l’écoute publique est autorisée.</span></div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'messages' && draft.messages}
          <div class="sub col">
            <label class="field"><span>Texte d’accueil du formulaire</span><input bind:value={draft.messages.welcome} onchange={() => saveSub('messages')} /></label>
            <label class="field"><span>Types de messages <small>(séparés par des virgules)</small></span>
              <input value={(draft.messages.kinds || []).join(', ')} onchange={(e) => { draft.messages.kinds = e.currentTarget.value.split(',').map((x) => x.trim()).filter(Boolean); saveSub('messages'); }} /></label>
            <div class="grid2">
              <label class="field"><span>Prix d’un passage <small>(0 = gratuit)</small></span><input type="number" min="0" bind:value={draft.messages.price} onchange={() => saveSub('messages')} /></label>
              <label class="field"><span>Monnaie</span><input bind:value={draft.messages.currency} onchange={() => saveSub('messages')} /></label>
              <label class="field"><span>Longueur maximale : {draft.messages.max_length} caractères</span><input type="range" min="200" max="3000" step="100" bind:value={draft.messages.max_length} onchange={() => saveSub('messages')} /></label>
            </div>
            {#if +draft.messages.price > 0}
              <div class="field"><span>Paiement mobile <small>(facultatif : sans moyen ajouté, l’auditeur paie directement à la radio)</small></span>
                <small class="muted">L’auditeur envoie le montant à votre numéro, puis recopie le code de transaction reçu par SMS. Vous le comparez avec le SMS reçu sur votre téléphone avant de cocher « payé » dans Messages.</small>
                {#each draft.messages.payments || [] as pm, i}
                  <div class="row wrap" style="gap:6px;align-items:flex-end">
                    <label class="check" title="Proposé aux auditeurs"><input type="checkbox" bind:checked={pm.enabled} onchange={() => saveSub('messages')} /></label>
                    <label class="field" style="flex:1 1 120px"><span>Nom</span><input bind:value={pm.name} onchange={() => saveSub('messages')} /></label>
                    <label class="field" style="flex:1 1 130px"><span>Votre numéro</span><input bind:value={pm.number} inputmode="tel" placeholder="032 00 000 00" onchange={() => saveSub('messages')} /></label>
                    <label class="field" style="flex:1 1 140px"><span>Au nom de</span><input bind:value={pm.holder} placeholder="Nom du compte" onchange={() => saveSub('messages')} /></label>
                    <label class="field" style="flex:0 1 90px"><span>Code</span><input bind:value={pm.ussd} placeholder="#144#" onchange={() => saveSub('messages')} /></label>
                    <button class="ghost icon danger" title="Retirer" onclick={() => { draft.messages.payments = draft.messages.payments.filter((_, k) => k !== i); saveSub('messages'); }}><Icon name="x" size={13} /></button>
                  </div>
                {/each}
                <div class="row wrap" style="gap:6px">
                  {#each [['Orange Money', '#144#'], ['MVola', '#111#'], ['Airtel Money', '*436#'], ['Autre', '']] as [n, u]}
                    <button class="small" onclick={() => { draft.messages.payments = [...(draft.messages.payments || []), { enabled: true, name: n === 'Autre' ? '' : n, number: '', holder: '', ussd: u }]; }}><Icon name="plus" size={12} /> {n}</button>
                  {/each}
                </div>
                {#if (draft.messages.payments || []).some((p) => p.enabled)}
                  <label class="check"><input type="checkbox" bind:checked={draft.messages.pay_required} onchange={() => saveSub('messages')} /> Paiement obligatoire pour envoyer <small class="muted">(sinon l’auditeur peut choisir « Payer à la radio »)</small></label>
                {/if}
                <small class="muted">Les codes indiqués sont ceux de Madagascar : vérifiez-les pour votre pays et votre opérateur.</small>
              </div>
            {/if}
            <small class="muted">Les messages contiennent des noms et des numéros : ils restent sur cet ordinateur et ne partent pas dans l’export de configuration. Anti-abus : 5 envois par heure et par appareil.</small>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'weather' && draft.weather}
          <div class="sub col">
            {@render citiesForm()}
            <div class="grid2">
              <label class="field"><span>Bulletin fabriqué chaque jour à</span><input type="time" bind:value={draft.weather.at} onchange={() => saveSub('weather')} /></label>
              <label class="field"><span>Prévisions de</span>
                <select bind:value={draft.weather.day} onchange={() => saveSub('weather')}><option value="today">aujourd’hui (bulletin du matin)</option><option value="tomorrow">demain (bulletin du soir)</option></select></label>
              <label class="field"><span>Phrase d’ouverture</span><input bind:value={draft.weather.intro} onchange={() => saveSub('weather')} /></label>
              <label class="field"><span>Phrase de fin</span><input bind:value={draft.weather.outro} onchange={() => saveSub('weather')} /></label>
              <VoicePicker bind:v={draft.weather.voice} voices={studioMeta?.voices || []} defaultVoice={studioMeta?.default_voice} onchange={() => saveSub('weather')} />
              <label class="field"><span>Fond musical</span>
                <select bind:value={draft.weather.bed} onchange={() => saveSub('weather')}><option value="">Aucun</option>{#each studioMeta?.styles || [] as st}<option value={'synth:' + st.id}>{st.label}</option>{/each}</select></label>
            </div>
            <div class="row wrap">
              <button onclick={meteoNow} disabled={!(draft.weather.cities || []).length}><Icon name="refresh" size={14} /> Faire le bulletin maintenant</button>
              <span class="small muted">puis</span>
              <input type="time" bind:value={schedAt} style="width:110px" />
              <button onclick={meteoSchedule}><Icon name="calendar" size={14} /> Le diffuser chaque jour à cette heure</button>
            </div>
            {#if meteo}<div class="reply">{meteo.spoken} ({meteo.duration.toFixed(0)} s)</div>{/if}
            <small class="muted">Sans Internet à l’heure du bulletin, l’ancien reste en place et vous êtes prévenu.</small>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'bulletin' && draft.bulletin}
          <div class="sub col">
            <div class="field"><span>Heures de diffusion</span>
              <div class="row wrap" style="gap:6px">
                {#each draft.bulletin.times as t, i}<span class="chip accent mono">{t}<button class="ghost icon" style="padding:0 2px" title="Retirer" onclick={() => { draft.bulletin.times = draft.bulletin.times.filter((_, k) => k !== i); saveSub('bulletin'); }}>✕</button></span>
                {:else}<span class="chip warn">Aucune heure : rien n’est diffusé</span>{/each}
                <input type="time" bind:value={jpTime} style="width:110px" />
                <button class="small" disabled={!jpTime} onclick={jpAdd}><Icon name="plus" size={13} /> Ajouter</button>
              </div></div>
            <div class="field"><span>Jours <small>(aucun = tous)</small></span>
              <div class="row wrap" style="gap:6px">{#each DAYS as d, i}<button class="chip" class:on={draft.bulletin.days.includes(i)} onclick={() => jpDay(i)}>{d}</button>{/each}</div></div>
            <div class="grid2">
              <VoicePicker bind:v={draft.bulletin.voice} voices={studioMeta?.voices || []} defaultVoice={studioMeta?.default_voice} onchange={() => saveSub('bulletin')} />
              <label class="field"><span>Fond musical</span>
                <select bind:value={draft.bulletin.bed} onchange={() => saveSub('bulletin')}><option value="">Aucun</option>{#each studioMeta?.styles || [] as st}<option value={'synth:' + st.id}>{st.label}</option>{/each}</select></label>
            </div>
            <label class="check"><input type="checkbox" bind:checked={draft.bulletin.weather} onchange={() => saveSub('bulletin')} /> Dire la météo</label>
            {#if draft.bulletin.weather}{@render citiesForm()}<small class="muted">Le soir (à partir de 17 h), c’est la météo du lendemain. Sans Internet, le journal passe sans la météo.</small>{/if}
            <label class="check"><input type="checkbox" bind:checked={draft.bulletin.messages} onchange={() => saveSub('bulletin')} /> Lire les messages des auditeurs</label>
            {#if draft.bulletin.messages}
              {#if isOn('messages')}<label class="field"><span>Messages par journal : {draft.bulletin.max_messages}</span><input type="range" min="1" max="20" bind:value={draft.bulletin.max_messages} onchange={() => saveSub('bulletin')} />
                <small>Dans la page Messages, choisissez « Lire dans le journal parlé » pour ceux que vous acceptez.</small></label>
              {:else}<small class="muted">Activez aussi « Messages des auditeurs » (plus bas) pour en recevoir.</small>{/if}
            {/if}
            <div class="grid2">
              <label class="field"><span>Phrase d’ouverture</span><input bind:value={draft.bulletin.intro} onchange={() => saveSub('bulletin')} placeholder="(phrase automatique)" /><small>{'{station}'}, {'{heure}'} et {'{date}'} sont remplacés.</small></label>
              <label class="field"><span>Phrase de fin</span><input bind:value={draft.bulletin.outro} onchange={() => saveSub('bulletin')} placeholder="(phrase automatique)" /></label>
            </div>
            <label class="field"><span>Texte à ajouter</span><textarea rows="2" bind:value={draft.bulletin.extra} onchange={() => saveSub('bulletin')} placeholder="Une annonce de la radio, un rappel…"></textarea></label>
            <div class="row wrap"><button disabled={jpBusy} onclick={jpNow}><Icon name="refresh" size={14} /> {jpBusy ? 'Fabrication…' : 'Fabriquer et écouter maintenant'}</button>
              <small class="muted">Écoute ici seulement, rien ne passe à l’antenne.</small></div>
            {#if jp}<div class="reply">{jp.spoken}</div>
              {#if jpAudio}<audio controls autoplay src={jpAudio}></audio>{/if}{/if}
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'reports' && draft.reports}
          <div class="sub col">
            <div class="field"><span>Dossier</span>
              <div class="row"><input class="grow mono small" value={draft.reports.folder} readonly placeholder="dans les données d’Ondaria (rapports)" />
                <button class="small" onclick={() => (picking = 'reports')}>Choisir</button>
                {#if draft.reports.folder}<button class="small ghost" onclick={() => { draft.reports.folder = ''; saveSub('reports'); }}>✕</button>{/if}</div>
              <small>Le nom, l’adresse et le téléphone viennent de « Facturation des annonceurs ».</small></div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'telegram' && draft.telegram}
          <div class="sub col">
            {#if !botOk}
              <div class="chip warn" style="white-space:normal">Configurez d’abord le bot dans <a href="#/reglages?t=alertes">Réglages → Alertes</a> (jeton du bot et numéro de conversation).</div>
            {/if}
            <label class="check"><input type="checkbox" bind:checked={draft.telegram.actions} onchange={() => saveSub('telegram')} />
              Autoriser les commandes qui agissent sur l’antenne (suivant, pause, annonce, heure). Sinon : consultation seulement.</label>
            <label class="field"><span>Autres conversations autorisées <small>(en plus de celle des alertes ; numéros séparés par des virgules)</small></span>
              <input class="mono small" value={(draft.telegram.chats || []).join(', ')} placeholder="ex. 123456789, -100987654321"
                onchange={(e) => { draft.telegram.chats = e.currentTarget.value.split(',').map((x) => x.trim()).filter(Boolean); saveSub('telegram'); }} />
              <small>Quelqu’un d’autre écrit au bot ? Il reçoit son numéro de conversation, à ajouter ici si vous l’autorisez.</small></label>
            <div class="field"><span>Essayer une commande ici</span>
              <div class="row"><input class="grow mono small" bind:value={tgCmd} onkeydown={(e) => e.key === 'Enter' && tgTry()} /><button class="small" onclick={tgTry}>Essayer</button></div>
              {#if tgReply}<pre class="reply">{tgReply}</pre>{/if}</div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'logger' && draft.logger}
          <div class="sub grid2">
            <label class="field"><span>Garder {draft.logger.keep_days} jours</span>
              <input type="range" min="1" max="365" bind:value={draft.logger.keep_days} onchange={() => saveSub('logger')} />
              <small>Environ {mb(draft.logger.bitrate) * 24 * draft.logger.keep_days / 1000 | 0} Go au total ({mb(draft.logger.bitrate)} Mo par heure).</small></label>
            <label class="field"><span>Qualité : {draft.logger.bitrate} kb/s</span>
              <select bind:value={draft.logger.bitrate} onchange={() => saveSub('logger')}>
                <option value={32}>32 kb/s — voix, très léger</option>
                <option value={64}>64 kb/s — bon compromis</option>
                <option value={128}>128 kb/s — qualité musique</option>
              </select></label>
            <div class="field" style="grid-column:1/-1"><span>Dossier</span>
              <div class="row"><input class="grow mono small" value={draft.logger.folder} readonly placeholder="dans les données d’Ondaria (enregistrements)" />
                <button class="small" onclick={() => (picking = 'logger')}>Choisir</button>
                {#if draft.logger.folder}<button class="small ghost" onclick={() => { draft.logger.folder = ''; saveSub('logger'); }}>✕</button>{/if}</div>
              <small>Un disque externe ou un second disque est une bonne idée pour une longue durée.</small></div>
          </div>
        {/if}
      </div>
    {/each}
  {/each}
</div>

{#if picking === 'podcast'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { draft.podcast.folders = [...(draft.podcast.folders || []), p]; picking = null; saveSub('podcast'); }} />{/if}
{#if picking === 'reports'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { draft.reports.folder = p; picking = null; saveSub('reports'); }} />{/if}
{#if picking === 'backup'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { draft.backup.folder = p; picking = null; saveSub('backup'); }} />{/if}
{#if picking === 'logger'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { draft.logger.folder = p; picking = null; saveSub('logger'); }} />{/if}

<style>
  .intro { display: flex; gap: 10px; align-items: center; }
  .feat { display: flex; flex-direction: column; gap: 10px; }
  .feat.on { border-color: color-mix(in srgb, var(--accent) 60%, var(--line)); }
  .ico { width: 34px; height: 34px; border-radius: 9px; display: grid; place-items: center; background: var(--bg-3); flex: none; }
  .feat.on .ico { background: rgba(var(--accent-rgb), .15); color: var(--accent); }
  .cityres { justify-content: flex-start; gap: 6px; }
  .reply { white-space: pre-wrap; font-family: var(--mono); font-size: .8rem; background: var(--bg); border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; margin: 6px 0 0; }
  .sub { padding: 10px 0 0 44px; border-top: 1px solid var(--line); }
  @media (max-width: 600px) { .sub { padding-left: 0; } }
</style>
