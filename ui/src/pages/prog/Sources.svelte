<script>
  import { onMount } from 'svelte';
  import { docs, get, post, api, act, toast, duplicateDoc } from '../../lib/api.svelte.js';
  import { PALETTE, KIND_LABEL, DAYS, basename, clone, autoCategory, onRadioComputer, saveDir } from '../../lib/util.js';
  import Icon from '../../components/Icon.svelte';
  import FilePicker from '../../components/FilePicker.svelte';

  let sources = $state([]);
  let sel = $state(null);
  let preview = $state(null);
  let picking = $state(null);
  let patterns = $state([]);
  let cats = $state([]);
  let dirty = $state(false);
  let uploading = $state(false);
  let dragOver = $state(false);
  let urlsText = $state('');

  const MODES = [
    { id: 'date', icon: 'calendar', label: 'Par date', desc: 'Le fichier dont le nom contient la date du jour de diffusion, au début, au milieu ou à la fin (ex. 2026-12-01 - Journal.mp3).' },
    { id: 'sequence', icon: 'log', label: 'Par numéro', desc: 'Épisode 1, puis 2, puis 3… Ondaria se souvient du dernier diffusé, même après un redémarrage.' },
    { id: 'all', icon: 'log', label: 'Tout le dossier', desc: 'Tous les fichiers du dossier, dans l’ordre, à chaque déclenchement (annonces, jingles, émission en plusieurs parties).' },
    { id: 'random', icon: 'shuffle', label: 'Aléatoire', desc: 'Au hasard, sans jamais répéter avant d’avoir tout diffusé.' },
    { id: 'newest', icon: 'refresh', label: 'Le plus récent', desc: 'Le dernier fichier déposé dans le dossier.' },
    { id: 'oldest', icon: 'history', label: 'Le plus ancien', desc: 'File d’attente : premier arrivé, premier diffusé, puis le suivant.' },
    { id: 'alphabetical', icon: 'library', label: 'Alphabétique', desc: 'Un fichier après l’autre, dans l’ordre des noms (et des sous-dossiers).' },
    { id: 'fixed', icon: 'refresh', label: 'Toujours le même', desc: 'Le même fichier à chaque fois (indicatif, générique, rediffusion…).' },
  ];
  const ADVANCE = [
    { id: 'each_play', label: 'À chaque diffusion', desc: 'un nouveau fichier à chaque fois' },
    { id: 'daily', label: 'Une fois par jour', desc: 'le même toute la journée, le suivant demain' },
    { id: 'every_n', label: 'Toutes les N diffusions', desc: 'le même N fois, puis le suivant' },
  ];
  const MISSING = [
    { id: 'skip', label: 'Ne rien diffuser', desc: 'la grille continue normalement' },
    { id: 'newest', label: 'Le plus récent du dossier', desc: 'rediffusion du dernier' },
    { id: 'random', label: 'Un fichier au hasard', desc: 'dans ce dossier' },
    { id: 'fallback', label: 'Un fichier de secours', desc: 'que vous choisissez' },
  ];
  const PATTERNS = {
    'AAAA-MM-JJ': 'Année, mois, jour',
    'JJ-MM-AAAA': 'Jour, mois, année',
    'MM-JJ-AAAA': 'Mois, jour, année (US)',
    'AA-MM-JJ': 'Année courte (26-12-01)',
    'JJ-MM-AA': 'Jour, mois, année courte',
  };
  // Anciens formats (« AAAA_MM_JJ », « JJMMAAAA »…) → leur équivalent : seul l'ordre compte désormais.
  function canon(p) {
    const q = p.toUpperCase().replace('YYYY', 'AAAA').replace('YY', 'AA').replace('DD', 'JJ');
    const a = q.indexOf('A'), m = q.indexOf('M'), j = q.indexOf('J');
    const y = q.includes('AAAA') ? 'AAAA' : 'AA';
    if (a < m && m < j) return `${y}-MM-JJ`;
    if (j < m && m < a) return `JJ-MM-${y}`;
    if (m < j && j < a) return `MM-JJ-${y}`;
    return p;
  }
  const ORDERED = ['sequence', 'alphabetical', 'oldest'];
  let testName = $state('');
  let testResult = $state(null);
  let testTimer;
  function runTest() {
    clearTimeout(testTimer);
    if (!testName.trim()) { testResult = null; return; }
    testTimer = setTimeout(async () => {
      const q = new URLSearchParams({ name: testName, patterns: (sel?.date_patterns || []).join(',') });
      testResult = await get(`/sources/date-test?${q}`).catch(() => null);
    }, 250);
  }
  // « a, a, a, b » → « a ×3 », « b »
  const group = (files) => files.reduce((acc, f) => { const l = acc[acc.length - 1]; if (l && l.f === f) l.n++; else acc.push({ f, n: 1 }); return acc; }, []);
  const fmtDate = (d) => d.split('-').reverse().join('/');

  // Rythme de vérification : un nombre et une unité (stocké en minutes)
  const UNITS = [['min', 1, 'minutes'], ['h', 60, 'heures'], ['j', 1440, 'jours'], ['sem', 10080, 'semaines'], ['mois', 43200, 'mois (30 j)']];
  const unitOf = (m) => [...UNITS].reverse().find(([, k]) => m >= k && m % k === 0) || UNITS[0];
  let everyN = $state(3);
  let everyUnit = $state(60);
  function syncEvery() {
    const m = sel?.check_every_min || 0;
    if (m > 0) { const u = unitOf(m); everyUnit = u[1]; everyN = m / u[1]; }
  }
  function setEvery(custom) {
    sel.check_every_min = custom ? Math.max(5, Math.round((everyN || 1) * everyUnit)) : 0;
    dirty = true;
  }
  function toggleDay(d) {
    const cur = sel.check_days || [];
    sel.check_days = cur.includes(d) ? cur.filter((x) => x !== d) : [...cur, d].sort();
    dirty = true;
  }
  let savingCopy = $state(false);
  async function copyAll(dest) {
    savingCopy = false;
    saveDir.set(dest);
    const r = await act(() => post('/cache/save', { paths: preview.files.map((f) => `${preview.dir}/${f}`), dest }));
    toast(r.copied ? `${r.copied} fichier(s) copié(s) dans ${r.dest}` : `Tout est déjà dans ${r.dest}`, 'ok', 6000);
  }
  const openDir = (path) => act(() => post('/desktop/montrer', { path }));

  const LINK_ORDERS = [
    { id: '', label: 'Automatique', desc: 'Playlist : on la parcourt en entier ; chaîne ou page : les publications les plus récentes.' },
    { id: 'recent', label: 'Les plus récentes', desc: 'Les premières de la page : idéal pour une émission ou une chaîne qui publie souvent.' },
    { id: 'walk', label: 'Parcourir toute la liste', desc: 'À chaque vérification, les suivantes pas encore prises : on finit par tout avoir, sans doublon.' },
    { id: 'random', label: 'Au hasard', desc: 'N’importe où dans la liste (début, milieu, fin), parmi celles pas encore prises.' },
    { id: 'oldest', label: 'Depuis la fin', desc: 'En commençant par les plus anciennes de la liste.' },
  ];
  // Blocs du formulaire : ouverts / repliés
  let openSec = $state({ 1: true, 2: false, 3: true, 4: false, 5: false });
  const host = (u) => { try { return new URL(u).hostname.replace(/^www\./, ''); } catch { return ''; } };
  function secSummary(k) {
    if (!sel) return '';
    if (k === 1) {
      if (sel.origin === 'folder') return (sel.folder ? basename(sel.folder) : 'aucun dossier choisi') + (sel.folder_links ? ` · sinon ${nLinks} lien(s)` : '');
      if (sel.origin === 'rss') return host(sel.rss_url) || 'adresse à renseigner';
      return `${nLinks} lien(s)${sel.link_first && nLinks > 1 ? ' dans l’ordre' : ''} · ${LINK_ORDERS.find((o) => o.id === (sel.link_order || ''))?.label.toLowerCase()}`;
    }
    if (k === 2) {
      const every = sel.check_every_min > 0 ? `toutes les ${everyN} ${UNITS.find((u) => u[1] === everyUnit)?.[2]}` : 'vérification automatique';
      const hours = sel.check_from || sel.check_until ? ` · ${sel.check_from || '00:00'}–${sel.check_until || '24:00'}` : '';
      return `${every}${hours} · garde ${sel.rss_keep}`;
    }
    if (k === 3) {
      const m = MODES.find((x) => x.id === sel.mode)?.label || '';
      if (sel.mode === 'date' && sel.date_offset) return `${m} · décalage ${sel.date_offset > 0 ? '+' : ''}${sel.date_offset} j`;
      return m;
    }
    if (k === 4) return `${sel.mode === 'all' ? 'tout le dossier' : `${sel.count} fichier(s)`}${sel.repeat_each > 1 ? ` · ×${sel.repeat_each}` : ''} · ${KIND_LABEL[sel.kind] || ''}`;
    if (k === 5) return MISSING.find((x) => x.id === sel.missing)?.label || '';
    return '';
  }

  const nLinks = $derived(urlsText.split('\n').filter((x) => x.trim()).length);
  // Cette source télécharge-t-elle quelque chose ?
  const remote = $derived(!!sel && (sel.origin !== 'folder' || sel.folder_links));

  const ORIGINS = [
    { id: 'folder', icon: 'folder', label: 'Dossier local' },
    { id: 'urls', icon: 'link', label: 'Liens (YouTube, Facebook…)' },
    { id: 'rss', icon: 'rss', label: 'Podcast RSS' },
  ];

  async function load() {
    sources = await docs.list('sources');
    get('/meta').then((m) => (patterns = m.date_patterns));
    docs.list('categories').then((c) => (cats = c)).catch(() => {});
  }
  onMount(load);

  async function loadPreview() {
    if (!sel?.id) { preview = null; return; }
    preview = await get(`/sources/${sel.id}/preview`).catch(() => null);
  }
  function select(s) {
    sel = { link_include: '', link_exclude: '', link_search_in: 'title', link_max_age_days: 0, link_scan: 15, check_every_min: 0, check_days: [], archive_dir: '', check_from: '', check_until: '', one_per_day: false, category: '', link_order: '', link_loop: true, link_first: false, folder_links: false, ...clone(s) };
    linkTest = null;
    sel.date_patterns = [...new Set((sel.date_patterns || []).map(canon))];
    urlsText = (sel.urls || []).join('\n');
    syncEvery();
    dirty = false;
    loadPreview();
  }
  function create() {
    sel = { name: 'Nouvelle source', color: PALETTE[sources.length % PALETTE.length], origin: 'folder', folder: '', urls: [], rss_url: '', rss_keep: 5, recursive: false, mode: 'date', date_patterns: [], date_offset: 0, missing: 'skip', fallback_path: '', sequence_loop: true, kind: 'show', count: 1, advance: 'each_play', advance_every: 3, repeat_each: 1, random_no_repeat: true, fixed_file: '', link_include: '', link_exclude: '', link_search_in: 'title', link_max_age_days: 0, link_scan: 15, check_every_min: 0, check_days: [], archive_dir: '', check_from: '', check_until: '', one_per_day: false, link_order: '', link_loop: true, link_first: false, folder_links: false };
    openSec = { 1: true, 2: true, 3: true, 4: true, 5: true };
    urlsText = '';
    preview = null;
    dirty = true;
  }
  async function save() {
    sel.urls = urlsText.split('\n').map((s) => s.trim()).filter(Boolean);
    const { remote_status, remote_next, ...data } = sel;
    sel = await act(() => docs.save('sources', data), !remote ? 'Source enregistrée' : 'Source enregistrée — téléchargement en arrière-plan');
    dirty = false;
    await load();
    loadPreview();
  }
  async function duplicate() {
    sel.urls = urlsText.split('\n').map((s) => s.trim()).filter(Boolean);
    const c = await act(() => duplicateDoc('sources', sel), 'Copie créée : modifiez-la puis enregistrez');
    await load();
    select(c);
  }
  async function remove() {
    if (!confirm(`Supprimer la source « ${sel.name} » ?`)) return;
    await act(() => docs.remove('sources', sel.id));
    sel = null;
    load();
  }
  function togglePattern(p) {
    sel.date_patterns = sel.date_patterns.includes(p) ? sel.date_patterns.filter((x) => x !== p) : [...sel.date_patterns, p];
    dirty = true;
    runTest();
  }
  let testing = $state(false);
  let linkTest = $state(null);
  async function testLinks() {
    testing = true;
    linkTest = null;
    try {
      const { remote_status, remote_next, ...data } = sel;
      data.urls = urlsText.split('\n').map((x) => x.trim()).filter(Boolean);
      linkTest = await act(() => post('/sources/test-links', data));
    } finally {
      testing = false;
    }
  }
  async function refresh() {
    const r = await act(() => post(`/sources/${sel.id}/refresh`));
    if (r) toast(`${r.new} nouveau(x) fichier(s) téléchargé(s)`);
    loadPreview();
    load();
  }
  async function upload(files) {
    if (!sel?.id || !files?.length) return;
    uploading = true;
    const fd = new FormData();
    for (const f of files) fd.append('file', f, f.name);
    try {
      const r = await act(() => api(`/upload?target=source:${sel.id}`, { method: 'POST', body: fd }));
      toast(`${r.saved.length} fichier(s) déposé(s)`);
      loadPreview();
    } finally {
      uploading = false;
    }
  }
  const sample = (p) => {
    const d = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    return p.replace('AAAA', d.getFullYear()).replace('AA', String(d.getFullYear()).slice(2)).replace('MM', pad(d.getMonth() + 1)).replace('JJ', pad(d.getDate()));
  };
  const wd = (s) => DAYS[(new Date(s + 'T12:00').getDay() + 6) % 7];
