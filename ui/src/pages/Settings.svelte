<script>
  import { onMount } from 'svelte';
  import { get, put, post, act, download, session, toast, docs } from '../lib/api.svelte.js';
  import { LANGS, lang, setLang } from '../lib/i18n.js';
  import { appearance, applyAppearance, THEMES, FONTS, DEFAULT_APPEARANCE } from '../lib/theme.svelte.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';
  import Updates from '../components/Updates.svelte';
  import FeaturesPanel from '../components/FeaturesPanel.svelte';
  import { ACTIONS, keyOf, comboOf } from '../lib/shortcuts.svelte.js';

  const fromHash = () => new URLSearchParams(location.hash.split('?')[1] || '').get('t');
  let tab = $state(fromHash() || 'apparence');
  let inputs = $state([]);
  let capturing = $state(null);
  let s = $state(null);
  let devices = $state([]); // [{ name, label, kind }]
  let cueInfo = $state(null);
  const devOpts = (cur) => (cur && !devices.some((d) => d.name === cur) ? [...devices, { name: cur, label: cur }] : devices);
  async function beep(device) {
    if (!device) return;
    await act(() => post('/preecoute/bip', { device }), 'Bip joué : l’entendez-vous dans votre casque, et pas à l’antenne ?');
  }
  // Même règle que le serveur, pour avertir avant d'enregistrer
  const isDef = (n) => !n || ['default', 'pipewire', 'pulse', 'sysdefault'].includes(String(n).toLowerCase());
  const cardOf = (n) => (String(n || '').match(/CARD=([^,\s]+)/) || [])[1];
  const sameOut = (a, b) => (isDef(a) && isDef(b)) || (cardOf(a) && cardOf(a) === cardOf(b)) || (a && a === b);
  let clocks = $state([]);
  let cats = $state([]);
  let hist = $state([]);
  let dirty = $state(false);
  const isAdmin = $derived(session.me?.role === 'admin');

  // Transfert vers un autre ordinateur : export / import de la configuration
  let imp = $state(null); // { data, info, remap: { ancien: nouveau } }
  let pickFor = $state(null);
  const KIND_COUNT = { folders: 'bibliothèque(s)', categories: 'catégorie(s)', sources: 'source(s)', clocks: 'horloge(s)', grid: 'plage(s) de grille', events: 'émission(s)', campaigns: 'campagne(s) pub', streams: 'serveur(s) de diffusion', cartwall: 'page(s) de cartouches' };
  const remapList = () => Object.entries(imp?.remap || {}).filter(([a, b]) => b && b.trim() && a !== b.trim()).map(([a, b]) => [a, b.trim()]);
  async function importFile(f) {
    if (!f) return;
    let data;
    try { data = JSON.parse(await f.text()); } catch { toast('Fichier illisible : ce n’est pas un export Ondaria', 'err'); return; }
    const info = await act(() => post('/config/import', { data, dry: true }));
    if (info) imp = { data, info, remap: Object.fromEntries(info.roots.map((r) => [r.path, ''])) };
  }
  async function recheck() {
    const info = await act(() => post('/config/import', { data: imp.data, remap: remapList(), dry: true }));
    if (info) imp.info = info;
  }
  async function doImport() {
    if (!confirm('Remplacer toute la configuration de cet ordinateur par celle du fichier ? (une sauvegarde est faite juste avant)')) return;
    const r = await act(() => post('/config/import', { data: imp.data, remap: remapList() }), 'Configuration importée');
    if (r) { imp = null; load(); loadHist(); }
  }

  const TABS = [
    { id: 'apparence', label: 'Apparence', icon: 'palette' },
    { id: 'raccourcis', label: 'Raccourcis', icon: 'key' },
    { id: 'station', label: 'Station', icon: 'onair', admin: true },
    { id: 'audio', label: 'Son', icon: 'wave', admin: true },
    { id: 'automate', label: 'Automate', icon: 'shuffle', admin: true },
    { id: 'alertes', label: 'Alertes', icon: 'warn', admin: true },
    { id: 'historique', label: 'Historique & sauvegardes', icon: 'history' },
    { id: 'fonctions', label: 'Fonctions', icon: 'sparkle' },
    { id: 'majs', label: 'Mises à jour', icon: 'download' },
  ];

  async function load() {
    s = await get('/settings');
    [devices, clocks, cats] = await Promise.all([get('/sorties').catch(() => []), docs.list('clocks'), docs.list('categories')]);
    cueInfo = await get('/preecoute').catch(() => null);
  }
  async function loadHist() {
    hist = await get('/history?limit=150').catch(() => []);
  }
  onMount(() => {
    load();
    loadHist();
    get('/devices/inputs').then((d) => (inputs = d)).catch(() => {});
    const h = () => { const t = fromHash(); if (t) tab = t; };
    window.addEventListener('hashchange', h);
    return () => window.removeEventListener('hashchange', h);
  });

  // Capture d'un nouveau raccourci
  function startCapture(id) {
    capturing = id;
    const onKey = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') { capturing = null; window.removeEventListener('keydown', onKey, true); return; }
      const c = comboOf(e);
      if (!c) return;
      setA('shortcuts', { ...(appearance.value.shortcuts || {}), [id]: c });
      capturing = null;
      window.removeEventListener('keydown', onKey, true);
    };
    window.addEventListener('keydown', onKey, true);
  }
  function resetKey(id) {
    const sc = { ...(appearance.value.shortcuts || {}) };
    delete sc[id];
    setA('shortcuts', sc);
  }
  const conflict = (id) => {
    const k = keyOf(id);
    return k && ACTIONS.some((a) => a.id !== id && keyOf(a.id).toLowerCase() === k.toLowerCase());
  };

  async function save() {
    const { appearance: _a, ...rest } = s;
    s = await act(() => put('/settings', rest), 'Réglages enregistrés et appliqués');
    dirty = false;
  }

  // Apparence : appliquée en direct, enregistrée sur le serveur (suit l'utilisateur)
  let at;
  function setA(k, v) {
    appearance.value = { ...appearance.value, [k]: v };
    applyAppearance();
    clearTimeout(at);
    at = setTimeout(() => put('/settings', { appearance: appearance.value }).catch(() => {}), 600);
  }
  function resetA() {
    appearance.value = { ...DEFAULT_APPEARANCE };
    setA('theme', DEFAULT_APPEARANCE.theme);
  }

  async function restore(h) {
    if (!confirm(`Restaurer cette version de « ${h.data?.name || h.kind} » (du ${h.at.replace('T', ' à ')}) ?`)) return;
    await act(() => post('/history/restore', { rev: h.rev }), 'Version restaurée');
    loadHist();
    load();
  }
  const KIND_FR = { settings: 'Réglages', folders: 'Dossier', categories: 'Catégorie', sources: 'Source', clocks: 'Horloge', grid: 'Grille', events: 'Émission', campaigns: 'Campagne', streams: 'Serveur de diffusion', cartwall: 'Cartwall', creations: 'Création du Studio', rundowns: 'Conducteur' };
  const mark = () => (dirty = true);
