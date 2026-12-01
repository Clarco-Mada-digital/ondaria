<script>
  // Cartwall : jingles, effets, et « fonds d'antenne » pour parler par-dessus.
  // Au clic ou au clavier (F1–F12 ou n'importe quelle touche choisie).
  import { onMount } from 'svelte';
  import { docs, post, act, live, session, toast } from '../lib/api.svelte.js';
  import { basename, PALETTE } from '../lib/util.js';
  import { comboOf, typing, actionFor } from '../lib/shortcuts.svelte.js';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';
  import Modal from './Modal.svelte';

  let pages = $state([]);
  let pageIdx = $state(0);
  let edit = $state(false);
  let editing = $state(null); // index du cart en édition
  let picking = $state(false);
  let capturing = $state(false);

  const page = $derived(pages[pageIdx]);
  const snap = $derived(live.status?.snapshot);
  const overlays = $derived(snap?.overlays || []);
  const bed = $derived(snap?.bed || null);
  const canEdit = $derived(['admin', 'programmer', 'host'].includes(session.me?.role));

  const MODES = [
    { id: 'jingle', icon: 'bolt', label: 'Jingle / effet', desc: 'Joué par-dessus le programme, qui baisse un peu.' },
    { id: 'fond', icon: 'mic', label: 'Fond d’antenne', desc: 'Le programme se met en pause en fondu, ce son tourne en boucle pendant que vous parlez. Réappuyez (ou Échap) : le programme reprend.' },
    { id: 'maintenant', icon: 'play', label: 'Lancer maintenant', desc: 'Coupe le titre en cours (fondu) et joue ce son, puis le programme continue.' },
    { id: 'suivant', icon: 'next', label: 'Juste après', desc: 'Passe juste après le titre en cours.' },
  ];
  const modeOf = (c) => c.mode || 'jingle';

  function blank(n) {
    return { label: '', path: '', color: PALETTE[n % PALETTE.length], key: `F${n + 1}`, duck_db: -8, mode: 'jingle', pause_program: true, mic: false, fade_in: 0.8, fade_out: 1.2, looping: false };
  }

  async function load() {
    pages = await docs.list('cartwall');
    if (!pages.length && canEdit) {
      const p = await docs.save('cartwall', { name: 'Jingles', carts: Array.from({ length: 12 }, (_, i) => blank(i)) });
      pages = [p];
    }
  }
  onMount(() => {
    load();
    const onKey = (e) => {
      if (typing(e) || capturing || editing !== null || !page) return;
      // Page précédente / suivante
      if (e.key === 'PageDown' || e.key === 'PageUp') {
        e.preventDefault();
        pageIdx = (pageIdx + (e.key === 'PageDown' ? 1 : pages.length - 1)) % pages.length;
        return;
      }
      const combo = comboOf(e);
      if (!combo) return;
      // Une touche du cartwall a priorité sur les raccourcis de base (sauf F-touches absentes)
      const c = page.carts.find((c) => c.path && c.key && c.key.toLowerCase() === combo.toLowerCase());
      if (c && (/^F\d{1,2}$/.test(c.key) || !actionFor(combo))) {
        e.preventDefault();
        e.stopPropagation();
        fire(c);
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  });

  const isBed = (c) => bed && bed.item.path === c.path;
  const playing = (c) => isBed(c) || overlays.some((o) => o.item.path === c.path);

  async function fire(c) {
    if (edit || !c.path) return;
    const mode = modeOf(c);
    if (mode === 'fond') {
      if (isBed(c)) return stopBed(c);
      return act(() => post('/player/bed', { path: c.path, fade_in: c.fade_in ?? 0.8, pause_program: c.pause_program !== false, duck_db: c.duck_db || -12, mic: !!c.mic, label: c.label }));
    }
    if (mode === 'maintenant') return act(() => post('/player/play', { path: c.path, mode: 'now' }));
    if (mode === 'suivant') return act(() => post('/player/play', { path: c.path, mode: 'next' }), 'Ajouté juste après le titre en cours');
    // jingle : un second appui l'arrête s'il tourne en boucle
    if (c.looping && playing(c)) return act(() => post('/player/stop_overlays'));
    return act(() => post('/player/overlay', { path: c.path, duck_db: c.duck_db || 0 }));
  }
  function stopBed(c) {
    const cart = c || page?.carts.find((x) => isBed(x));
    return act(() => post('/player/bed/stop', { fade_out: cart?.fade_out ?? 1.2, resume: true, close_mic: !!cart?.mic }));
  }

  async function save() {
    pages[pageIdx] = await docs.save('cartwall', page);
  }
  async function addPage() {
    const p = await docs.save('cartwall', { name: `Page ${pages.length + 1}`, carts: Array.from({ length: 12 }, (_, i) => blank(i)) });
    pages = [...pages, p];
    pageIdx = pages.length - 1;
  }
  async function addCarts() {
    const n = page.carts.length;
    page.carts = [...page.carts, ...Array.from({ length: 4 }, (_, i) => ({ ...blank(n + i), key: '' }))];
    save();
  }
  async function removePage() {
    if (pages.length < 2 || !confirm(`Supprimer la page « ${page.name} » ?`)) return;
    await act(() => docs.remove('cartwall', page.id));
    pages = pages.filter((_, i) => i !== pageIdx);
    pageIdx = 0;
  }
  function capture() {
    capturing = true;
    const h = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') { capturing = false; window.removeEventListener('keydown', h, true); return; }
      const k = comboOf(e);
      if (!k) return;
      const other = page.carts.findIndex((x, i) => i !== editing && x.key && x.key.toLowerCase() === k.toLowerCase());
      if (other >= 0) { page.carts[other].key = ''; toast(`Touche retirée de « ${page.carts[other].label || basename(page.carts[other].path) || 'case ' + (other + 1)} »`); }
      if (actionFor(k)) toast(`« ${k} » est aussi un raccourci d’Ondaria : le cartwall aura la priorité`, 'warn');
      page.carts[editing].key = k;
      capturing = false;
      window.removeEventListener('keydown', h, true);
    };
    window.addEventListener('keydown', h, true);
  }
</script>

<div class="row panel-title head">
  <h3 style="margin:0;flex:none"><Icon name="bolt" size={17} /> Cartwall</h3>
  <!-- onglets des pages : défilent sur le côté (molette ou doigt) s'ils sont nombreux -->
  <div class="pages" onwheel={(e) => { if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) { e.currentTarget.scrollLeft += e.deltaY; e.preventDefault(); } }}>
    {#each pages as p, i}<button class="ptab" class:on={i === pageIdx} onclick={(e) => { pageIdx = i; e.currentTarget.scrollIntoView({ inline: 'nearest', block: 'nearest' }); }}>{p.name}</button>{/each}
  </div>
  <div class="row" style="flex:none">
    {#if overlays.length}<button class="danger small" onclick={() => act(() => post('/player/stop_overlays'))}><Icon name="stop" size={13} /> Stop</button>{/if}
    {#if canEdit}
      <button class="ghost icon" class:on={edit} onclick={() => (edit = !edit)} title="Modifier"><Icon name="edit" size={15} /></button>
    {/if}
  </div>
</div>

{#if bed}
  <div class="bed">
    <span class="dot"></span>
    <div class="grow" style="min-width:0">
      <b class="ellipsis" style="display:block">Fond d’antenne : {bed.item.title || basename(bed.item.path)}</b>
      <span class="tiny muted">{snap?.paused ? 'Programme en pause : il reprendra là où il s’est arrêté' : 'Le programme continue, baissé'} · Échap ou réappui pour reprendre</span>
    </div>
    <button class="primary" onclick={() => stopBed()}><Icon name="play" size={14} /> Reprendre le programme</button>
  </div>
{/if}

{#if page}
  <div class="carts">
    {#each page.carts as c, i}
      {@const m = modeOf(c)}
      <button class="cart" class:empty={!c.path} class:playing={playing(c)} class:bedcart={m === 'fond'} style="--c:{c.color}"
        onclick={() => (edit ? (editing = i) : fire(c))}>
        <span class="key mono">{c.key}</span>
        {#if c.path && m !== 'jingle'}<span class="mode tiny"><Icon name={MODES.find((x) => x.id === m)?.icon} size={11} /></span>
        {:else if c.duck_db < 0 && c.path}<span class="mode tiny">↓{Math.abs(c.duck_db)}</span>{/if}
        <span class="lbl">{c.label || (c.path ? basename(c.path).replace(/\.[^.]+$/, '') : edit ? '+ Assigner' : '')}</span>
        {#if isBed(c)}<span class="tiny bedlbl">⏸ stop = reprise</span>{/if}
      </button>
    {/each}
  </div>
  {#if edit}
    <div class="row wrap" style="margin-top:10px">
      <input bind:value={page.name} onchange={save} class="grow" placeholder="Nom de la page" />
      <button onclick={addCarts}><Icon name="plus" size={14} /> 4 cases</button>
      <button onclick={addPage}><Icon name="plus" size={14} /> Page</button>
      {#if pages.length > 1}<button class="ghost" onclick={removePage}><Icon name="trash" size={14} /></button>{/if}
    </div>
  {:else if pages.length > 1}
    <div class="tiny muted" style="margin-top:6px">Page ↑ / Page ↓ : changer de page</div>
  {/if}
{:else}
  <div class="empty">Aucune page de cartwall</div>
{/if}

{#if editing !== null && page}
  {@const c = page.carts[editing]}
  <Modal title={`Case ${editing + 1}${c.key ? ' · ' + c.key : ''}`} onclose={() => { editing = null; save(); }} width={560}>
    <label class="field"><span>Fichier</span>
      <div class="row"><input class="grow mono small" value={c.path} readonly placeholder="Aucun" /><button onclick={() => (picking = true)}><Icon name="folder" size={14} /> Choisir</button></div>
      <small>Astuce : les créations du <a href="#/studio">Studio</a> (jingles, fonds, annonces) sont dans la bibliothèque.</small>
    </label>
    <div class="row">
      <label class="field grow"><span>Libellé</span><input bind:value={c.label} placeholder={basename(c.path)} /></label>
      <label class="field"><span>Couleur</span><input type="color" bind:value={c.color} /></label>
      <div class="field"><span>Touche</span>
        <button onclick={capture} class:on={capturing} style="min-width:110px">{capturing ? 'Appuyez…' : c.key || 'Choisir'}</button></div>
    </div>
    <div class="label">Que fait cette touche ?</div>
    <div class="modes">
      {#each MODES as m}
        <button class="mode" class:on={modeOf(c) === m.id} onclick={() => (c.mode = m.id)}>
          <span class="row" style="gap:6px"><Icon name={m.icon} size={15} /><b>{m.label}</b></span>
          <span class="tiny muted">{m.desc}</span>
        </button>
      {/each}
    </div>
    {#if modeOf(c) === 'fond'}
      <label class="check small"><input type="checkbox" checked={c.pause_program !== false} onchange={(e) => (c.pause_program = e.currentTarget.checked)} /> Mettre le programme en pause (sinon il continue, baissé)</label>
      {#if c.pause_program === false}
        <label class="field"><span>Baisser le programme de {c.duck_db || 0} dB</span><input type="range" min="-30" max="0" bind:value={c.duck_db} /></label>
      {/if}
      <label class="check small"><input type="checkbox" bind:checked={c.mic} /> Ouvrir le micro en même temps (et le fermer à la reprise)</label>
      <div class="row">
        <label class="field grow"><span>Fondu d’entrée : {c.fade_in ?? 0.8} s</span><input type="range" min="0" max="4" step="0.1" bind:value={c.fade_in} /></label>
        <label class="field grow"><span>Fondu de sortie : {c.fade_out ?? 1.2} s</span><input type="range" min="0" max="5" step="0.1" bind:value={c.fade_out} /></label>
      </div>
    {:else if modeOf(c) === 'jingle'}
      <label class="field"><span>Baisser la musique pendant la lecture : {c.duck_db || 0} dB</span>
        <input type="range" min="-24" max="0" step="1" bind:value={c.duck_db} /></label>
      <label class="check small"><input type="checkbox" bind:checked={c.looping} /> Un second appui l’arrête</label>
    {/if}
    <div class="row">
      <button class="danger" onclick={() => { page.carts[editing] = { ...blank(editing), key: c.key }; editing = null; save(); }}>Vider</button>
      <button class="primary right" onclick={() => { editing = null; save(); }}>Enregistrer</button>
    </div>
  </Modal>
{/if}
{#if picking && editing !== null}
  <FilePicker onclose={() => (picking = false)} onpick={(p) => { page.carts[editing].path = p; picking = false; }} />
{/if}

<style>
  .head { min-width: 0; }
  .pages { flex: 1 1 auto; min-width: 0; display: flex; gap: 4px; overflow-x: auto; scrollbar-width: thin; padding-bottom: 2px; }
  .ptab { flex: none; padding: 4px 10px; font-size: .82rem; border-radius: 999px; }
  .ptab.on { border-color: var(--accent); color: var(--accent); background: rgba(var(--accent-rgb), .12); }
  .carts { display: grid; grid-template-columns: repeat(auto-fill, minmax(110px, 1fr)); gap: 8px; }
  .cart { position: relative; height: 64px; flex-direction: column; align-items: flex-start; justify-content: flex-end; padding: 8px 10px;
    background: color-mix(in srgb, var(--c) 18%, var(--bg-3)); border-color: color-mix(in srgb, var(--c) 45%, var(--line));
    white-space: normal; text-align: left; overflow: hidden; }
  .cart::before { content: ''; position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: var(--c); }
  .cart.bedcart::before { width: 100%; height: 3px; bottom: auto; }
  .cart:hover { background: color-mix(in srgb, var(--c) 30%, var(--bg-3)); }
  .cart.empty { background: transparent; border-style: dashed; color: var(--ink-2); }
  .cart.empty::before { display: none; }
  .cart.playing { box-shadow: 0 0 0 2px var(--c), 0 0 22px color-mix(in srgb, var(--c) 60%, transparent); animation: pulse 1s infinite; }
  .key { position: absolute; top: 5px; right: 7px; font-size: .65rem; opacity: .6; }
  .mode { position: absolute; top: 5px; left: 9px; opacity: .7; }
  .bedlbl { opacity: .8; }
  .lbl { font-size: .82rem; font-weight: 600; line-height: 1.15; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  button.on { color: var(--accent); }
  .bed { display: flex; gap: 12px; align-items: center; padding: 10px 12px; margin-bottom: 10px; border-radius: var(--radius);
    background: rgba(var(--accent-rgb), .12); border: 1px solid var(--accent); }
  .dot { width: 10px; height: 10px; border-radius: 50%; background: var(--accent); animation: pulse 1s infinite; flex: none; }
  .modes { display: grid; grid-template-columns: repeat(2, 1fr); gap: 8px; }
  .modes .mode { flex-direction: column; align-items: flex-start; gap: 4px; white-space: normal; text-align: left; padding: 10px 12px; position: static; opacity: 1; }
  .modes .mode.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
</style>
