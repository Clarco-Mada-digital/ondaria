<script>
  // Conducteur d'émission (fonction optionnelle) : préparer le déroulé, puis se
  // laisser guider pendant le direct (temps restant par rubrique, avance/retard).
  import { onMount } from 'svelte';
  import { docs, act, duplicateDoc } from '../lib/api.svelte.js';
  import { PALETTE, basename, clone } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';
  import { rd, startRundown } from '../lib/rundown.svelte.js';

  const KINDS = { rubrique: 'Rubrique', titre: 'Titre', jingle: 'Jingle', pub: 'Pub', intervention: 'Intervention', invite: 'Invité', note: 'Note' };
  let list = $state([]);
  let sel = $state(null);
  let dirty = $state(false);
  let picking = $state(null);

  async function load() {
    list = await docs.list('rundowns');
  }
  onMount(() => {
    load();
    return () => {};
  });
  function create() {
    sel = { name: 'Nouvelle émission', color: PALETTE[list.length % PALETTE.length], start: '', items: [{ kind: 'jingle', label: 'Générique', seconds: 30, path: '', notes: '' }, { kind: 'rubrique', label: 'Ouverture', seconds: 180, path: '', notes: 'Bonjour, bienvenue…' }] };
    dirty = true;
    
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

</script>

<div class="page">
  <div class="page-head">
    <div><h1>Conducteur d’émission</h1><p>Préparez ici le déroulé de vos directs. Pendant l’émission, il s’affiche sur la page <a href="#/antenne">Antenne</a>, dans l’onglet « Conducteur » (à côté du Cartwall) : rubrique en cours, temps restant, notes, avance ou retard. Rubrique suivante : bouton ou Ctrl + →.</p></div>
  </div>

  {#if rd.live}
    <div class="panel row wrap" style="margin-bottom:var(--gap);border-color:var(--accent)">
      <Icon name="onair" size={16} />
      <span class="grow">Direct en cours : <b>{rd.live.rundown.name}</b> · {rd.live.idx + 1}/{rd.live.rundown.items.length}</span>
      <a class="btn primary" href="#/antenne">Suivre sur la page Antenne (onglet Conducteur)</a>
    </div>
  {/if}
  <div class="split">
    <div class="col">
      <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouveau conducteur</button>
      <div class="card-list">
        {#each list as r (r.id)}
          <button class="item-card" class:sel={sel?.id === r.id} onclick={() => { sel = clone(r); dirty = false;  }}>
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
          <button class="primary" disabled={!sel.items.length} onclick={async () => { if (dirty) await save(); startRundown(sel); location.hash = '#/antenne'; }}><Icon name="onair" size={15} /> Démarrer le direct</button>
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
</style>
