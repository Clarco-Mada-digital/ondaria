<script>
  import { onMount } from 'svelte';
  import { docs, act, duplicateDoc } from '../../lib/api.svelte.js';
  import { PALETTE, basename, clone, DAYS } from '../../lib/util.js';
  import Icon from '../../components/Icon.svelte';
  import FilePicker from '../../components/FilePicker.svelte';

  let clocks = $state([]);
  let cats = $state([]);
  let sources = $state([]);
  let sel = $state(null);
  let dirty = $state(false);
  let picking = $state(null);

  const TYPES = [
    { id: 'category', label: 'Titre(s) d’une catégorie' },
    { id: 'source', label: 'Source (émission, chronique…)' },
    { id: 'spot_break', label: 'Écran publicitaire' },
    { id: 'file', label: 'Fichier précis' },
  ];

  async function load() {
    [clocks, cats, sources] = await Promise.all([docs.list('clocks'), docs.list('categories'), docs.list('sources')]);
  }
  onMount(load);

  const catColor = (n) => cats.find((c) => c.name === n)?.color || 'var(--accent)';
  const catKind = (n) => cats.find((c) => c.name === n)?.kind;
  // durée estimée de chaque élément (pour le cadran)
  function est(it) {
    if (it.type === 'category') return (catKind(it.category) === 'jingle' ? 0.15 : catKind(it.category) === 'spot' ? 0.5 : 3.6) * (it.count || 1);
    if (it.type === 'spot_break') return 1.5 * Math.min(it.max_spots || 3, 4) / 3;
    if (it.type === 'source') return 10;
    return 3;
  }
  function colorOf(it) {
    if (it.type === 'category') return catColor(it.category);
    if (it.type === 'spot_break') return '#d0574f';
    if (it.type === 'source') return sources.find((s) => s.id === it.source)?.color || '#8f7ad8';
    return '#c9a96e';
  }
  function labelOf(it) {
    if (it.type === 'category') return `${it.count || 1} × ${it.category}`;
    if (it.type === 'spot_break') return `Écran pub (max ${it.max_spots})`;
    if (it.type === 'source') return sources.find((s) => s.id === it.source)?.name || 'Source ?';
    return basename(it.path) || 'Fichier';
  }

  const arcs = $derived.by(() => {
    if (!sel) return [];
    const total = sel.items.reduce((s, it) => s + est(it), 0) || 1;
    let a = 0;
    return sel.items.map((it) => {
      const frac = est(it) / total;
      const r = { start: a, end: a + frac, color: colorOf(it) };
      a += frac;
      return r;
    });
  });
  const totalMin = $derived(sel ? sel.items.reduce((s, it) => s + est(it), 0) : 0);

  function arcPath(s, e, R = 80, r = 54) {
    const pt = (f, rad) => [100 + rad * Math.sin(f * 2 * Math.PI), 100 - rad * Math.cos(f * 2 * Math.PI)];
    if (e - s >= 0.9999) e = s + 0.9999;
    const large = e - s > 0.5 ? 1 : 0;
    const [x1, y1] = pt(s, R), [x2, y2] = pt(e, R), [x3, y3] = pt(e, r), [x4, y4] = pt(s, r);
    return `M${x1},${y1} A${R},${R} 0 ${large} 1 ${x2},${y2} L${x3},${y3} A${r},${r} 0 ${large} 0 ${x4},${y4} Z`;
  }

  function create() {
    const music = cats.find((c) => c.kind === 'music')?.name || 'Musique';
    const jingle = cats.find((c) => c.kind === 'jingle')?.name || 'Jingles';
    sel = { name: 'Nouvelle horloge', color: PALETTE[clocks.length % PALETTE.length], items: [
      { type: 'category', category: jingle, count: 1 }, { type: 'category', category: music, count: 3 }, { type: 'spot_break', intro: '', outro: '', max_spots: 3 }, { type: 'category', category: music, count: 3 },
    ] };
    dirty = true;
  }
  function blankItem(type) {
    const it = { type };
    if (type === 'category') { it.category = cats[0]?.name || ''; it.count = 1; }
    if (type === 'source') it.source = sources[0]?.id || '';
    if (type === 'spot_break') { it.intro = ''; it.outro = ''; it.max_spots = 3; }
    if (type === 'file') it.path = '';
    return it;
  }
  function changeType(i, type) {
    const when = sel.items[i].when;
    sel.items[i] = { ...blankItem(type), ...(when ? { when } : {}) };
    dirty = true;
  }

  // Conditions de passage d'un élément (jours, heures, période) : repliées par défaut
  let openWhen = $state(new Set());
  const toggleWhen = (i) => { const n = new Set(openWhen); n.has(i) ? n.delete(i) : n.add(i); openWhen = n; };
  const W = (it) => (it.when ??= { days: [], from: '', until: '', date_from: '', date_until: '' });
  const hasWhen = (w) => !!w && (w.days?.length || w.from || w.until || w.date_from || w.date_until);
  const fmtD = (d) => d.split('-').reverse().slice(0, 2).join('/');
  function whenText(w) {
    if (!hasWhen(w)) return '';
    const p = [];
    if (w.days?.length) p.push([...w.days].sort().map((d) => DAYS[d]).join(' '));
    if (w.from || w.until) p.push(`${w.from || '00:00'}–${w.until || '24:00'}`);
    if (w.date_from || w.date_until) p.push(w.date_from && w.date_until ? `du ${fmtD(w.date_from)} au ${fmtD(w.date_until)}` : w.date_from ? `dès le ${fmtD(w.date_from)}` : `jusqu'au ${fmtD(w.date_until)}`);
    return p.join(' · ');
  }
  function toggleDay(it, d) {
    const w = W(it);
    w.days = w.days?.includes(d) ? w.days.filter((x) => x !== d) : [...(w.days || []), d];
    dirty = true;
  }
  function clearWhen(it) {
    delete it.when;
    sel.items = [...sel.items];
    dirty = true;
  }
  const PRESETS = [
    ['Matin', '06:00', '12:00'], ['Après-midi', '12:00', '18:00'], ['Soir', '18:00', '23:00'], ['Nuit', '23:00', '06:00'],
  ];
  function addItem(type) {
    const it = { type };
    if (type === 'category') { it.category = cats[0]?.name || ''; it.count = 1; }
    if (type === 'source') it.source = sources[0]?.id || '';
    if (type === 'spot_break') { it.intro = ''; it.outro = ''; it.max_spots = 3; }
    if (type === 'file') it.path = '';
    sel.items = [...sel.items, it];
    dirty = true;
  }
  function move(i, d) {
    const a = [...sel.items];
    const [x] = a.splice(i, 1);
    a.splice(i + d, 0, x);
    sel.items = a;
    dirty = true;
  }
  async function save() {
    sel = await act(() => docs.save('clocks', sel), 'Horloge enregistrée');
    dirty = false;
    load();
  }
  async function duplicate() {
    sel = await act(() => duplicateDoc('clocks', sel), 'Copie créée : modifiez-la puis enregistrez');
    dirty = false;
    load();
  }
  async function remove() {
    if (!confirm(`Supprimer l'horloge « ${sel.name} » ?`)) return;
    await act(() => docs.remove('clocks', sel.id));
    sel = null;
    load();
  }
