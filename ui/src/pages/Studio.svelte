<script>
  // Studio voix : jingles, promos, messages et annonces fabriqués à partir d'un
  // texte, posés sur un fond musical généré ; annonces express à l'antenne ;
  // catalogue des voix ; outils embarqués.
  import { onMount } from 'svelte';
  import { docs, get, post, del, act, toast, getToken, session, duplicateDoc } from '../lib/api.svelte.js';
  import { PALETTE, KIND_LABEL, basename, clone, autoCategory } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';
  import Modal from '../components/Modal.svelte';
  import { preview } from '../lib/cue.svelte.js';

  const fromHash = () => new URLSearchParams(location.hash.split('?')[1] || '').get('t');
  let tab = $state(fromHash() || 'creations');
  const TABS = [
    { id: 'creations', label: 'Créations', icon: 'sparkle', desc: 'Jingles, promos, messages, dédicaces… : un texte, une voix, un fond musical. Le résultat va dans la bibliothèque.' },
    { id: 'express', label: 'Annonce express', icon: 'mic', desc: 'Tapez, et la voix le dit à l’antenne tout de suite : par-dessus la musique, maintenant, ou après le titre.' },
    { id: 'voix', label: 'Voix', icon: 'wave', desc: 'Des centaines de voix, dont le malgache, hors ligne. Installez celles qui vous plaisent : les nouvelles publiées apparaissent ici toutes seules.' },
    { id: 'outils', label: 'Outils embarqués', icon: 'tool', desc: 'Ondaria apporte ses propres outils, à jour, sans rien installer sur l’ordinateur (ni Python, ni pip).' },
  ];
  const cur = $derived(TABS.find((t) => t.id === tab));
  const isAdmin = $derived(session.me?.role === 'admin');

  let meta = $state(null);
  let categories = $state([]);
  async function loadMeta() {
    meta = await get('/studio/meta').catch(() => null);
  }

  // ---------------------------------------------------------------- Lecture
  let audioSrc = $state('');
  let audioEl = $state(null);
  const fileUrl = (p) => `/api/studio/fichier?path=${encodeURIComponent(p)}&token=${encodeURIComponent(getToken())}&t=${Date.now()}`;
  // Écoute d'un essai : carte de pré-écoute si possible, jamais à l'antenne sans prévenir
  async function play(p) {
    const where = await preview(p);
    if (where !== 'browser') { audioSrc = ''; return; }
    audioSrc = fileUrl(p);
    setTimeout(() => audioEl?.play().catch(() => {}), 50);
  }
  let busy = $state('');
  async function listen(what, extra = {}) {
    busy = what || 'voix';
    try {
      const r = await act(() => post('/studio/apercu', { what, ...extra }));
      if (r?.path) play(r.path);
    } finally {
      busy = '';
    }
  }

  // ---------------------------------------------------------------- Créations
  let list = $state([]);
  let sel = $state(null);
  let dirty = $state(false);
  let picking = $state(null); // 'bed' | 'fx_start' | 'fx_end'
  let textEl = $state(null);
  const VARS = [
    ['{station}', 'nom de la station'], ['{slogan}', 'slogan'], ['{site}', 'site web'], ['{date}', 'mardi 1er décembre 2026'],
    ['{jour}', 'jour'], ['{demain}', 'demain'], ['{mois}', 'mois'], ['{annee}', 'année'], ['{heure}', 'heure du rendu'],
  ];
  const TEMPLATES = [
    { name: 'Jingle de station', kind: 'jingle', text: '{station}. {slogan}.', mix: { bed: 'synth:pop', fx_start: 'whoosh', fx_end: 'signature', pre_s: 0.6, post_s: 1.5 } },
    { name: 'Identification', kind: 'jingle', text: 'Vous écoutez {station}.', mix: { bed: '', fx_start: 'signature', fx_end: '', pre_s: 0, post_s: 0 } },
    { name: 'Promo d’émission', kind: 'spot', text: 'Ne manquez pas votre émission, chaque samedi à 10 heures, sur {station}.', mix: { bed: 'synth:epique', fx_start: 'montee', fx_end: 'impact', pre_s: 2.5, post_s: 2.5 } },
    { name: 'Le journal', kind: 'jingle', text: '{station}, le journal. Nous sommes le {date}.', daily: true, mix: { bed: 'synth:info', fx_start: 'carillon', fx_end: '', pre_s: 2, post_s: 1.5 } },
    { name: 'Message d’intérêt public', kind: 'spot', text: 'Information importante : …', mix: { bed: 'synth:douce', fx_start: 'ding', fx_end: '', pre_s: 1.5, post_s: 2 } },
    { name: 'Dédicace / fête', kind: 'voice', text: 'Joyeux anniversaire à …, de la part de toute l’équipe de {station} !', mix: { bed: 'synth:afro', fx_start: 'signature', fx_end: '', pre_s: 1.5, post_s: 3 } },
    { name: 'Bonne nuit', kind: 'jingle', text: 'Il est l’heure de se dire bonne nuit. {station} vous accompagne jusqu’au matin.', mix: { bed: 'synth:chill', fx_start: '', fx_end: 'ding', pre_s: 2, post_s: 3 } },
    { name: 'Louange', kind: 'jingle', text: '{station}, la radio qui vous élève.', mix: { bed: 'synth:gospel', fx_start: '', fx_end: '', pre_s: 2, post_s: 3 } },
  ];
  const DEFAULT_MIX = { bed: 'synth:pop', bed_variation: 0, bed_db: -3, duck_db: -15, pre_s: 1.5, post_s: 2, fx_start: 'whoosh', fx_end: '', voice_db: 0 };

  async function loadList() {
    list = await docs.list('creations');
  }
  function select(c) {
    sel = clone(c);
    sel.mix = { ...DEFAULT_MIX, ...(sel.mix || {}) };
    sel.voice = { voice: '', speaker: null, speed: 1, pause: 0.3, ...(sel.voice || {}) };
    dirty = false;
  }
  function create(t) {
    select({ name: t?.name || 'Nouvelle création', color: PALETTE[list.length % PALETTE.length], text: t?.text || '', kind: t?.kind || 'jingle', category: '', daily: !!t?.daily, mix: { ...DEFAULT_MIX, ...(t?.mix || {}) }, voice: {} });
    dirty = true;
  }
  const mark = () => (dirty = true);
  function insertVar(v) {
    const el = textEl;
    const a = el?.selectionStart ?? sel.text.length, b = el?.selectionEnd ?? a;
    sel.text = sel.text.slice(0, a) + v + sel.text.slice(b);
    mark();
    setTimeout(() => { el?.focus(); el?.setSelectionRange(a + v.length, a + v.length); });
  }
  async function saveSel() {
    const { remote_status, ...data } = sel;
    sel = await act(() => docs.save('creations', data));
    sel.mix = { ...DEFAULT_MIX, ...(sel.mix || {}) };
    dirty = false;
    await loadList();
  }
  let rendering = $state(false);
  async function render() {
    rendering = true;
    try {
      if (dirty || !sel.id) await saveSel();
      const r = await act(() => post(`/studio/rendre/${sel.id}`), 'Fabriqué : disponible dans la bibliothèque');
      if (r) { select(r); await loadList(); play(r.file); }
    } finally {
      rendering = false;
    }
  }
  async function trial() {
    busy = 'essai';
    try {
      const r = await act(() => post('/studio/apercu', { text: sel.text, voice: sel.voice, mix: sel.mix }));
      if (r?.path) play(r.path);
    } finally {
      busy = '';
    }
  }
  async function duplicate() {
    const c = await act(() => duplicateDoc('creations', sel, (x) => { x.file = ''; x.rendered_at = ''; x.duration = 0; x.spoken = ''; }), 'Copie créée : modifiez le texte puis fabriquez');
    await loadList();
    select(c);
  }
  // ---------------------------------------------------------------- Suppression et ménage
  let delAsk = $state(null); // { items: [création], refs: { id: [où] } }
  let picked = $state(new Set());
  let picking2 = $state(false); // mode sélection de la liste
  let usage = $state([]);
  const fmtSize = (b) => (b >= 1e9 ? (b / 1e9).toFixed(1) + ' Go' : b >= 1e6 ? (b / 1e6).toFixed(1) + ' Mo' : Math.round(b / 1e3) + ' Ko');
  const usedTotal = $derived(usage.reduce((a, u) => a + u.bytes, 0));
  async function loadUsage() {
    usage = await get('/studio/espace').catch(() => []);
  }
  async function askDelete(items) {
    const refs = {};
    for (const c of items) {
      if (!c.id) continue;
      const r = await get(`/studio/creation/${c.id}/references`).catch(() => ({ references: [] }));
      if (r.references.length) refs[c.id] = r.references;
    }
    delAsk = { items, refs };
  }
  const removeSel = () => askDelete([sel]);
  async function doDelete(withFile) {
    let freed = 0;
    for (const c of delAsk.items) {
      const r = await act(() => post(`/studio/creation/${c.id}/supprimer`, { with_file: withFile }));
      freed += r?.bytes || 0;
    }
    toast(`${delAsk.items.length} création(s) supprimée(s)${freed ? ` · ${fmtSize(freed)} libérés` : ''}`);
    if (delAsk.items.some((c) => c.id === sel?.id)) sel = null;
    delAsk = null;
    picked = new Set();
    picking2 = false;
    loadList();
    loadUsage();
  }
  async function cleanUp(u) {
    if (!confirm(`Vider « ${u.label} » (${u.count} fichier(s), ${fmtSize(u.bytes)}) ?`)) return;
    const r = await act(() => post(`/studio/menage/${u.id}`));
    if (r) toast(`${r.count} fichier(s) effacé(s) · ${fmtSize(r.bytes)} libérés`);
    loadUsage();
  }
  const togglePick = (c) => { const s = new Set(picked); s.has(c.id) ? s.delete(c.id) : s.add(c.id); picked = s; };
  async function toAir(mode) {
    if (!sel.file) return;
    await act(() => post('/player/play', { path: sel.file, mode }), mode === 'now' ? 'À l’antenne' : 'Ajouté juste après le titre en cours');
  }
  const bedKind = (b) => (!b ? 'none' : b.startsWith('synth:') ? 'synth' : 'file');
  const speakersOf = (key) => meta?.voices.find((v) => v.key === (key || meta?.default_voice))?.speakers || [];

  // ---------------------------------------------------------------- Express
  const exStore = { get: () => { try { return JSON.parse(localStorage.getItem('ondaria.express') || '[]'); } catch { return []; } }, set: (v) => { try { localStorage.setItem('ondaria.express', JSON.stringify(v)); } catch {} } };
  let ex = $state({ text: '', voice: { voice: '', speaker: null, speed: 1, pause: 0.3 }, dress: 'ding', duck_db: -14 });
  let exHistory = $state(exStore.get());
  let exBusy = $state(false);
  const DRESS = [
    { id: '', label: 'Voix seule' },
    { id: 'ding', label: 'Ding-dong avant' },
    { id: 'carillon', label: 'Carillon info' },
    { id: 'bip', label: 'Bips' },
    { id: 'bed:douce', label: 'Fond doux' },
    { id: 'bed:info', label: 'Fond info' },
  ];
  const QUICK = [
    'Petit rappel : {station} est aussi en écoute sur Internet, sur {site}.',
    'Nous sommes le {date}. Merci d’être à l’écoute de {station}.',
    'Information trafic : …',
    'Avis de recherche : …',
    'Coupure de courant prévue dans le quartier de … demain de … à …',
    'Restez avec nous, la suite arrive tout de suite sur {station}.',
  ];
  async function express(mode) {
    if (!ex.text.trim()) return toast('Écrivez d’abord le texte', 'warn');
    const mix = { ...DEFAULT_MIX, bed: '', fx_start: '', fx_end: '', pre_s: 0.8, post_s: 1.2 };
    if (ex.dress.startsWith('bed:')) mix.bed = 'synth:' + ex.dress.slice(4);
    else mix.fx_start = ex.dress;
    exBusy = true;
    try {
      await act(() => post('/studio/express', { text: ex.text, voice: ex.voice, mix, mode, duck_db: ex.duck_db }), mode === 'overlay' ? 'À l’antenne, par-dessus la musique' : mode === 'now' ? 'À l’antenne' : 'Passera juste après le titre en cours');
      exHistory = [ex.text, ...exHistory.filter((t) => t !== ex.text)].slice(0, 12);
      exStore.set(exHistory);
    } finally {
      exBusy = false;
    }
  }

  // ---------------------------------------------------------------- Voix
  let catalogue = $state(null);
  let catErr = $state('');
  let lang = $state('fr');
  let q = $state('');
  let installing = $state('');
  let catBusy = $state(false);
  let onlyFree = $state(false);
  const MAX_SHOWN = 150; // (plus de 1300 voix : la page resterait figée)
  async function loadCatalogue(maj = false) {
    catErr = '';
    catBusy = true;
    const c = await get('/voix' + (maj ? '?maj=true' : '')).catch((e) => { catErr = e.message; return null; });
    catBusy = false;
    if (c) catalogue = c;
  }
  const family = (v) => v.code.split(/[_-]/)[0];
  const names = new Intl.DisplayNames(['fr'], { type: 'language', fallback: 'none' });
  const langs = $derived.by(() => {
    const m = new Map();
    for (const v of catalogue || []) {
      const c = family(v);
      let n = '';
      try { n = names.of(c); } catch {}
      if (!m.has(c)) m.set(c, { c, n: c === 'multi' ? 'plusieurs langues' : n || v.language, k: 0 });
      m.get(c).k++;
    }
    const top = ['mg', 'fr', 'en', 'multi'];
    const rank = (c) => (top.includes(c) ? top.indexOf(c) : top.length);
    return [...m.values()].sort((a, b) => rank(a.c) - rank(b.c) || a.n.localeCompare(b.n));
  });
  const fresh = $derived((catalogue || []).filter((v) => v.is_new));
  const shown = $derived((catalogue || []).filter((v) => (!lang || (lang === '*new' ? v.is_new : family(v) === lang)) && (!onlyFree || !v.non_commercial) && (!q || (v.key + v.label + v.language).toLowerCase().includes(q.toLowerCase()))));
  async function installVoice(v) {
    installing = v.key;
    try {
      await act(() => post(`/voix/${v.key}`), `Voix ${v.label || v.key} installée`);
      v.installed = true;
      loadMeta();
    } finally {
      installing = '';
    }
  }
  async function removeVoice(v) {
    if (!confirm(`Supprimer la voix ${v.label || v.key} ?`)) return;
    await act(() => del(`/voix/${v.key}`));
    v.installed = false;
    loadMeta();
  }
  const SAMPLE = { mg: 'Miarahaba anao, mihaino ny {station} ianao.', multi: 'Bonjour, vous écoutez {station}. Bonne écoute !', fr: 'Bonjour, vous écoutez {station}. Bonne écoute !', en: 'Hello, you are listening to {station}. Enjoy!', es: 'Hola, estás escuchando {station}.', de: 'Hallo, Sie hören {station}.', it: 'Ciao, state ascoltando {station}.', pt: 'Olá, você está ouvindo {station}.', sw: 'Habari, unasikiliza {station}.' };
  async function sampleVoice(v, speaker) {
    if (!v.installed) await installVoice(v);
    if (!v.installed) return;
    await listen('', { text: SAMPLE[family(v)] || SAMPLE.en, voice: { voice: v.key, speaker, speed: 1, pause: 0.3 } });
  }

  // ---------------------------------------------------------------- Outils
  let tools = $state([]);
  let toolBusy = $state('');
  async function loadTools() {
    tools = await get('/outils').catch(() => []);
  }
  async function installTool(t) {
    toolBusy = t.id;
    try {
      await act(() => post(`/outils/${t.id}`), `${t.name} ${t.installed ? 'mis à jour' : 'installé'}`);
    } finally {
      toolBusy = '';
      loadTools();
      loadMeta();
    }
  }
  // Dossier des voix : partageable avec d'autres programmes (Orbit…)
  let vdir = $state(null);
  let vdirInput = $state('');
  let vdirMsg = $state('');
  async function loadVoicesDir() {
    vdir = await get('/voix-dossier').catch(() => null);
  }
  async function setVoicesDir(path, move) {
    if (!path && !confirm('Revenir au dossier des voix d’Ondaria ? Les voix du dossier choisi restent où elles sont.')) return;
    toolBusy = 'voix-dossier';
    vdirMsg = move ? 'Déplacement…' : '';
    try {
      const r = await act(() => post('/voix-dossier', { path, move }));
      vdir = r;
      const rep = r.report || {};
      const bits = [];
      if (rep.moved) bits.push(`${rep.moved} fichier(s) déplacé(s)`);
      if (rep.deduplicated) bits.push(`${rep.deduplicated} doublon(s) supprimé(s), ${Math.round(rep.saved_bytes / 1e6)} Mo libérés`);
      if (rep.conflicts?.length) bits.push(`laissés en place (contenu différent) : ${rep.conflicts.join(', ')}`);
      vdirMsg = bits.join(' · ') || 'Dossier enregistré.';
      vdirInput = '';
    } catch { vdirMsg = ''; } finally {
      toolBusy = '';
      loadTools();
      loadMeta();
    }
  }
  async function removeTool(t) {
    if (!confirm(`Supprimer ${t.name} ? (il sera retéléchargé au besoin)`)) return;
    await act(() => del(`/outils/${t.id}`));
    loadTools();
  }

  onMount(() => {
    loadMeta();
    loadList();
    docs.list('categories').then((c) => (categories = c)).catch(() => {});
    const h = () => { const t = fromHash(); if (t) tab = t; };
    window.addEventListener('hashchange', h);
    return () => window.removeEventListener('hashchange', h);
  });
  $effect(() => {
    if (tab === 'voix' && !catalogue && !catBusy && !catErr) loadCatalogue();
    if (tab === 'outils') { loadTools(); loadVoicesDir(); }
  });
