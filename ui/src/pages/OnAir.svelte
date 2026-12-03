<script>
  import { onMount } from 'svelte';
  import { live, post, get, put, act, serverNow, docs, toast } from '../lib/api.svelte.js';
  import { fmtDur, fmtTime, KIND_LABEL, today } from '../lib/util.js';
  import Tape from '../components/Tape.svelte';
  import Meter from '../components/Meter.svelte';
  import Icon from '../components/Icon.svelte';
  import Cartwall from '../components/Cartwall.svelte';
  import RundownLive from '../components/RundownLive.svelte';
  import { rd, mmss } from '../lib/rundown.svelte.js';
  import { on as featureOn } from '../lib/features.svelte.js';
  import FilePicker from '../components/FilePicker.svelte';
  import OnlineSearch from '../components/OnlineSearch.svelte';
  import { keyOf } from '../lib/shortcuts.svelte.js';

  let now = $state(Date.now());
  let picked = $state(null); // élément cliqué sur la bande
  let pickPos = $state({ x: 0, y: 0 });
  let addOpen = $state(false);
  // panneau de droite : Cartwall, recherche en ligne, ou conducteur (s'il est en cours, on l'ouvre)
  let rightTab = $state(rd.live ? 'conducteur' : 'cart');
  // temps restant de la rubrique, affiché sur l'onglet quand il est fermé
  let tick = $state(Date.now());
  $effect(() => { if (!rd.live) return; const t = setInterval(() => (tick = Date.now()), 500); return () => clearInterval(t); });
  const rdLeft = () => { const L = rd.live; const it = L?.rundown.items[L.idx]; return it ? mmss(it.seconds - (tick - L.itemStart) / 1000) : ''; };
  let online; // composant de recherche en ligne
  let categories = $state([]);
  let fillCat = $state('');
  let nextShows = $state([]);

  const snap = $derived(live.status?.snapshot);
  const cur = $derived(snap?.current);
  const queue = $derived(snap?.queue || []);
  // position interpolée entre deux mises à jour
  const pos = $derived(cur ? cur.pos + (snap.paused ? 0 : Math.max(0, (now + live.offset - snap.at) / 1000)) : 0);
  const onAir = $derived(live.status?.on_air !== false);
  const end = $derived(cur ? (cur.item.cue_out > cur.item.cue_in + 0.5 ? cur.item.cue_out : cur.item.duration) : 0);
  const elapsed = $derived(cur ? pos - cur.item.cue_in : 0);
  const remain = $derived(cur ? Math.max(0, end - pos) : 0);
  const progress = $derived(cur && end > cur.item.cue_in ? Math.min(1, elapsed / (end - cur.item.cue_in)) : 0);
  const queueTotal = $derived(queue.reduce((s, q) => s + Math.max(0, (q.cue_out || q.duration) - q.cue_in), 0));
  const nextShow = $derived(nextShows.find((s) => new Date(`${s.date}T${s.time}:00`).getTime() > now));

  onMount(() => {
    let raf;
    const loop = () => { now = Date.now(); raf = requestAnimationFrame(loop); };
    raf = requestAnimationFrame(loop);
    loadCategories();
    get('/forecast?days=2').then((f) => (nextShows = f)).catch(() => {});
    return () => cancelAnimationFrame(raf);
  });

  // Les mêmes catégories que dans la Bibliothèque, avec le nombre de titres
  // réellement disponibles pour l'antenne.
  async function loadCategories() {
    const [cs, st] = await Promise.all([docs.list('categories'), get('/library/stats')]).catch(() => [[], { categories: [] }]);
    const n = (name) => st.categories.filter((x) => x.name.toLowerCase() === name.toLowerCase()).reduce((a, x) => a + x.count, 0);
    categories = cs.map((c) => ({ name: c.name, count: n(c.name) }));
    if (!categories.some((c) => c.name === fillCat)) fillCat = categories.find((c) => c.count)?.name || categories[0]?.name || '';
  }

  const skip = () => act(() => post('/player/skip'));
  const pause = () => act(() => post('/player/pause', { paused: !snap?.paused }));
  const stopAntenna = () =>
    confirm('Arrêter l’antenne ?\n\nLa musique s’arrête en fondu, la file est vidée et aucune émission ne se déclenchera jusqu’à ce que vous la relanciez.') &&
    act(() => post('/antenna', { on: false }), 'Antenne arrêtée');
  const micOpen = $derived(!!snap?.mic_open);
  const micLevel = $derived(Math.max(0, Math.min(1, (20 * Math.log10(snap?.mic_level || 1e-5) + 48) / 48)));
  const toggleMic = () => act(() => post('/mic', { open: !micOpen }));
  const startAntenna = () => act(() => post('/antenna', { on: true }), 'Antenne lancée : la programmation reprend');
  const toggleAuto = () => act(() => put('/settings', { automation: !live.status?.automation }), live.status?.automation ? 'Automate en pause : la file ne se remplit plus' : 'Automate relancé');
  const remove = (uid) => act(() => post('/queue/remove', { uid }));
  const moveTo = (uid, to) => act(() => post('/queue/move', { uid, to }));

  // Glisser-déposer dans la file (à la souris, fiable aussi dans la fenêtre de l'application)
  let qRows = [];
  let qListEl;
  let qdrag = $state(null); // { uid, from, y0, moved, target }
  function qStart(e, q, i) {
    if (e.button !== 0 || e.target.closest('button')) return;
    qdrag = { uid: q.uid, from: i, y0: e.clientY, moved: false, target: i };
    window.addEventListener('pointermove', qMove);
    window.addEventListener('pointerup', qUp, { once: true });
    window.addEventListener('pointercancel', qCancel, { once: true });
  }
  function qMove(e) {
    if (!qdrag) return;
    if (!qdrag.moved && Math.abs(e.clientY - qdrag.y0) < 5) return;
    qdrag.moved = true;
    e.preventDefault();
    let t = queue.length;
    for (let k = 0; k < queue.length; k++) {
      const r = qRows[k]?.getBoundingClientRect();
      if (r && e.clientY < r.top + r.height / 2) { t = k; break; }
    }
    qdrag.target = t;
    const r = qListEl?.getBoundingClientRect();
    if (r && e.clientY < r.top + 30) qListEl.scrollTop -= 10;
    else if (r && e.clientY > r.bottom - 30) qListEl.scrollTop += 10;
  }
  function qCancel() {
    window.removeEventListener('pointermove', qMove);
    window.removeEventListener('pointerup', qUp);
    qdrag = null;
  }
  function qUp() {
    window.removeEventListener('pointermove', qMove);
    window.removeEventListener('pointercancel', qCancel);
    const d = qdrag;
    qdrag = null;
    if (!d?.moved) return;
    const to = d.target > d.from ? d.target - 1 : d.target;
    if (to !== d.from) moveTo(d.uid, to);
  }
  // Glisser un résultat de recherche en ligne (ou un fichier téléchargé) dans la file
  let odrag = $state(null); // { item, label, x, y, x0, y0, moved, target, over }
  function odStart(item, e) {
    if (e.pointerType === 'touch') return; // au doigt : boutons +, la liste doit pouvoir défiler
    const label = item.kind === 'hit' ? item.hit.title : item.file.title || item.file.name;
    odrag = { item, label, x: e.clientX, y: e.clientY, x0: e.clientX, y0: e.clientY, moved: false, target: queue.length, over: false };
    window.addEventListener('pointermove', odMove);
    window.addEventListener('pointerup', odUp, { once: true });
    window.addEventListener('pointercancel', odCancel, { once: true });
  }
  function odMove(e) {
    if (!odrag) return;
    if (!odrag.moved && Math.hypot(e.clientX - odrag.x0, e.clientY - odrag.y0) < 6) return;
    odrag.moved = true;
    e.preventDefault();
    odrag.x = e.clientX;
    odrag.y = e.clientY;
    const r = qListEl?.getBoundingClientRect();
    odrag.over = !!r && e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top - 20 && e.clientY <= r.bottom + 20;
    let t = queue.length;
    for (let k = 0; k < queue.length; k++) {
      const rr = qRows[k]?.getBoundingClientRect();
      if (rr && e.clientY < rr.top + rr.height / 2) { t = k; break; }
    }
    odrag.target = t;
    if (odrag.over && r && e.clientY < r.top + 30) qListEl.scrollTop -= 10;
    else if (odrag.over && r && e.clientY > r.bottom - 30) qListEl.scrollTop += 10;
  }
  function odCancel() {
    window.removeEventListener('pointermove', odMove);
    window.removeEventListener('pointerup', odUp);
    odrag = null;
  }
  function odUp() {
    window.removeEventListener('pointermove', odMove);
    window.removeEventListener('pointercancel', odCancel);
    const d = odrag;
    odrag = null;
    if (!d?.moved || !d.over) return;
    const before = queue[d.target]?.uid;
    if (d.item.kind === 'hit') online?.fetchHit(d.item.hit, 'queue', before);
    else act(() => post('/player/play', { path: d.item.file.path, mode: 'queue', before }), 'Ajouté à la file');
  }

  const fill = async () => {
    const r = await act(() => post('/queue/fill', { category: fillCat, count: 3 }));
    toast(r.added ? `${r.added} titre(s) ajouté(s)` : `Aucun titre disponible dans « ${fillCat} »`, r.added ? 'ok' : 'warn');
  };
  const playNow = (it) => act(() => post('/player/play', { track_id: it.track_id, path: it.path, mode: 'now' }));

  function pick(it, e) {
    picked = it;
    pickPos = { x: e.clientX, y: e.clientY };
  }

  function addPath(path, tr, mode = 'queue') {
    addOpen = false;
    act(() => post('/player/play', { track_id: tr?.id, path, mode }), mode === 'queue' ? 'Ajouté à la file' : 'Ajouté');
  }

  function untilText(ms) {
    const s = Math.round((ms - now) / 1000);
    if (s < 3600) return `dans ${Math.max(0, Math.round(s / 60))} min`;
    return `dans ${Math.floor(s / 3600)} h ${String(Math.round((s % 3600) / 60)).padStart(2, '0')}`;
  }
