<script>
  import { onMount } from 'svelte';
  import { docs, post, act, duplicateDoc } from '../../lib/api.svelte.js';
  import { on } from '../../lib/features.svelte.js';
  import { DAYS, DAYS_LONG, PALETTE, basename, clone } from '../../lib/util.js';
  import Icon from '../../components/Icon.svelte';
  import FilePicker from '../../components/FilePicker.svelte';

  let events = $state([]);
  let sources = $state([]);
  let clocks = $state([]);
  let cats = $state([]);
  let sel = $state(null);
  let newTime = $state('');
  let newDate = $state('');
  let picking = $state(null); // 'file' | 'intro' | 'outro'
  let dirty = $state(false);
  // Heures différentes selon le jour (ex. lundi 18:00, jeudi 10:00)
  let perDay = $state(false);
  let dayNew = $state({});

  const ACTIONS = [
    { id: 'source', label: 'Diffuser une source', hint: 'Le fichier est choisi par la règle de la source (date, numéro, hasard…)' },
    { id: 'file', label: 'Diffuser un fichier précis' },
    { id: 'category', label: 'Titres d’une catégorie' },
    { id: 'spot_break', label: 'Écran publicitaire' },
    { id: 'clock', label: 'Changer d’horloge (1 h)' },
    { id: 'stop_automation', label: 'Mettre l’automate en pause' },
    { id: 'start_automation', label: 'Relancer l’automate' },
    { id: 'station_on', label: 'Mettre l’antenne en marche (ouverture)' },
    { id: 'station_off', label: 'Couper l’antenne (fermeture)' },
    { id: 'record', label: 'Enregistrer l’antenne (pour rediffuser)', feature: 'replay' },
    { id: 'relay', label: 'Relayer un direct (radio, YouTube, Facebook)', feature: 'relay' },
  ];
  // Essai d'un direct, sans rien passer à l'antenne
  let testing = $state(false);
  let testResult = $state('');
  async function testLive() {
    testing = true;
    testResult = '';
    try {
      const r = await post('/live/test', { url: sel.action.url });
      testResult = `✓ En direct, le son arrive${r.title ? ` : ${r.title}` : ''}`;
    } catch (e) {
      testResult = `⚠ ${e.message}`;
    } finally {
      testing = false;
    }
  }

  const STARTS = [
    { id: 'hard', label: 'À l’heure pile', hint: 'fondu sur ce qui joue' },
    { id: 'soft', label: 'Après le titre en cours', hint: 'aucune coupure' },
    { id: 'queue', label: 'À la suite de la file', hint: 'quand son tour vient' },
  ];

  async function load() {
    [events, sources, clocks, cats] = await Promise.all([docs.list('events'), docs.list('sources'), docs.list('clocks'), docs.list('categories')]);
  }
  onMount(load);

  function create() {
    perDay = false;
    dayNew = {};
    sel = { day_times: {}, name: 'Nouvelle émission', enabled: true, color: PALETTE[events.length % PALETTE.length], days: [], dates: [], from: null, until: null, times: ['18:00'], start: 'hard', action: { type: 'source', source: sources[0]?.id || '' }, intro: '', outro: '' };
    dirty = true;
  }
  function select(e) {
    sel = clone(e);
    testResult = '';
    if (sel.action.type === 'station_off' && sel.action.shutdown === undefined) sel.action.shutdown = false;
    if (sel.action.type === 'source' && !sel.action.rerun_days) sel.action.rerun_days = 0;
    perDay = !!sel.day_times && Object.keys(sel.day_times).length > 0;
    if (!perDay) sel.day_times = {};
    dayNew = {};
    dirty = false;
  }
  async function save() {
    if (perDay) {
      // Jours cochés = jours qui ont au moins une heure ; « times » garde toutes les heures (aperçus)
      const dt = {};
      for (const [d, ts] of Object.entries(sel.day_times)) if (ts.length) dt[d] = [...ts].sort();
      sel.day_times = dt;
      sel.days = Object.keys(dt).map(Number).sort();
      sel.times = [...new Set(Object.values(dt).flat())].sort();
    } else {
      sel.day_times = {};
    }
    const saved = await act(() => docs.save('events', sel), 'Émission enregistrée');
    select(saved);
    load();
  }
  function togglePerDay() {
    if (!perDay) {
      const days = sel.days.length ? sel.days : [0, 1, 2, 3, 4, 5, 6];
      sel.day_times = Object.fromEntries(days.map((d) => [d, [...sel.times]]));
      perDay = true;
    } else {
      const all = Object.values(sel.day_times).flat();
      if (all.length) sel.times = [...new Set(all)].sort();
      const days = Object.entries(sel.day_times).filter(([, ts]) => ts.length).map(([d]) => +d).sort();
      sel.days = days.length === 7 ? [] : days;
      sel.day_times = {};
      perDay = false;
    }
    dirty = true;
  }
  function addDayTime(d) {
    const t = dayNew[d];
    const cur = sel.day_times[d] || [];
    if (t && !cur.includes(t)) sel.day_times[d] = [...cur, t].sort();
    dayNew[d] = '';
    dirty = true;
  }
  function removeDayTime(d, t) {
    sel.day_times[d] = (sel.day_times[d] || []).filter((x) => x !== t);
    dirty = true;
  }
  async function duplicate() {
    // désactivée : sinon l'émission passerait deux fois à la même heure
    const c = await act(() => duplicateDoc('events', sel, (x) => (x.enabled = false)), 'Copie créée (désactivée) : changez l’heure ou les jours, puis activez-la');
    await load();
    select(c);
  }
  async function replaySource() {
    if (dirty) await save();
    const src = await act(() => post('/rediffusion/source', { event_id: sel.id }), 'Source créée : choisissez quand la rediffuser dans une automatisation « Diffuser une source »');
    if (src) location.hash = '#/programmation?t=sources';
  }
  async function remove() {
    if (!confirm(`Supprimer « ${sel.name} » ? (restaurable depuis l'historique)`)) return;
    await act(() => docs.remove('events', sel.id));
    sel = null;
    load();
  }
  function setAction(type) {
    const a = { type };
    if (type === 'source') { a.source = sources[0]?.id || ''; a.rerun_days = 0; }
    if (type === 'file') a.path = '';
    if (type === 'category') { a.category = cats[0]?.name || ''; a.count = 1; }
    if (type === 'clock') a.clock = clocks[0]?.id || '';
    if (type === 'station_off') a.shutdown = false;
    if (type === 'record') { a.minutes = 60; a.folder = ''; }
    if (type === 'relay') { a.url = ''; a.minutes = 30; }
    sel.action = a;
    dirty = true;
  }
  function toggleDay(d) {
    sel.days = sel.days.includes(d) ? sel.days.filter((x) => x !== d) : [...sel.days, d].sort();
    dirty = true;
  }
  function addTime() {
    if (newTime && !sel.times.includes(newTime)) sel.times = [...sel.times, newTime].sort();
    newTime = '';
    dirty = true;
  }
  function addDate() {
    if (newDate && !sel.dates.includes(newDate)) sel.dates = [...sel.dates, newDate].sort();
    newDate = '';
    dirty = true;
  }
  const daysText = (e) => (e.days.length === 0 && e.dates.length === 0 ? 'tous les jours' : e.days.length === 7 ? 'tous les jours' : [e.days.map((d) => DAYS[d]).join(' '), e.dates.length ? `${e.dates.length} date(s)` : ''].filter(Boolean).join(' · '));
  const timesText = (e) => {
    const dt = e.day_times || {};
    if (!Object.keys(dt).length) return e.times.join(' · ');
    return Object.entries(dt).map(([d, ts]) => `${DAYS[d]} ${ts.join(', ')}`).join(' · ');
  };
  const actionText = (e) => {
    const a = e.action;
    if (a.type === 'source') return '↳ ' + (a.rerun_days ? 'Rediffusion · ' : '') + (sources.find((s) => s.id === a.source)?.name || 'source ?');
    if (a.type === 'file') return '↳ ' + basename(a.path);
    if (a.type === 'category') return `↳ ${a.count}× ${a.category}`;
    if (a.type === 'relay') return `↳ Relais · ${a.minutes} min`;
    if (a.type === 'record') return `↳ Enregistrer l’antenne · ${a.minutes} min`;
    if (a.type === 'station_off') return '↳ Couper l’antenne' + (a.shutdown ? ' · extinction de l’ordinateur' : '');
    return '↳ ' + ACTIONS.find((x) => x.id === a.type)?.label;
  };
  const isPower = (t) => t === 'station_on' || t === 'station_off';
