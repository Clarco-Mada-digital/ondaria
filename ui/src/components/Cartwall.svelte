<script>
  // Cartwall : jingles et effets instantanés, au clic ou au clavier (F1–F12).
  import { onMount } from 'svelte';
  import { docs, post, act, live, session } from '../lib/api.svelte.js';
  import { basename, PALETTE } from '../lib/util.js';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';
  import Modal from './Modal.svelte';

  let pages = $state([]);
  let pageIdx = $state(0);
  let edit = $state(false);
  let editing = $state(null); // index du cart en édition
  let picking = $state(false);

  const page = $derived(pages[pageIdx]);
  const overlays = $derived(live.status?.snapshot?.overlays || []);
  const canEdit = $derived(['admin', 'programmer', 'host'].includes(session.me?.role));

  function blank(n) {
    return { label: '', path: '', color: PALETTE[n % PALETTE.length], key: `F${n + 1}`, duck_db: -8 };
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
      if (['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName)) return;
      const m = e.key.match(/^F(\d{1,2})$/);
      if (m && page) {
        const c = page.carts.find((c) => c.key === e.key);
        if (c?.path) { e.preventDefault(); fire(c); }
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  function fire(c) {
    if (edit) return;
    if (!c.path) return;
    act(() => post('/player/overlay', { path: c.path, duck_db: c.duck_db || 0 }));
  }

  async function save() {
    pages[pageIdx] = await docs.save('cartwall', page);
  }

  async function addPage() {
    const p = await docs.save('cartwall', { name: `Page ${pages.length + 1}`, carts: Array.from({ length: 12 }, (_, i) => blank(i)) });
    pages = [...pages, p];
    pageIdx = pages.length - 1;
  }

  const playing = (c) => overlays.some((o) => o.item.path === c.path);
</script>

<div class="row panel-title">
  <h3 style="margin:0"><Icon name="bolt" size={17} /> Cartwall</h3>
  <div class="seg">
    {#each pages as p, i}<button class:on={i === pageIdx} onclick={() => (pageIdx = i)}>{p.name}</button>{/each}
  </div>
  <div class="row right">
    {#if overlays.length}<button class="danger small" onclick={() => act(() => post('/player/stop_overlays'))}><Icon name="stop" size={13} /> Stop</button>{/if}
    {#if canEdit}
      <button class="ghost icon" class:on={edit} onclick={() => (edit = !edit)} title="Modifier"><Icon name="edit" size={15} /></button>
    {/if}
  </div>
</div>

{#if page}
  <div class="carts">
    {#each page.carts as c, i}
      <button class="cart" class:empty={!c.path} class:playing={playing(c)} style="--c:{c.color}"
        onclick={() => (edit ? (editing = i) : fire(c))}>
        <span class="key mono">{c.key}</span>
        <span class="lbl">{c.label || (c.path ? basename(c.path).replace(/\.[^.]+$/, '') : edit ? '+ Assigner' : '')}</span>
        {#if c.duck_db < 0 && c.path}<span class="duck tiny">↓{Math.abs(c.duck_db)} dB</span>{/if}
      </button>
    {/each}
  </div>
  {#if edit}
    <div class="row" style="margin-top:10px">
      <input bind:value={page.name} onchange={save} class="grow" placeholder="Nom de la page" />
      <button onclick={addPage}><Icon name="plus" size={14} /> Page</button>
    </div>
  {/if}
{:else}
  <div class="empty">Aucune page de cartwall</div>
{/if}

{#if editing !== null && page}
  {@const c = page.carts[editing]}
  <Modal title={`Touche ${c.key}`} onclose={() => { editing = null; save(); }} width={460}>
    <label class="field"><span>Fichier</span>
      <div class="row"><input class="grow mono small" bind:value={c.path} readonly placeholder="Aucun" /><button onclick={() => (picking = true)}><Icon name="folder" size={14} /> Choisir</button></div>
    </label>
    <label class="field"><span>Libellé</span><input bind:value={c.label} placeholder={basename(c.path)} /></label>
    <div class="row">
      <label class="field"><span>Couleur</span><input type="color" bind:value={c.color} /></label>
      <label class="field grow"><span>Baisser la musique pendant la lecture : {c.duck_db || 0} dB</span>
        <input type="range" min="-24" max="0" step="1" bind:value={c.duck_db} /></label>
    </div>
    <div class="row">
      <button class="danger" onclick={() => { page.carts[editing] = blank(editing); editing = null; save(); }}>Vider</button>
      <button class="primary right" onclick={() => { editing = null; save(); }}>Enregistrer</button>
    </div>
  </Modal>
{/if}
{#if picking && editing !== null}
  <FilePicker onclose={() => (picking = false)} onpick={(p) => { page.carts[editing].path = p; picking = false; }} />
{/if}

<style>
  .carts { display: grid; grid-template-columns: repeat(4, 1fr); gap: 8px; }
  .cart { position: relative; height: 64px; flex-direction: column; align-items: flex-start; justify-content: flex-end; padding: 8px 10px;
    background: color-mix(in srgb, var(--c) 18%, var(--bg-3)); border-color: color-mix(in srgb, var(--c) 45%, var(--line));
    white-space: normal; text-align: left; overflow: hidden; }
  .cart::before { content: ''; position: absolute; left: 0; top: 0; bottom: 0; width: 3px; background: var(--c); }
  .cart:hover { background: color-mix(in srgb, var(--c) 30%, var(--bg-3)); }
  .cart.empty { background: transparent; border-style: dashed; color: var(--ink-2); }
  .cart.empty::before { display: none; }
  .cart.playing { box-shadow: 0 0 0 2px var(--c), 0 0 22px color-mix(in srgb, var(--c) 60%, transparent); animation: pulse 1s infinite; }
  .key { position: absolute; top: 5px; right: 7px; font-size: .65rem; opacity: .6; }
  .lbl { font-size: .82rem; font-weight: 600; line-height: 1.15; display: -webkit-box; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
  .duck { position: absolute; top: 5px; left: 9px; opacity: .6; }
  button.on { color: var(--accent); }
</style>
