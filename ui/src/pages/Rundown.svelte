<script>
  // Conducteur d'émission (fonction optionnelle) : préparer le déroulé, puis se
  // laisser guider pendant le direct (temps restant par rubrique, avance/retard).
  import { onMount } from 'svelte';
  import { docs, post, act, live, duplicateDoc } from '../lib/api.svelte.js';
  import { PALETTE, basename, clone } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';

  const KINDS = { rubrique: 'Rubrique', titre: 'Titre', jingle: 'Jingle', pub: 'Pub', intervention: 'Intervention', invite: 'Invité', note: 'Note' };
  let list = $state([]);
  let sel = $state(null);
  let dirty = $state(false);
  let picking = $state(null);
  // Direct : position et horloge de la rubrique en cours
  let liveIdx = $state(-1);
  let itemStart = $state(0);
  let showStart = $state(0);
  let now = $state(Date.now());

  async function load() {
    list = await docs.list('rundowns');
  }
  onMount(() => {
    load();
    const t = setInterval(() => (now = Date.now()), 250);
    return () => clearInterval(t);
  });
  function create() {
    sel = { name: 'Nouvelle émission', color: PALETTE[list.length % PALETTE.length], start: '', items: [{ kind: 'jingle', label: 'Générique', seconds: 30, path: '', notes: '' }, { kind: 'rubrique', label: 'Ouverture', seconds: 180, path: '', notes: 'Bonjour, bienvenue…' }] };
    dirty = true;
    liveIdx = -1;
  }
  async function save() {
    sel = await act(() => docs.save('rundowns', sel), 'Conducteur enregistré');
    dirty = false;
    load();
  }
  async function remove() {
    if (!confirm(`Supprimer le conducteur « ${sel.name} » ?`)) return;
    await act(() => docs.remove('rundowns', sel.id));
    sel = null;
    load();
  }
  async function duplicate() {
    sel = await act(() => duplicateDoc('rundowns', sel), 'Copie créée');
    load();
  }
  const add = (kind) => { sel.items = [...sel.items, { kind, label: KINDS[kind], seconds: kind === 'jingle' ? 15 : 120, path: '', notes: '' }]; dirty = true; };
  const move = (i, d) => { const a = [...sel.items]; const [x] = a.splice(i, 1); a.splice(i + d, 0, x); sel.items = a; dirty = true; };
  const mmss = (s) => `${s < 0 ? '-' : ''}${Math.floor(Math.abs(s) / 60)}:${String(Math.floor(Math.abs(s) % 60)).padStart(2, '0')}`;
  const total = $derived((sel?.items || []).reduce((a, x) => a + (+x.seconds || 0), 0));
  const setDur = (it, v) => { const [m, s] = String(v).split(':'); it.seconds = s === undefined ? Math.round(+m * 60) : (+m || 0) * 60 + (+s || 0); dirty = true; };

  // ---- Direct
  function goLive() { liveIdx = 0; itemStart = Date.now(); showStart = Date.now(); }
  function next() { if (liveIdx < sel.items.length - 1) { liveIdx++; itemStart = Date.now(); } else { liveIdx = -1; } }
  function prev() { if (liveIdx > 0) { liveIdx--; itemStart = Date.now(); } }
  const item = $derived(sel && liveIdx >= 0 ? sel.items[liveIdx] : null);
  const elapsed = $derived((now - itemStart) / 1000);
  const left = $derived(item ? item.seconds - elapsed : 0);
  // retard : temps passé depuis le début - temps prévu pour les rubriques déjà faites
  const planned = $derived(sel && liveIdx >= 0 ? sel.items.slice(0, liveIdx).reduce((a, x) => a + (+x.seconds || 0), 0) + Math.min(elapsed, item?.seconds || 0) : 0);
  const drift = $derived(liveIdx >= 0 ? (now - showStart) / 1000 - planned : 0);
  const play = (it, mode) => act(() => post('/player/play', { path: it.path, mode }), mode === 'now' ? 'À l’antenne' : 'Passera après le titre en cours');
  const micOn = $derived(!!live.status?.snapshot?.mic_open);
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Conducteur d’émission</h1><p>Préparez le déroulé, puis laissez-vous guider pendant le direct : temps restant par rubrique, avance ou retard, fichiers à lancer.</p></div>
  </div>

  {#if sel && liveIdx >= 0 && item}
    <div class="panel livebox">
      <div class="row wrap">
        <span class="chip" class:accent={micOn}>{micOn ? '● Micro ouvert' : 'Micro fermé'}</span>
        <b class="grow">{sel.name} · {liveIdx + 1}/{sel.items.length}</b>
        <span class="drift" class:late={drift > 30} class:early={drift < -30}>{Math.abs(drift) < 30 ? 'À l’heure' : drift > 0 ? `Retard ${mmss(drift)}` : `Avance ${mmss(-drift)}`}</span>
        <button class="ghost" onclick={() => (liveIdx = -1)}>Terminer</button>
      </div>
      <div class="now">
        <span class="kind">{KINDS[item.kind] || item.kind}</span>
        <div class="label">{item.label}</div>
        <div class="count num" class:over={left < 0} class:soon={left >= 0 && left < 15}>{mmss(left)}</div>
        {#if item.notes}<div class="notes">{item.notes}</div>{/if}
        {#if item.path}
          <div class="row"><button class="primary" onclick={() => play(item, 'now')}><Icon name="play" size={14} /> Lancer {basename(item.path)}</button><button onclick={() => play(item, 'next')}>Après le titre</button></div>
        {/if}
      </div>
      <div class="row">
        <button onclick={prev} disabled={liveIdx === 0}>← Précédent</button>
        <div class="grow small muted ellipsis">Ensuite : {sel.items[liveIdx + 1] ? `${KINDS[sel.items[liveIdx + 1].kind]} · ${sel.items[liveIdx + 1].label} (${mmss(sel.items[liveIdx + 1].seconds)})` : 'fin de l’émission'}</div>
        <button class="primary big" onclick={next}>{liveIdx < sel.items.length - 1 ? 'Rubrique suivante →' : 'Terminer ✓'}</button>
      </div>
    </div>
  {/if}

  <div class="split">
    <div class="col">
      <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouveau conducteur</button>
      <div class="card-list">
        {#each list as r (r.id)}
          <button class="item-card" class:sel={sel?.id === r.id} onclick={() => { sel = clone(r); dirty = false; liveIdx = -1; }}>
            <span class="swatch" style="background:{r.color}"></span>
            <span class="grow"><b>{r.name}</b><span class="tiny muted" style="display:block">{r.items.length} élément(s) · {mmss(r.items.reduce((a, x) => a + (+x.seconds || 0), 0))}{r.start ? ' · ' + r.start : ''}</span></span>
          </button>
        {:else}<div class="empty small">Préparez le déroulé de vos émissions en direct.</div>{/each}
      </div>
    </div>

    {#if sel}
      <div class="panel col">
        <div class="row">
          <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
          <label class="field" style="width:120px"><span>Début prévu</span><input type="time" bind:value={sel.start} onchange={() => (dirty = true)} /></label>
        </div>
        <div class="small muted">Durée totale : <b>{mmss(total)}</b>{sel.start ? ` · fin prévue vers ${(() => { const [h, m] = sel.start.split(':').map(Number); const e = h * 60 + m + Math.round(total / 60); return `${String(Math.floor(e / 60) % 24).padStart(2, '0')}:${String(e % 60).padStart(2, '0')}`; })()}` : ''}</div>

        {#each sel.items as it, i}
          <div class="it">
            <div class="row">
              <select bind:value={it.kind} onchange={() => (dirty = true)} style="width:130px">{#each Object.entries(KINDS) as [k, l]}<option value={k}>{l}</option>{/each}</select>
              <input class="grow" bind:value={it.label} oninput={() => (dirty = true)} />
              <input class="num" style="width:70px" value={mmss(it.seconds)} onchange={(e) => setDur(it, e.currentTarget.value)} title="durée (min:s)" />
              <button class="ghost icon" disabled={i === 0} onclick={() => move(i, -1)}><Icon name="up" size={13} /></button>
              <button class="ghost icon" disabled={i === sel.items.length - 1} onclick={() => move(i, 1)}><Icon name="down" size={13} /></button>
              <button class="ghost icon danger" onclick={() => { sel.items = sel.items.filter((_, k) => k !== i); dirty = true; }}><Icon name="x" size={13} /></button>
            </div>
            <div class="row">
              <input class="grow small" bind:value={it.notes} oninput={() => (dirty = true)} placeholder="Notes pour l’animateur (questions, chiffres, nom de l’invité…)" />
              <button class="small" onclick={() => (picking = i)}><Icon name="file" size={13} /> {it.path ? basename(it.path) : 'Fichier'}</button>
              {#if it.path}<button class="ghost icon" onclick={() => { it.path = ''; dirty = true; }}>✕</button>{/if}
            </div>
          </div>
        {/each}
        <div class="row wrap">{#each Object.entries(KINDS) as [k, l]}<button class="small" onclick={() => add(k)}><Icon name="plus" size={12} /> {l}</button>{/each}</div>

        <div class="row">
          {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /></button><button onclick={duplicate}><Icon name="copy" size={14} /> Dupliquer</button>{/if}
          {#if dirty}<span class="chip warn">Non enregistré</span>{/if}
          <button class="right" onclick={save}><Icon name="check" size={14} /> Enregistrer</button>
          <button class="primary" disabled={!sel.items.length} onclick={async () => { if (dirty) await save(); goLive(); }}><Icon name="onair" size={15} /> Démarrer le direct</button>
        </div>
      </div>
    {:else}
      <div class="empty">Sélectionnez ou créez un conducteur</div>
    {/if}
  </div>
</div>

{#if picking !== null}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.items[picking].path = p; picking = null; dirty = true; }} />{/if}

<style>
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .it { display: flex; flex-direction: column; gap: 6px; padding: 8px; border: 1px solid var(--line); border-radius: 8px; }
  .livebox { margin-bottom: var(--gap); border-color: var(--accent); display: flex; flex-direction: column; gap: 12px; }
  .now { text-align: center; padding: 10px 0; display: flex; flex-direction: column; gap: 8px; align-items: center; }
  .now .kind { text-transform: uppercase; letter-spacing: .1em; font-size: .75rem; color: var(--ink-2); }
  .now .label { font-size: 1.8rem; font-weight: 800; }
  .count { font-size: 4rem; font-weight: 800; color: var(--accent); line-height: 1; }
  .count.soon { color: var(--warn); }
  .count.over { color: var(--err); }
  .notes { font-size: 1.1rem; white-space: pre-wrap; max-width: 760px; background: var(--bg); padding: 10px 14px; border-radius: 10px; }
  .drift { font-weight: 700; }
  .drift.late { color: var(--err); }
  .drift.early { color: var(--ok); }
  .big { padding: 12px 18px; }
</style>
