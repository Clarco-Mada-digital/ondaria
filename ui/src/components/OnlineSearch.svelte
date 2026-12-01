<script>
  // Recherche en ligne (YouTube, SoundCloud…) : on choisit, Ondaria télécharge
  // puis ajoute à la file. Les fichiers sont gardés quelques jours, sauf copie.
  import { onMount, onDestroy } from 'svelte';
  import Modal from './Modal.svelte';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';
  import { get, post, act, toast } from '../lib/api.svelte.js';
  import { fmtDur, fmtBytes, onRadioComputer, saveDir } from '../lib/util.js';

  let { onclose } = $props();

  let tab = $state('search');
  let q = $state('');
  let site = $state('youtube');
  let hits = $state([]);
  let searching = $state(false);
  let searched = $state(false);
  let jobs = $state([]);
  let cached = $state(null);
  let saving = $state(null); // liste de chemins à copier
  let timer;

  const fmtDate = (s) => s ? `${s.slice(8, 10)}/${s.slice(5, 7)} ${s.slice(11, 16)}` : '';
  const active = $derived(jobs.filter((j) => j.state === 'downloading'));
  const jobFor = (url) => jobs.find((j) => j.url === url);

  async function search() {
    if (!q.trim()) return;
    searching = true;
    searched = true;
    try {
      hits = await act(() => get(`/online/search?site=${site}&q=${encodeURIComponent(q.trim())}`));
    } catch {
      hits = [];
    } finally {
      searching = false;
    }
  }
  async function loadJobs() {
    const before = active.length;
    jobs = await get('/online/jobs').catch(() => jobs);
    if (before && !active.length) loadFiles();
    clearTimeout(timer);
    timer = setTimeout(loadJobs, active.length ? 1500 : 6000);
  }
  async function loadFiles() {
    cached = await get('/online/files').catch(() => cached);
  }
  onMount(() => { loadJobs(); loadFiles(); });
  onDestroy(() => clearTimeout(timer));

  const MODE_TEXT = { queue: 'sera ajouté à la file', next: 'passera juste après le titre en cours', now: 'passera tout de suite', none: 'sera gardé dans « Téléchargés »' };
  async function fetchHit(h, mode) {
    await act(() => post('/online/fetch', { url: h.url, title: h.title, mode }), `Téléchargement lancé : « ${h.title} » ${MODE_TEXT[mode]} une fois prêt`);
    loadJobs();
  }
  const playFile = (f, mode) => act(() => post('/player/play', { path: f.path, mode }), mode === 'next' ? 'Passera juste après' : 'Ajouté à la file');
  async function removeFile(f) {
    if (!confirm(`Effacer « ${f.title || f.name} » du cache ?`)) return;
    await act(() => post('/online/delete', { path: f.path }));
    loadFiles();
  }
  async function saveTo(dest) {
    const paths = saving;
    saving = null;
    saveDir.set(dest);
    const r = await act(() => post('/cache/save', { paths, dest }));
    toast(r.copied ? `${r.copied} fichier(s) copié(s) dans ${r.dest} : ils ne seront pas effacés` : `Déjà présent(s) dans ${r.dest}`, 'ok', 6000);
  }
  const openDir = (path) => act(() => post('/desktop/montrer', { path }));
</script>

