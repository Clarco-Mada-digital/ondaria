<script>
  import { onMount } from 'svelte';
  import { get, getToken } from '../lib/api.svelte.js';
  import { on } from '../lib/features.svelte.js';
  import { preview } from '../lib/cue.svelte.js';
  import Icon from '../components/Icon.svelte';
  import { KIND_LABEL, KIND_COLOR, today } from '../lib/util.js';

  let date = $state(today());
  let rows = $state([]);
  let filter = $state('');

  async function load() {
    rows = await get(`/log?date=${date}`);
  }
  onMount(load);

  // Enregistreur d'antenne (fonction optionnelle)
  let rec = $state(null);
  let audioSrc = $state('');
  let audioEl = $state(null);
  async function loadRec() {
    rec = await get('/enregistrements').catch(() => null);
  }
  $effect(() => { if (on('logger')) loadRec(); });
  const recDay = $derived(rec?.days?.find((d) => d.day === date));
  const fileUrl = (p, dl) => `/api/enregistrements/fichier?path=${encodeURIComponent(p)}&token=${encodeURIComponent(getToken())}${dl ? '&dl=1' : ''}`;
  async function listen(h) {
    const where = await preview(h.path);
    if (where !== 'browser') { audioSrc = ''; return; }
    audioSrc = fileUrl(h.path);
    setTimeout(() => audioEl?.play().catch(() => {}), 50);
  }
  const mo = (b) => (b / 1e6).toFixed(0) + ' Mo';
  const shown = $derived(filter ? rows.filter((r) => r.kind === filter) : rows);
  const counts = $derived(rows.reduce((m, r) => ((m[r.kind] = (m[r.kind] || 0) + 1), m), {}));
  const dur = (r) => {
    if (!r.ended_at) return '';
    const s = (new Date(r.ended_at) - new Date(r.started_at)) / 1000;
    return `${Math.floor(s / 60)}:${String(Math.round(s % 60)).padStart(2, '0')}`;
  };
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Journal de diffusion</h1><p>Tout ce qui est passé à l'antenne, à la seconde près.</p></div>
    <div class="row right"><input type="date" bind:value={date} onchange={load} /></div>
  </div>
  {#if on('logger')}
    <div class="panel col rec">
      <div class="row"><h3 class="grow" style="margin:0"><Icon name="mic" size={16} /> Enregistrements de l’antenne · {date.split('-').reverse().join('/')}</h3>
        {#if rec}<span class="tiny muted">{rec.days.length} jour(s) gardé(s)</span>{/if}</div>
      {#if recDay}
        <div class="hours">
          {#each recDay.hours as h}
            <div class="hour">
              <b class="mono">{h.hour}</b>
              <span class="tiny muted">{mo(h.size)}</span>
              <button class="ghost icon" title="Réécouter" onclick={() => listen(h)}><Icon name="play" size={13} /></button>
              <a class="ghost icon btn" title="Télécharger" href={fileUrl(h.path)} download><Icon name="download" size={13} /></a>
            </div>
          {/each}
        </div>
      {:else}
        <div class="small muted">Aucun enregistrement ce jour-là.</div>
      {/if}
      {#if audioSrc}<audio bind:this={audioEl} src={audioSrc} controls style="width:100%"></audio>{/if}
    </div>
  {/if}
  <div class="row wrap" style="margin-bottom:12px">
    <button class="chip" class:on={!filter} onclick={() => (filter = '')}>Tout · {rows.length}</button>
    {#each Object.entries(counts) as [k, n]}<button class="chip" class:on={filter === k} onclick={() => (filter = k)}>{KIND_LABEL[k] || k} · {n}</button>{/each}
  </div>
  <div class="panel">
    <table class="list">
      <thead><tr><th>Heure</th><th>Titre</th><th>Type</th><th>Origine</th><th>Durée</th></tr></thead>
      <tbody>
        {#each shown as r}
          <tr>
            <td class="mono small">{r.started_at.slice(11, 19)}</td>
            <td><b>{r.title}</b> <span class="muted small">{r.artist}</span></td>
            <td><span class="chip" style="color:{KIND_COLOR[r.kind]}">{KIND_LABEL[r.kind] || r.kind}</span></td>
            <td class="small muted">{r.origin}</td>
            <td class="mono small muted">{dur(r)}</td>
          </tr>
        {:else}
          <tr><td colspan="5"><div class="empty">Rien n'a été diffusé ce jour-là.</div></td></tr>
        {/each}
      </tbody>
    </table>
  </div>
</div>

<style>
  .rec { margin-bottom: 14px; }
  .hours { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 6px; }
  .hour { display: flex; align-items: center; gap: 6px; padding: 4px 8px; border: 1px solid var(--line); border-radius: 8px; }
  .hour .tiny { flex: 1; }
</style>