</script>

<div class="split">
  <div class="col">
    <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouvelle automatisation</button>
    <div class="card-list">
      {#each events as e (e.id)}
        <button class="item-card" class:sel={sel?.id === e.id} onclick={() => select(e)} style="opacity:{e.enabled ? 1 : .5}">
          <span class="swatch" style="background:{e.color}"></span>
          <span class="grow" style="min-width:0">
            <b class="ellipsis" style="display:block">{e.name}</b>
            <span class="small muted mono">{timesText(e)}</span> {#if !Object.keys(e.day_times || {}).length}<span class="tiny muted">{daysText(e)}</span>{/if}
            <span class="tiny muted ellipsis" style="display:block">{actionText(e)}</span>
          </span>
        </button>
      {:else}
        <div class="empty small">Aucune automatisation programmée.<br />Ex. : ouverture de l'antenne à 6h, « Le Journal » à 7h et 19h, fermeture à 22h.</div>
      {/each}
    </div>
  </div>

  {#if sel}
    <div class="panel col editor">
      <div class="row">
        <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
        <input type="color" bind:value={sel.color} oninput={() => (dirty = true)} />
        <label class="check"><input type="checkbox" bind:checked={sel.enabled} onchange={() => (dirty = true)} /> Active</label>
      </div>

      <div class="label">Quand</div>
      <label class="check"><input type="checkbox" checked={perDay} onchange={togglePerDay} /> Heures différentes selon le jour <small class="muted">(ex. lundi 18:00, jeudi 10:00)</small></label>
      {#if perDay}
        <div class="col perday">
          {#each DAYS_LONG as dn, d}
            <div class="row wrap" style="gap:6px">
              <span class="dayname" class:muted={!(sel.day_times[d] || []).length}>{dn}</span>
              {#each sel.day_times[d] || [] as t}<span class="chip accent mono">{t}<button class="ghost icon" style="padding:0 2px" onclick={() => removeDayTime(d, t)}>✕</button></span>{/each}
              <input type="time" bind:value={dayNew[d]} style="width:120px" />
              <button class="small" onclick={() => addDayTime(d)} disabled={!dayNew[d]}><Icon name="plus" size={13} /></button>
            </div>
          {/each}
          <small class="muted">Un jour sans heure : pas de diffusion ce jour-là.</small>
        </div>
      {:else}
        <div class="field"><span>Heures de diffusion</span>
          <div class="row wrap" style="gap:6px">
            {#each sel.times as t}<span class="chip accent mono">{t}<button class="ghost icon" style="padding:0 2px" onclick={() => { sel.times = sel.times.filter((x) => x !== t); dirty = true; }}>✕</button></span>{/each}
            <input type="time" bind:value={newTime} style="width:120px" />
            <button onclick={addTime} disabled={!newTime}><Icon name="plus" size={14} /> Ajouter</button>
          </div>
        </div>
        <div class="field"><span>Jours <small>(aucun = tous les jours)</small></span>
          <div class="row wrap" style="gap:6px">
            {#each DAYS as dn, d}<button class="chip" class:on={sel.days.includes(d)} onclick={() => toggleDay(d)}>{dn}</button>{/each}
            <button class="chip" onclick={() => { sel.days = [0, 1, 2, 3, 4]; dirty = true; }}>Lun→Ven</button>
            <button class="chip" onclick={() => { sel.days = [5, 6]; dirty = true; }}>Week-end</button>
          </div>
        </div>
      {/if}
      <details>
        <summary class="small muted">Dates précises et période de validité</summary>
        <div class="col" style="margin-top:10px">
          <div class="row wrap" style="gap:6px">
            {#each sel.dates as d}<span class="chip mono">{d}<button class="ghost icon" style="padding:0 2px" onclick={() => { sel.dates = sel.dates.filter((x) => x !== d); dirty = true; }}>✕</button></span>{/each}
            <input type="date" bind:value={newDate} /><button onclick={addDate} disabled={!newDate}>Ajouter une date</button>
          </div>
          <small class="muted">Avec des dates et aucun jour coché, l'émission ne passe qu'à ces dates.</small>
          <div class="row">
            <label class="field grow"><span>Du</span><input type="date" bind:value={sel.from} onchange={() => (dirty = true)} /></label>
            <label class="field grow"><span>Au</span><input type="date" bind:value={sel.until} onchange={() => (dirty = true)} /></label>
          </div>
        </div>
      </details>

      {#if !isPower(sel.action.type)}
        <div class="label">Démarrage</div>
        <div class="opts">
          {#each STARTS as s}
            <button class="opt" class:on={sel.start === s.id} onclick={() => { sel.start = s.id; dirty = true; }}><b>{s.label}</b><span class="tiny muted">{s.hint}</span></button>
          {/each}
        </div>
      {/if}

      <div class="label">Quoi</div>
      <select value={sel.action.type} onchange={(e) => setAction(e.currentTarget.value)}>
        {#each ACTIONS.filter((a) => !a.feature || on(a.feature) || sel.action.type === a.id) as a}<option value={a.id}>{a.label}</option>{/each}
      </select>
      {#if sel.action.type === 'station_off'}
        <small class="muted">L'antenne se coupe à l'heure dite. Pour un jingle de fermeture, programmez-le dans l'habillage ci-dessous.</small>
        <label class="check"><input type="checkbox" bind:checked={sel.action.shutdown} onchange={() => (dirty = true)} /> Éteindre l'ordinateur après la fermeture</label>
        {#if sel.action.shutdown}<small class="chip warn">L'ordinateur s'éteindra une fois le jingle de fermeture terminé. Ondaria s'arrête aussi : il ne redémarrera qu'au prochain allumage de la machine.</small>{/if}
      {:else if sel.action.type === 'station_on'}
        <small class="muted">L'antenne démarre à l'heure dite, même si elle était arrêtée (l'ordinateur doit être allumé et Ondaria ouvert).</small>
      {/if}
      {#if sel.action.type === 'source'}
        <select bind:value={sel.action.source} onchange={() => (dirty = true)}>
          {#each sources as s}<option value={s.id}>{s.name}</option>{/each}
        </select>
        {#if !sources.length}<small class="chip warn">Créez une source dans l'onglet « Sources »</small>{/if}
        <label class="check"><input type="checkbox" checked={sel.action.rerun_days > 0} onchange={(e) => { sel.action.rerun_days = e.currentTarget.checked ? 7 : 0; dirty = true; }} /> C’est une rediffusion</label>
        {#if sel.action.rerun_days > 0}
          <div class="row" style="gap:6px">
            <small class="muted">Rejouer le dernier épisode paru dans les</small>
            <input type="number" min="1" max="60" bind:value={sel.action.rerun_days} style="width:70px" oninput={() => (dirty = true)} />
            <small class="muted">derniers jours</small>
          </div>
          <small class="muted">Source « par date » : le fichier le plus récent daté de ces jours-là (ex. l’émission du lundi, rediffusée le jeudi). Autres sources : le même fichier qu’à la dernière diffusion, sans passer à l’épisode suivant.</small>
        {/if}
      {:else if sel.action.type === 'file'}
        <div class="row"><input class="grow mono small" value={sel.action.path} readonly /><button onclick={() => (picking = 'file')}>Choisir</button></div>
      {:else if sel.action.type === 'category'}
        <div class="row">
          <select class="grow" bind:value={sel.action.category} onchange={() => (dirty = true)}>{#each cats as c}<option value={c.name}>{c.name}</option>{/each}</select>
          <input type="number" min="1" max="50" bind:value={sel.action.count} style="width:80px" oninput={() => (dirty = true)} /> titre(s)
        </div>
      {:else if sel.action.type === 'relay'}
        <label class="field"><span>Adresse du direct</span>
          <input class="mono small" bind:value={sel.action.url} oninput={() => (dirty = true)} placeholder="https://… (flux radio, chaîne YouTube, page Facebook)" /></label>
        <div class="row"><button class="small" onclick={testLive} disabled={testing || !sel.action.url}><Icon name="stream" size={13} /> {testing ? 'Essai en cours…' : 'Tester maintenant'}</button><small class="muted grow">{testResult}</small></div>
        <label class="field"><span>Durée : {sel.action.minutes} min</span>
          <input type="range" min="5" max="240" step="5" bind:value={sel.action.minutes} oninput={() => (dirty = true)} /></label>
        <small class="muted">Flux radio (MP3, AAC, Ogg, HLS), vidéo, chaîne YouTube ou page Facebook : avec une chaîne ou une page, Ondaria trouve le direct du moment. Il entre à l’antenne dès que le son arrive ; en retard ou coupé, la programmation continue et il revient tout seul, jusqu’à la fin de la durée. ⚠ Seulement des directs publics que vous avez le droit de rediffuser.</small>
      {:else if sel.action.type === 'record'}
        <label class="field"><span>Durée : {sel.action.minutes} min</span>
          <input type="range" min="5" max="300" step="5" bind:value={sel.action.minutes} oninput={() => (dirty = true)} /></label>
        <small class="muted">À l’heure dite, Ondaria enregistre ce qui passe à l’antenne : « {new Date().toISOString().slice(0, 10)} - {sel.name}.mp3 ». Une source « Par date » peut ensuite le rediffuser (avec un décalage d’un jour, par exemple).</small>
        {#if sel.id}<button class="small" onclick={replaySource}><Icon name="plus" size={13} /> Créer la source de rediffusion</button>{/if}
      {:else if sel.action.type === 'clock'}
        <select bind:value={sel.action.clock} onchange={() => (dirty = true)}>{#each clocks as c}<option value={c.id}>{c.name}</option>{/each}</select>
      {/if}

      <div class="label">Habillage</div>
      {#if isPower(sel.action.type)}
        <small class="muted">Le jingle d'ouverture est joué au démarrage de l'antenne ; le jingle de fermeture est joué en entier avant la coupure.</small>
      {/if}
      <div class="grid2">
        <div class="field"><span>Jingle d'ouverture</span>
          <div class="row"><input class="grow small" value={basename(sel.intro)} readonly placeholder="aucun" /><button onclick={() => (picking = 'intro')}>…</button>{#if sel.intro}<button class="ghost" onclick={() => { sel.intro = ''; dirty = true; }}>✕</button>{/if}</div>
        </div>
        <div class="field"><span>Jingle de fermeture</span>
          <div class="row"><input class="grow small" value={basename(sel.outro)} readonly placeholder="aucun" /><button onclick={() => (picking = 'outro')}>…</button>{#if sel.outro}<button class="ghost" onclick={() => { sel.outro = ''; dirty = true; }}>✕</button>{/if}</div>
        </div>
      </div>

      <div class="row" style="margin-top:8px">
        {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
        {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
        {#if dirty}<span class="chip warn right">Modifications non enregistrées</span>{/if}
        <button class="primary" class:right={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
      </div>
    </div>
  {:else}
    <div class="empty">Sélectionnez ou créez une émission</div>
  {/if}
</div>

{#if picking}
  <FilePicker onclose={() => (picking = null)} onpick={(p) => { if (picking === 'file') sel.action.path = p; else sel[picking] = p; picking = null; dirty = true; }} />
{/if}

<style>
  .editor { gap: 10px; }
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .title-input:hover, .title-input:focus { border-color: var(--line); }
  .opts { display: grid; grid-template-columns: repeat(3, 1fr); gap: 8px; }
  .opt { flex-direction: column; align-items: flex-start; gap: 2px; white-space: normal; text-align: left; padding: 10px; }
  .perday { gap: 6px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; }
  .dayname { width: 80px; font-weight: 600; }
  .opt.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
</style>
