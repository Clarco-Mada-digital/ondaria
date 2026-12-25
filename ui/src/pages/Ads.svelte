<script>
  import { onMount } from 'svelte';
  import { docs, get, act, download, duplicateDoc } from '../lib/api.svelte.js';
  import { on, features } from '../lib/features.svelte.js';
  import { DAYS, basename, clone, today } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';

  let camps = $state([]);
  let sel = $state(null);
  let dirty = $state(false);
  let picking = $state(false);
  let playsToday = $state({});
  let repFrom = $state('');
  let repTo = $state(today());
  let repMonth = $state(today().slice(0, 7));

  async function load() {
    camps = await docs.list('campaigns');
    const log = await get(`/log?date=${today()}`).catch(() => []);
    const counts = {};
    for (const r of log) if (r.kind === 'spot') counts[r.origin] = (counts[r.origin] || 0) + 1;
    playsToday = counts;
  }
  onMount(load);

  function create() {
    sel = { name: 'Nouvelle campagne', advertiser: '', enabled: true, from: today(), until: '', files: [], max_per_day: 6, hours: [], days: [], priority: 0 };
    dirty = true;
  }
  async function save() {
    sel = await act(() => docs.save('campaigns', sel), 'Campagne enregistrée');
    dirty = false;
    load();
  }
  async function duplicate() {
    // désactivée : sinon les spots passeraient deux fois plus souvent
    sel = await act(() => duplicateDoc('campaigns', sel, (x) => (x.enabled = false)), 'Copie créée (désactivée) : modifiez-la puis activez-la');
    dirty = false;
    load();
  }
  async function remove() {
    if (!confirm(`Supprimer la campagne « ${sel.name} » ?`)) return;
    await act(() => docs.remove('campaigns', sel.id));
    sel = null;
    load();
  }
  const toggle = (arr, v) => (arr.includes(v) ? arr.filter((x) => x !== v) : [...arr, v].sort((a, b) => a - b));
  const status = (c) => {
    const t = today();
    if (!c.enabled) return ['désactivée', ''];
    if (c.from && c.from > t) return ['à venir', 'warn'];
    if (c.until && c.until < t) return ['terminée', ''];
    return ['en cours', 'ok'];
  };
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Pub & spots</h1>
      <p>Les campagnes passent dans les écrans publicitaires de vos horloges : période, nombre de passages par jour, tranches horaires, rotation des spots. Le rapport de diffusion sert de preuve pour l'annonceur.</p></div>
  </div>
  <div class="split">
    <div class="col">
      <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouvelle campagne</button>
      <div class="card-list">
        {#each camps as c (c.id)}
          {@const [st, cls] = status(c)}
          {@const n = playsToday['Pub · ' + c.name] || 0}
          <button class="item-card" class:sel={sel?.id === c.id} onclick={() => { sel = clone(c); dirty = false; }}>
            <span class="swatch" style="background:#d0574f"></span>
            <span class="grow" style="min-width:0">
              <b class="ellipsis" style="display:block">{c.name}</b>
              <span class="tiny muted">{c.advertiser || '—'} · {c.files.length} spot(s)</span>
              <div class="quota"><div style="width:{c.max_per_day ? Math.min(100, (n / c.max_per_day) * 100) : 0}%"></div></div>
              <span class="tiny muted">aujourd'hui : {n}{c.max_per_day ? ' / ' + c.max_per_day : ''}</span>
            </span>
            <span class="chip {cls}">{st}</span>
          </button>
        {:else}
          <div class="empty small">Aucune campagne. Pensez à ajouter un « Écran publicitaire » dans vos horloges.</div>
        {/each}
      </div>
    </div>

    {#if sel}
      <div class="panel col">
        <div class="row">
          <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
          <label class="check"><input type="checkbox" bind:checked={sel.enabled} onchange={() => (dirty = true)} /> Active</label>
        </div>
        <div class="grid2">
          <label class="field"><span>Annonceur</span><input bind:value={sel.advertiser} oninput={() => (dirty = true)} /></label>
          <label class="field"><span>Passages max. par jour <small>(0 = illimité)</small></span><input type="number" min="0" bind:value={sel.max_per_day} oninput={() => (dirty = true)} /></label>
          <label class="field"><span>Début</span><input type="date" bind:value={sel.from} onchange={() => (dirty = true)} /></label>
          <label class="field"><span>Fin</span><input type="date" bind:value={sel.until} onchange={() => (dirty = true)} /></label>
          {#if on('invoicing')}
            <label class="field"><span>Prix par passage <small>({features.value.invoicing?.currency || 'Ar'})</small></span><input type="number" min="0" bind:value={sel.unit_price} oninput={() => (dirty = true)} /></label>
            <label class="field"><span>Ou forfait pour la campagne <small>(remplace le prix par passage)</small></span><input type="number" min="0" bind:value={sel.flat_price} oninput={() => (dirty = true)} /></label>
          {/if}
          <label class="field"><span>Priorité : {sel.priority}</span><input type="range" min="-5" max="5" bind:value={sel.priority} oninput={() => (dirty = true)} /><small>Les plus prioritaires passent en premier dans l'écran</small></label>
        </div>
        <div class="field"><span>Jours <small>(aucun = tous)</small></span>
          <div class="row wrap" style="gap:6px">{#each DAYS as d, i}<button class="chip" class:on={sel.days.includes(i)} onclick={() => { sel.days = toggle(sel.days, i); dirty = true; }}>{d}</button>{/each}</div>
        </div>
        <div class="field"><span>Heures autorisées <small>(aucune = toute la journée)</small></span>
          <div class="hours">{#each Array(24) as _, h}<button class="chip mono" class:on={sel.hours.includes(h)} onclick={() => { sel.hours = toggle(sel.hours, h); dirty = true; }}>{h}h</button>{/each}</div>
        </div>
        <div class="field"><span>Spots (diffusés en alternance)</span>
          <div class="card-list">
            {#each sel.files as f, i}
              <div class="row spot"><Icon name="file" size={15} /><span class="grow ellipsis small">{basename(f)}</span>
                <button class="ghost icon danger" onclick={() => { sel.files = sel.files.filter((_, j) => j !== i); dirty = true; }}><Icon name="x" size={13} /></button></div>
            {/each}
            <button onclick={() => (picking = true)}><Icon name="plus" size={14} /> Ajouter un spot</button>
          </div>
        </div>
        <div class="row">
          {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
          {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
          {#if dirty}<span class="chip warn right">Non enregistré</span>{/if}
          <button class="primary" class:right={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
        </div>
        {#if sel.id}
          <div class="hr"></div>
          <div class="label">Rapport de diffusion</div>
          <div class="row wrap">
            <input type="date" bind:value={repFrom} /> <span class="muted">→</span> <input type="date" bind:value={repTo} />
            <button onclick={() => act(() => download(`/report/campaign/${sel.id}?from=${repFrom}&to=${repTo}`, 'rapport.csv'))}><Icon name="download" size={14} /> Télécharger (CSV / Excel)</button>
            {#if on('invoicing')}
              <button class="primary" disabled={dirty} title={dirty ? 'Enregistrez d’abord' : ''} onclick={() => act(() => download(`/facture/${sel.id}?from=${repFrom}&to=${repTo}`, 'facture.html'))}><Icon name="file" size={14} /> Facture et attestation</button>
            {/if}
          </div>
          <div class="row wrap">
            <label class="row" style="gap:6px"><span class="muted">Mois</span> <input type="month" bind:value={repMonth} max={today().slice(0, 7)} /></label>
            <button disabled={dirty || !repMonth} title={dirty ? 'Enregistrez d’abord' : ''} onclick={() => act(() => download(`/rapport-annonceur?annonceur=${encodeURIComponent(sel.advertiser?.trim() || sel.name)}&mois=${repMonth}`, 'rapport.pdf'))}><Icon name="file" size={14} /> Rapport du mois (PDF)</button>
            <small class="muted">Toutes les campagnes de « {sel.advertiser?.trim() || sel.name} », avec le jour et l’heure de chaque passage.</small>
          </div>
          {#if on('invoicing')}<small class="muted">La facture compte les passages réellement diffusés sur la période (journal de diffusion) et joint l’attestation détaillée. Ouvrez le fichier puis « Imprimer / PDF ». Chaque facture reçoit un numéro qui se suit.</small>{/if}
        {/if}
      </div>
    {:else}
      <div class="empty">Sélectionnez ou créez une campagne</div>
    {/if}
  </div>
</div>

{#if picking}<FilePicker onclose={() => (picking = false)} onpick={(p) => { sel.files = [...sel.files, p]; picking = false; dirty = true; }} />{/if}

<style>
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .hours { display: grid; grid-template-columns: repeat(12, 1fr); gap: 4px; }
  .hours .chip { justify-content: center; padding: 3px 0; }
  .spot { padding: 6px 8px; background: var(--bg); border-radius: 6px; }
  .quota { height: 3px; background: var(--bg-3); border-radius: 3px; margin: 5px 0 2px; overflow: hidden; }
  .quota div { height: 100%; background: #d0574f; }
</style>