</script>

{#snippet linksForm()}
          <label class="field"><span>Liens (un par ligne)</span>
            <textarea rows="4" class="mono small" bind:value={urlsText} oninput={() => (dirty = true)} placeholder={'https://exemple.com/emission.mp3\nhttps://www.youtube.com/watch?v=…\nhttps://www.youtube.com/playlist?list=…\nhttps://www.facebook.com/…/videos/…'}></textarea>
            <small>Liens directs vers un fichier audio, mais aussi <b>YouTube</b> (vidéos et playlists), <b>Facebook</b>, SoundCloud, Vimeo, Dailymotion, Mixcloud, TikTok… (plus de 1000 sites, grâce à l'outil libre yt-dlp, installé automatiquement).
              Le son est téléchargé à l'avance, gardé sur le disque, et nommé avec sa date de publication : la diffusion marche même sans Internet.
              <br />⚠ N'utilisez que des contenus que vous avez le droit de diffuser.</small>
          </label>
          {#if nLinks > 1}
            <div class="field"><span>Avec plusieurs liens</span>
              <div class="modes small-modes">
                <button class="mode" class:on={!sel.link_first} onclick={() => { sel.link_first = false; dirty = true; }}><b>Prendre dans tous</b><span class="tiny muted">pour la musique : tout est mélangé</span></button>
                <button class="mode" class:on={sel.link_first} onclick={() => { sel.link_first = true; dirty = true; }}><b>Dans l’ordre</b><span class="tiny muted">pour une émission : le 2ᵉ lien seulement si le 1ᵉʳ n’a rien, etc.</span></button>
              </div>
              {#if sel.link_first}<small>« N’a rien » = pas de publication {sel.link_max_age_days > 1 ? `des ${sel.link_max_age_days} derniers jours` : 'd’aujourd’hui'} qui corresponde aux mots-clés (réglable avec « Date de publication »), ou lien en panne.
                Si le premier lien publie plus tard, avant l’émission, c’est lui qui passe.</small>{/if}
            </div>
          {/if}
          <div class="sub">Que récupérer sur ces pages ?</div>
          <div class="small muted" style="margin-top:-6px">Une chaîne YouTube entière (ex. https://www.youtube.com/@MaChaine) : Ondaria n'y prend que les vidéos qui correspondent.</div>
          <div class="grid2">
            <label class="field"><span>Mots-clés à trouver <small>(séparés par des virgules ; vide = tout)</small></span>
              <input bind:value={sel.link_include} oninput={() => (dirty = true)} placeholder="ex. Journal, Lesona" /></label>
            <label class="field"><span>Mots-clés à exclure</span>
              <input bind:value={sel.link_exclude} oninput={() => (dirty = true)} placeholder="ex. bande-annonce, extrait" /></label>
            <label class="field"><span>Chercher dans</span>
              <select bind:value={sel.link_search_in} onchange={() => (dirty = true)}>
                <option value="title">le titre</option>
                <option value="title_desc">le titre et la description</option>
                <option value="all">le titre, la description et les tags (plus lent)</option>
              </select></label>
            <label class="field"><span>Date de publication</span>
              <select bind:value={sel.link_max_age_days} onchange={() => (dirty = true)}>
                <option value={0}>peu importe</option>
                <option value={1}>aujourd'hui seulement</option>
                <option value={2}>aujourd'hui ou hier</option>
                <option value={3}>3 derniers jours</option>
                <option value={7}>7 derniers jours</option>
                <option value={30}>30 derniers jours</option>
              </select></label>
          </div>
          <div class="field"><span>Où chercher dans la liste ?</span>
            <div class="seg wrap">
              {#each LINK_ORDERS as o}<button class:on={(sel.link_order || '') === o.id} onclick={() => { sel.link_order = o.id; dirty = true; }} title={o.desc}>{o.label}</button>{/each}
            </div>
            <small>{LINK_ORDERS.find((o) => o.id === (sel.link_order || ''))?.desc}</small>
          </div>
          {#if (sel.link_order || '') !== 'recent'}
            <label class="check small"><input type="checkbox" bind:checked={sel.link_loop} onchange={() => (dirty = true)} /> Quand toute la liste a été prise, recommencer au début <span class="tiny muted">(sinon, plus rien de nouveau)</span></label>
          {/if}
          <label class="field"><span>{(sel.link_order || '') === 'recent' ? `Vidéos récentes examinées à chaque vérification : ${sel.link_scan}` : `Vidéos prises à chaque vérification : ${Math.min(sel.link_scan, sel.rss_keep)}`}</span>
            <input type="range" min="1" max="60" bind:value={sel.link_scan} oninput={() => (dirty = true)} />
            <small>{(sel.link_order || '') === 'recent' ? 'Les vidéos déjà téléchargées ou déjà écartées ne sont pas réexaminées : la vérification reste rapide.' : `Pour une playlist, jamais plus que le nombre de fichiers gardés (${sel.rss_keep}, bloc 2) : les autres seraient effacées aussitôt.`}</small></label>
          <div class="row">
            <button onclick={testLinks} disabled={testing || !urlsText.trim()}><Icon name={testing ? 'refresh' : 'search'} size={14} /> {testing ? 'Recherche sur les pages…' : 'Tester : que trouverait Ondaria ?'}</button>
            <span class="tiny muted">Rien n'est téléchargé pendant le test.</span>
          </div>
          {#if linkTest}
            <div class="linktest">
              {#each linkTest as t}
                <div class="tiny mono muted ellipsis">{t.url}</div>
                {#if t.error}<div class="small" style="color:var(--warn)">⚠ {t.error}</div>{/if}
                {#each t.items || [] as it}
                  <div class="lt" class:take={it.take}>
                    <span class="mono tiny" style="min-width:78px">{it.date ? it.date.split('-').reverse().join('/') : '—'}</span>
                    <span class="grow ellipsis small" title={it.title}>{it.title}</span>
                    <span class="tiny" style="color:{it.take ? 'var(--ok)' : 'var(--ink-2)'}">{it.take ? '✓' : '·'} {it.reason}</span>
                  </div>
                {:else}{#if !t.error}<div class="small muted">Aucune vidéo trouvée.</div>{/if}{/each}
              {/each}
            </div>
          {/if}
{/snippet}

<div class="split">
  <div class="col">
    <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouvelle source</button>
    <div class="card-list">
      {#each sources as s (s.id)}
        <button class="item-card" class:sel={sel?.id === s.id} onclick={() => select(s)}>
          <span class="swatch" style="background:{s.color}"></span>
          <span class="grow" style="min-width:0">
            <b class="ellipsis" style="display:block">{s.name}</b>
            <span class="tiny muted">{MODES.find((m) => m.id === s.mode)?.label} · {ORIGINS.find((o) => o.id === s.origin)?.label}</span>
            {#if s.remote_status}<span class="tiny ellipsis" title={s.remote_status.message} style="display:block;color:{s.remote_status.ok ? 'var(--ok)' : 'var(--warn)'}">{s.remote_status.files} en cache · {s.remote_status.message}</span>{/if}
          </span>
        </button>
      {:else}
        <div class="empty small">Une source est un dossier « intelligent » : Ondaria sait quel fichier y prendre selon la règle choisie.</div>
      {/each}
    </div>
  </div>

  {#if sel}
    <div class="col">
      <div class="panel col">
        <div class="row">
          <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
          <input type="color" bind:value={sel.color} oninput={() => (dirty = true)} />
        </div>

        <details class="sec" bind:open={openSec[1]}>
          <summary><span class="n">1</span><b>Provenance</b><span class="sum">{secSummary(1)}</span></summary>
          <div class="sec-body">
        <div class="seg">
          {#each ORIGINS as o}<button class:on={sel.origin === o.id} onclick={() => { sel.origin = o.id; dirty = true; }}><Icon name={o.icon} size={14} /> {o.label}</button>{/each}
        </div>
        {#if sel.origin === 'folder'}
          <div class="row">
            <input class="grow mono small" bind:value={sel.folder} placeholder="Dossier…" oninput={() => (dirty = true)} />
            <button onclick={() => (picking = 'dir')}><Icon name="folder" size={14} /> Parcourir</button>
          </div>
          <label class="check small"><input type="checkbox" bind:checked={sel.recursive} onchange={() => (dirty = true)} /> Inclure les sous-dossiers
            <span class="tiny muted">— ex. 2025 / Janvier / 1. Titre.mp3 : les années, puis les mois (même écrits en lettres), puis les numéros sont pris dans l'ordre.</span></label>
          <label class="check small"><input type="checkbox" bind:checked={sel.folder_links} onchange={() => (dirty = true)} /> Si le dossier n’a rien à diffuser, chercher dans des liens
            <span class="tiny muted">— le dossier passe toujours en premier ; rien n’est téléchargé tant qu’il a ce qu’il faut.</span></label>
          {#if sel.folder_links}{@render linksForm()}{/if}
        {:else if sel.origin === 'urls'}
          {@render linksForm()}
        {:else}
          <label class="field"><span>Adresse du flux RSS</span><input class="mono small" bind:value={sel.rss_url} oninput={() => (dirty = true)} placeholder="https://…/feed.xml" /></label>
        {/if}
          </div>
        </details>

        {#if remote}
        <details class="sec" bind:open={openSec[2]}>
          <summary><span class="n">2</span><b>Récupération</b><span class="sum">{secSummary(2)}</span></summary>
          <div class="sec-body">
          {#if sel.origin !== 'rss'}
          <label class="field"><span>Fichiers gardés par lien : {sel.rss_keep}</span><input type="range" min="1" max="50" bind:value={sel.rss_keep} oninput={() => (dirty = true)} />
            <small>Au-delà, les plus anciens (déjà passés) sont effacés du cache automatiquement, et ne sont pas retéléchargés.</small></label>

          {:else}
          <label class="field"><span>Épisodes gardés en cache : {sel.rss_keep}</span><input type="range" min="1" max="30" bind:value={sel.rss_keep} oninput={() => (dirty = true)} />
            <small>Les épisodes sont renommés avec leur date de publication : le mode « Par date » fonctionne aussi avec les podcasts. Les plus anciens sont effacés du cache automatiquement.</small></label>
          {/if}
          <div class="sub">Quand vérifier ?</div>
          <div class="grid2">
            <div class="field"><span>Rythme</span>
              <div class="seg">
                <button class:on={!sel.check_every_min} onclick={() => setEvery(false)} title="Selon le réglage général (automatique par défaut : d'après le rythme de publication)">Automatique</button>
                <button class:on={sel.check_every_min > 0} onclick={() => setEvery(true)}>Toutes les…</button>
              </div>
              {#if sel.check_every_min > 0}
                <div class="row">
                  <input type="number" min="1" max="999" style="width:80px" bind:value={everyN} oninput={() => setEvery(true)} />
                  <select bind:value={everyUnit} onchange={() => setEvery(true)}>{#each UNITS as [, k, l]}<option value={k}>{l}</option>{/each}</select>
                </div>
              {:else}
                <small>Réglage général (Réglages › Bibliothèque). Une émission hebdomadaire n'est alors vérifiée que toutes les 12 h.</small>
              {/if}
            </div>
            <div class="field"><span>Seulement entre <small>(vide = toute la journée)</small></span>
              <div class="row">
                <input type="time" bind:value={sel.check_from} oninput={() => (dirty = true)} />
                <span>et</span>
                <input type="time" bind:value={sel.check_until} oninput={() => (dirty = true)} />
                {#if sel.check_from || sel.check_until}<button class="ghost small" onclick={() => { sel.check_from = ''; sel.check_until = ''; dirty = true; }}>✕</button>{/if}
              </div></div>
          </div>
          <div class="field"><span>Jours de vérification <small>(aucun coché = tous les jours)</small></span>
            <div class="row wrap" style="gap:6px">
              {#each DAYS as d, i}<button class="chip" class:on={(sel.check_days || []).includes(i + 1)} onclick={() => toggleDay(i + 1)}>{d}</button>{/each}
            </div>
            <small>Ex. émission publiée le mardi soir : cochez « Mar », vérifiez entre 18:00 et 23:00 toutes les heures, avec « une seule publication par jour ». Aucune requête les autres jours.</small></div>
          <label class="check small"><input type="checkbox" bind:checked={sel.one_per_day} onchange={() => (dirty = true)} />
            Une seule publication par jour : dès que celle d'aujourd'hui est arrivée, ne plus vérifier avant demain
            {#if sel.check_until}<span class="muted">— et prévenir si rien n'est arrivé à {sel.check_until}</span>{/if}</label>
          {#if sel.remote_next}<div class="small muted"><Icon name="clock" size={13} /> {sel.remote_next}</div>{/if}
          <div class="field"><span>Garder une copie de chaque fichier dans <small>(vide = non)</small></span>
            <div class="row">
              <input class="grow mono small" bind:value={sel.archive_dir} placeholder="ex. ~/Musique/Archives {sel.name}" oninput={() => (dirty = true)} />
              <button onclick={() => (picking = 'archive')}><Icon name="folder" size={14} /> Parcourir</button>
              {#if sel.archive_dir}<button class="ghost" onclick={() => { sel.archive_dir = ''; dirty = true; }}>✕</button>{/if}
            </div>
            <small>Le cache d'Ondaria est nettoyé automatiquement (au-delà de {sel.rss_keep} fichier(s)). Les copies faites ici sur votre ordinateur ne sont jamais effacées.</small></div>
          {#if sel.id}
          {#if sel.remote_status}
            <div class="small" style="color:{sel.remote_status.ok ? 'var(--ok)' : 'var(--warn)'}">{sel.remote_status.ok ? '✓' : '⚠'} {sel.remote_status.files} fichier(s) en cache · {sel.remote_status.message}
              <span class="tiny muted">({sel.remote_status.at.replace('T', ' ').slice(0, 16)})</span></div>
          {/if}
          <button onclick={refresh}><Icon name="download" size={14} /> Télécharger maintenant</button>
          {/if}
          </div>
        </details>
        {/if}

        <details class="sec" bind:open={openSec[3]}>
          <summary><span class="n">{remote ? 3 : 2}</span><b>Quel fichier diffuser</b><span class="sum">{secSummary(3)}</span></summary>
          <div class="sec-body">
        <div class="modes">
          {#each MODES as m}
            <button class="mode" class:on={sel.mode === m.id} onclick={() => { sel.mode = m.id; dirty = true; }}>
              <span class="row" style="gap:6px"><Icon name={m.icon} size={16} /><b>{m.label}</b></span>
              <span class="tiny muted">{m.desc}</span>
            </button>
          {/each}
        </div>

        {#if sel.mode === 'date'}
          <div class="field"><span>Ordre de la date dans le nom <small>(rien de coché = détection automatique : année-mois-jour ou jour-mois-année)</small></span>
            <div class="row wrap" style="gap:6px">
              {#each patterns as p}<button class="chip" class:on={sel.date_patterns.includes(p)} onclick={() => togglePattern(p)} title={'ex. ' + sample(p)}><span class="mono">{p}</span> <span class="tiny muted">{PATTERNS[p] || ''}</span></button>{/each}
            </div>
            <small>La date peut être n'importe où dans le nom, avec n'importe quels séparateurs, ou dans les sous-dossiers :
              « {sample('AAAA-MM-JJ')} - Journal.mp3 », « Journal du {sample('JJ.MM.AAAA')}.mp3 », « {sample('AAAAMMJJ')}_journal.mp3 », « Émission du 1er décembre 2026.mp3 », « {sample('AAAA')}/{sample('MM')}/{sample('JJ')} - journal.mp3 ».</small>
          </div>
          <label class="field"><span>Tester un nom de fichier</span>
            <input class="mono small" bind:value={testName} oninput={runTest} placeholder="collez ici le nom d'un de vos fichiers" />
            {#if testResult}
              <small style="color:{testResult.dates.length ? 'var(--ok)' : 'var(--warn)'}">
                {testResult.dates.length ? `✓ date reconnue : ${testResult.dates.map(fmtDate).join(' ou ')}` : '⚠ aucune date reconnue avec ce format : essayez un autre ordre ci-dessus'}
              </small>
            {/if}
          </label>
          <label class="field"><span>Décalage : {sel.date_offset === 0 ? 'fichier du jour même' : sel.date_offset < 0 ? `fichier d'il y a ${-sel.date_offset} jour(s) (rediffusion)` : `fichier de dans ${sel.date_offset} jour(s)`}</span>
            <input type="range" min="-7" max="7" bind:value={sel.date_offset} oninput={() => (dirty = true)} /></label>
        {/if}
        {#if ORDERED.includes(sel.mode)}
          <label class="check small"><input type="checkbox" bind:checked={sel.sequence_loop} onchange={() => (dirty = true)} /> Reprendre au premier fichier après le dernier</label>
          <small class="tiny muted">Ondaria retient le dernier fichier diffusé. Un fichier ajouté plus loin dans l'ordre sera diffusé à son tour ; un fichier ajouté avant celui déjà diffusé attendra le prochain tour.</small>
        {/if}
        {#if sel.mode === 'random'}
          <label class="check small"><input type="checkbox" bind:checked={sel.random_no_repeat} onchange={() => (dirty = true)} /> Ne rien répéter avant d'avoir tout diffusé (sinon : hasard total, jamais deux fois de suite)</label>
        {/if}
        {#if sel.mode === 'fixed'}
          <div class="row"><input class="grow small" value={basename(sel.fixed_file)} readonly placeholder="premier fichier du dossier" /><button onclick={() => (picking = 'fixed')}>Choisir</button>{#if sel.fixed_file}<button class="ghost" onclick={() => { sel.fixed_file = ''; dirty = true; }}>✕</button>{/if}</div>
        {/if}

          </div>
        </details>

        <details class="sec" bind:open={openSec[4]}>
          <summary><span class="n">{remote ? 4 : 3}</span><b>Répétitions et rangement</b><span class="sum">{secSummary(4)}</span></summary>
          <div class="sec-body">
        {#if !['date', 'fixed', 'all', 'newest'].includes(sel.mode)}
          <div class="field"><span>Passer au fichier suivant…</span>
            <div class="modes small-modes">
              {#each ADVANCE as a}
                <button class="mode" class:on={sel.advance === a.id} onclick={() => { sel.advance = a.id; dirty = true; }}><b>{a.label}</b><span class="tiny muted">{a.desc}</span></button>
              {/each}
            </div>
          </div>
          {#if sel.advance === 'every_n'}
            <label class="field"><span>Même fichier pendant {sel.advance_every} diffusion(s)</span><input type="range" min="2" max="30" bind:value={sel.advance_every} oninput={() => (dirty = true)} /></label>
          {/if}
        {/if}
        <label class="field"><span>Jouer chaque fichier {sel.repeat_each} fois d'affilée</span><input type="range" min="1" max="10" bind:value={sel.repeat_each} oninput={() => (dirty = true)} />
          <small>Ex. : un épisode le matin, rediffusé midi et soir → « Par numéro » + « Une fois par jour », avec l'émission programmée à 3 heures dans la journée.</small></label>

        <div class="grid2">
          <label class="field"><span>Type d'élément</span>
            <select bind:value={sel.kind} onchange={() => (dirty = true)}>{#each Object.entries(KIND_LABEL) as [k, l]}<option value={k}>{l}</option>{/each}</select>
          </label>
          <label class="field"><span>Catégorie dans la bibliothèque</span>
            <select bind:value={sel.category} onchange={() => (dirty = true)}>
              <option value="">Automatique : {autoCategory(cats, sel.kind)}</option>
              {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
            </select>
            <small>Tous les fichiers de la source y sont rangés, et la suivent si vous la changez.</small></label>
          {#if sel.mode === 'all'}
            <div class="field"><span>Fichiers à enchaîner</span><small>Tout le dossier, sans limite.</small></div>
          {:else}
            <label class="field"><span>Fichiers à enchaîner</span><input type="number" min="1" max="20" bind:value={sel.count} oninput={() => (dirty = true)} /></label>
          {/if}
        </div>

          </div>
        </details>

        <details class="sec" bind:open={openSec[5]}>
          <summary><span class="n">{remote ? 5 : 4}</span><b>Si aucun fichier ne correspond</b><span class="sum">{secSummary(5)}</span></summary>
          <div class="sec-body">
        <div class="modes small-modes">
          {#each MISSING as m}
            <button class="mode" class:on={sel.missing === m.id} onclick={() => { sel.missing = m.id; dirty = true; }}><b>{m.label}</b><span class="tiny muted">{m.desc}</span></button>
          {/each}
        </div>
        {#if sel.missing === 'fallback'}
          <div class="row"><input class="grow small" value={basename(sel.fallback_path)} readonly placeholder="Fichier de secours" /><button onclick={() => (picking = 'fallback')}>Choisir</button></div>
        {/if}

          </div>
        </details>

        <div class="row">
          {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
          {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
          {#if dirty}<span class="chip warn right">Non enregistré</span>{/if}
          <button class="primary" class:right={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
        </div>
      </div>

      {#if sel.id && preview}
        <div class="panel col">
          <h3 style="margin:0"><Icon name="eye" size={16} /> Aperçu : ce qui sera diffusé</h3>
          {#if dirty}<div class="small" style="color:var(--warn)">Enregistrez pour mettre l'aperçu à jour.</div>{/if}
          <div class="week-prev">
            {#each preview.week as w}
              <div class="wp" class:bad={!w.ok} class:off={w.plays === 0}>
                <span class="mono small">{wd(w.date)} {w.date.slice(8)}/{w.date.slice(5, 7)}</span>
                <span class="grow wp-files small" title={w.files.join('\n')}>
                  {#each group(w.files) as g}<span class="ellipsis">{basename(g.f)}{#if g.n > 1} <b class="tiny">×{g.n}</b>{/if}</span>{:else}—{/each}
                </span>
                <span class="tiny wp-why" style="color:{w.ok ? 'var(--ok)' : 'var(--warn)'}">
                  {#if w.plays === 0}pas programmée ce jour{:else}{w.ok ? '✓' : '⚠'} {w.reason}{#if w.plays > 1} · {w.plays} diffusions{/if}{/if}</span>
              </div>
            {/each}
          </div>
          <div class="tiny muted">{preview.week[0]?.scheduled ? 'Simulation selon les heures de vos émissions : les épisodes avancent comme ils avanceront à l’antenne.' : 'Simulation à raison d’une diffusion par jour (source utilisée dans une horloge ou pas encore programmée).'}</div>
          <div
            class="drop" class:over={dragOver} role="region" aria-label="Déposer des fichiers"
            ondragover={(e) => { e.preventDefault(); dragOver = true; }} ondragleave={() => (dragOver = false)}
            ondrop={(e) => { e.preventDefault(); dragOver = false; upload(e.dataTransfer.files); }}>
            <Icon name="upload" size={22} />
            <div><b>{uploading ? 'Envoi en cours…' : 'Déposez ici l’émission de demain'}</b>
              <div class="tiny muted">Même depuis votre téléphone, à distance. Les fichiers vont dans : <span class="mono">{preview.dir}</span></div></div>
            <label class="btn right">Parcourir<input type="file" multiple accept="audio/*" hidden onchange={(e) => upload(e.currentTarget.files)} /></label>
          </div>
          <div class="row wrap">
            {#if onRadioComputer()}<button class="small" onclick={() => openDir(preview.dir)}><Icon name="folder" size={13} /> Ouvrir le dossier</button>{/if}
            {#if sel.origin !== 'folder' && preview.files.length}<button class="small" onclick={() => (savingCopy = true)} title="Copier les fichiers téléchargés sur l'ordinateur : ils ne seront pas effacés"><Icon name="save" size={13} /> Garder une copie…</button>{/if}
          </div>
          <details><summary class="small muted">{preview.files.length} fichier(s) dans le dossier</summary>
            <div class="mono tiny files">{#each preview.files as f, i}<div class="row" style="gap:8px">{#if sel.mode === 'date'}<span style="min-width:78px;color:{preview.dates[i] ? 'var(--ok)' : 'var(--warn)'}">{preview.dates[i] ? fmtDate(preview.dates[i]) : 'sans date'}</span>{/if}<span>{f}</span></div>{/each}</div>
          </details>
          {#if preview.backup?.length}
            <details><summary class="small muted">{preview.backup.length} fichier(s) pris dans les liens de secours</summary>
              <div class="mono tiny files">{#each preview.backup as f}<div>{f}</div>{/each}</div>
            </details>
          {/if}
        </div>
      {/if}
    </div>
  {:else}
    <div class="empty">Sélectionnez ou créez une source</div>
  {/if}
</div>

{#if picking === 'dir'}<FilePicker mode="dir" start={sel.folder} onclose={() => (picking = null)} onpick={(p) => { sel.folder = p; picking = null; dirty = true; }} />{/if}
{#if picking === 'archive'}<FilePicker mode="dir" start={sel.archive_dir || saveDir.get()} onclose={() => (picking = null)} onpick={(p) => { sel.archive_dir = p; saveDir.set(p); picking = null; dirty = true; }} />{/if}
{#if savingCopy}<FilePicker mode="dir" title="Garder une copie dans…" start={sel.archive_dir || saveDir.get()} onclose={() => (savingCopy = false)} onpick={copyAll} />{/if}
{#if picking === 'fixed'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.fixed_file = p; picking = null; dirty = true; }} />{/if}
{#if picking === 'fallback'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.fallback_path = p; picking = null; dirty = true; }} />{/if}

<style>
  .sec { border: 1px solid var(--line); border-radius: var(--radius); background: var(--bg); }
  .sec[open] { background: transparent; }
  .sec > summary { display: flex; align-items: center; gap: 10px; padding: 10px 12px; cursor: pointer; list-style: none; user-select: none; }
  .sec > summary::-webkit-details-marker { display: none; }
  .sec > summary::after { content: '▸'; margin-left: 8px; color: var(--ink-2); transition: transform .15s; }
  .sec[open] > summary::after { transform: rotate(90deg); }
  .sec[open] > summary { border-bottom: 1px solid var(--line); }
  .sec .n { display: inline-grid; place-items: center; width: 22px; height: 22px; border-radius: 50%; background: rgba(var(--accent-rgb), .15); color: var(--accent); font-size: .75rem; font-weight: 700; flex: none; }
  .sec .sum { margin-left: auto; color: var(--ink-2); font-size: .8rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .sec-body { display: flex; flex-direction: column; gap: 10px; padding: 12px; }
  .sub { font-size: .72rem; font-weight: 700; letter-spacing: .06em; text-transform: uppercase; color: var(--ink-2); margin-top: 4px; }
  .seg.wrap { flex-wrap: wrap; }
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .title-input:hover, .title-input:focus { border-color: var(--line); }
  .modes { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 8px; }
  .mode { flex-direction: column; align-items: flex-start; gap: 4px; white-space: normal; text-align: left; padding: 10px 12px; }
  .mode.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
  .mode.on :global(svg) { color: var(--accent); }
  .week-prev { display: flex; flex-direction: column; gap: 4px; }
  .wp { display: flex; gap: 10px; align-items: center; padding: 6px 10px; border-radius: 6px; background: var(--bg); border-left: 3px solid var(--ok); }
  .wp.bad { border-left-color: var(--warn); }
  .wp-files { display: flex; flex-direction: column; min-width: 0; max-height: 7.5em; overflow-y: auto; }
  .wp-why { flex: 0 1 auto; max-width: 38%; text-align: right; }
  .wp > .mono { flex: none; }
  .files > div { white-space: nowrap; }
  .linktest { display: flex; flex-direction: column; gap: 3px; max-height: 300px; overflow: auto; padding: 8px; border: 1px solid var(--line); border-radius: 8px; }
  .lt { display: flex; gap: 8px; align-items: center; opacity: .65; min-width: 0; }
  .lt.take { opacity: 1; }
  .wp.off { opacity: .5; border-left-color: var(--line); }
  .drop { display: flex; align-items: center; gap: 14px; padding: 16px; border: 2px dashed var(--line); border-radius: var(--radius); transition: .15s; }
  .drop.over { border-color: var(--accent); background: rgba(var(--accent-rgb), .08); }
  .files { max-height: 200px; overflow: auto; margin-top: 6px; color: var(--ink-2); }
</style>