</script>

<div class="page">
  <div class="page-head"><div><h1>Réglages</h1><p>Chaque modification est enregistrée immédiatement et archivée : vous pouvez revenir à n'importe quelle version précédente.</p></div></div>
  <div class="tabs">
    {#each TABS.filter((t) => !t.admin || isAdmin) as t}<button class:on={tab === t.id} onclick={() => (tab = t.id)}><Icon name={t.icon} size={15} /> {t.label}</button>{/each}
  </div>

  {#if tab === 'apparence'}
    <div class="col">
      <div class="panel row wrap">
        <span class="grow" style="min-width:220px"><b>Langue de l’interface</b><br /><small class="muted">Propre à cet appareil. En malgache, les textes pas encore traduits restent en français.</small></span>
        <div class="seg" data-brut>{#each LANGS as [id, l]}<button class:on={lang() === id} onclick={() => lang() !== id && setLang(id)}>{l}</button>{/each}</div>
      </div>
      <div class="label">Thème</div>
      <div class="themes">
        {#each Object.entries(THEMES) as [id, t]}
          <button class="theme" class:on={appearance.value.theme === id} onclick={() => setA('theme', id)} style="--tb:{t.bg};--tb2:{t.bg2};--ti:{t.ink};--ti2:{t.ink2};--ta:{t.accent};--tt:{t.tape}">
            <div class="tprev">
              <div class="tbar"></div>
              <div class="ttape"><span style="width:22%;opacity:.4"></span><span style="width:34%"></span><span style="width:14%;background:#5fb7a5"></span><span style="width:30%"></span></div>
              <div class="thead"></div>
            </div>
            <b>{t.name}</b><span class="tiny" style="color:var(--ink-2)">{t.desc}</span>
          </button>
        {/each}
      </div>
      <div class="grid2">
        <div class="panel col">
          <div class="field"><span>Couleur d'accent</span>
            <div class="row"><input type="color" value={appearance.value.accent || THEMES[appearance.value.theme]?.accent} oninput={(e) => setA('accent', e.currentTarget.value)} />
              {#if appearance.value.accent}<button class="small" onclick={() => setA('accent', '')}>Couleur du thème</button>{/if}</div>
          </div>
          <label class="field"><span>Police</span>
            <select value={appearance.value.font} onchange={(e) => setA('font', e.currentTarget.value)}>{#each Object.entries(FONTS) as [id, f]}<option value={id}>{f.name}</option>{/each}</select>
          </label>
          <label class="field"><span>Taille du texte : {appearance.value.scale} %</span><input type="range" min="80" max="140" step="5" value={appearance.value.scale} oninput={(e) => setA('scale', +e.currentTarget.value)} /></label>
          <label class="field"><span>Arrondi des angles : {appearance.value.radius} px</span><input type="range" min="0" max="20" value={appearance.value.radius} oninput={(e) => setA('radius', +e.currentTarget.value)} /></label>
          <div class="field"><span>Densité</span>
            <div class="seg">{#each [['compact', 'Compacte'], ['confort', 'Confort'], ['aere', 'Aérée']] as [id, l]}<button class:on={appearance.value.density === id} onclick={() => setA('density', id)}>{l}</button>{/each}</div>
          </div>
        </div>
        <div class="panel col">
          <label class="field"><span>Zoom de la bande : {appearance.value.tapeZoom} px par seconde</span><input type="range" min="0.5" max="30" step="0.5" value={appearance.value.tapeZoom} oninput={(e) => setA('tapeZoom', +e.currentTarget.value)} />
            <small>Aussi : molette sur la bande. Glisser pour regarder plus loin, double-clic pour revenir au direct.</small></label>
          <label class="check"><input type="checkbox" checked={appearance.value.waveforms} onchange={(e) => setA('waveforms', e.currentTarget.checked)} /> Formes d'onde sur la bande</label>
          <label class="check"><input type="checkbox" checked={appearance.value.grain} onchange={(e) => setA('grain', e.currentTarget.checked)} /> Texture « grain » analogique</label>
          <label class="check"><input type="checkbox" checked={appearance.value.animations} onchange={(e) => setA('animations', e.currentTarget.checked)} /> Animations</label>
          <div><button class="small" onclick={resetA}><Icon name="refresh" size={13} /> Apparence par défaut</button></div>
        </div>
      </div>
    </div>
  {:else if tab === 'raccourcis'}
    <div class="panel col form">
      <p class="small muted" style="margin:0">Cliquez sur « Changer » puis appuyez sur la touche ou la combinaison voulue (Échap pour annuler). Vos raccourcis vous suivent sur tous vos appareils.
        Les jingles du cartwall utilisent F1 à F12 (touche réglable par jingle dans le cartwall).</p>
      <table class="list">
        <tbody>
          {#each ACTIONS as a}
            <tr>
              <td><span class="small">{a.label}</span> <span class="tiny muted">· {a.group}</span>{#if a.hold}<span class="chip" style="margin-left:6px">maintenir</span>{/if}</td>
              <td style="width:170px">
                {#if capturing === a.id}<span class="chip accent"><span class="dot pulse"></span> appuyez…</span>
                {:else}<kbd class:warn={conflict(a.id)} title={conflict(a.id) ? 'Utilisé par une autre action' : ''}>{keyOf(a.id) || 'aucun'}</kbd>{/if}
              </td>
              <td style="width:250px">
                <button class="small" onclick={() => startCapture(a.id)}>Changer</button>
                <button class="small ghost" onclick={() => setA('shortcuts', { ...(appearance.value.shortcuts || {}), [a.id]: '' })}>Désactiver</button>
                {#if appearance.value.shortcuts?.[a.id] !== undefined}<button class="small ghost" onclick={() => resetKey(a.id)}>Défaut</button>{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  {:else if tab === 'fonctions'}
    <FeaturesPanel />
  {:else if tab === 'majs'}
    <Updates />
  {:else if tab === 'historique'}
    <div class="col">
      {#if isAdmin}
        <div class="panel row wrap">
          <Icon name="download" />
          <div class="grow"><b>Sauvegarde complète</b><div class="small muted">Toute la station dans un seul fichier : bibliothèque, grille, émissions, pubs, serveurs, réglages. Une sauvegarde automatique est aussi faite chaque jour dans le dossier des données.</div></div>
          <button class="primary" onclick={() => act(() => download('/backup', 'ondaria.db'))}>Télécharger</button>
        </div>
        <div class="panel col">
          <div class="row wrap">
            <Icon name="upload" />
            <div class="grow"><b>Changer d’ordinateur : exporter / importer la configuration</b>
              <div class="small muted">Réglages, bibliothèques, catégories, sources, horloges, grille, émissions, pubs, serveurs de diffusion, cartouches, et où en est chaque source (épisode en cours…).
                Sur le nouvel ordinateur : installez Ondaria, importez ce fichier, indiquez où sont vos dossiers, et vous pouvez diffuser.
                <br />⚠ Le fichier contient les mots de passe des serveurs de diffusion : gardez-le en lieu sûr.</div></div>
            <button onclick={() => act(() => download('/config/export', 'ondaria-configuration.json'))}><Icon name="download" size={14} /> Exporter</button>
            <label class="btn">Importer…<input type="file" accept=".json,application/json" hidden onchange={(e) => { importFile(e.currentTarget.files[0]); e.currentTarget.value = ''; }} /></label>
          </div>
          {#if imp}
            <div class="col import">
              <div class="small">Fichier exporté le <b>{(imp.info.exported_at || '').replace('T', ' ').slice(0, 16)}</b> (Ondaria {imp.info.version}) :
                {Object.entries(imp.info.counts).filter(([, n]) => n).map(([k, n]) => `${n} ${KIND_COUNT[k] || k}`).join(', ')}.</div>
              {#if imp.info.library && (imp.info.library.detached || imp.info.library.reclassed)}
                <div class="small" style="color:var(--warn)">Bibliothèque :
                  {#if imp.info.library.detached}<b>{imp.info.library.detached}</b> titre(s) de dossiers absents du fichier ne passeront plus à l'antenne (ils sont gardés et reviennent si le dossier est réajouté){/if}{#if imp.info.library.detached && imp.info.library.reclassed} ; {/if}{#if imp.info.library.reclassed}<b>{imp.info.library.reclassed}</b> titre(s) changeront de catégorie pour suivre leur dossier{/if}.</div>
              {/if}
              {#if imp.info.roots.length}
                <div class="label">Dossiers introuvables sur cet ordinateur : où sont-ils maintenant ?</div>
                {#each imp.info.roots as r}
                  <div class="row wrap">
                    <span class="small" style="min-width:150px">{r.what}</span>
                    <span class="mono tiny muted ellipsis" style="max-width:260px" title={r.path}>{r.path}</span>
                    <span>→</span>
                    <input class="grow mono small" placeholder="nouveau chemin" bind:value={imp.remap[r.path]} />
                    <button class="small" onclick={() => (pickFor = r.path)}><Icon name="folder" size={13} /> Parcourir</button>
                  </div>
                {/each}
                <div class="tiny muted">Le début des chemins est remplacé partout (fichiers des émissions, jingles, secours… compris). Laissez vide pour corriger plus tard dans Bibliothèque.</div>
              {/if}
              {#if imp.info.missing.length}
                <details><summary class="small" style="color:var(--warn)">⚠ {imp.info.missing.length} chemin(s) encore introuvable(s)</summary>
                  <div class="mono tiny files">{#each imp.info.missing as m}<div>{m}</div>{/each}</div></details>
              {:else}
                <div class="small" style="color:var(--ok)">✓ Tous les fichiers et dossiers sont trouvés.</div>
              {/if}
              <div class="row">
                <button class="ghost" onclick={() => (imp = null)}>Annuler</button>
                {#if imp.info.roots.length}<button onclick={recheck}><Icon name="refresh" size={14} /> Revérifier</button>{/if}
                <button class="primary right" onclick={doImport}><Icon name="check" size={14} /> Importer et remplacer</button>
              </div>
            </div>
          {/if}
        </div>
      {/if}
      <div class="panel">
        <div class="row panel-title"><h3 style="margin:0">Historique des modifications</h3><button class="right small" onclick={loadHist}><Icon name="refresh" size={13} /></button></div>
        <table class="list">
          <thead><tr><th>Quand</th><th>Quoi</th><th>Action</th><th>Par</th><th></th></tr></thead>
          <tbody>
            {#each hist as h}
              <tr>
                <td class="mono small">{h.at.replace('T', ' ').slice(0, 16)}</td>
                <td><span class="chip">{KIND_FR[h.kind] || h.kind}</span> {h.data?.name || h.data?.path || ''}</td>
                <td class="small">{h.action}</td>
                <td class="small muted">{h.author}</td>
                <td>{#if h.data}<button class="small" onclick={() => restore(h)}><Icon name="history" size={13} /> Restaurer</button>{/if}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </div>
  {:else if s}
    <div class="panel col form">
      {#if tab === 'station'}
        <div class="grid2">
          <label class="field"><span>Nom de la station</span><input bind:value={s.station_name} oninput={mark} /></label>
          <label class="field"><span>Slogan <small>(affiché aux auditeurs pendant les jingles)</small></span><input bind:value={s.station_slogan} oninput={mark} /></label>
          <label class="field"><span>Genre</span><input bind:value={s.station_genre} oninput={mark} /></label>
          <label class="field"><span>Site web</span><input bind:value={s.station_url} oninput={mark} /></label>
        </div>
      {:else if tab === 'audio'}
        <div class="grid2">
          <label class="field"><span>Fondu enchaîné : {s.crossfade} s</span><input type="range" min="0" max="12" step="0.5" bind:value={s.crossfade} oninput={mark} /><small>Jingles et pubs : fondu court automatique ; émissions : enchaînement sec</small></label>
          <label class="field"><span>Gain général : {s.master_gain_db} dB</span><input type="range" min="-12" max="6" step="0.5" bind:value={s.master_gain_db} oninput={mark} /></label>
          <div class="field"><span>Normalisation du volume (EBU R128)</span>
            <label class="check"><input type="checkbox" checked={s.loudness_target != null} onchange={(e) => { s.loudness_target = e.currentTarget.checked ? -16 : null; mark(); }} /> Tous les titres au même volume perçu</label>
            {#if s.loudness_target != null}<input type="range" min="-23" max="-9" step="1" bind:value={s.loudness_target} oninput={mark} /><small>Cible : {s.loudness_target} LUFS (−16 conseillé pour le web, −23 broadcast)</small>{/if}
          </div>
          <label class="field"><span>Gain max. de normalisation : +{s.max_gain_db} dB</span><input type="range" min="0" max="18" bind:value={s.max_gain_db} oninput={mark} /></label>
          <label class="field"><span>Seuil de silence (début/fin de titre) : {s.silence_threshold_db} dB</span><input type="range" min="-70" max="-25" bind:value={s.silence_threshold_db} oninput={mark} /></label>
          <label class="field"><span>Fréquence du moteur</span>
            <select bind:value={s.sample_rate} onchange={mark}><option value={44100}>44,1 kHz</option><option value={48000}>48 kHz</option></select><small>Appliquée au prochain démarrage</small></label>
          <div class="field" style="grid-column:1/-1"><span class="label" style="margin-top:8px">Micro de l'animateur</span></div>
          <label class="field"><span>Micro</span>
            <select bind:value={s.mic.device} onchange={mark}><option value={null}>Micro par défaut du système</option>{#each inputs as d}<option value={d}>{d}</option>{/each}</select>
            <small>Le micro n'est jamais ouvert sans votre action (bouton Micro ou touche {keyOf('micHold')}).</small></label>
          <label class="field"><span>Volume du micro : {s.mic.gain_db > 0 ? '+' : ''}{s.mic.gain_db} dB</span><input type="range" min="-12" max="24" step="1" bind:value={s.mic.gain_db} oninput={mark} /></label>
          <label class="field"><span>La musique baisse de {Math.abs(s.mic.duck_db)} dB quand vous parlez</span><input type="range" min="-40" max="0" step="1" bind:value={s.mic.duck_db} oninput={mark} /><small>0 = la musique ne baisse pas ; −40 = presque coupée</small></label>
          <label class="field"><span>Fondu d'ouverture/fermeture : {s.mic.fade_s} s</span><input type="range" min="0.05" max="2" step="0.05" bind:value={s.mic.fade_s} oninput={mark} /></label>
          <div class="field" style="grid-column:1/-1"><span class="label" style="margin-top:8px">Sortie</span></div>
          <div class="field"><span>Carte son</span>
            <label class="check"><input type="checkbox" bind:checked={s.local_output} onchange={mark} /> Jouer aussi sur cet ordinateur (écoute, émetteur FM, console)</label>
            <select bind:value={s.output_device} onchange={mark}><option value={null}>Sortie par défaut du système</option>{#each devOpts(s.output_device) as d}{#if d.name !== 'default'}<option value={d.name}>{d.label}</option>{/if}{/each}</select>
            <small>La carte de l'antenne : celle qui va à l'émetteur FM ou à la console.</small>
          </div>
          <div class="field"><span>Carte de pré-écoute <small>(essais du Studio, voix…)</small></span>
            <div class="row">
              <select class="grow" bind:value={s.cue_device} onchange={mark}>
                <option value={null}>Aucune : demander avant d’écouter un essai</option>
                {#each devOpts(s.cue_device) as d}<option value={d.name}>{d.label}</option>{/each}
              </select>
              <button class="small" disabled={!s.cue_device} onclick={() => beep(s.cue_device)} title="Jouer un petit carillon sur cette carte"><Icon name="play" size={13} /> Bip</button>
            </div>
            {#if s.local_output && s.cue_device && sameOut(s.output_device, s.cue_device)}
              <small style="color:var(--err)">⚠ C’est la même carte que l’antenne : vos auditeurs entendraient vos essais.</small>
            {:else if s.local_output && s.cue_device && (isDef(s.output_device) || isDef(s.cue_device))}
              <small style="color:var(--warn)">Cartes différentes : avec « Bip », vérifiez à l’oreille que la pré-écoute ne sort pas aussi à l’antenne.</small>
            {:else if s.cue_device}
              <small style="color:var(--ok)">✓ Pré-écoute séparée : les auditeurs n’entendent pas vos essais.</small>
            {:else}
              <small>Comme le bouton « PFL » d’une console : un casque ou une petite carte USB pour écouter sans passer à l’antenne. La diffusion Internet n’est jamais concernée.</small>
            {/if}
          </div>
        </div>
      {:else if tab === 'automate'}
        <div class="grid2">
          <div class="field" style="grid-column:1/-1"><span>Rotation, horloge par défaut, secours</span>
            <a class="btn" href="#/programmation?t=rotation" style="width:fit-content;text-decoration:none"><Icon name="shuffle" size={14} /> Réglés dans Programmation › Rotation</a></div>
          <label class="field"><span>Réindexer les dossiers toutes les {s.scan_interval_min} min</span><input type="range" min="1" max="120" bind:value={s.scan_interval_min} oninput={mark} /></label>
          <label class="field"><span>Vérifier les sources distantes (liens, podcasts)</span>
            <select bind:value={s.remote_refresh_min} onchange={mark}>
              <option value={0}>Automatique (recommandé) : selon le rythme de publication</option>
              <option value={30}>toutes les 30 min</option>
              <option value={60}>toutes les heures</option>
              <option value={180}>toutes les 3 h</option>
              <option value={360}>toutes les 6 h</option>
              <option value={720}>toutes les 12 h</option>
              <option value={1440}>une fois par jour</option>
              <option value={10080}>une fois par semaine</option>
              {#if ![0, 30, 60, 180, 360, 720, 1440, 10080].includes(s.remote_refresh_min)}<option value={s.remote_refresh_min}>toutes les {s.remote_refresh_min} min</option>{/if}
            </select>
            <small>Automatique : une émission quotidienne est vérifiée toutes les 3 h, une hebdomadaire toutes les 12 h (au plus une fois par heure). Chaque source peut avoir son propre rythme.</small></label>
          <label class="field"><span>Recherche en ligne : garder les fichiers téléchargés {s.online_keep_days} jour(s)</span><input type="range" min="1" max="60" bind:value={s.online_keep_days} oninput={mark} />
            <small>Ensuite ils sont effacés, sauf ceux que vous avez choisi de garder (copiés dans un dossier de votre choix).</small></label>
          <label class="field"><span>Garder {s.backup_keep_days} jours de sauvegardes</span><input type="range" min="1" max="90" bind:value={s.backup_keep_days} oninput={mark} /></label>
        </div>
      {:else if tab === 'alertes'}
        <p class="small muted" style="margin:0">Recevez un message sur votre téléphone quand quelque chose ne va pas — même quand vous n'êtes pas au studio.</p>
        <div class="grid2">
          <label class="field"><span>Telegram : jeton du bot</span><input class="mono" bind:value={s.alerts.telegram_bot_token} oninput={mark} placeholder="123456:ABC…" /><small>Créez un bot avec @BotFather</small></label>
          <label class="field"><span>Telegram : identifiant de discussion</span><input class="mono" bind:value={s.alerts.telegram_chat_id} oninput={mark} /></label>
          <label class="field"><span>Webhook (JSON)</span><input class="mono" bind:value={s.alerts.webhook_url} oninput={mark} placeholder="https://…" /></label>
        </div>
        <label class="check"><input type="checkbox" bind:checked={s.alerts.on_stream_down} onchange={mark} /> Flux Internet coupé depuis plus d'une minute (et rétabli)</label>
        <label class="check"><input type="checkbox" bind:checked={s.alerts.on_dead_air} onchange={mark} /> Blanc d'antenne</label>
        <label class="check"><input type="checkbox" bind:checked={s.alerts.on_missing_show} onchange={mark} /> Émission manquante (et vérification chaque soir pour le lendemain)</label>
      {/if}
      <div class="row" style="margin-top:6px">
        {#if dirty}<span class="chip warn">Non enregistré</span>{/if}
        <button class="primary right" onclick={save} disabled={!dirty}><Icon name="check" size={15} /> Enregistrer</button>
      </div>
    </div>
  {/if}
</div>

{#if pickFor}<FilePicker mode="dir" onclose={() => (pickFor = null)} onpick={(p) => { imp.remap[pickFor] = p; pickFor = null; }} />{/if}

<style>
  .import { border-top: 1px solid var(--line); padding-top: 10px; gap: 8px; }
  .import .files { max-height: 180px; overflow: auto; margin-top: 6px; color: var(--ink-2); }
  .themes { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 10px; }
  .theme { flex-direction: column; align-items: flex-start; gap: 4px; padding: 10px; white-space: normal; text-align: left; background: var(--tb2); color: var(--ti); border-color: color-mix(in srgb, var(--ti) 15%, transparent); }
  .theme.on { box-shadow: 0 0 0 2px var(--ta); border-color: var(--ta); }
  .tprev { width: 100%; height: 64px; background: var(--tb); border-radius: 6px; position: relative; overflow: hidden; margin-bottom: 4px; }
  .tbar { position: absolute; left: 8px; top: 8px; width: 40%; height: 6px; border-radius: 3px; background: var(--ti); opacity: .8; }
  .ttape { position: absolute; left: 0; right: 0; top: 26px; height: 26px; background: var(--tt); display: flex; gap: 3px; padding: 4px 0; }
  .ttape span { background: var(--ta); border-radius: 3px; opacity: .75; }
  .thead { position: absolute; left: 36%; top: 20px; bottom: 6px; width: 2px; background: var(--ta); box-shadow: 0 0 8px var(--ta); }
  .form { max-width: 1000px; }
  kbd { font-family: var(--mono); font-size: .8rem; border: 1px solid var(--line); border-bottom-width: 2px; border-radius: 5px; padding: 2px 8px; background: var(--bg); }
  kbd.warn { border-color: var(--warn); color: var(--warn); }
</style>