<Modal title="Recherche en ligne" {onclose} width={820}>
  <div class="seg">
    <button class:on={tab === 'search'} onclick={() => (tab = 'search')}><Icon name="search" size={14} /> Rechercher</button>
    <button class:on={tab === 'files'} onclick={() => { tab = 'files'; loadFiles(); }}><Icon name="download" size={14} /> Téléchargés {#if cached?.files?.length}<span class="muted">({cached.files.length})</span>{/if}</button>
  </div>

  {#if active.length}
    <div class="jobs">
      {#each active as j (j.id)}<div class="row small"><Icon name="refresh" size={13} /><span class="grow ellipsis">{j.title || j.url}</span><span class="muted tiny">téléchargement…</span></div>{/each}
    </div>
  {/if}
  {#each jobs.filter((j) => j.state === 'error').slice(0, 3) as j (j.id)}
    <div class="small" style="color:var(--warn)">⚠ « {j.title || j.url} » : {j.message}</div>
  {/each}

  {#if tab === 'search'}
    <form class="row" onsubmit={(e) => { e.preventDefault(); search(); }}>
      <select bind:value={site} style="flex:none">
        <option value="youtube">YouTube</option>
        <option value="soundcloud">SoundCloud</option>
      </select>
      <!-- svelte-ignore a11y_autofocus -->
      <input class="grow" bind:value={q} placeholder="Titre, artiste… ou collez un lien (YouTube, Facebook, Vimeo…)" autofocus />
      <button class="primary" disabled={searching || !q.trim()}><Icon name={searching ? 'refresh' : 'search'} size={14} /> {searching ? 'Recherche…' : 'Chercher'}</button>
    </form>
    <div class="results">
      {#each hits as h (h.id)}
        {@const j = jobFor(h.url)}
        <div class="hit">
          {#if h.thumbnail}<img src={h.thumbnail} alt="" loading="lazy" referrerpolicy="no-referrer" />{:else}<span class="thumb"><Icon name="music" /></span>{/if}
          <div class="grow" style="min-width:0">
            <div class="ellipsis" title={h.title}><b>{h.title}</b></div>
            <div class="tiny muted ellipsis">{h.uploader}{h.duration ? ' · ' + fmtDur(h.duration) : ''}</div>
          </div>
          {#if j?.state === 'downloading'}
            <span class="chip">téléchargement…</span>
          {:else if j?.state === 'done'}
            <span class="chip ok"><Icon name="check" size={12} /> prêt</span>
          {:else}
            <div class="row acts">
              <button class="small" onclick={() => fetchHit(h, 'queue')} title="Télécharger puis ajouter à la fin de la file"><Icon name="plus" size={13} /> File</button>
              <button class="small" onclick={() => fetchHit(h, 'next')} title="Télécharger puis passer juste après le titre en cours"><Icon name="next" size={13} /> Après</button>
              <button class="small ghost" onclick={() => fetchHit(h, 'none')} title="Seulement télécharger (onglet « Téléchargés »)"><Icon name="download" size={13} /></button>
            </div>
          {/if}
        </div>
      {:else}
        {#if searched && !searching}<div class="empty small">Aucun résultat.</div>{/if}
      {/each}
    </div>
    <small class="muted">Le son est téléchargé avec l'outil intégré (yt-dlp), puis diffusé depuis le disque. Les fichiers sont effacés automatiquement au bout de {cached?.keep_days ?? 7} jour(s) (réglable dans Réglages), sauf si vous en gardez une copie. Ils ne passent pas tout seuls dans la rotation musicale.
      <br />⚠ N'utilisez que des contenus que vous avez le droit de diffuser.</small>
  {:else}
    {#if cached}
      <div class="row small muted">
        <span class="grow">Effacés automatiquement {cached.keep_days} jour(s) après leur téléchargement.</span>
        {#if cached.files.length}<button class="small" onclick={() => (saving = cached.files.map((f) => f.path))}><Icon name="save" size={13} /> Tout garder…</button>{/if}
        {#if onRadioComputer()}<button class="small" onclick={() => openDir(cached.dir)}><Icon name="folder" size={13} /> Ouvrir le dossier</button>{/if}
      </div>
      <div class="results">
        {#each cached.files as f (f.path)}
          <div class="hit">
            <span class="thumb"><Icon name="music" /></span>
            <div class="grow" style="min-width:0">
              <div class="ellipsis" title={f.name}><b>{f.title || f.name}</b></div>
              <div class="tiny muted">{fmtDur(f.duration)} · {fmtBytes(f.size)} · reçu le {fmtDate(f.arrived)} · <span style="color:var(--warn)">effacé le {fmtDate(f.expires)}</span></div>
            </div>
            <div class="row acts">
              <button class="small" onclick={() => playFile(f, 'queue')} title="Ajouter à la file"><Icon name="plus" size={13} /> File</button>
              <button class="small" onclick={() => (saving = [f.path])} title="Garder une copie sur l'ordinateur (jamais effacée)"><Icon name="save" size={13} /> Garder</button>
              <button class="small ghost danger" onclick={() => removeFile(f)} title="Effacer maintenant"><Icon name="trash" size={13} /></button>
            </div>
          </div>
        {:else}
          <div class="empty small">Rien de téléchargé pour l'instant.</div>
        {/each}
      </div>
    {/if}
  {/if}
</Modal>

{#if saving}
  <FilePicker mode="dir" title="Garder une copie dans…" start={saveDir.get()} onclose={() => (saving = null)} onpick={saveTo} />
{/if}

<style>
  .results { display: flex; flex-direction: column; gap: 4px; max-height: 55vh; overflow: auto; }
  .hit { display: flex; align-items: center; gap: 10px; padding: 6px; border-radius: 8px; }
  .hit:hover { background: color-mix(in srgb, var(--bg-3) 50%, transparent); }
  .hit img, .thumb { width: 64px; height: 36px; object-fit: cover; border-radius: 4px; flex: none; background: var(--bg-3); display: grid; place-items: center; color: var(--ink-2); }
  .acts { gap: 4px; flex: none; }
  .jobs { display: flex; flex-direction: column; gap: 4px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; }
</style>
