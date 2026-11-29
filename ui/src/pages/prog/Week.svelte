<script>
  import { onMount } from 'svelte';
  import { docs, get, put, act } from '../../lib/api.svelte.js';
  import { DAYS, DAYS_LONG, minToHHMM, hhmmToMin } from '../../lib/util.js';
  import Modal from '../../components/Modal.svelte';
  import Icon from '../../components/Icon.svelte';

  let blocks = $state([]);
  let clocks = $state([]);
  let events = $state([]);
  let settings = $state(null);
  let edit = $state(null);
  const HOUR = 30; // px par heure
  const todayIdx = (new Date().getDay() + 6) % 7;
  let nowMin = $state(new Date().getHours() * 60 + new Date().getMinutes());

  async function load() {
    [blocks, clocks, events, settings] = await Promise.all([docs.list('grid'), docs.list('clocks'), docs.list('events'), get('/settings')]);
  }
  let weekEl;
  onMount(() => {
    load().then(() => weekEl && (weekEl.scrollTop = Math.max(0, (nowMin / 60 - 2) * HOUR)));
    const t = setInterval(() => (nowMin = new Date().getHours() * 60 + new Date().getMinutes()), 30000);
    return () => clearInterval(t);
  });

  const clockOf = (id) => clocks.find((c) => c.id === id);
  const evOn = (d) => events.filter((e) => e.enabled && (e.days.length === 0 || e.days.includes(d)) && (e.dates.length === 0 || e.days.length));

  function newBlock(day, hour) {
    edit = { day, start: minToHHMM(hour * 60), end: minToHHMM(Math.min(24 * 60, hour * 60 + 180)), clock: clocks[0]?.id || '', days: [day] };
  }
  function editBlock(b) {
    edit = { ...b, start: minToHHMM(b.start), end: minToHHMM(b.end), days: [b.day] };
  }
  async function save() {
    const s = hhmmToMin(edit.start), e = edit.end === '00:00' ? 1440 : hhmmToMin(edit.end);
    if (e <= s) return alert('La fin doit être après le début');
    if (edit.id) {
      await act(() => docs.save('grid', { id: edit.id, day: edit.day, start: s, end: e, clock: edit.clock }));
    } else {
      for (const d of edit.days) await act(() => docs.save('grid', { day: d, start: s, end: e, clock: edit.clock }));
    }
    edit = null;
    load();
  }
  async function remove() {
    await act(() => docs.remove('grid', edit.id));
    edit = null;
    load();
  }
  async function setDefault(id) {
    settings = await act(() => put('/settings', { default_clock: id || null }), 'Horloge par défaut enregistrée');
  }
  function toggleDay(d) {
    edit.days = edit.days.includes(d) ? edit.days.filter((x) => x !== d) : [...edit.days, d];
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
  <span class="muted small right">Cliquez sur une case pour ajouter une plage · les ◆ sont les émissions à heure fixe</span>
</div>

<div class="week panel" bind:this={weekEl}>
  <div class="hours">
    <div class="dh"></div>
    {#each Array(24) as _, h}<div class="h mono tiny" style="height:{HOUR}px">{String(h).padStart(2, '0')}h</div>{/each}
  </div>
  {#each DAYS as dname, d}
    <div class="day" class:today={d === todayIdx}>
      <div class="dh">{dname}</div>
      <div class="cells" style="height:{HOUR * 24}px">
        {#each Array(24) as _, h}
          <button class="cell" style="top:{h * HOUR}px;height:{HOUR}px" onclick={() => newBlock(d, h)} aria-label="Ajouter"></button>
        {/each}
        {#each blocks.filter((b) => b.day === d) as b (b.id)}
          {@const c = clockOf(b.clock)}
          <button class="block" style="top:{(b.start / 60) * HOUR}px;height:{((b.end - b.start) / 60) * HOUR - 2}px;--c:{c?.color || 'var(--ink-2)'}" onclick={() => editBlock(b)}>
            <b class="ellipsis">{c?.name || 'Horloge supprimée'}</b>
            <span class="tiny mono">{minToHHMM(b.start)}–{minToHHMM(b.end)}</span>
          </button>
        {/each}
        {#each evOn(d) as e}
          {#each e.times as t}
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
    {#if !edit.id}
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
      {#if edit.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
      <button class="primary right" onclick={save} disabled={!edit.clock}>Enregistrer</button>
    </div>
  </Modal>
{/if}

<style>
  .week { display: grid; grid-template-columns: 46px repeat(7, minmax(90px, 1fr)); padding: 0; overflow: auto; max-height: calc(100vh - 290px); }
  .dh { height: 34px; position: sticky; top: 0; background: var(--bg-2); z-index: 3; display: grid; place-items: center; font-weight: 600; font-size: .85rem; border-bottom: 1px solid var(--line); }
  .day.today .dh { color: var(--accent); }
  .hours .h { color: var(--ink-2); text-align: right; padding-right: 6px; transform: translateY(-6px); }
  .day { border-left: 1px solid var(--line); }
  .cells { position: relative; }
  .cell { position: absolute; left: 0; right: 0; border: 0; border-radius: 0; border-bottom: 1px solid color-mix(in srgb, var(--line) 45%, transparent); background: transparent; padding: 0; }
  .cell:hover { background: rgba(var(--accent-rgb), .07); }
  .block { position: absolute; left: 3px; right: 3px; flex-direction: column; align-items: flex-start; justify-content: flex-start; gap: 0; padding: 4px 7px; overflow: hidden;
    background: color-mix(in srgb, var(--c) 22%, var(--bg-3)); border: 1px solid color-mix(in srgb, var(--c) 55%, transparent); border-left: 3px solid var(--c); z-index: 1; text-align: left; font-size: .8rem; white-space: normal; }
  .ev { position: absolute; left: 2px; right: 2px; z-index: 2; display: flex; gap: 4px; align-items: center; font-size: .68rem; color: var(--ink); pointer-events: none;
    background: color-mix(in srgb, var(--c) 70%, var(--bg)); border-radius: 4px; padding: 0 5px; height: 15px; box-shadow: 0 1px 4px rgba(0,0,0,.4); }
  .nowline { position: absolute; left: 0; right: 0; height: 2px; background: var(--err); z-index: 4; box-shadow: 0 0 8px var(--err); }
</style>
