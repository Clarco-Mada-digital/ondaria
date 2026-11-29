<script>
  import { onMount } from 'svelte';
  import { get } from '../../lib/api.svelte.js';
  import { DAYS_LONG, basename, today } from '../../lib/util.js';
  import Icon from '../../components/Icon.svelte';

  let days = $state(7);
  let rows = $state([]);
  let loading = $state(false);

  async function load() {
    loading = true;
    rows = await get(`/forecast?days=${days}`).finally(() => (loading = false));
  }
  onMount(load);

  const groups = $derived.by(() => {
    const m = new Map();
    for (const r of rows) {
      if (!m.has(r.date)) m.set(r.date, []);
      m.get(r.date).push(r);
    }
    return [...m.entries()];
  });
  const problems = $derived(rows.filter((r) => !r.ok).length);
  const dayName = (d) => (d === today() ? "Aujourd'hui" : DAYS_LONG[(new Date(d + 'T12:00').getDay() + 6) % 7]);
</script>

<div class="row" style="margin-bottom:14px">
  {#if !loading}
    {#if problems}
      <span class="chip warn big-chip"><Icon name="warn" size={15} /> {problems} point(s) à vérifier sur {days} jours</span>
    {:else if rows.length}
      <span class="chip ok big-chip"><Icon name="check" size={15} /> Tout est prêt pour les {days} prochains jours</span>
    {:else}
      <span class="muted">Aucune émission programmée sur cette période.</span>
    {/if}
  {/if}
  <div class="seg right">
    {#each [3, 7, 14, 31] as d}<button class:on={days === d} onclick={() => { days = d; load(); }}>{d} j</button>{/each}
  </div>
  <button onclick={load}><Icon name="refresh" size={14} /></button>
</div>
<p class="muted small" style="margin-top:0">Ondaria vérifie aussi tout seul chaque soir que les émissions du lendemain sont prêtes, et peut vous prévenir par Telegram (Réglages → Alertes).</p>

<div class="col">
  {#each groups as [date, list]}
    <div class="panel">
      <div class="row" style="margin-bottom:8px"><b>{dayName(date)}</b><span class="muted small mono">{date.split('-').reverse().join('/')}</span>
        {#if list.some((r) => !r.ok)}<span class="chip warn right">{list.filter((r) => !r.ok).length} à vérifier</span>{/if}</div>
      {#each list as r}
        <div class="fr" class:bad={!r.ok} style="--c:{r.color}">
          <span class="mono">{r.time}</span>
          <span class="swatch" style="background:{r.color};min-height:18px;width:4px"></span>
          <b class="ellipsis" style="min-width:140px">{r.name}</b>
          <span class="grow ellipsis small muted">{r.files.length ? r.files.map(basename).join(', ') : ''}</span>
          <span class="small" style="color:{r.ok ? 'var(--ok)' : 'var(--warn)'}">{r.ok ? '✓' : '⚠'} {r.reason}</span>
        </div>
      {/each}
    </div>
  {/each}
</div>

<style>
  .big-chip { font-size: .9rem; padding: 6px 12px; }
  .fr { display: flex; align-items: center; gap: 10px; padding: 7px 4px; border-top: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  .fr.bad { background: color-mix(in srgb, var(--warn) 7%, transparent); }
</style>
