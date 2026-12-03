<script>
  import { onMount } from 'svelte';
  import { docs, get, put, act, toast } from '../../lib/api.svelte.js';
  import { DAYS, DAYS_LONG, minToHHMM, hhmmToMin, timesOn } from '../../lib/util.js';
  import Modal from '../../components/Modal.svelte';
  import Icon from '../../components/Icon.svelte';

  let blocks = $state([]);
  let clocks = $state([]);
  let events = $state([]);
  let settings = $state(null);
  let edit = $state(null);
  let copyDay = $state(null); // { from, to: [], replace }
  const todayIdx = (new Date().getDay() + 6) % 7;
  let nowMin = $state(new Date().getHours() * 60 + new Date().getMinutes());

  // ---------------------------------------------------------------- Zoom
  const ZMIN = 18, ZMAX = 240;
  const store = { get: (k) => { try { return localStorage.getItem(k); } catch { return null; } }, set: (k, v) => { try { localStorage.setItem(k, v); } catch {} } };
  let HOUR = $state(Math.min(ZMAX, Math.max(ZMIN, Number(store.get('ondaria.week.zoom')) || 30))); // px par heure
  $effect(() => store.set('ondaria.week.zoom', String(HOUR)));
  let weekEl;
  /** Zoom en gardant sous la souris (ou au centre) la même heure. */
  function zoom(factor, clientY) {
    const r = weekEl.getBoundingClientRect();
    const y = (clientY ?? r.top + r.height / 2) - r.top - 34;
    const minAt = ((weekEl.scrollTop + y) / HOUR) * 60;
    HOUR = Math.round(Math.min(ZMAX, Math.max(ZMIN, HOUR * factor)));
    requestAnimationFrame(() => (weekEl.scrollTop = (minAt / 60) * HOUR - y));
  }
  function fit() {
    HOUR = Math.max(ZMIN, Math.floor((weekEl.clientHeight - 40) / 24));
    weekEl.scrollTop = 0;
  }
  function onWheel(e) {
    if (!e.ctrlKey && !e.metaKey) return;
    e.preventDefault();
    zoom(e.deltaY < 0 ? 1.15 : 1 / 1.15, e.clientY);
  }

  async function load() {
    [blocks, clocks, events, settings] = await Promise.all([docs.list('grid'), docs.list('clocks'), docs.list('events'), get('/settings')]);
  }
  onMount(() => {
    load().then(() => weekEl && (weekEl.scrollTop = Math.max(0, (nowMin / 60 - 2) * HOUR)));
    const t = setInterval(() => (nowMin = new Date().getHours() * 60 + new Date().getMinutes()), 30000);
    const key = (e) => {
      if (e.target.closest?.('input, textarea, select, [contenteditable]') || edit || copyDay) return;
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && e.key.toLowerCase() === 'z') { e.preventDefault(); undo(); }
      else if ((e.ctrlKey || e.metaKey) && (e.key === '+' || e.key === '=')) { e.preventDefault(); zoom(1.25); }
      else if ((e.ctrlKey || e.metaKey) && e.key === '-') { e.preventDefault(); zoom(0.8); }
      else if (e.key === 'Escape' && drag) { drag = null; }
    };
    window.addEventListener('keydown', key);
    weekEl.addEventListener('wheel', onWheel, { passive: false });
    return () => { clearInterval(t); window.removeEventListener('keydown', key); weekEl?.removeEventListener('wheel', onWheel); };
  });

  const clockOf = (id) => clocks.find((c) => c.id === id);
  const evOn = (d) => events.filter((e) => e.enabled && (e.days.length === 0 || e.days.includes(d)) && (e.dates.length === 0 || e.days.length));
  const dur = (m) => (m >= 60 ? `${Math.floor(m / 60)} h${m % 60 ? String(m % 60).padStart(2, '0') : ''}` : `${m} min`);
  /** Plages qui se chevauchent (la plus récente gagne : on le signale). */
  const clash = (b) => blocks.some((o) => o.id !== b.id && o.day === b.day && o.start < b.end && b.start < o.end);

  // ---------------------------------------------------------------- Annuler (Ctrl+Z)
  let undoStack = [];
  let canUndo = $state(false);
  function pushUndo(label, fn) {
    undoStack.push({ label, fn });
    if (undoStack.length > 30) undoStack.shift();
    canUndo = true;
  }
  async function undo() {
    const u = undoStack.pop();
    canUndo = undoStack.length > 0;
    if (!u) return;
    await act(u.fn);
    toast(`Annulé : ${u.label}`);
    load();
  }
  const raw = (b) => ({ id: b.id, day: b.day, start: b.start, end: b.end, clock: b.clock });
  const restoreFn = (list) => async () => { for (const b of list) await docs.save('grid', raw(b)); };
  const removeFn = (ids) => async () => { for (const id of ids) await docs.remove('grid', id); };
  const recreateFn = (list) => async () => { for (const b of list) await docs.save('grid', { day: b.day, start: b.start, end: b.end, clock: b.clock }); };

  // ---------------------------------------------------------------- Glisser-déposer
  // Déplacer : glisser la plage (aussi vers un autre jour).
  // Dupliquer : Ctrl (ou Alt) + glisser. Redimensionner : les bords haut/bas.
  // Créer : glisser dans une zone vide. Pas de 15 min (5 min avec Maj).
  let dayEls = [];
  let drag = $state(null);
  const snapOf = (e) => (e.shiftKey ? 5 : 15);
  function at(e) {
    let day = 0;
    for (let d = 0; d < 7; d++) {
      const r = dayEls[d]?.getBoundingClientRect();
      if (r && e.clientX >= r.left) day = d;
    }
    const r = dayEls[day].getBoundingClientRect();
    return { day, min: ((e.clientY - r.top) / HOUR) * 60 };
  }
  const snap = (m, s) => Math.round(m / s) * s;
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

  function startBlock(e, b, mode) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const p = at(e);
    drag = { mode, b, x0: e.clientX, y0: e.clientY, moved: false, grab: p.min - b.start, day: b.day, start: b.start, end: b.end, copy: e.ctrlKey || e.metaKey || e.altKey };
    listen();
  }
  function startCreate(e, day) {
    if (e.button !== 0 || e.target.closest('.block')) return;
    e.preventDefault();
    const m = clamp(Math.floor(at(e).min / 60) * 60, 0, 1380);
    drag = { mode: 'create', x0: e.clientX, y0: e.clientY, moved: false, day, anchor: m, start: m, end: m + 60 };
    listen();
  }
  function listen() {
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up, { once: true });
    window.addEventListener('pointercancel', cancelDrag, { once: true });
  }
  function move(e) {
    if (!drag) return;
    if (!drag.moved && Math.hypot(e.clientX - drag.x0, e.clientY - drag.y0) < 4) return;
    drag.moved = true;
    const p = at(e), s = snapOf(e);
    drag.copy = drag.mode === 'move' && (e.ctrlKey || e.metaKey || e.altKey);
    if (drag.mode === 'move') {
      const len = drag.b.end - drag.b.start;
      drag.start = clamp(snap(p.min - drag.grab, s), 0, 1440 - len);
      drag.end = drag.start + len;
      drag.day = p.day;
    } else if (drag.mode === 'top') {
      drag.start = clamp(snap(p.min, s), 0, drag.end - s);
    } else if (drag.mode === 'bottom') {
      drag.end = clamp(snap(p.min, s), drag.start + s, 1440);
    } else if (drag.mode === 'create') {
      const m = clamp(snap(p.min, s), 0, 1440);
      drag.start = Math.min(drag.anchor, m);
      drag.end = Math.max(drag.anchor + s, m);
    }
    // défilement automatique près des bords
    const r = weekEl.getBoundingClientRect();
    if (e.clientY < r.top + 50) weekEl.scrollTop -= 12;
    else if (e.clientY > r.bottom - 30) weekEl.scrollTop += 12;
  }
  function cancelDrag() {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    drag = null;
  }
  async function up() {
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointercancel', cancelDrag);
    const d = drag;
    drag = null;
    if (!d) return;
    if (d.mode === 'create') {
      edit = { day: d.day, start: minToHHMM(d.start), end: minToHHMM(d.moved ? d.end : d.start + 180 > 1440 ? 1440 : d.start + 180), clock: clocks[0]?.id || '', days: [d.day] };
      if (edit.end === '24:00') edit.end = '00:00';
      return;
    }
    if (!d.moved) { editBlock(d.b); return; }
    if (d.day === d.b.day && d.start === d.b.start && d.end === d.b.end) return;
    const nb = { day: d.day, start: d.start, end: d.end, clock: d.b.clock };
    try { await commitDrag(d, nb); } catch {} finally { load(); }
  }
  async function commitDrag(d, nb) {
    if (d.copy) {
      const r = await act(() => docs.save('grid', nb), `Plage dupliquée vers ${DAYS_LONG[d.day].toLowerCase()} ${minToHHMM(d.start)}`);
      if (r?.id) pushUndo('duplication', removeFn([r.id]));
    } else {
      const before = raw(d.b);
      Object.assign(d.b, nb); // affichage immédiat
      await act(() => docs.save('grid', { id: d.b.id, ...nb }));
      pushUndo(d.mode === 'move' ? 'déplacement' : 'changement d’horaire', restoreFn([before]));
    }
  }

  // ---------------------------------------------------------------- Formulaire
  function editBlock(b) {
    edit = { ...b, start: minToHHMM(b.start), end: b.end === 1440 ? '00:00' : minToHHMM(b.end), days: [b.day] };
  }
  async function save() {
    const s = hhmmToMin(edit.start), e = edit.end === '00:00' ? 1440 : hhmmToMin(edit.end);
    if (e <= s) return toast('La fin doit être après le début', 'err');
    if (edit.id) {
      const before = raw(blocks.find((b) => b.id === edit.id));
      await act(() => docs.save('grid', { id: edit.id, day: edit.day, start: s, end: e, clock: edit.clock }));
      pushUndo('modification', restoreFn([before]));
    } else {
      const ids = [];
      for (const d of edit.days) { const r = await act(() => docs.save('grid', { day: d, start: s, end: e, clock: edit.clock })); if (r?.id) ids.push(r.id); }
      pushUndo('ajout', removeFn(ids));
    }
    edit = null;
    load();
  }
  async function duplicateEdit() {
    const r = await act(() => docs.save('grid', { day: edit.day, start: hhmmToMin(edit.start), end: edit.end === '00:00' ? 1440 : hhmmToMin(edit.end), clock: edit.clock }), 'Plage dupliquée : déplacez-la où vous voulez');
    if (r?.id) pushUndo('duplication', removeFn([r.id]));
    edit = null;
    load();
  }
  async function remove() {
    const before = blocks.find((b) => b.id === edit.id);
    await act(() => docs.remove('grid', edit.id));
    if (before) pushUndo('suppression', recreateFn([before]));
    edit = null;
    load();
  }
  async function setDefault(id) {
    settings = await act(() => put('/settings', { default_clock: id || null }), 'Horloge par défaut enregistrée');
  }
  function toggleDay(d) {
    edit.days = edit.days.includes(d) ? edit.days.filter((x) => x !== d) : [...edit.days, d];
  }

  // ---------------------------------------------------------------- Copier / vider un jour
  async function doCopyDay() {
    const src = blocks.filter((b) => b.day === copyDay.from);
    const removed = copyDay.replace ? blocks.filter((b) => copyDay.to.includes(b.day)) : [];
    const created = [];
    for (const b of removed) await docs.remove('grid', b.id);
    for (const d of copyDay.to) {
      for (const b of src) { const r = await docs.save('grid', { day: d, start: b.start, end: b.end, clock: b.clock }); if (r?.id) created.push(r.id); }
    }
    pushUndo('copie de journée', async () => { await removeFn(created)(); await recreateFn(removed)(); });
    toast(`${src.length} plage(s) copiée(s) vers ${copyDay.to.length} jour(s)`);
    copyDay = null;
    load();
  }
  async function clearDay(d) {
    const list = blocks.filter((b) => b.day === d);
    if (!list.length || !confirm(`Vider le ${DAYS_LONG[d].toLowerCase()} (${list.length} plage(s)) ?`)) return;
    await act(removeFn(list.map((b) => b.id)), 'Journée vidée');
    pushUndo('journée vidée', recreateFn(list));
    copyDay = null;
    load();
  }
