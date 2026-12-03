<script>
  // Conducteur en direct, sur la page Antenne : la rubrique en cours, son temps,
  // les notes, la suivante, l'avance ou le retard. Ctrl + → : rubrique suivante.
  import { onMount } from 'svelte';
  import { docs, post, act } from '../lib/api.svelte.js';
  import { rd, startRundown, nextItem, prevItem, stopRundown, KINDS, mmss } from '../lib/rundown.svelte.js';
  import { basename } from '../lib/util.js';
  import Icon from './Icon.svelte';

  let now = $state(Date.now());
  let list = $state([]);
  let pick = $state('');
  onMount(() => {
    const t = setInterval(() => (now = Date.now()), 250);
    docs.list('rundowns').then((l) => (list = l)).catch(() => {});
    return () => clearInterval(t);
  });
  const L = $derived(rd.live);
  const item = $derived(L ? L.rundown.items[L.idx] : null);
  const nextIt = $derived(L ? L.rundown.items[L.idx + 1] : null);
  const elapsed = $derived(L ? (now - L.itemStart) / 1000 : 0);
  const left = $derived(item ? item.seconds - elapsed : 0);
  const planned = $derived(L ? L.rundown.items.slice(0, L.idx).reduce((a, x) => a + (+x.seconds || 0), 0) + Math.min(elapsed, item?.seconds || 0) : 0);
  const drift = $derived(L ? (now - L.showStart) / 1000 - planned : 0);
  const play = (it, mode) => act(() => post('/player/play', { path: it.path, mode }), mode === 'now' ? 'À l’antenne' : 'Passera après le titre en cours');
</script>

<div class="panel col rl">
  {#if L && item}
    <div class="row">
      <span class="tiny muted grow">CONDUCTEUR · {L.rundown.name} · {L.idx + 1}/{L.rundown.items.length}</span>
      <span class="tiny drift" class:late={drift > 30} class:early={drift < -30}>{Math.abs(drift) < 30 ? 'À l’heure' : drift > 0 ? `Retard ${mmss(drift)}` : `Avance ${mmss(-drift)}`}</span>
      <button class="ghost icon" title="Terminer le conducteur" onclick={() => confirm('Terminer ce conducteur ?') && stopRundown()}><Icon name="x" size={13} /></button>
    </div>
    <div class="row cur">
      <div class="grow" style="min-width:0">
        <span class="tiny kind">{KINDS[item.kind] || item.kind}</span>
        <div class="lbl ellipsis">{item.label}</div>
      </div>
      <div class="count num" class:soon={left >= 0 && left < 15} class:over={left < 0}>{mmss(left)}</div>
    </div>
    {#if item.notes}<div class="notes small">{item.notes}</div>{/if}
    {#if item.path}
      <div class="row"><button class="small primary" onclick={() => play(item, 'now')}><Icon name="play" size={13} /> Lancer {basename(item.path)}</button><button class="small" onclick={() => play(item, 'next')}>Après le titre</button></div>
    {/if}
    <div class="row">
      <button class="small" onclick={prevItem} disabled={L.idx === 0} title="Rubrique précédente">←</button>
      <span class="tiny muted grow ellipsis">Ensuite : {nextIt ? `${nextIt.label} (${mmss(nextIt.seconds)})` : 'fin'}</span>
      <button class="primary" onclick={nextItem} title="Ctrl + →">{nextIt ? 'Rubrique suivante →' : 'Terminer ✓'}</button>
    </div>
  {:else}
    <div class="row">
      <Icon name="log" size={15} />
      <select class="grow" bind:value={pick}>
        <option value="">Conducteur…</option>
        {#each list as r}<option value={r.id}>{r.name} ({r.items.length})</option>{/each}
      </select>
      <button class="primary small" disabled={!pick} onclick={() => startRundown(list.find((r) => r.id === pick))}><Icon name="onair" size={13} /> Démarrer</button>
    </div>
    {#if !list.length}<div class="tiny muted">Préparez d’abord un déroulé dans <a href="#/conducteur">Conducteur</a>.</div>{/if}
  {/if}
</div>

<style>
  /* ne jamais élargir la colonne des commandes de l'antenne */
  .rl { gap: 8px; border-color: color-mix(in srgb, var(--accent) 45%, var(--line)); width: 100%; min-width: 0; max-width: 100%; box-sizing: border-box; }
  .rl select { width: 0; min-width: 0; flex: 1 1 auto; }
  .rl .lbl, .rl .notes { overflow-wrap: anywhere; }
  .cur { align-items: center; }
  .kind { text-transform: uppercase; letter-spacing: .08em; color: var(--ink-2); }
  .lbl { font-size: 1.2rem; font-weight: 800; }
  .count { font-size: 2rem; font-weight: 800; color: var(--accent); }
  .count.soon { color: var(--warn); }
  .count.over { color: var(--err); }
  .notes { white-space: pre-wrap; background: var(--bg); padding: 8px 10px; border-radius: 8px; max-height: 120px; overflow: auto; }
  .drift { font-weight: 700; }
  .drift.late { color: var(--err); }
  .drift.early { color: var(--ok); }
</style>