</script>

<div class="split">
  <div class="col">
    <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouvelle horloge</button>
    <div class="card-list">
      {#each clocks as c (c.id)}
        <button class="item-card" class:sel={sel?.id === c.id} onclick={() => { sel = clone(c); dirty = false; openWhen = new Set(); }}>
          <span class="swatch" style="background:{c.color}"></span>
          <span class="grow"><b>{c.name}</b><span class="tiny muted" style="display:block">{c.items.length} élément(s) en boucle</span></span>
        </button>
      {/each}
    </div>
  </div>

  {#if sel}
    <div class="panel clock-ed">
      <div class="dial">
        <svg viewBox="0 0 200 200" width="230" height="230">
          <circle cx="100" cy="100" r="88" fill="none" stroke="var(--line)" stroke-dasharray="1 5.9" />
          {#each arcs as a}<path d={arcPath(a.start, a.end)} fill={a.color} opacity=".85" stroke="var(--bg-2)" stroke-width="1.5" />{/each}
          <text x="100" y="96" text-anchor="middle" fill="var(--ink)" font-size="20" font-weight="700">{Math.round(totalMin)}</text>
          <text x="100" y="114" text-anchor="middle" fill="var(--ink-2)" font-size="9">min / cycle (estim.)</text>
        </svg>
        <p class="tiny muted center" style="max-width:230px">L'horloge tourne en boucle pendant toute la plage, puis repart du début à la plage suivante.</p>
      </div>
      <div class="col grow">
        <div class="row">
          <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
          <input type="color" bind:value={sel.color} oninput={() => (dirty = true)} />
        </div>
        <div class="card-list">
          {#each sel.items as it, i}
            <div class="ci" style="--c:{colorOf(it)}">
              <span class="mono tiny muted">{i + 1}</span>
              <select value={it.type} onchange={(e) => changeType(i, e.currentTarget.value)} class="small" style="width:170px">
                {#each TYPES as t}<option value={t.id}>{t.label}</option>{/each}
              </select>
              {#if it.type === 'category'}
                <input type="number" min="1" max="20" bind:value={it.count} style="width:64px" oninput={() => (dirty = true)} />
                <select class="grow" bind:value={it.category} onchange={() => (dirty = true)}>{#each cats as c}<option value={c.name}>{c.name}</option>{/each}</select>
              {:else if it.type === 'source'}
                <select class="grow" bind:value={it.source} onchange={() => (dirty = true)}>{#each sources as s}<option value={s.id}>{s.name}</option>{/each}</select>
              {:else if it.type === 'spot_break'}
                <span class="small muted">max</span><input type="number" min="1" max="10" bind:value={it.max_spots} style="width:64px" oninput={() => (dirty = true)} />
                <button class="small" onclick={() => (picking = { i, f: 'intro' })}>{it.intro ? 'Intro : ' + basename(it.intro) : '+ jingle intro'}</button>
                <button class="small" onclick={() => (picking = { i, f: 'outro' })}>{it.outro ? 'Outro : ' + basename(it.outro) : '+ jingle fin'}</button>
              {:else}
                <button class="grow small" onclick={() => (picking = { i, f: 'path' })}>{it.path ? basename(it.path) : 'Choisir un fichier'}</button>
              {/if}
              <div class="row right" style="gap:0">
                {#if hasWhen(it.when)}<span class="chip when-chip" title="Cet élément ne passe que dans ces conditions">{whenText(it.when)}</span>{/if}
                <button class="ghost icon" class:on={openWhen.has(i)} onclick={() => toggleWhen(i)} title="Plus de paramètres : jours, heures, période"><Icon name="settings" size={13} /></button>
                <button class="ghost icon" onclick={() => { sel.items = [...sel.items.slice(0, i + 1), clone(it), ...sel.items.slice(i + 1)]; openWhen = new Set([i + 1]); dirty = true; }} title="Dupliquer cet élément (ex. le même jingle avec d'autres horaires)"><Icon name="copy" size={13} /></button>
                <button class="ghost icon" disabled={i === 0} onclick={() => move(i, -1)}><Icon name="up" size={13} /></button>
                <button class="ghost icon" disabled={i === sel.items.length - 1} onclick={() => move(i, 1)}><Icon name="down" size={13} /></button>
                <button class="ghost icon danger" onclick={() => { sel.items = sel.items.filter((_, j) => j !== i); openWhen = new Set(); dirty = true; }}><Icon name="x" size={13} /></button>
              </div>
              {#if openWhen.has(i)}
                <div class="when">
                  <div class="small muted">Ne passer cet élément que… <span class="tiny">(rien de choisi = toujours ; sinon il est sauté et l'horloge passe au suivant)</span></div>
                  <div class="row wrap" style="gap:6px">
                    <span class="small lbl">Jours</span>
                    {#each DAYS as d, k}<button class="chip" class:on={it.when?.days?.includes(k)} onclick={() => toggleDay(it, k)}>{d}</button>{/each}
                  </div>
                  <div class="row wrap" style="gap:6px">
                    <span class="small lbl">Heures</span>
                    <input type="time" value={it.when?.from || ''} oninput={(e) => { W(it).from = e.currentTarget.value; dirty = true; }} />
                    <span class="small">à</span>
                    <input type="time" value={it.when?.until || ''} oninput={(e) => { W(it).until = e.currentTarget.value; dirty = true; }} />
                    {#each PRESETS as [l, f, u]}<button class="chip" class:on={it.when?.from === f && it.when?.until === u} onclick={() => { W(it).from = f; W(it).until = u; dirty = true; }}>{l}</button>{/each}
                  </div>
                  <div class="row wrap" style="gap:6px">
                    <span class="small lbl">Période</span>
                    <input type="date" value={it.when?.date_from || ''} oninput={(e) => { W(it).date_from = e.currentTarget.value; dirty = true; }} />
                    <span class="small">au</span>
                    <input type="date" value={it.when?.date_until || ''} oninput={(e) => { W(it).date_until = e.currentTarget.value; dirty = true; }} />
                    <span class="tiny muted">ex. jingles de Noël</span>
                  </div>
                  {#if hasWhen(it.when)}<div><button class="small ghost" onclick={() => clearWhen(it)}><Icon name="x" size={12} /> Toujours passer (retirer les conditions)</button></div>{/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>
        <div class="row wrap">
          {#each TYPES as t}<button class="small" onclick={() => addItem(t.id)}><Icon name="plus" size={13} /> {t.label}</button>{/each}
        </div>
        <div class="row">
          {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
          {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
          {#if dirty}<span class="chip warn right">Non enregistré</span>{/if}
          <button class="primary" class:right={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
        </div>
      </div>
    </div>
  {:else}
    <div class="empty">Une horloge décrit le déroulé type d'une heure. Sélectionnez-en une ou créez-la.</div>
  {/if}
</div>

{#if picking}
  <FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.items[picking.i][picking.f] = p; picking = null; dirty = true; }} />
{/if}

<style>
  .clock-ed { display: flex; gap: 20px; align-items: flex-start; flex-wrap: wrap; }
  .dial { display: flex; flex-direction: column; align-items: center; gap: 6px; }
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .when { flex-basis: 100%; display: flex; flex-direction: column; gap: 8px; padding: 8px 10px; margin-top: 4px; border-radius: 6px; background: var(--bg-2); }
  .when .lbl { width: 60px; color: var(--ink-2); }
  .when-chip { font-size: .72rem; max-width: 220px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; border-color: var(--c); }
  .ci { display: flex; align-items: center; gap: 8px; padding: 6px 8px; border-radius: 8px; background: var(--bg); border-left: 3px solid var(--c); flex-wrap: wrap; }
</style>