</script>

<div class="row wrap" style="margin-bottom:12px">
  <span class="muted small">En dehors des plages, l'antenne utilise l'horloge par défaut :</span>
  {#if settings}
    <select value={settings.default_clock || ''} onchange={(e) => setDefault(e.currentTarget.value)}>
      <option value="">Rotation libre (toute la bibliothèque)</option>
      {#each clocks as c}<option value={c.id}>{c.name}</option>{/each}
    </select>
  {/if}
  <div class="row right zoombar">
    <button class="small ghost" onclick={undo} disabled={!canUndo} title="Annuler (Ctrl+Z)"><Icon name="history" size={14} /> Annuler</button>
    <button class="small" onclick={() => zoom(0.8)} title="Dézoomer (Ctrl+molette, Ctrl+−)">−</button>
    <span class="mono tiny muted" style="min-width:42px;text-align:center">{Math.round((HOUR / 30) * 100)} %</span>
    <button class="small" onclick={() => zoom(1.25)} title="Zoomer (Ctrl+molette, Ctrl++)">+</button>
    <button class="small ghost" onclick={fit} title="Toute la journée à l'écran">24 h</button>
  </div>
</div>
<div class="tiny muted help">
  Cliquer ou glisser dans une case vide : nouvelle plage · glisser une plage : la déplacer (même vers un autre jour) · <b>Ctrl + glisser</b> : la dupliquer ·
  bords haut/bas : changer l'horaire · <b>Maj</b> : pas de 5 min · cliquer sur un jour : le copier vers d'autres jours · <b>Ctrl+Z</b> : annuler · ◆ émissions à heure fixe
</div>

<div class="week panel" class:dragging={!!drag} bind:this={weekEl}>
  <div class="hours">
    <div class="dh"></div>
    {#each Array(24) as _, h}<div class="h mono tiny" style="height:{HOUR}px">{String(h).padStart(2, '0')}h</div>{/each}
  </div>
  {#each DAYS as dname, d}
    <div class="day" class:today={d === todayIdx}>
      <button class="dh" onclick={() => (copyDay = { from: d, to: [], replace: true })} title="Copier ou vider ce jour">{dname}</button>
      <div class="cells" bind:this={dayEls[d]} style="height:{HOUR * 24}px;--hour:{HOUR}px" onpointerdown={(e) => startCreate(e, d)} role="presentation">
        {#each blocks.filter((b) => b.day === d) as b (b.id)}
          {@const c = clockOf(b.clock)}
          {@const moving = drag?.b?.id === b.id && drag.moved}
          <div class="block" class:ghosted={moving && !drag.copy} class:clash={clash(b)} role="button" tabindex="0"
            style="top:{(b.start / 60) * HOUR}px;height:{((b.end - b.start) / 60) * HOUR - 2}px;--c:{c?.color || 'var(--ink-2)'}"
            title="{c?.name || 'Horloge supprimée'} · {minToHHMM(b.start)}–{minToHHMM(b.end)}{clash(b) ? ' · ⚠ chevauche une autre plage' : ''}"
            onpointerdown={(e) => startBlock(e, b, 'move')} onkeydown={(e) => e.key === 'Enter' && editBlock(b)}>
            <span class="grip top" onpointerdown={(e) => startBlock(e, b, 'top')} role="presentation"></span>
            <b class="ellipsis">{#if clash(b)}⚠ {/if}{c?.name || 'Horloge supprimée'}</b>
            {#if (b.end - b.start) / 60 * HOUR > 30}<span class="tiny mono">{minToHHMM(b.start)}–{minToHHMM(b.end)} · {dur(b.end - b.start)}</span>{/if}
            <span class="grip bottom" onpointerdown={(e) => startBlock(e, b, 'bottom')} role="presentation"></span>
          </div>
        {/each}
        {#if drag?.moved && drag.day === d}
          {@const c = drag.b ? clockOf(drag.b.clock) : null}
          <div class="block preview" class:copy={drag.copy} style="top:{(drag.start / 60) * HOUR}px;height:{Math.max(14, ((drag.end - drag.start) / 60) * HOUR - 2)}px;--c:{c?.color || 'var(--accent)'}">
            <b class="ellipsis">{drag.copy ? '＋ Copie' : drag.mode === 'create' ? 'Nouvelle plage' : c?.name || ''}</b>
            <span class="tiny mono">{minToHHMM(drag.start)}–{minToHHMM(drag.end)} · {dur(drag.end - drag.start)}</span>
          </div>
        {/if}
        {#each evOn(d) as e}
          {#each timesOn(e, d) as t}
            <div class="ev" style="top:{(hhmmToMin(t) / 60) * HOUR - 7}px;--c:{e.color}" title="{t} · {e.name}">
              <span>◆</span><span class="ellipsis">{t} {e.name}</span>
            </div>
          {/each}
        {/each}
        {#if d === todayIdx}<div class="nowline" style="top:{(nowMin / 60) * HOUR}px"></div>{/if}
      </div>
    </div>
  {/each}
</div>

{#if edit}
  <Modal title={edit.id ? `Plage du ${DAYS_LONG[edit.day].toLowerCase()}` : 'Nouvelle plage'} onclose={() => (edit = null)} width={480}>
    {#if !clocks.length}<div class="chip warn">Créez d'abord une horloge (onglet Horloges)</div>{/if}
    <label class="field"><span>Horloge</span>
      <select bind:value={edit.clock}>{#each clocks as c}<option value={c.id}>{c.name}</option>{/each}</select>
    </label>
    <div class="row">
      <label class="field grow"><span>Début</span><input type="time" bind:value={edit.start} /></label>
      <label class="field grow"><span>Fin</span><input type="time" bind:value={edit.end} /><small>00:00 = minuit</small></label>
    </div>
    {#if edit.id}
      <label class="field"><span>Jour</span>
        <select bind:value={edit.day}>{#each DAYS_LONG as dn, d}<option value={d}>{dn}</option>{/each}</select>
      </label>
    {:else}
      <div class="field"><span>Jours</span>
        <div class="row wrap" style="gap:6px">
          {#each DAYS as dn, d}<button class="chip" class:on={edit.days.includes(d)} onclick={() => toggleDay(d)}>{dn}</button>{/each}
          <button class="chip" onclick={() => (edit.days = [0, 1, 2, 3, 4])}>Semaine</button>
          <button class="chip" onclick={() => (edit.days = [5, 6])}>Week-end</button>
          <button class="chip" onclick={() => (edit.days = [0, 1, 2, 3, 4, 5, 6])}>Tous</button>
        </div>
      </div>
    {/if}
    <div class="row">
      {#if edit.id}
        <button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>
        <button onclick={duplicateEdit} title="Ou Ctrl + glisser la plage">Dupliquer</button>
      {/if}
      <button class="primary right" onclick={save} disabled={!edit.clock}>Enregistrer</button>
    </div>
  </Modal>
{/if}

{#if copyDay}
  <Modal title={`${DAYS_LONG[copyDay.from]} : copier vers…`} onclose={() => (copyDay = null)} width={460}>
    <div class="small muted">{blocks.filter((b) => b.day === copyDay.from).length} plage(s) ce jour-là.</div>
    <div class="row wrap" style="gap:6px">
      {#each DAYS as dn, d}
        {#if d !== copyDay.from}<button class="chip" class:on={copyDay.to.includes(d)} onclick={() => (copyDay.to = copyDay.to.includes(d) ? copyDay.to.filter((x) => x !== d) : [...copyDay.to, d])}>{dn}</button>{/if}
      {/each}
      <button class="chip" onclick={() => (copyDay.to = [0, 1, 2, 3, 4].filter((d) => d !== copyDay.from))}>Semaine</button>
      <button class="chip" onclick={() => (copyDay.to = [0, 1, 2, 3, 4, 5, 6].filter((d) => d !== copyDay.from))}>Tous</button>
    </div>
    <label class="check small"><input type="checkbox" bind:checked={copyDay.replace} /> Remplacer les plages existantes de ces jours</label>
    <div class="row">
      <button class="danger" onclick={() => clearDay(copyDay.from)}><Icon name="trash" size={14} /> Vider ce jour</button>
      <button class="primary right" disabled={!copyDay.to.length || !blocks.some((b) => b.day === copyDay.from)} onclick={() => act(doCopyDay)}>Copier</button>
    </div>
  </Modal>
{/if}

<style>
  .zoombar { gap: 4px; }
  .help { margin: -4px 0 8px; line-height: 1.5; }
  .week { display: grid; grid-template-columns: 46px repeat(7, minmax(90px, 1fr)); padding: 0; overflow: auto; max-height: calc(100vh - 310px); }
  .week.dragging { user-select: none; cursor: grabbing; }
  .dh { height: 34px; position: sticky; top: 0; background: var(--bg-2); z-index: 5; display: grid; place-items: center; font-weight: 600; font-size: .85rem; border: 0; border-bottom: 1px solid var(--line); border-radius: 0; width: 100%; padding: 0; }
  button.dh:hover { color: var(--accent); }
  .day.today .dh { color: var(--accent); }
  .hours .h { color: var(--ink-2); text-align: right; padding-right: 6px; transform: translateY(-6px); }
  .day { border-left: 1px solid var(--line); }
  /* au doigt, glisser dans le vide fait défiler ; seules les plages se déplacent */
  .cells { position: relative; cursor: cell; touch-action: pan-x pan-y;
    background-image: repeating-linear-gradient(to bottom, transparent 0, transparent calc(var(--hour) - 1px), color-mix(in srgb, var(--line) 45%, transparent) calc(var(--hour) - 1px), color-mix(in srgb, var(--line) 45%, transparent) var(--hour)); }
  .cells:hover { background-color: rgba(var(--accent-rgb), .025); }
  .block { position: absolute; left: 3px; right: 3px; display: flex; flex-direction: column; align-items: flex-start; justify-content: flex-start; gap: 0; padding: 4px 7px; overflow: hidden; cursor: grab; border-radius: 6px;
    background: color-mix(in srgb, var(--c) 22%, var(--bg-3)); border: 1px solid color-mix(in srgb, var(--c) 55%, transparent); border-left: 3px solid var(--c); z-index: 1; text-align: left; font-size: .8rem; white-space: normal; }
  .block:hover { filter: brightness(1.12); }
  .block, .grip { touch-action: none; }
  .block.clash { outline: 1px dashed var(--warn); }
  .block.ghosted { opacity: .3; }
  .block.preview { z-index: 4; pointer-events: none; box-shadow: 0 4px 16px rgba(0,0,0,.45); outline: 2px solid var(--c); }
  .block.preview.copy { outline-style: dashed; }
  .grip { position: absolute; left: 0; right: 0; height: 6px; cursor: ns-resize; z-index: 2; }
  .grip.top { top: 0; }
  .grip.bottom { bottom: 0; }
  .grip:hover { background: color-mix(in srgb, var(--c) 50%, transparent); }
  .ev { position: absolute; left: 2px; right: 2px; z-index: 3; display: flex; gap: 4px; align-items: center; font-size: .68rem; color: var(--ink); pointer-events: none;
    background: color-mix(in srgb, var(--c) 70%, var(--bg)); border-radius: 4px; padding: 0 5px; height: 15px; box-shadow: 0 1px 4px rgba(0,0,0,.4); }
  .nowline { position: absolute; left: 0; right: 0; height: 2px; background: var(--err); z-index: 4; box-shadow: 0 0 8px var(--err); pointer-events: none; }
</style>
