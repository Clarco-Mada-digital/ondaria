<script>
  // Horloge de studio plein écran (fonction optionnelle) : pour un second écran
  // ou une tablette posée sur la console. Échap ou le bouton ✕ pour revenir.
  import { onMount } from 'svelte';
  import { live, get } from '../lib/api.svelte.js';
  import { fmtDur } from '../lib/util.js';

  let now = $state(new Date());
  let shows = $state([]);
  const snap = $derived(live.status?.snapshot);
  const cur = $derived(snap?.current);
  const left = $derived(cur ? Math.max(0, (cur.item.cue_out || cur.item.duration) - cur.pos) : 0);
  const micOn = $derived(!!snap?.mic_open);
  const next = $derived.by(() => {
    const t = now.getTime();
    return shows.map((s) => ({ ...s, at: new Date(`${s.date}T${s.time}:00`).getTime() })).filter((s) => s.at > t).sort((a, b) => a.at - b.at)[0];
  });
  const pad = (n) => String(n).padStart(2, '0');
  const until = (ms) => {
    const s = Math.max(0, Math.round(ms / 1000));
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
    return h ? `${h} h ${pad(m)}` : `${m}:${pad(s % 60)}`;
  };
  const DAYS = ['dimanche', 'lundi', 'mardi', 'mercredi', 'jeudi', 'vendredi', 'samedi'];
  const MONTHS = ['janvier', 'février', 'mars', 'avril', 'mai', 'juin', 'juillet', 'août', 'septembre', 'octobre', 'novembre', 'décembre'];

  onMount(() => {
    const t = setInterval(() => (now = new Date()), 250);
    const load = () => get('/forecast?days=2').then((f) => (shows = f)).catch(() => {});
    load();
    const f = setInterval(load, 60000);
    const key = (e) => { if (e.key === 'Escape') history.length > 1 ? history.back() : (location.hash = '#/antenne'); };
    window.addEventListener('keydown', key);
    return () => { clearInterval(t); clearInterval(f); window.removeEventListener('keydown', key); };
  });
</script>

<div class="clock-page">
  <a class="close" href="#/antenne" title="Revenir (Échap)">✕</a>
  <div class="lamp" class:on={micOn}>{micOn ? 'À L’ANTENNE' : snap?.paused ? 'EN PAUSE' : live.status?.on_air === false ? 'ANTENNE ARRÊTÉE' : 'MICRO FERMÉ'}</div>

  <div class="time num">{pad(now.getHours())}:{pad(now.getMinutes())}<span class="sec">:{pad(now.getSeconds())}</span></div>
  <div class="date">{DAYS[now.getDay()]} {now.getDate()} {MONTHS[now.getMonth()]}</div>
  <div class="secs">{#each Array(60) as _, i}<span class:lit={i <= now.getSeconds()}></span>{/each}</div>

  <div class="bottom">
    <div class="box">
      <div class="lbl">En cours</div>
      {#if cur}
        <div class="title">{cur.item.title}</div>
        <div class="artist">{cur.item.artist}</div>
        <div class="count num" class:warn={left < 15}>-{fmtDur(left)}</div>
      {:else}
        <div class="title muted">—</div>
      {/if}
    </div>
    <div class="box">
      <div class="lbl">Prochaine émission</div>
      {#if next}
        <div class="title">{next.name}</div>
        <div class="artist">{next.time}{next.date !== new Date().toISOString().slice(0, 10) ? ' (demain)' : ''}</div>
        <div class="count num" class:warn={next.at - now.getTime() < 120000}>dans {until(next.at - now.getTime())}</div>
      {:else}
        <div class="title muted">—</div>
      {/if}
    </div>
  </div>
</div>

<style>
  .clock-page { position: fixed; inset: 0; background: #0b0a08; color: #f3ead9; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 1.5vh; padding: 3vh 4vw; z-index: 1000; }
  .close { position: absolute; top: 14px; right: 18px; color: #776c5c; text-decoration: none; font-size: 1.4rem; }
  .lamp { font-weight: 800; letter-spacing: .12em; font-size: clamp(1.2rem, 4vw, 3rem); padding: .3em 1em; border-radius: 14px; border: 3px solid #3a332a; color: #5d5446; }
  .lamp.on { background: #d0312d; border-color: #ff5a4f; color: #fff; box-shadow: 0 0 60px rgba(255, 60, 50, .55); animation: glow 1.6s ease-in-out infinite; }
  @keyframes glow { 50% { box-shadow: 0 0 25px rgba(255, 60, 50, .3); } }
  .time { font-size: clamp(4rem, 19vw, 16rem); font-weight: 700; line-height: 1; letter-spacing: -.02em; }
  .sec { font-size: .4em; color: var(--accent, #e8a33d); }
  .date { font-size: clamp(1rem, 2.6vw, 2rem); color: #a89a83; text-transform: capitalize; }
  .secs { display: grid; grid-template-columns: repeat(60, 1fr); gap: 3px; width: min(80vw, 900px); }
  .secs span { height: 6px; border-radius: 3px; background: #2a251f; }
  .secs span.lit { background: var(--accent, #e8a33d); }
  .bottom { display: grid; grid-template-columns: 1fr 1fr; gap: 2vw; width: min(92vw, 1200px); margin-top: 2vh; }
  .box { background: #17140f; border: 1px solid #2a251f; border-radius: 16px; padding: 2vh 2vw; min-width: 0; }
  .lbl { text-transform: uppercase; letter-spacing: .1em; font-size: .8rem; color: #776c5c; }
  .title { font-size: clamp(1.1rem, 2.6vw, 2.2rem); font-weight: 700; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .artist { color: #a89a83; font-size: clamp(.9rem, 1.8vw, 1.4rem); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .count { font-size: clamp(1.6rem, 4.5vw, 3.6rem); font-weight: 700; color: var(--accent, #e8a33d); }
  .count.warn { color: #ff5a4f; }
  @media (max-width: 700px) { .bottom { grid-template-columns: 1fr; } }
</style>
