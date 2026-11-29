<script>
  // Choix d'un fichier (bibliothèque ou disque) ou d'un dossier — fonctionne aussi à distance.
  import { onMount } from 'svelte';
  import Modal from './Modal.svelte';
  import Icon from './Icon.svelte';
  import { get } from '../lib/api.svelte.js';
  import { fmtDur } from '../lib/util.js';

  let { mode = 'file', title, onpick, onclose, start = '' } = $props();
  // valeurs initiales seulement : voulu
  // svelte-ignore state_referenced_locally
  let tab = $state(mode === 'dir' ? 'disk' : 'lib');
  // svelte-ignore state_referenced_locally
  let path = $state(start);
  let listing = $state(null);
  let q = $state('');
  let tracks = $state([]);
  let manual = $state('');

  async function browse(p) {
    listing = await get('/fs?path=' + encodeURIComponent(p || ''));
    path = listing.path || '';
  }
  async function search() {
    const r = await get('/tracks?limit=60&q=' + encodeURIComponent(q));
    tracks = r.items;
  }
  onMount(() => {
    browse(start);
    if (mode === 'file') search();
  });
  let t;
  function onq() {
    clearTimeout(t);
    t = setTimeout(search, 200);
  }
</script>

<Modal title={title || (mode === 'dir' ? 'Choisir un dossier' : 'Choisir un fichier')} {onclose} width={720}>
  {#if mode === 'file'}
    <div class="seg">
      <button class:on={tab === 'lib'} onclick={() => (tab = 'lib')}>Bibliothèque</button>
      <button class:on={tab === 'disk'} onclick={() => (tab = 'disk')}>Disque</button>
    </div>
  {/if}
  {#if tab === 'lib'}
    <!-- svelte-ignore a11y_autofocus -->
    <input placeholder="Rechercher un titre, un artiste…" bind:value={q} oninput={onq} autofocus />
    <div class="list">
      {#each tracks as tr}
        <button class="line" onclick={() => onpick(tr.path, tr)}>
          <span class="grow ellipsis"><b>{tr.title}</b> <span class="muted">{tr.artist}</span></span>
          <span class="chip">{tr.category || '—'}</span>
          <span class="num muted small">{fmtDur(tr.duration)}</span>
        </button>
      {:else}
        <div class="empty">Aucun résultat</div>
      {/each}
    </div>
  {:else if listing}
    <div class="row">
      <button class="icon" disabled={!listing.parent} onclick={() => browse(listing.parent)} title="Dossier parent"><Icon name="up" size={15} /></button>
      <input class="grow mono small" bind:value={path} onkeydown={(e) => e.key === 'Enter' && browse(path)} placeholder="Racines" />
      <button onclick={() => browse('')}>Racines</button>
    </div>
    <div class="list">
      {#each listing.dirs as d}
        <button class="line" ondblclick={() => browse(d.path)} onclick={() => browse(d.path)}>
          <Icon name="folder" size={16} /> <span class="grow ellipsis">{d.name}</span>
        </button>
      {/each}
      {#if mode === 'file'}
        {#each listing.files as f}
          <button class="line" onclick={() => onpick(f.path)}>
            <Icon name="file" size={16} /> <span class="grow ellipsis">{f.name}</span>
          </button>
        {/each}
      {:else if listing.files.length}
        <div class="muted small" style="padding:6px 10px">{listing.files.length} fichier(s) audio dans ce dossier</div>
      {/if}
      {#if !listing.dirs.length && !listing.files.length}<div class="empty">Dossier vide</div>{/if}
    </div>
    {#if mode === 'dir'}
      <div class="row">
        <span class="muted small grow ellipsis mono">{path || '—'}</span>
        <button class="primary" disabled={!path} onclick={() => onpick(path)}><Icon name="check" size={15} /> Choisir ce dossier</button>
      </div>
    {/if}
  {/if}
  <details>
    <summary class="muted small">Saisir un chemin à la main</summary>
    <div class="row" style="margin-top:8px">
      <input class="grow mono" bind:value={manual} placeholder={mode === 'dir' ? '/chemin/vers/dossier' : '/chemin/vers/fichier.mp3'} />
      <button onclick={() => manual && onpick(manual)}>Valider</button>
    </div>
  </details>
</Modal>

<style>
  .list { display: flex; flex-direction: column; max-height: 52vh; overflow: auto; border: 1px solid var(--line); border-radius: var(--radius); }
  .line { border: 0; border-radius: 0; background: transparent; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); justify-content: flex-start; text-align: left; padding: 8px 10px; }
  .line:hover { background: var(--bg-3); }
</style>