</script>

<div class="page onair">
  <section class="hero">
    <div class="now">
      <div class="row tags">
        <span class="onair-badge" class:off={!cur || snap?.paused || !onAir} class:paused={snap?.paused}><span class="dot"></span>{!onAir && !cur ? 'ANTENNE ARRÊTÉE' : snap?.paused ? 'EN PAUSE' : cur ? "À L'ANTENNE" : 'SILENCE'}</span>
        {#if cur}
          <span class="chip">{KIND_LABEL[cur.item.kind]}</span>
          <span class="muted small ellipsis">{cur.item.origin}</span>
        {/if}
      </div>
      <h1 class="title ellipsis">{cur?.item.title || (onAir ? 'Rien ne joue pour l’instant' : 'L’antenne est arrêtée')}</h1>
      <div class="artist ellipsis">{cur?.item.artist || (cur ? '' : onAir ? 'Ajoutez des dossiers dans la Bibliothèque : l’automate prendra le relais.' : 'Rien n’est diffusé. Appuyez sur « Lancer l’antenne » pour reprendre la programmation.')}</div>
      <div class="progress"><div style="transform:scaleX({progress})"></div></div>
      <div class="row times num">
        <span>{fmtDur(elapsed)}</span>
        <span class="muted">/ {fmtDur(cur ? end - cur.item.cue_in : 0)}</span>
        <span class="right muted small">fin à {cur ? fmtTime(serverNow() + remain * 1000, true) : '–'}</span>
      </div>
    </div>
    <div class="countdown">
      <div class="label">Reste</div>
      <div class="big num" class:urgent={cur && remain < 10}>{fmtDur(remain)}</div>
      <Meter />
    </div>
    <div class="controls">
      {#if onAir}
        <div class="row">
          <button class="big" class:paused-btn={snap?.paused} onclick={pause} title="Pause / reprise">
            <Icon name={snap?.paused ? 'play' : 'pause'} /> {snap?.paused ? 'Reprendre' : 'Pause'}
          </button>
          <button class="big primary" onclick={skip} title="Passer au suivant (fondu)"><Icon name="skip" /> Suivant</button>
          <button class="big icon danger" onclick={stopAntenna} title="Arrêter l’antenne"><Icon name="power" /></button>
        </div>
      {:else}
        <button class="big primary start-btn" onclick={startAntenna}><Icon name="power" /> Lancer l’antenne</button>
      {/if}
      <button class="mic" class:open={micOpen} onclick={toggleMic} title="Ouvrir / fermer le micro ({keyOf('micToggle')}) — ou maintenir {keyOf('micHold')}">
        <Icon name="mic" size={20} />
        <span class="col" style="gap:0;align-items:flex-start">
          <b>{micOpen ? 'MICRO OUVERT' : 'Micro'}</b>
          <span class="tiny">{micOpen ? 'vous êtes à l’antenne — cliquez pour fermer' : `cliquez, ou maintenez « ${keyOf('micHold')} » pour parler`}</span>
        </span>
        {#if micOpen}<span class="miclevel"><span style="transform:scaleX({micLevel})"></span></span>{/if}
      </button>
      {#if snap?.mic_error}<span class="chip err" title={snap.mic_error}>Micro : {snap.mic_error}</span>{/if}
      <button class="auto" class:on={live.status?.automation} onclick={toggleAuto}>
        <span class="switch"><span></span></span>
        <span class="col" style="gap:0;align-items:flex-start">
          <b>Automate {live.status?.automation ? 'actif' : 'en pause'}</b>
          <span class="tiny muted">{live.status?.automation ? 'la grille remplit l’antenne' : 'mode assisté : vous gérez la file'}</span>
        </span>
      </button>
      {#if nextShow}
        <div class="next-show" style="--c:{nextShow.color}">
          <span class="label">Prochaine émission</span>
          <div class="row"><b class="ellipsis grow">{nextShow.date === today() ? '' : 'Demain '}{nextShow.time} · {nextShow.name}</b>
            {#if !nextShow.ok}<span class="chip warn" title={nextShow.reason}><Icon name="warn" size={12} /> à vérifier</span>{/if}</div>
          <span class="tiny muted">{untilText(new Date(`${nextShow.date}T${nextShow.time}:00`).getTime())}</span>
        </div>
      {/if}
    </div>
  </section>

  <section class="tape-wrap panel">
    <Tape onpick={pick} />
  </section>

  <section class="bottom">
    <div class="panel queue">
      <div class="row panel-title qhead">
        <h3 style="margin:0">File d'attente</h3>
        <span class="chip">{queue.length} · {fmtDur(queueTotal, true)}</span>
        <div class="row right">
          <button onclick={() => (addOpen = true)}><Icon name="plus" size={15} /> Ajouter</button>
          <button class:on={rightTab === 'online'} onclick={() => (rightTab = rightTab === 'online' ? 'cart' : 'online')} title="Chercher un titre sur YouTube, SoundCloud… et l'ajouter à la file"><Icon name="globe" size={15} /> En ligne</button>
          <div class="seg">
            <select bind:value={fillCat} style="border:0;border-radius:0" onfocus={loadCategories}>
              {#each categories as c}<option value={c.name} disabled={!c.count}>{c.name} ({c.count})</option>{/each}
            </select>
            <button onclick={fill} title="Ajouter 3 titres de cette catégorie"><Icon name="shuffle" size={15} /> +3</button>
          </div>
          <button class="ghost" onclick={() => confirm('Vider la file ?') && act(() => post('/queue/clear'))} title="Vider"><Icon name="trash" size={15} /></button>
        </div>
      </div>
      <div class="qlist" class:sorting={qdrag?.moved} class:dropping={odrag?.over} bind:this={qListEl}>
        {#each queue as q, i (q.uid)}
          <div class="qrow" class:dragging={qdrag?.moved && qdrag.uid === q.uid}
            class:drop-before={qdrag?.moved && qdrag.target === i && qdrag.from !== i && qdrag.from !== i - 1}
            class:drop-after={(qdrag?.moved && i === queue.length - 1 && qdrag.target === queue.length && qdrag.from !== i) || (odrag?.over && i === queue.length - 1 && odrag.target === queue.length)}
            class:drop-in={odrag?.over && odrag.target === i}
            role="listitem" bind:this={qRows[i]} onpointerdown={(e) => qStart(e, q, i)}>
            <span class="grip" title="Glisser pour déplacer"><Icon name="grip" size={14} /></span>
            <span class="num eta">{fmtTime(q.eta)}</span>
            <span class="swatch" style="background:{q.color || ({ jingle: '#5fb7a5', spot: '#d0574f', show: '#8f7ad8' })[q.kind] || 'var(--accent)'}"></span>
            <div class="grow" style="min-width:0">
              <div class="ellipsis"><b>{q.title}</b> <span class="muted">{q.artist}</span></div>
              <div class="tiny muted ellipsis">{KIND_LABEL[q.kind]} · {q.origin}</div>
            </div>
            <span class="num muted small">{fmtDur((q.cue_out || q.duration) - q.cue_in)}</span>
            <div class="acts">
              <button class="ghost icon" title="Jouer maintenant" onclick={() => playNow(q)}><Icon name="play" size={14} /></button>
              <button class="ghost icon" title="Monter" disabled={i === 0} onclick={() => moveTo(q.uid, i - 1)}><Icon name="up" size={14} /></button>
              <button class="ghost icon" title="Descendre" onclick={() => moveTo(q.uid, i + 1)}><Icon name="down" size={14} /></button>
              <button class="ghost icon danger" title="Retirer" onclick={() => remove(q.uid)}><Icon name="x" size={14} /></button>
            </div>
          </div>
        {:else}
          <div class="empty">La file est vide — {live.status?.automation ? 'l’automate la remplit selon la grille.' : 'ajoutez des titres ou relancez l’automate.'}</div>
        {/each}
      </div>
    </div>
    <div class="panel col right-panel">
      <div class="seg rtabs">
        <button class:on={rightTab === 'cart'} onclick={() => (rightTab = 'cart')}><Icon name="bolt" size={14} /> Cartwall</button>
        <button class:on={rightTab === 'online'} onclick={() => (rightTab = 'online')}><Icon name="globe" size={14} /> En ligne</button>
        {#if featureOn('rundown')}
          <button class:on={rightTab === 'conducteur'} onclick={() => (rightTab = 'conducteur')} title="Conducteur de l’émission en direct">
            <Icon name="log" size={14} /> Conducteur{#if rd.live && rightTab !== 'conducteur'}&nbsp;<span class="rdchip num">{rdLeft()}</span>{/if}
          </button>
        {/if}
      </div>
      <!-- caché plutôt que retiré : les touches du Cartwall restent actives -->
      <div class:hidden={rightTab !== 'cart'}><Cartwall /></div>
      {#if rightTab === 'online'}<OnlineSearch bind:this={online} ondragitem={odStart} />{/if}
      {#if rightTab === 'conducteur' && featureOn('rundown')}<RundownLive />{/if}
    </div>
  </section>
</div>

{#if picked}
  <div class="pop-back" role="presentation" onclick={() => (picked = null)}></div>
  <div class="pop panel" style="left:{Math.min(pickPos.x, innerWidth - 270)}px; top:{pickPos.y + 10}px">
    <b class="ellipsis">{picked.title}</b>
    <div class="muted small ellipsis">{picked.artist} · {KIND_LABEL[picked.kind]}</div>
    <div class="muted tiny">{picked.origin}</div>
    {#if !picked.past && !picked.current && !picked.overlay}
      <div class="row" style="margin-top:8px">
        <button onclick={() => { playNow(picked); picked = null; }}><Icon name="play" size={14} /> Maintenant</button>
        <button class="danger" onclick={() => { remove(picked.uid); picked = null; }}><Icon name="x" size={14} /> Retirer</button>
      </div>
    {:else if picked.current}
      <div class="row" style="margin-top:8px"><button onclick={() => { skip(); picked = null; }}><Icon name="skip" size={14} /> Passer</button></div>
    {/if}
  </div>
{/if}

{#if odrag?.moved}
  <div class="drag-ghost" style="left:{odrag.x + 12}px; top:{odrag.y + 8}px"><Icon name="globe" size={13} /> {odrag.label}</div>
{/if}

{#if addOpen}
  <FilePicker title="Ajouter à la file" onclose={() => (addOpen = false)} onpick={(p, tr) => addPath(p, tr)} />
{/if}

<style>
  .rdchip { font-size: .75rem; background: rgba(var(--accent-rgb), .18); color: var(--accent); border-radius: 6px; padding: 0 5px; }
  .onair { display: flex; flex-direction: column; gap: var(--gap); }
  .hero { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 22px; align-items: stretch; }
  .now { min-width: 0; display: flex; flex-direction: column; gap: 6px; justify-content: center; }
  .tags { gap: 8px; }
  .onair-badge { display: inline-flex; align-items: center; gap: 7px; font-weight: 800; font-size: .72rem; letter-spacing: .16em;
    color: #fff; background: #c8362b; padding: 4px 10px; border-radius: 4px; box-shadow: 0 0 18px rgba(200, 54, 43, .45); }
  .onair-badge .dot { animation: pulse 1.4s infinite; }
  .onair-badge.off { background: var(--bg-3); color: var(--ink-2); box-shadow: none; }
  .onair-badge.paused { background: var(--accent); color: var(--bg); animation: pulse 1.2s infinite; }
  .paused-btn { border-color: var(--accent); color: var(--accent); animation: pulse 1.6s infinite; }
  .mic { justify-content: flex-start; gap: 12px; padding: 10px 14px; text-align: left; position: relative; overflow: hidden; }
  .mic.open { background: #b3261e; border-color: #ff5a4f; color: #fff; box-shadow: 0 0 26px rgba(255, 70, 60, .55); animation: pulse 1.6s infinite; }
  .mic.open .tiny { color: #ffd9d6; }
  .miclevel { position: absolute; left: 0; right: 0; bottom: 0; height: 4px; background: rgba(0,0,0,.3); }
  .miclevel span { display: block; height: 100%; background: #fff; transform-origin: left; transition: transform .08s; }
  .start-btn { justify-content: center; font-size: 1.1rem; padding: 16px; box-shadow: 0 0 24px rgba(var(--accent-rgb), .35); }
  .title { font-size: clamp(1.6rem, 3.4vw, 2.7rem); margin: 4px 0 0; letter-spacing: -.03em; line-height: 1.1; }
  .artist { font-size: 1.15rem; color: var(--ink-2); }
  .progress { height: 4px; background: var(--bg-3); border-radius: 4px; overflow: hidden; margin-top: 10px; }
  .progress div { height: 100%; background: var(--accent); transform-origin: left; }
  .times { font-size: .9rem; gap: 6px; }
  .countdown { display: flex; flex-direction: column; justify-content: center; gap: 6px; padding: 0 22px; border-left: 1px solid var(--line); border-right: 1px solid var(--line); }
  .big.num { font-size: 3.2rem; font-weight: 300; letter-spacing: -.02em; line-height: 1; }
  .big.num.urgent { color: var(--err); animation: pulse 1s infinite; }
  .controls { display: flex; flex-direction: column; gap: 10px; justify-content: center; min-width: 290px; }
  .auto { justify-content: flex-start; gap: 12px; padding: 10px 12px; text-align: left; }
  .switch { width: 36px; height: 20px; border-radius: 20px; background: var(--bg); border: 1px solid var(--line); position: relative; flex: none; }
  .switch span { position: absolute; top: 2px; left: 2px; width: 14px; height: 14px; border-radius: 50%; background: var(--ink-2); transition: transform .2s, background .2s; }
  .auto.on .switch span { transform: translateX(16px); background: var(--ok); }
  .next-show { border-left: 3px solid var(--c, var(--accent)); padding: 4px 10px; display: flex; flex-direction: column; gap: 2px; }
  .tape-wrap { padding: 6px 0; overflow: hidden; }
  .bottom { display: grid; grid-template-columns: minmax(0, 1.5fr) minmax(0, 1fr); gap: var(--gap); align-items: start; }
  .bottom > :global(*) { min-width: 0; }
  .qlist { display: flex; flex-direction: column; max-height: 46vh; overflow: auto; }
  .qrow { display: flex; align-items: center; gap: 10px; padding: 6px 4px; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); min-height: var(--row); }
  .qrow:hover { background: color-mix(in srgb, var(--bg-3) 50%, transparent); }
  .qrow.dragging { opacity: .4; }
  .qhead { flex-wrap: wrap; row-gap: 8px; }
  .qhead > :global(.right) { flex-wrap: wrap; }
  .qrow { position: relative; cursor: grab; }
  .qlist.sorting, .qlist.sorting .qrow { cursor: grabbing; user-select: none; }
  .qrow.drop-before::before, .qrow.drop-after::after { content: ''; position: absolute; left: 0; right: 0; height: 3px; border-radius: 2px; background: var(--accent); box-shadow: 0 0 8px var(--accent); z-index: 2; }
  .qrow.drop-before::before { top: -2px; }
  .qrow.drop-in::before { content: ''; position: absolute; left: 0; right: 0; top: -2px; height: 3px; border-radius: 2px; background: var(--accent); box-shadow: 0 0 8px var(--accent); z-index: 2; }
  .qlist.dropping { outline: 2px dashed rgba(var(--accent-rgb), .5); outline-offset: 2px; border-radius: 6px; min-height: 60px; }
  .right-panel .rtabs { align-self: flex-start; }
  .hidden { display: none; }
  .drag-ghost { position: fixed; z-index: 400; pointer-events: none; max-width: 300px; padding: 6px 10px; border-radius: 8px; background: var(--bg-2, var(--bg)); border: 1px solid var(--accent);
    box-shadow: 0 10px 30px rgba(0,0,0,.4); font-size: .85rem; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .qrow.drop-after::after { bottom: -2px; }
  .grip { touch-action: none; color: var(--ink-2); opacity: .35; display: grid; place-items: center; margin-right: -4px; }
  .qrow:hover .grip { opacity: .9; }
  .qrow .swatch { min-height: 26px; width: 4px; }
  .eta { color: var(--ink-2); font-size: .85rem; width: 44px; }
  .acts { display: flex; opacity: .25; transition: opacity .15s; }
  .qrow:hover .acts { opacity: 1; }
  .pop-back { position: fixed; inset: 0; z-index: 300; }
  .pop { position: fixed; z-index: 301; width: 260px; display: flex; flex-direction: column; gap: 2px; box-shadow: 0 20px 50px rgba(0,0,0,.45); }
  @media (max-width: 1100px) {
    .hero { grid-template-columns: minmax(0, 1fr); }
    .countdown { border: 0; padding: 0; flex-direction: row; align-items: center; justify-content: space-between; }
    .bottom { grid-template-columns: minmax(0, 1fr); }
    .controls { min-width: 0; }
  }
</style>
