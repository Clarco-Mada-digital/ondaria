<script>
  import { onMount } from 'svelte';
  import { live } from '../lib/api.svelte.js';
  // Vumètres crête avec maintien, animés à 60 i/s (interpolation douce)
  let { vertical = false } = $props();
  let l = $state(0), r = $state(0), hl = $state(0), hr = $state(0);
  let holdT = [0, 0];

  const norm = (v) => {
    if (!v || v <= 0) return 0;
    const db = 20 * Math.log10(v);
    return Math.max(0, Math.min(1, (db + 48) / 48));
  };

  onMount(() => {
    let raf;
    const loop = () => {
      const lv = live.status?.snapshot?.level || [0, 0];
      const tl = norm(lv[0]), tr = norm(lv[1]);
      l = tl > l ? tl : l * 0.9 + tl * 0.1;
      r = tr > r ? tr : r * 0.9 + tr * 0.1;
      const now = performance.now();
      if (l >= hl) { hl = l; holdT[0] = now; } else if (now - holdT[0] > 900) hl = Math.max(l, hl - 0.01);
      if (r >= hr) { hr = r; holdT[1] = now; } else if (now - holdT[1] > 900) hr = Math.max(r, hr - 0.01);
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(raf);
  });
</script>

<div class="meter" class:vertical>
  {#each [[l, hl, 'G'], [r, hr, 'D']] as [v, h, n]}
    <div class="ch">
      <span class="n">{n}</span>
      <div class="bar">
        <div class="fill" style="--v:{v}"></div>
        <div class="hold" style="--v:{h}"></div>
      </div>
    </div>
  {/each}
  <div class="scale tiny mono">{#each [[-48, 0], [-24, 50], [-12, 75], [-6, 87.5], [0, 100]] as [db, x]}<span style="left:{x}%">{db}</span>{/each}</div>
</div>

<style>
  .meter { display: flex; flex-direction: column; gap: 5px; min-width: 160px; }
  .ch { display: flex; align-items: center; gap: 6px; }
  .n { font-size: .65rem; color: var(--ink-2); width: 10px; font-weight: 700; }
  .bar { position: relative; flex: 1; height: 9px; border-radius: 3px; overflow: hidden;
    background: repeating-linear-gradient(90deg, var(--bg-3) 0 5px, var(--bg) 5px 6px); }
  .fill { position: absolute; inset: 0; transform-origin: left; transform: scaleX(var(--v));
    background: linear-gradient(90deg, var(--ok) 0 62%, var(--warn) 75%, var(--err) 92%);
    -webkit-mask: repeating-linear-gradient(90deg, #000 0 5px, transparent 5px 6px); mask: repeating-linear-gradient(90deg, #000 0 5px, transparent 5px 6px); }
  .hold { position: absolute; top: 0; bottom: 0; width: 2px; left: calc(var(--v) * 100% - 2px); background: var(--ink); opacity: .8; }
  .scale { position: relative; height: 12px; margin-left: 16px; color: var(--ink-2); opacity: .7; }
  .scale span { position: absolute; transform: translateX(-50%); }
  .scale span:first-child { transform: none; }
  .scale span:last-child { transform: translateX(-100%); }
</style>
