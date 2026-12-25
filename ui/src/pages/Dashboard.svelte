<script>
  // Tableau de bord (fonction optionnelle) : écoute, diffusion, pubs, incidents.
  import { onMount } from 'svelte';
  import { get } from '../lib/api.svelte.js';
  import { features } from '../lib/features.svelte.js';
  import { KIND_LABEL } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';

  let days = $state(7);
  let d = $state(null);
  async function load() {
    d = await get(`/tableau-de-bord?days=${days}`).catch(() => null);
  }
  onMount(load);
  const cur = $derived(features.value?.invoicing?.currency || 'Ar');
  const totalPlays = $derived((d?.by_kind || []).reduce((a, k) => a + k.n, 0));
  const adsTotal = $derived((d?.ads || []).reduce((a, x) => a + x.n, 0));
  const revenue = $derived((d?.ads || []).reduce((a, x) => a + x.revenue, 0));
  const peak = $derived((d?.listeners || []).reduce((a, x) => Math.max(a, x.max), 0));
  const fmt = (n) => Math.round(n).toLocaleString('fr-FR');

  const hours = $derived(d?.hours || []);
  const hourTop = $derived(Math.max(1, ...hours.map((h) => h || 0)));
  const one = (n) => n.toLocaleString('fr-FR', { maximumFractionDigits: 1 });

  // Courbe des auditeurs (SVG)
  const W = 760, H = 180, P = 28;
  const chart = $derived.by(() => {
    const pts = d?.listeners || [];
    if (pts.length < 2) return null;
    const max = Math.max(1, ...pts.map((p) => p.max));
    const x = (i) => P + (i * (W - P * 2)) / (pts.length - 1);
    const y = (v) => H - P - (v / max) * (H - P * 2);
    const line = (key) => pts.map((p, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${y(p[key]).toFixed(1)}`).join(' ');
    const area = `${line('avg')} L${x(pts.length - 1)},${H - P} L${x(0)},${H - P} Z`;
    return { avg: line('avg'), max: line('max'), area, top: max, first: pts[0].t, last: pts[pts.length - 1].t };
  });
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Tableau de bord</h1><p>Écoute, diffusion, publicité et incidents de la station.</p></div>
    <div class="row right seg">
      {#each [[1, '24 h'], [7, '7 jours'], [30, '30 jours'], [90, '3 mois']] as [v, l]}<button class:on={days === v} onclick={() => { days = v; load(); }}>{l}</button>{/each}
    </div>
  </div>

  {#if d}
    <div class="kpis">
      <div class="panel kpi"><span class="lbl">Pic d’auditeurs Internet</span><b>{fmt(peak)}</b></div>
      <div class="panel kpi"><span class="lbl">Éléments diffusés</span><b>{fmt(totalPlays)}</b></div>
      <div class="panel kpi"><span class="lbl">Spots publicitaires</span><b>{fmt(adsTotal)}</b>{#if revenue}<span class="small muted">{fmt(revenue)} {cur}</span>{/if}</div>
      <div class="panel kpi" class:bad={d.dead_air || d.outages}><span class="lbl">Incidents</span><b>{d.dead_air + d.outages}</b><span class="small muted">{d.dead_air} blanc(s) · {d.outages} coupure(s) de flux</span></div>
    </div>

    <div class="panel">
      <h3 style="margin:0 0 8px"><Icon name="stream" size={16} /> Auditeurs Internet</h3>
      <div class="row wrap small" style="margin-bottom:8px">
        <span class="muted">En ce moment :</span>
        {#each d.now || [] as s}<span class="chip"><span data-brut>{s.name}</span> : <b class="num">{s.n ?? '?'}</b></span>{/each}
        <span class="chip">Écoute intégrée : <b class="num">{d.direct || 0}</b></span>
        {#if (d.now || []).some((s) => s.n == null)}<span class="tiny muted">? = ce serveur ne donne pas son nombre d’auditeurs</span>{/if}
      </div>
      {#if chart}
        <svg viewBox="0 0 {W} {H}" class="chart" role="img" aria-label="Auditeurs dans le temps">
          <line x1={P} y1={H - P} x2={W - P} y2={H - P} class="axis" />
          <text x={P} y={P - 8} class="tick">{chart.top} max</text>
          <path d={chart.area} class="area" />
          <path d={chart.max} class="lmax" />
          <path d={chart.avg} class="lavg" />
          <text x={P} y={H - 8} class="tick">{chart.first}</text>
          <text x={W - P} y={H - 8} class="tick" text-anchor="end">{chart.last}</text>
        </svg>
        <div class="tiny muted">Trait plein : moyenne · pointillés : maximum. Relevé toutes les 5 minutes depuis l’activation du tableau de bord.</div>
      {:else}
        <div class="small muted">Les relevés commencent à l’activation du tableau de bord (un toutes les 5 minutes) : revenez un peu plus tard.</div>
      {/if}
    </div>

    <div class="grid2" style="margin-top:var(--gap)">
      <div class="panel">
        <h3 style="margin:0 0 8px">Écoute par émission</h3>
        {#each d.programs || [] as p}
          <div class="bar"><span class="grow ellipsis"><b>{p.name}</b></span><span class="tiny muted">{p.show ? 'émission' : 'horloge'}</span><span class="num" title={`${p.days} jour(s) relevé(s)`}>{one(p.avg)} <small class="muted">max {p.max}</small></span>
            <div class="fill" style="width:{d.programs[0].avg ? (p.avg / d.programs[0].avg) * 100 : 0}%"></div></div>
        {:else}<div class="small muted">Rien sur la période.</div>{/each}
        <div class="tiny muted" style="margin-top:6px">Auditeurs en moyenne pendant que l’émission ou l’horloge passait.</div>
      </div>
      <div class="panel">
        <h3 style="margin:0 0 8px">Écoute par heure de la journée</h3>
        {#if hours.some((h) => h != null)}
          <div class="hours" role="img" aria-label="Auditeurs en moyenne pour chaque heure">
            {#each hours as h, i}<div class="hcol" title={h == null ? `${i} h : pas de relevé` : `${i} h : ${one(h)} auditeur(s) en moyenne`}><div class="hbar" class:peak={h && h === hourTop} style="height:{h == null ? 0 : Math.max(2, (h / hourTop) * 100)}%"></div></div>{/each}
          </div>
          <div class="hlabels tiny muted">{#each [0, 6, 12, 18] as h}<span>{h} h</span>{/each}</div>
          <div class="tiny muted">{#if hours.includes(hourTop)}Meilleure heure : {hours.indexOf(hourTop)} h ({one(hourTop)} en moyenne).{/if}</div>
        {:else}<div class="small muted">Rien sur la période.</div>{/if}
      </div>
    </div>

    <div class="grid2" style="margin-top:var(--gap)">
      <div class="panel">
        <h3 style="margin:0 0 8px">Titres les plus diffusés</h3>
        {#each d.top as t, i}
          <div class="bar"><span class="num muted">{i + 1}</span><span class="grow ellipsis"><b>{t.title}</b> <span class="muted small">{t.artist}</span></span><span class="num">{t.n}</span>
            <div class="fill" style="width:{(t.n / d.top[0].n) * 100}%"></div></div>
        {:else}<div class="small muted">Rien sur la période.</div>{/each}
      </div>
      <div class="panel">
        <h3 style="margin:0 0 8px">Artistes</h3>
        {#each d.artists as a}
          <div class="bar"><span class="grow ellipsis">{a.artist}</span><span class="num">{a.n}</span><div class="fill" style="width:{(a.n / d.artists[0].n) * 100}%"></div></div>
        {:else}<div class="small muted">Rien sur la période.</div>{/each}
        <h3 style="margin:14px 0 8px">Par type</h3>
        {#each d.by_kind as k}
          <div class="bar"><span class="grow">{KIND_LABEL[k.kind] || k.kind}</span><span class="num">{k.n}</span><div class="fill" style="width:{(k.n / totalPlays) * 100}%"></div></div>
        {/each}
      </div>
    </div>

    <div class="panel" style="margin-top:var(--gap)">
      <h3 style="margin:0 0 8px">Publicité</h3>
      <table class="list">
        <thead><tr><th>Campagne</th><th>Annonceur</th><th class="r">Passages</th><th class="r">Recette</th></tr></thead>
        <tbody>
          {#each d.ads as a}<tr><td>{a.name}</td><td class="muted">{a.advertiser}</td><td class="r num">{a.n}</td><td class="r num">{a.revenue ? fmt(a.revenue) + ' ' + cur : '—'}</td></tr>
          {:else}<tr><td colspan="4" class="muted small">Aucun spot diffusé sur la période.</td></tr>{/each}
        </tbody>
      </table>
      {#if !features.value?.invoicing?.enabled}<div class="tiny muted">Activez « Facturation des annonceurs » pour saisir les prix et voir les recettes.</div>{/if}
    </div>
  {/if}
</div>

<style>
  .kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: var(--gap); margin-bottom: var(--gap); }
  .kpi { display: flex; flex-direction: column; gap: 4px; }
  .kpi b { font-size: 1.8rem; }
  .kpi .lbl { font-size: .75rem; text-transform: uppercase; letter-spacing: .06em; color: var(--ink-2); }
  .kpi.bad b { color: var(--warn); }
  .chart { width: 100%; height: auto; }
  .axis { stroke: var(--line); }
  .area { fill: rgba(var(--accent-rgb), .15); }
  .lavg { fill: none; stroke: var(--accent); stroke-width: 2; }
  .lmax { fill: none; stroke: var(--accent); stroke-width: 1; stroke-dasharray: 4 3; opacity: .6; }
  .tick { fill: var(--ink-2); font-size: 11px; }
  .bar { position: relative; display: flex; gap: 8px; align-items: center; padding: 5px 6px; font-size: .88rem; }
  .bar .fill { position: absolute; left: 0; top: 0; bottom: 0; background: rgba(var(--accent-rgb), .1); border-radius: 4px; z-index: -1; }
  .bar { isolation: isolate; }
  .r { text-align: right; }
  .hours { display: grid; grid-template-columns: repeat(24, 1fr); gap: 3px; height: 130px; border-bottom: 1px solid var(--line); }
  .hcol { display: flex; align-items: flex-end; height: 100%; }
  .hbar { width: 100%; background: rgba(var(--accent-rgb), .45); border-radius: 3px 3px 0 0; }
  .hbar.peak { background: var(--accent); }
  .hlabels { display: grid; grid-template-columns: repeat(4, 1fr); margin-top: 3px; }
</style>
