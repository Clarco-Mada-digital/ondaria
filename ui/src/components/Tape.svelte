<script>
  // La bande magnétique : l'antenne défile devant une tête de lecture fixe.
  // Passé à gauche, avenir à droite, formes d'onde réelles des titres.
  import { onMount } from 'svelte';
  import { live, get } from '../lib/api.svelte.js';
  import { appearance } from '../lib/theme.svelte.js';
  import { KIND_LABEL, today } from '../lib/util.js';

  let { onpick = () => {}, height = 190 } = $props();

  let canvas;
  let wrap;
  let width = $state(800);
  let drag = $state(0); // décalage manuel (s)
  let dragging = false;
  let lastDragAt = 0;
  let zoom = $state(appearance.value.tapeZoom || 6);

  const history = []; // { uid, title, artist, color, kind, start, end, track_id, cue_in, dur }
  let lastUid = null;
  const peaks = new Map();
  const pending = new Set();
  let colors = {};
  let blocks = []; // pour le clic
  // Mouvement fluide : horloge lissée + points d'ancrage stables par élément
  let smoothOffset = null;
  const anchors = new Map();
  // Pause : la bande se fige sur le dernier état avant la pause
  let frozen = null;
  let lastRunning = null;

  function readColors() {
    const cs = getComputedStyle(document.documentElement);
    const v = (n) => cs.getPropertyValue(n).trim();
    colors = { bg: v('--bg'), bg2: v('--bg-2'), bg3: v('--bg-3'), line: v('--line'), ink: v('--ink'), ink2: v('--ink-2'), accent: v('--accent'), tape: v('--tape'), mono: v('--mono'), font: v('--font') };
  }

  function mixAt(it) {
    const end = it.cue_out > it.cue_in + 0.5 ? it.cue_out : it.duration;
    return it.mix_point > it.cue_in + 1 && it.mix_point < end ? it.mix_point : end;
  }

  function kindColor(it) {
    if (it.color) return it.color;
    return { jingle: '#5fb7a5', spot: '#d0574f', show: '#8f7ad8', voice: '#c9a96e' }[it.kind] || colors.accent;
  }

  function loadPeaks(id) {
    if (!id || peaks.has(id) || pending.has(id) || !appearance.value.waveforms) return;
    pending.add(id);
    get(`/tracks/${id}/peaks`)
      .then((p) => peaks.set(id, p && p.length ? p : null))
      .catch(() => peaks.set(id, null))
      .finally(() => pending.delete(id));
  }

  function trackHistory(snap) {
    const cur = snap?.current;
    const uid = cur?.item.uid ?? null;
    if (uid !== lastUid) {
      const now = Date.now() + live.offset;
      const prev = history.find((h) => h.uid === lastUid);
      if (prev && !prev.closed) {
        prev.end = Math.min(prev.end, now);
        prev.closed = true;
      }
      if (cur) {
        const start = snap.at - (cur.pos - cur.item.cue_in) * 1000;
        history.push({ ...cur.item, start, end: start + (mixAt(cur.item) - cur.item.cue_in) * 1000, closed: false });
        while (history.length > 30) history.shift();
      }
      lastUid = uid;
    }
  }

  function roundRect(ctx, x, y, w, h, r) {
    r = Math.min(r, w / 2, h / 2);
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.arcTo(x + w, y, x + w, y + h, r);
    ctx.arcTo(x + w, y + h, x, y + h, r);
    ctx.arcTo(x, y + h, x, y, r);
    ctx.arcTo(x, y, x + w, y, r);
    ctx.closePath();
  }

  function stableStart(uid, computed) {
    const a = anchors.get(uid);
    if (a !== undefined && Math.abs(a - computed) < 400) return a;
    anchors.set(uid, computed);
    if (anchors.size > 80) anchors.delete(anchors.keys().next().value);
    return computed;
  }

  function draw() {
    const liveSnap = live.status?.snapshot;
    if (smoothOffset === null) smoothOffset = live.offset;
    else smoothOffset += (live.offset - smoothOffset) * 0.03;
    const paused = !!liveSnap?.paused;
    if (!paused && liveSnap) { lastRunning = liveSnap; frozen = null; }
    if (paused && !frozen) frozen = { now: Date.now() + smoothOffset, snap: lastRunning || liveSnap };
    const snap = paused ? frozen.snap : liveSnap;
    const offAir = live.status && live.status.on_air === false;
    const ctx = canvas.getContext('2d');
    const dpr = window.devicePixelRatio || 1;
    const W = width, H = height;
    if (canvas.width !== Math.round(W * dpr) || canvas.height !== Math.round(H * dpr)) {
      canvas.width = Math.round(W * dpr);
      canvas.height = Math.round(H * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, W, H);

    if (!dragging && drag !== 0 && Date.now() - lastDragAt > 6000) drag *= 0.85;
    if (Math.abs(drag) < 0.05) drag = 0;

    const realNow = paused ? frozen.now : Date.now() + smoothOffset;
    const now = realNow + drag * 1000;
    const pps = zoom; // pixels par seconde
    const headX = Math.round(W * 0.36);
    const X = (t) => headX + ((t - now) / 1000) * pps;
    const top = 34, bandH = H - 74, bottom = top + bandH;

    // Bande
    const g = ctx.createLinearGradient(0, top, 0, bottom);
    g.addColorStop(0, colors.tape);
    g.addColorStop(0.5, colors.bg2);
    g.addColorStop(1, colors.tape);
    ctx.fillStyle = g;
    ctx.fillRect(0, top - 10, W, bandH + 20);
    // perforations défilantes
    const spacing = 22;
    const shift = (((now / 1000) * pps) % spacing + spacing) % spacing;
    ctx.fillStyle = colors.bg;
    for (let x = -shift; x < W + spacing; x += spacing) {
      roundRect(ctx, x, top - 7, 9, 4, 2); ctx.fill();
      roundRect(ctx, x, bottom + 3, 9, 4, 2); ctx.fill();
    }

    // Graduations horaires
    ctx.font = `11px ${colors.mono}`;
    ctx.textBaseline = 'top';
    const stepSec = pps >= 12 ? 15 : pps >= 5 ? 30 : pps >= 2 ? 60 : 300;
    const t0 = Math.floor((now - (headX / pps) * 1000) / (stepSec * 1000)) * stepSec * 1000;
    for (let t = t0; X(t) < W; t += stepSec * 1000) {
      const x = X(t);
      const d = new Date(t);
      const major = d.getSeconds() === 0;
      ctx.strokeStyle = colors.line;
      ctx.globalAlpha = major ? 0.9 : 0.4;
      ctx.beginPath(); ctx.moveTo(x + 0.5, bottom + 12); ctx.lineTo(x + 0.5, bottom + (major ? 22 : 17)); ctx.stroke();
      if (major) {
        ctx.fillStyle = colors.ink2;
        ctx.fillText(`${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`, x + 4, bottom + 14);
      }
      ctx.globalAlpha = 1;
    }

    // Éléments
    const items = [];
    if (snap) {
      trackHistory(snap);
      for (const h of history) if (h.uid !== snap.current?.item.uid) items.push({ ...h, past: true });
      if (snap.current) {
        const c = snap.current;
        const start = stableStart(c.item.uid, snap.at - (c.pos - c.item.cue_in) * 1000);
        items.push({ ...c.item, start, end: start + (mixAt(c.item) - c.item.cue_in) * 1000, current: true });
      }
      for (const q of snap.queue) {
        const start = stableStart(q.uid, q.eta);
        items.push({ ...q, start, end: start + (mixAt(q) - q.cue_in) * 1000 });
      }
      for (const o of snap.overlays || []) {
        const start = snap.at - (o.pos - o.item.cue_in) * 1000;
        items.push({ ...o.item, start, end: start + (mixAt(o.item) - o.item.cue_in) * 1000, overlay: true });
      }
    }
    blocks = [];
    for (const it of items) {
      let x1 = X(it.start), x2 = X(it.end);
      if (x2 < -20 || x1 > W + 20) continue;
      const col = kindColor(it);
      const y = it.overlay ? top + bandH * 0.62 : top + 6;
      const h = it.overlay ? bandH * 0.34 : bandH - 12;
      const w = Math.max(3, x2 - x1 - 3);
      blocks.push({ x1, x2: x1 + w, y, h, it });
      ctx.save();
      roundRect(ctx, x1, y, w, h, 7);
      ctx.clip();
      ctx.globalAlpha = it.past ? 0.35 : 1;
      ctx.fillStyle = colors.bg3;
      ctx.fillRect(x1, y, w, h);
      // teinte
      ctx.globalAlpha = it.past ? 0.12 : 0.2;
      ctx.fillStyle = col;
      ctx.fillRect(x1, y, w, h);
      // forme d'onde
      if (appearance.value.waveforms && it.track_id) {
        loadPeaks(it.track_id);
        const p = peaks.get(it.track_id);
        if (p && it.duration > 0) {
          const mid = y + h * 0.58, amp = h * 0.36;
          const secPerPeak = it.duration / p.length;
          const step = Math.max(1, Math.round(2));
          for (let px = Math.max(x1, 0); px < Math.min(x1 + w, W); px += step) {
            const sec = it.cue_in + (px - x1) / pps;
            const v = (p[Math.floor(sec / secPerPeak)] || 0) / 255;
            const played = it.past || (it.current && px < headX);
            ctx.globalAlpha = played ? 0.35 : it.current ? 0.95 : 0.6;
            ctx.fillStyle = col;
            const hh = Math.max(1, v * amp);
            ctx.fillRect(px, mid - hh, 1.4, hh * 2);
          }
        }
      }
      // liseré gauche
      ctx.globalAlpha = it.past ? 0.4 : 1;
      ctx.fillStyle = col;
      ctx.fillRect(x1, y, 3, h);
      // textes
      const tx = Math.max(x1 + 9, it.current ? Math.min(headX + 10, x1 + w - 60) : x1 + 9);
      if (w > 40) {
        ctx.globalAlpha = it.past ? 0.55 : 1;
        ctx.fillStyle = colors.ink;
        ctx.font = `600 13px ${colors.font}`;
        ctx.textBaseline = 'top';
        const maxW = x1 + w - tx - 8;
        const fit = (s) => {
          if (ctx.measureText(s).width <= maxW) return s;
          while (s.length > 1 && ctx.measureText(s + '…').width > maxW) s = s.slice(0, -1);
          return s + '…';
        };
        if (maxW > 20) {
          ctx.fillText(fit(it.title || ''), tx, y + 7);
          ctx.font = `12px ${colors.font}`;
          ctx.fillStyle = colors.ink2;
          ctx.fillText(fit(it.artist || KIND_LABEL[it.kind] || ''), tx, y + 24);
        }
      }
      ctx.restore();
    }

    // Zone passée assombrie
    const pg = ctx.createLinearGradient(0, 0, headX, 0);
    pg.addColorStop(0, colors.bg);
    pg.addColorStop(1, 'transparent');
    ctx.globalAlpha = 0.55;
    ctx.fillStyle = pg;
    ctx.fillRect(0, top - 10, headX, bandH + 20);
    ctx.globalAlpha = 1;

    // Pause / antenne arrêtée : voile et message
    if (paused || (offAir && !snap?.current)) {
      ctx.fillStyle = colors.bg;
      ctx.globalAlpha = 0.55;
      ctx.fillRect(0, top - 10, W, bandH + 20);
      const pulse = 0.55 + 0.45 * Math.sin(performance.now() / 380);
      ctx.globalAlpha = paused ? pulse : 0.9;
      ctx.fillStyle = paused ? colors.accent : colors.ink2;
      ctx.font = `800 15px ${colors.font}`;
      ctx.textBaseline = 'middle';
      ctx.textAlign = 'center';
      const label = paused ? '❚❚  EN PAUSE — la bande est arrêtée' : '■  ANTENNE ARRÊTÉE';
      ctx.fillText(label, W / 2, top + bandH / 2);
      ctx.textAlign = 'left';
      ctx.globalAlpha = 1;
    }

    // Tête de lecture
    const hx = X(realNow);
    ctx.strokeStyle = paused || offAir ? colors.ink2 : colors.accent;
    ctx.lineWidth = 2;
    ctx.shadowColor = colors.accent;
    ctx.shadowBlur = 12;
    ctx.beginPath(); ctx.moveTo(hx, top - 14); ctx.lineTo(hx, bottom + 10); ctx.stroke();
    ctx.shadowBlur = 0;
    ctx.fillStyle = colors.accent;
    ctx.beginPath(); ctx.moveTo(hx - 7, top - 20); ctx.lineTo(hx + 7, top - 20); ctx.lineTo(hx, top - 11); ctx.closePath(); ctx.fill();
    ctx.lineWidth = 1;

    // Légende
    ctx.font = `600 10px ${colors.font}`;
    ctx.fillStyle = colors.ink2;
    ctx.textBaseline = 'top';
    ctx.globalAlpha = 0.8;
    ctx.fillText('PASSÉ', 10, 6);
    ctx.fillText('À VENIR →', W - 70, 6);
    ctx.globalAlpha = 1;
  }

  function onWheel(e) {
    e.preventDefault();
    if (e.ctrlKey || Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
      zoom = Math.min(30, Math.max(0.5, zoom * (e.deltaY > 0 ? 0.9 : 1.1)));
      appearance.value.tapeZoom = Math.round(zoom * 10) / 10;
    } else {
      drag += e.deltaX / zoom;
      lastDragAt = Date.now();
    }
  }

  let startX = 0, startDrag = 0, moved = false;
  function down(e) {
    dragging = true; moved = false; startX = e.clientX; startDrag = drag;
    canvas.setPointerCapture(e.pointerId);
  }
  function move(e) {
    if (!dragging) return;
    const dx = e.clientX - startX;
    if (Math.abs(dx) > 4) moved = true;
    drag = startDrag - dx / zoom;
    lastDragAt = Date.now();
  }
  function up(e) {
    dragging = false;
    if (!moved) {
      const r = canvas.getBoundingClientRect();
      const x = e.clientX - r.left, y = e.clientY - r.top;
      const b = [...blocks].reverse().find((b) => x >= b.x1 && x <= b.x2 && y >= b.y && y <= b.y + b.h);
      if (b) onpick(b.it, e);
    }
  }

  onMount(() => {
    readColors();
    const ro = new ResizeObserver(() => (width = wrap.clientWidth));
    ro.observe(wrap);
    width = wrap.clientWidth;
    let raf;
    let lastColors = 0;
    const loop = () => {
      if (Date.now() - lastColors > 1000) { readColors(); lastColors = Date.now(); }
      draw();
      raf = requestAnimationFrame(loop);
    };
    raf = requestAnimationFrame(loop);
    // historique récent (avant l'ouverture de la page)
    get(`/log?date=${today()}`).then((rows) => {
      for (const r of rows.slice(0, 12).reverse()) {
        const start = new Date(r.started_at).getTime();
        const end = r.ended_at ? new Date(r.ended_at).getTime() : start + 1000;
        if (!r.ended_at) continue;
        history.unshift({ uid: 'log' + start, title: r.title, artist: r.artist, kind: r.kind, start, end, closed: true, track_id: r.track_id, cue_in: 0, duration: (end - start) / 1000 });
      }
      history.sort((a, b) => a.start - b.start);
    }).catch(() => {});
    return () => { cancelAnimationFrame(raf); ro.disconnect(); };
  });
</script>

<div class="tape" bind:this={wrap}>
  <canvas bind:this={canvas} style="width:100%;height:{height}px" onwheel={onWheel} onpointerdown={down} onpointermove={move} onpointerup={up} ondblclick={() => (drag = 0)}></canvas>
  {#if Math.abs(drag) > 2}
    <button class="chip accent back" onclick={() => (drag = 0)}>Revenir au direct</button>
  {/if}
</div>

<style>
  .tape { position: relative; user-select: none; touch-action: pan-y; }
  canvas { display: block; cursor: grab; }
  canvas:active { cursor: grabbing; }
  .back { position: absolute; right: 12px; bottom: 6px; }
</style>
