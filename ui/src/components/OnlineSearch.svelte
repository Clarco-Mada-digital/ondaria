<script>
  // Recherche en ligne (YouTube, SoundCloud…) : on choisit, Ondaria télécharge
  // puis ajoute à la file. Les fichiers sont gardés quelques jours, sauf copie.
  // Affichée dans la page Antenne, à côté du Cartwall : on peut glisser un
  // résultat directement à sa place dans la file d'attente (`ondragitem`).
  import { onMount, onDestroy } from 'svelte';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';
  import Dropdown from './Dropdown.svelte';
  import { get, post, del, act, toast, docs } from '../lib/api.svelte.js';
  import { fmtDur, fmtBytes, onRadioComputer, saveDir, basename } from '../lib/util.js';

  let { ondragitem } = $props();

  let tab = $state('search');
  let q = $state('');
  let site = $state('youtube');
  let hits = $state([]);
  let searching = $state(false);
  let searched = $state(false);
  let jobs = $state([]);
  let cached = $state(null);
  let saving = $state(null); // liste de chemins à copier
  let folders = $state([]);
  let timer;

  // Direct (radio, YouTube, Facebook) : passe à l'antenne une fois, sans
  // téléchargement ni automatisation à créer.
  let lives = $state([]);
  let minutes = $state(60);
  const isLink = $derived(/^https?:\/\/\S+$/.test(q.trim()));
  const LIVE_TEXT = { connecting: 'connexion…', on_air: 'à l’antenne', waiting: 'en attente' };
  async function goLive(url, title = '') {
    await act(() => post('/live', { url, title, minutes }), 'Connexion au direct : il passe à l’antenne dès que le son arrive');
    loadJobs();
  }
  async function stopLive(l) {
    await act(() => del(`/live/${l.id}`));
    loadJobs();
  }

  const fmtDate = (s) => (s ? `${s.slice(8, 10)}/${s.slice(5, 7)} ${s.slice(11, 16)}` : '');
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
    [jobs, lives] = await Promise.all([get('/online/jobs').catch(() => jobs), get('/live').catch(() => lives)]);
    if (before && !active.length) loadFiles();
    clearTimeout(timer);
    timer = setTimeout(loadJobs, active.length || lives.some((l) => l.state === 'connecting') ? 1500 : 6000);
  }
  async function loadFiles() {
    cached = await get('/online/files').catch(() => cached);
  }
  onMount(() => {
    loadJobs();
    loadFiles();
    docs.list('folders').then((f) => (folders = f.filter((x) => x.enabled !== false))).catch(() => {});
  });
  onDestroy(() => clearTimeout(timer));

  const MODE_TEXT = { queue: 'sera ajouté à la file', next: 'passera juste après le titre en cours', none: 'sera gardé dans « Téléchargés »' };
  /** Aussi appelée par la page Antenne quand on dépose un résultat dans la file. */
  export async function fetchHit(h, mode, before) {
    await act(() => post('/online/fetch', { url: h.url, title: h.title, mode, before }), `Téléchargement lancé : « ${h.title} » ${MODE_TEXT[mode]} une fois prêt`);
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
  // Ranger dans la Bibliothèque : copie dans un dossier de la bibliothèque, qui
  // lui donne sa catégorie ; le titre entre alors dans la rotation.
  async function toLibrary(f, folder) {
    const r = await act(() => post('/cache/save', { paths: [f.path], dest: folder.path }));
    await post('/library/scan').catch(() => {});
    toast(r.copied ? `« ${f.title || f.name} » rangé dans ${basename(folder.path)} (catégorie ${folder.category})` : `Déjà dans ${basename(folder.path)}`, 'ok', 6000);
  }
  const openDir = (path) => act(() => post('/desktop/montrer', { path }));

  function grab(e, item) {
    if (e.button !== 0 || e.target.closest('button, a, input, select')) return;
    ondragitem?.(item, e);
  }
</script>

<div class="online">
  <div class="seg">
    <button class:on={tab === 'search'} onclick={() => (tab = 'search')}><Icon name="search" size={14} /> Rechercher</button>
    <button class:on={tab === 'files'} onclick={() => { tab = 'files'; loadFiles(); }}><Icon name="download" size={14} /> Téléchargés{#if cached?.files?.length}&nbsp;<span class="muted">({cached.files.length})</span>{/if}</button>
  </div>

  {#if lives.length}
    <div class="jobs">
      {#each lives as l (l.id)}
        <div class="row small">
          <Icon name="stream" size={13} />
          <div class="grow" style="min-width:0">
            <div class="ellipsis" title={l.url}><b>{l.title}</b></div>
            <div class="tiny muted">{LIVE_TEXT[l.state]} · jusqu’à {l.until.slice(11, 16)}{l.message && l.state === 'waiting' ? ` · ${l.message}` : ''}</div>
          </div>
          <button class="small icon ghost danger" onclick={() => stopLive(l)} title={l.state === 'on_air' ? 'Arrêter ce direct et reprendre la programmation' : 'Ne plus attendre ce direct'}><Icon name="x" size={13} /></button>
        </div>
      {/each}
    </div>
  {/if}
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
      <input class="grow" style="min-width:0" bind:value={q} placeholder="Titre, artiste… ou un lien (vidéo, direct)" />
      <button class="primary" disabled={searching || !q.trim()} title="Chercher"><Icon name={searching ? 'refresh' : 'search'} size={14} /></button>
    </form>
    {#if isLink || hits.some((h) => h.live)}
      <div class="jobs">
        <div class="row small wrap">
          <span class="grow">Direct</span>
          <select bind:value={minutes} title="Durée maximale à l’antenne">
            {#each [[15, '15 min'], [30, '30 min'], [60, '1 h'], [120, '2 h'], [180, '3 h'], [360, '6 h']] as [m, l]}<option value={m}>{l}</option>{/each}
          </select>
          {#if isLink}<button class="small primary" onclick={() => goLive(q.trim())} title="Une seule fois, sans créer d’automatisation"><Icon name="stream" size={13} /> Passer en direct maintenant</button>{/if}
        </div>
        <span class="tiny muted">Il entre à l’antenne dès que le son arrive, puis la programmation reprend. Pour une vidéo déjà publiée, utilisez plutôt la recherche.</span>
      </div>
    {/if}
    <div class="results">
      {#each hits as h (h.id)}
        {@const j = jobFor(h.url)}
        <div class="hit" role="listitem" onpointerdown={(e) => !h.live && grab(e, { kind: 'hit', hit: h })} title="Glissez dans la file pour le placer où vous voulez">
          {#if h.thumbnail}<img src={h.thumbnail} alt="" loading="lazy" referrerpolicy="no-referrer" draggable="false" />{:else}<span class="thumb"><Icon name="music" /></span>{/if}
          <div class="grow" style="min-width:0">
            <div class="ellipsis" title={h.title}><b>{h.title}</b></div>
            <div class="tiny muted ellipsis">{h.uploader}{h.duration ? ' · ' + fmtDur(h.duration) : ''}</div>
          </div>
          {#if h.live}
            <button class="small" onclick={() => goLive(h.url, h.title)} title="Passer ce direct à l’antenne maintenant, une seule fois"><Icon name="stream" size={13} /> En direct</button>
          {:else if j?.state === 'downloading'}
            <span class="chip">…</span>
          {:else if j?.state === 'done'}
            <span class="chip ok"><Icon name="check" size={12} /></span>
          {:else}
            <div class="row acts">
              <button class="small icon" onclick={() => fetchHit(h, 'queue')} title="Télécharger puis ajouter à la fin de la file"><Icon name="plus" size={13} /></button>
              <button class="small icon" onclick={() => fetchHit(h, 'next')} title="Télécharger puis passer juste après le titre en cours"><Icon name="next" size={13} /></button>
              <button class="small icon ghost" onclick={() => fetchHit(h, 'none')} title="Seulement télécharger (onglet « Téléchargés »)"><Icon name="download" size={13} /></button>
            </div>
          {/if}
        </div>
      {:else}
        {#if searched && !searching}<div class="empty small">Aucun résultat.</div>
        {:else}<div class="empty small">Cherchez un titre sur YouTube ou SoundCloud, puis cliquez sur <b>+</b> ou <b>glissez-le dans la file</b>.</div>{/if}
      {/each}
    </div>
    <small class="muted tiny">Téléchargé avec l'outil intégré puis diffusé depuis le disque, effacé après {cached?.keep_days ?? 7} jour(s) sauf copie gardée. Hors rotation automatique. ⚠ Seulement des contenus que vous avez le droit de diffuser.</small>
  {:else if cached}
    <div class="row wrap small muted">
      <span class="grow">Effacés {cached.keep_days} jour(s) après leur téléchargement.</span>
      {#if cached.files.length}<button class="small" onclick={() => (saving = cached.files.map((f) => f.path))}><Icon name="save" size={13} /> Tout garder…</button>{/if}
      {#if onRadioComputer()}<button class="small" onclick={() => openDir(cached.dir)}><Icon name="folder" size={13} /> Dossier</button>{/if}
    </div>
    <div class="results">
      {#each cached.files as f (f.path)}
        <div class="hit" role="listitem" onpointerdown={(e) => grab(e, { kind: 'file', file: f })} title="Glissez dans la file pour le placer où vous voulez">
          <span class="thumb"><Icon name="music" /></span>
          <div class="grow" style="min-width:0">
            <div class="ellipsis" title={f.name}><b>{f.title || f.name}</b></div>
            <div class="tiny muted ellipsis">{fmtDur(f.duration)} · {fmtBytes(f.size)} · <span style="color:var(--warn)">effacé le {fmtDate(f.expires)}</span></div>
          </div>
          <div class="row acts">
            <button class="small icon" onclick={() => playFile(f, 'queue')} title="Ajouter à la file"><Icon name="plus" size={13} /></button>
            <Dropdown width={260} align="right" btnClass="small icon" title="Garder : copie sur l'ordinateur, ou rangement dans la Bibliothèque">
              {#snippet trigger()}<Icon name="save" size={13} />{/snippet}
              {#snippet children(close)}
                <button class="dd-item" onclick={() => { close(); saving = [f.path]; }}><Icon name="folder" size={13} /> Copier dans un dossier…</button>
                {#if folders.length}<div class="dd-label">Ranger dans la Bibliothèque (entre dans la rotation)</div>{/if}
                {#each folders as fo (fo.id)}
                  <button class="dd-item" onclick={() => { close(); toLibrary(f, fo); }} title={fo.path}><span class="ellipsis">{basename(fo.path) || fo.path}</span> <span class="tiny muted">· {fo.category}</span></button>
                {/each}
              {/snippet}
            </Dropdown>
            <button class="small icon ghost danger" onclick={() => removeFile(f)} title="Effacer maintenant"><Icon name="trash" size={13} /></button>
          </div>
        </div>
      {:else}
        <div class="empty small">Rien de téléchargé pour l'instant.</div>
      {/each}
    </div>
  {/if}
</div>

{#if saving}
  <FilePicker mode="dir" title="Garder une copie dans…" start={saveDir.get()} onclose={() => (saving = null)} onpick={saveTo} />
{/if}

<style>
  .online { display: flex; flex-direction: column; gap: 10px; min-width: 0; }
  .results { display: flex; flex-direction: column; gap: 2px; max-height: 46vh; overflow: auto; }
  .hit { display: flex; align-items: center; gap: 8px; padding: 5px; border-radius: 8px; cursor: grab; user-select: none; }
  .hit:hover { background: color-mix(in srgb, var(--bg-3) 50%, transparent); }
  .hit img, .thumb { width: 56px; height: 32px; object-fit: cover; border-radius: 4px; flex: none; background: var(--bg-3); display: grid; place-items: center; color: var(--ink-2); }
  .acts { gap: 2px; flex: none; }
  .jobs { display: flex; flex-direction: column; gap: 4px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; }
</style>
