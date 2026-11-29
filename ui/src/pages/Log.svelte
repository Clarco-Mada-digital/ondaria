<script>
  import { onMount } from 'svelte';
  import { get } from '../lib/api.svelte.js';
  import { KIND_LABEL, KIND_COLOR, today } from '../lib/util.js';

  let date = $state(today());
  let rows = $state([]);
  let filter = $state('');

  async function load() {
    rows = await get(`/log?date=${date}`);
  }
  onMount(load);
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
