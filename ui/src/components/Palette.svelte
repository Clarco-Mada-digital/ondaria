<script>
  // Palette de commandes (Ctrl+K) : naviguer, agir, chercher un titre et le lancer.
  import { get, post, act, put, live } from '../lib/api.svelte.js';
  import { fmtDur } from '../lib/util.js';
  import Icon from './Icon.svelte';

  let { onclose, go, nav, openGuide } = $props();
  let q = $state('');
  let idx = $state(0);
  let tracks = $state([]);

  const actions = [
    { label: 'Ouvrir le guide de prise en main', icon: 'eye', run: () => openGuide?.() },
    { label: 'Passer au titre suivant', icon: 'skip', run: () => act(() => post('/player/skip')) },
    { label: 'Pause / reprise', icon: 'pause', run: () => act(() => post('/player/pause', { paused: !live.status?.snapshot?.paused })) },
    { label: 'Automate : activer / mettre en pause', icon: 'shuffle', run: () => act(() => put('/settings', { automation: !live.status?.automation })) },
    { label: 'Réindexer la bibliothèque', icon: 'refresh', run: () => act(() => post('/library/scan'), 'Indexation lancée') },
    { label: 'Arrêter les jingles du cartwall', icon: 'stop', run: () => act(() => post('/player/stop_overlays')) },
  ];

  const results = $derived.by(() => {
    const s = q.toLowerCase().trim();
    const navs = nav.map((n) => ({ label: 'Aller à : ' + n.label, icon: n.icon, run: () => go(n.id) }));
    const base = [...actions, ...navs].filter((a) => !s || a.label.toLowerCase().includes(s));
    const tr = tracks.flatMap((t) => [
      { label: `${t.title}`, sub: `${t.artist} · ${fmtDur(t.duration)} — jouer ensuite`, icon: 'next', run: () => act(() => post('/player/play', { track_id: t.id, mode: 'next' }), 'Joué juste après') },
    ]);
    return [...base, ...tr].slice(0, 30);
  });

  let t;
  function onInput() {
    idx = 0;
    clearTimeout(t);
    if (q.trim().length < 2) { tracks = []; return; }
    t = setTimeout(async () => (tracks = (await get('/tracks?limit=8&q=' + encodeURIComponent(q))).items), 180);
  }
  function key(e) {
    if (e.key === 'ArrowDown') { idx = Math.min(results.length - 1, idx + 1); e.preventDefault(); }
    if (e.key === 'ArrowUp') { idx = Math.max(0, idx - 1); e.preventDefault(); }
    if (e.key === 'Enter' && results[idx]) { results[idx].run(); onclose(); }
    if (e.key === 'Escape') onclose();
  }
</script>

<div class="back" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="pal panel">
    <!-- svelte-ignore a11y_autofocus -->
    <div class="row inp"><Icon name="search" /><input bind:value={q} oninput={onInput} onkeydown={key} placeholder="Une action, une page, un titre à lancer…" autofocus /></div>
    <div class="res">
      {#each results as r, i}
        <button class="r" class:on={i === idx} onmouseenter={() => (idx = i)} onclick={() => { r.run(); onclose(); }}>
          <Icon name={r.icon} size={16} /><span class="grow ellipsis">{r.label}{#if r.sub}<span class="muted small"> — {r.sub}</span>{/if}</span>
        </button>
      {/each}
    </div>
    <div class="tiny muted foot">↑↓ pour choisir · Entrée pour lancer · Échap pour fermer · Alt+1…8 pour changer de page</div>
  </div>
</div>

<style>
  .back { position: fixed; inset: 0; background: rgba(0, 0, 0, .5); z-index: 600; display: flex; justify-content: center; padding-top: 12vh; backdrop-filter: blur(2px); }
  .pal { width: min(620px, 94vw); height: fit-content; padding: 0; overflow: hidden; box-shadow: 0 30px 90px rgba(0, 0, 0, .6); }
  .inp { padding: 12px 14px; border-bottom: 1px solid var(--line); }
  .inp input { flex: 1; border: 0; background: transparent; font-size: 1.05rem; outline: none; }
  .res { max-height: 50vh; overflow: auto; padding: 6px; }
  .r { width: 100%; border: 0; background: transparent; justify-content: flex-start; padding: 9px 10px; }
  .r.on { background: rgba(var(--accent-rgb), .14); }
  .foot { padding: 8px 14px; border-top: 1px solid var(--line); }
</style>