</script>

{#snippet voicePicker(v, onchange)}
  <div class="grid2">
    <label class="field"><span>Voix</span>
      <select bind:value={v.voice} onchange={() => { v.speaker = null; onchange?.(); }}>
        <option value="">Française par défaut (Siwis)</option>
        {#each meta?.voices || [] as x}{#if x.key !== meta.default_voice}<option value={x.key}>{x.label || x.key}</option>{/if}{/each}
      </select>
      <small><button class="linkish" onclick={() => (tab = 'voix')}>+ d’autres voix…</button></small>
    </label>
    {#if speakersOf(v.voice).length > 1}
      <label class="field"><span>Locuteur</span>
        <select bind:value={v.speaker} onchange={() => onchange?.()}>{#each speakersOf(v.voice) as [n, id]}<option value={id}>{n}</option>{/each}</select>
      </label>
    {/if}
    <label class="field"><span>Vitesse : {Math.round((v.speed || 1) * 100)} %</span><input type="range" min="0.6" max="1.6" step="0.05" bind:value={v.speed} oninput={() => onchange?.()} /></label>
  </div>
{/snippet}

<div class="page">
  <div class="page-head">
    <div><h1>Studio voix</h1><p>{cur.desc}</p></div>
  </div>
  <div class="tabs">
    {#each TABS as t}<button class:on={tab === t.id} onclick={() => (tab = t.id)}><Icon name={t.icon} size={15} /> {t.label}</button>{/each}
  </div>

  {#if meta && !meta.piper && tab !== 'outils'}
    <div class="panel row small notice"><Icon name="warn" size={16} /> La voix de synthèse s’installe toute seule au premier usage (≈ 25 Mo + 60 Mo par voix, une seule fois).
      <button class="small right" onclick={() => (tab = 'outils')}>Voir les outils</button></div>
  {/if}

  {#if tab === 'creations'}
    <div class="split">
      <div class="col">
        <button class="primary" onclick={() => create()}><Icon name="plus" size={15} /> Nouvelle création</button>
        <div class="card-list">
          {#if list.length}
            <div class="row small">
              {#if picking2}
                <button class="small" onclick={() => (picked = picked.size === list.length ? new Set() : new Set(list.map((c) => c.id)))}>{picked.size === list.length ? 'Aucune' : 'Toutes'}</button>
                <button class="small danger" disabled={!picked.size} onclick={() => askDelete(list.filter((c) => picked.has(c.id)))}><Icon name="trash" size={13} /> Supprimer ({picked.size})</button>
                <button class="small ghost right" onclick={() => { picking2 = false; picked = new Set(); }}>Terminer</button>
              {:else}
                <span class="muted grow">{list.length} création(s)</span>
                <button class="small ghost" onclick={() => (picking2 = true)}>Sélectionner…</button>
              {/if}
            </div>
          {/if}
          {#each list as c (c.id)}
            <button class="item-card" class:sel={picking2 ? picked.has(c.id) : sel?.id === c.id} onclick={() => (picking2 ? togglePick(c) : select(c))}>
              {#if picking2}<input type="checkbox" checked={picked.has(c.id)} tabindex="-1" style="pointer-events:none" />{/if}
              <span class="swatch" style="background:{c.color}"></span>
              <span class="grow" style="min-width:0">
                <b class="ellipsis" style="display:block">{c.name}</b>
                <span class="tiny muted ellipsis" style="display:block">{c.text || '—'}</span>
                <span class="tiny" style="color:{c.file ? 'var(--ok)' : 'var(--warn)'}">{c.file ? `✓ ${c.duration.toFixed(1)} s` : 'pas encore fabriqué'}{c.daily ? ' · refait chaque jour' : ''}</span>
              </span>
            </button>
          {/each}
        </div>
        <div class="label">Partir d’un modèle</div>
        <div class="tpls">
          {#each TEMPLATES as t}<button class="small" onclick={() => create(t)}>{t.name}</button>{/each}
        </div>
        <details class="usage" ontoggle={(e) => e.currentTarget.open && loadUsage()}>
          <summary class="small"><Icon name="folder" size={13} /> Espace utilisé{usage.length ? ` : ${fmtSize(usedTotal)}` : ''}</summary>
          {#each usage as u}
            <div class="urow">
              <div class="grow" style="min-width:0"><b class="small">{u.label}</b> <span class="tiny muted">· {u.count} · {fmtSize(u.bytes)}</span>
                <div class="tiny muted">{u.desc}</div></div>
              {#if u.clean && u.count}<button class="small" onclick={() => cleanUp(u)}>Vider</button>{/if}
            </div>
          {/each}
        </details>
      </div>

      {#if sel}
        <div class="col">
          <div class="panel col">
            <div class="row">
              <input class="title-input grow" bind:value={sel.name} oninput={mark} />
              <input type="color" bind:value={sel.color} oninput={mark} />
            </div>

            <label class="field"><span>Texte dit par la voix <small>(vide = musique et effets seuls)</small></span>
              <textarea rows="3" bind:this={textEl} bind:value={sel.text} oninput={mark} placeholder="Vous écoutez {'{station}'}…"></textarea>
            </label>
            <div class="row wrap vars">
              {#each VARS as [v, d]}<button class="chip small" title={d} onclick={() => insertVar(v)}>{v}</button>{/each}
            </div>
            {@render voicePicker(sel.voice, mark)}

            <div class="label">Fond musical</div>
            <div class="seg">
              <button class:on={bedKind(sel.mix.bed) === 'none'} onclick={() => { sel.mix.bed = ''; mark(); }}>Aucun</button>
              <button class:on={bedKind(sel.mix.bed) === 'synth'} onclick={() => { sel.mix.bed = 'synth:pop'; mark(); }}><Icon name="sparkle" size={13} /> Musique générée</button>
              <button class:on={bedKind(sel.mix.bed) === 'file'} onclick={() => (picking = 'bed')}><Icon name="music" size={13} /> Un de mes fichiers</button>
            </div>
            {#if bedKind(sel.mix.bed) === 'synth'}
              <div class="styles">
                {#each meta?.styles || [] as st}
                  <div class="style" class:on={sel.mix.bed === 'synth:' + st.id}>
                    <button class="pick" onclick={() => { sel.mix.bed = 'synth:' + st.id; mark(); }}><b>{st.label}</b><span class="tiny muted">{st.desc}</span></button>
                    <button class="ghost icon" title="Écouter" disabled={!!busy} onclick={() => listen('synth:' + st.id, { variation: sel.mix.bed_variation })}><Icon name={busy === 'synth:' + st.id ? 'refresh' : 'play'} size={14} /></button>
                  </div>
                {/each}
              </div>
              <div class="row small">
                <span class="muted">Variante n° {sel.mix.bed_variation + 1} (autre tonalité, autres motifs)</span>
                <button class="small" onclick={() => { sel.mix.bed_variation = (sel.mix.bed_variation + 1) % 64; mark(); listen(sel.mix.bed, { variation: sel.mix.bed_variation }); }}>🎲 Autre variante</button>
              </div>
              <div class="tiny muted">Musique composée par Ondaria au moment du rendu : libre de droits, utilisable sans déclaration.</div>
            {:else if bedKind(sel.mix.bed) === 'file'}
              <div class="row"><span class="mono small grow ellipsis">{sel.mix.bed}</span><button class="small" onclick={() => (picking = 'bed')}>Changer</button></div>
            {/if}
            {#if sel.mix.bed}
              <div class="grid2">
                <label class="field"><span>Musique seule avant la voix : {sel.mix.pre_s} s</span><input type="range" min="0" max="10" step="0.5" bind:value={sel.mix.pre_s} oninput={mark} /></label>
                <label class="field"><span>Musique après la voix : {sel.mix.post_s} s</span><input type="range" min="0.5" max="15" step="0.5" bind:value={sel.mix.post_s} oninput={mark} /></label>
                <label class="field"><span>Volume de la musique : {sel.mix.bed_db} dB</span><input type="range" min="-20" max="0" bind:value={sel.mix.bed_db} oninput={mark} /></label>
                <label class="field"><span>Sous la voix : {sel.mix.duck_db} dB</span><input type="range" min="-36" max="-3" bind:value={sel.mix.duck_db} oninput={mark} /></label>
              </div>
            {/if}

            <div class="label">Effets</div>
            <div class="grid2">
              {#each [['fx_start', 'Au début'], ['fx_end', 'À la fin']] as [k, l]}
                <label class="field"><span>{l}</span>
                  <div class="row">
                    <select class="grow" value={sel.mix[k].includes('/') || sel.mix[k].includes('\\') ? '__file' : sel.mix[k]} onchange={(e) => { const v = e.currentTarget.value; if (v === '__file') picking = k; else { sel.mix[k] = v; mark(); } }}>
                      <option value="">Aucun</option>
                      {#each meta?.effects || [] as fx}<option value={fx.id}>{fx.label}</option>{/each}
                      <option value="__file">{sel.mix[k].includes('/') || sel.mix[k].includes('\\') ? basename(sel.mix[k]) : 'Un de mes fichiers…'}</option>
                    </select>
                    {#if sel.mix[k] && !sel.mix[k].includes('/')}<button class="ghost icon" title="Écouter" onclick={() => listen('fx:' + sel.mix[k])}><Icon name="play" size={14} /></button>{/if}
                  </div>
                </label>
              {/each}
            </div>

            <div class="label">Dans la bibliothèque</div>
            <div class="grid2">
              <label class="field"><span>Type</span>
                <select bind:value={sel.kind} onchange={mark}>{#each Object.entries(KIND_LABEL) as [k, l]}<option value={k}>{l}</option>{/each}</select></label>
              <label class="field"><span>Catégorie</span>
                <select bind:value={sel.category} onchange={mark}><option value="">Automatique : {autoCategory(categories, sel.kind)}</option>{#each categories as c}<option value={c.name}>{c.name}</option>{/each}</select></label>
            </div>
            <label class="check small"><input type="checkbox" bind:checked={sel.daily} onchange={mark} /> Refaire chaque jour (pour les textes avec {'{date}'}, {'{jour}'}…)</label>

            <div class="row wrap">
              {#if sel.id}<button class="danger" onclick={removeSel}><Icon name="trash" size={14} /></button>{/if}
              {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
              {#if dirty}<span class="chip warn">Non enregistré</span>{/if}
              <button class="right" onclick={trial} disabled={!!busy || rendering}><Icon name={busy === 'essai' ? 'refresh' : 'play'} size={14} /> {busy === 'essai' ? 'Préparation…' : 'Écouter un essai'}</button>
              <button class="primary" onclick={render} disabled={rendering}><Icon name={rendering ? 'refresh' : 'check'} size={15} /> {rendering ? 'Fabrication…' : 'Enregistrer et fabriquer'}</button>
            </div>
          </div>

          {#if sel.file}
            <div class="panel col">
              <div class="row">
                <Icon name="music" size={16} />
                <b class="grow">Résultat · {sel.duration.toFixed(1)} s</b>
                <button class="small" onclick={() => play(sel.file)}><Icon name="play" size={13} /> Écouter</button>
                <button class="small" onclick={() => toAir('next')}><Icon name="next" size={13} /> Après le titre</button>
                <button class="small" onclick={() => toAir('now')}><Icon name="onair" size={13} /> Maintenant</button>
              </div>
              {#if sel.spoken}<div class="small muted">« {sel.spoken} »</div>{/if}
              <div class="tiny muted">Fabriqué le {sel.rendered_at.replace('T', ' à ').slice(0, 19)} · <span class="mono">{sel.file}</span>
                <br />À utiliser dans les horloges, les automatisations ou le cartwall, comme n'importe quel fichier.</div>
            </div>
          {/if}
        </div>
      {:else}
        <div class="empty">Créez un jingle, une promo, un message… ou partez d’un modèle.</div>
      {/if}
    </div>

  {:else if tab === 'express'}
    <div class="grid2" style="align-items:start">
      <div class="panel col">
        <label class="field"><span>Ce que la voix va dire</span>
          <textarea rows="5" bind:value={ex.text} placeholder="Tapez votre annonce…" onkeydown={(e) => { if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) express('overlay'); }}></textarea>
          <small>Ctrl+Entrée : à l’antenne par-dessus la musique. Variables : {'{station}'}, {'{date}'}, {'{heure}'}…</small>
        </label>
        {@render voicePicker(ex.voice)}
        <div class="field"><span>Habillage</span>
          <div class="row wrap" style="gap:6px">{#each DRESS as d}<button class="chip" class:on={ex.dress === d.id} onclick={() => (ex.dress = d.id)}>{d.label}</button>{/each}</div>
        </div>
        <label class="field"><span>Musique baissée de {Math.abs(ex.duck_db)} dB pendant l’annonce (par-dessus)</span><input type="range" min="-30" max="-3" bind:value={ex.duck_db} /></label>
        <div class="row wrap">
          <button onclick={() => listen('', { text: ex.text, voice: ex.voice })} disabled={!!busy || !ex.text.trim()}><Icon name="play" size={14} /> Écouter d’abord</button>
          <button class="right" onclick={() => express('next')} disabled={exBusy}><Icon name="next" size={14} /> Après le titre</button>
          <button onclick={() => express('now')} disabled={exBusy}><Icon name="play" size={14} /> Maintenant</button>
          <button class="primary" onclick={() => express('overlay')} disabled={exBusy}><Icon name="onair" size={15} /> {exBusy ? 'Préparation…' : 'Par-dessus la musique'}</button>
        </div>
      </div>
      <div class="col">
        <div class="panel col">
          <h3 style="margin:0">Phrases toutes prêtes</h3>
          {#each QUICK as t}<button class="phrase" onclick={() => (ex.text = t)}>{t}</button>{/each}
        </div>
        {#if exHistory.length}
          <div class="panel col">
            <div class="row"><h3 style="margin:0" class="grow">Récemment dites</h3><button class="ghost small" onclick={() => { exHistory = []; exStore.set([]); }}>Effacer</button></div>
            {#each exHistory as t}<button class="phrase" onclick={() => (ex.text = t)}>{t}</button>{/each}
          </div>
        {/if}
      </div>
    </div>

  {:else if tab === 'voix'}
    <div class="panel col">
      <div class="row wrap">
        <select bind:value={lang} style="max-width:260px">
          <option value="">Toutes les langues</option>
          {#if fresh.length}<option value="*new">Nouveautés ({fresh.length})</option>{/if}
          {#each langs as l}<option value={l.c}>{l.n} ({l.k})</option>{/each}
        </select>
        <input class="grow" style="min-width:180px" bind:value={q} placeholder="Chercher une voix…" />
        <label class="check small"><input type="checkbox" bind:checked={onlyFree} /> Usage commercial permis</label>
        <button class="small" disabled={catBusy} onclick={() => loadCatalogue(true)} title="Relire les listes en ligne maintenant (fait tout seul chaque jour)"><Icon name="refresh" size={13} /> {catBusy ? 'Recherche…' : 'Chercher des nouveautés'}</button>
        <span class="small muted">{shown.length} voix · installée = ✓</span>
      </div>
      {#if catErr}<div class="chip warn">Catalogue injoignable : {catErr}</div>{/if}
      {#if !catalogue && !catErr}<div class="muted small">Chargement du catalogue…</div>{/if}
      <div class="voices">
        {#each shown.slice(0, MAX_SHOWN) as v (v.key)}
          <div class="voice" class:inst={v.installed}>
            <div class="grow" style="min-width:0">
              <b class="small" class:mono={!v.label}>{v.installed ? '✓ ' : ''}{v.label || v.key}</b>
              {#if v.is_new}<span class="chip small">nouveau</span>{/if}
              {#if v.non_commercial}<span class="chip warn small" title="{v.license} : ni pubs, ni messages payants, ni radio commerciale">non commercial</span>{/if}
              <div class="tiny muted" title={v.license}>{v.language}{v.quality ? ` · qualité ${v.quality}` : ''} · {v.size_mb} Mo{v.speakers.length > 1 ? ` · ${v.speakers.length} voix` : ''}</div>
            </div>
            <button class="ghost icon" title="Écouter (installe la voix si besoin)" disabled={!!installing || !!busy} onclick={() => sampleVoice(v, v.speakers.length > 1 ? 0 : null)}><Icon name="play" size={14} /></button>
            {#if v.installed}
              {#if v.key !== meta?.default_voice}<button class="ghost icon" title="Supprimer" onclick={() => removeVoice(v)}><Icon name="trash" size={14} /></button>{/if}
            {:else}
              <button class="small" disabled={!!installing} onclick={() => installVoice(v)}>{installing === v.key ? 'Installation…' : 'Installer'}</button>
            {/if}
          </div>
        {/each}
      </div>
      {#if shown.length > MAX_SHOWN}<div class="small muted">Les {MAX_SHOWN} premières sont affichées : choisissez une langue ou cherchez un nom pour voir les autres.</div>{/if}
      <div class="tiny muted">La liste est relue chaque jour : les nouvelles voix publiées y apparaissent toutes seules. Voix <b>MMS</b> (Meta) : plus de 1000 langues, mais interdites pour un usage commercial, lentes sur un petit ordinateur, et elles ne lisent pas les chiffres (sauf en malgache) : écrivez les nombres en lettres.</div>
    </div>

  {:else if tab === 'outils'}
    <div class="col">
      {#each tools as t}
        <div class="panel row wrap tool">
          <span class="state" class:ok={t.installed}></span>
          <div class="grow" style="min-width:220px">
            <b>{t.name}</b> {#if t.version}<span class="chip small mono">{t.version}</span>{/if}
            {#if t.installed && !t.ours}<span class="chip warn small">version du système</span>{/if}
            <div class="small muted">{t.desc}</div>
            {#if t.path}<div class="tiny muted mono ellipsis">{t.path} · {t.size_mb} Mo</div>{/if}
          </div>
          {#if isAdmin}
            {#if t.id !== 'voix' || !t.installed}
              <button onclick={() => installTool(t)} disabled={!!toolBusy}><Icon name={toolBusy === t.id ? 'refresh' : 'download'} size={14} /> {toolBusy === t.id ? 'Téléchargement…' : t.installed && t.ours ? 'Mettre à jour' : 'Installer'}</button>
            {/if}
            {#if t.installed && t.ours && t.id !== 'voix'}<button class="ghost icon" title="Supprimer" onclick={() => removeTool(t)}><Icon name="trash" size={14} /></button>{/if}
          {/if}
        </div>
      {/each}
      {#if vdir}
        <div class="panel col">
          <div><b>Dossier des voix</b> {#if vdir.custom}<span class="chip small">dossier choisi</span>{/if}</div>
          <div class="small muted">Où sont rangées les voix. Choisissez un dossier commun à vos autres programmes (Orbit…) pour ne garder qu’un exemplaire de chaque voix sur l’ordinateur.</div>
          <div class="tiny muted mono ellipsis">{vdir.path} · {vdir.size_mb} Mo</div>
          {#if isAdmin}
            <div class="row wrap">
              <input class="grow" style="min-width:220px" placeholder="~/.local/share/voix-piper" bind:value={vdirInput} aria-label="Nouveau dossier des voix" />
              <button disabled={!!toolBusy || !vdirInput.trim()} title="Déplace les voix actuelles ; une voix déjà présente n’est pas recopiée" onclick={() => setVoicesDir(vdirInput.trim(), true)}>Déplacer les voix ici</button>
              <button class="ghost" disabled={!!toolBusy || !vdirInput.trim()} title="Utilise les voix déjà présentes dans ce dossier, sans rien déplacer" onclick={() => setVoicesDir(vdirInput.trim(), false)}>Utiliser tel quel</button>
              <button class="ghost" onclick={() => act(() => post('/voix-dossier/ouvrir'))}><Icon name="folder" size={14} /> Ouvrir</button>
              {#if vdir.custom}<button class="ghost" disabled={!!toolBusy} onclick={() => setVoicesDir('', false)}>Par défaut</button>{/if}
            </div>
            {#if vdirMsg}<div class="small">{vdirMsg}</div>{/if}
          {/if}
        </div>
      {/if}
      <div class="small muted">Tout est rangé dans le dossier des données d’Ondaria (sous-dossier « outils ») : il suffit de le copier pour une installation portable. Rien n’est installé dans le système, et rien n’est demandé à Python. Seul le dossier des voix peut être placé ailleurs.</div>
    </div>
  {/if}
</div>

{#if audioSrc}
  <div class="player panel">
    <Icon name="music" size={15} />
    <audio bind:this={audioEl} src={audioSrc} controls></audio>
    <button class="ghost icon" onclick={() => (audioSrc = '')}><Icon name="x" size={14} /></button>
  </div>
{/if}

{#if delAsk}
  <Modal title={delAsk.items.length > 1 ? `Supprimer ${delAsk.items.length} créations` : `Supprimer « ${delAsk.items[0].name} »`} onclose={() => (delAsk = null)} width={480}>
    {#if Object.keys(delAsk.refs).length}
      <div class="chip warn" style="white-space:normal;padding:8px 12px;display:block">
        ⚠ Encore utilisé :
        {#each delAsk.items.filter((c) => delAsk.refs[c.id]) as c}<div class="small">« {c.name} » → {delAsk.refs[c.id].join(', ')}</div>{/each}
        <div class="tiny">Si vous effacez le fichier, ces éléments ne trouveront plus rien à diffuser.</div>
      </div>
    {/if}
    <p class="small" style="margin:0">Le fichier audio fabriqué peut être effacé du disque (et retiré de la bibliothèque), ou gardé pour continuer à le diffuser.
      La création elle-même reste restaurable depuis Réglages → Historique.</p>
    <div class="row wrap">
      <button class="ghost" onclick={() => (delAsk = null)}>Annuler</button>
      <button class="right" onclick={() => doDelete(false)}>Garder le fichier</button>
      <button class="danger" onclick={() => doDelete(true)}><Icon name="trash" size={14} /> Supprimer aussi le fichier</button>
    </div>
  </Modal>
{/if}

{#if picking === 'bed'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.mix.bed = p; picking = null; mark(); }} />{/if}
{#if picking === 'fx_start' || picking === 'fx_end'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.mix[picking] = p; picking = null; mark(); }} />{/if}

<style>
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .title-input:hover, .title-input:focus { border-color: var(--line); }
  .notice { gap: 8px; margin-bottom: 12px; color: var(--ink-2); }
  .usage { border: 1px solid var(--line); border-radius: 8px; padding: 6px 10px; }
  .usage summary { cursor: pointer; color: var(--ink-2); }
  .urow { display: flex; gap: 8px; align-items: center; padding: 6px 0; border-top: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  .tpls { display: flex; flex-wrap: wrap; gap: 6px; }
  .vars { gap: 4px; margin-top: -6px; }
  .vars .chip { font-family: var(--mono, monospace); font-size: .72rem; }
  .styles { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 6px; }
  .style { display: flex; align-items: stretch; border: 1px solid var(--line); border-radius: 8px; overflow: hidden; }
  .style.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
  .style .pick { flex: 1; flex-direction: column; align-items: flex-start; gap: 2px; border: 0; border-radius: 0; background: transparent; white-space: normal; text-align: left; padding: 8px 10px; min-width: 0; }
  .style .icon { border-radius: 0; }
  .phrase { justify-content: flex-start; white-space: normal; text-align: left; font-size: .85rem; }
  .voices { display: grid; grid-template-columns: repeat(auto-fill, minmax(320px, 1fr)); gap: 6px; max-height: calc(100vh - 360px); overflow: auto; }
  .voice { display: flex; align-items: center; gap: 8px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; }
  .voice.inst { border-color: color-mix(in srgb, var(--ok) 60%, var(--line)); }
  .tool { align-items: center; gap: 12px; }
  .state { width: 10px; height: 10px; border-radius: 50%; background: var(--warn); flex: none; }
  .state.ok { background: var(--ok); }
  .linkish { background: none; border: 0; padding: 0; color: var(--accent); font-size: inherit; }
  .player { position: fixed; right: 20px; bottom: 20px; display: flex; align-items: center; gap: 8px; z-index: 50; padding: 8px 10px; box-shadow: 0 8px 30px rgba(0,0,0,.4); }
  .player audio { height: 34px; max-width: 70vw; }
</style>
