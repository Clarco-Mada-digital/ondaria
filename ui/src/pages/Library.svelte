<script>
  import { onMount } from 'svelte';
  import { get, post, patch, docs, act, live, toast } from '../lib/api.svelte.js';
  import { fmtDur, PALETTE, KIND_LABEL, basename } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';
  import Modal from '../components/Modal.svelte';
  import Dropdown from '../components/Dropdown.svelte';

  let folders = $state([]);
  let cats = $state([]);
  let stats = $state(null);
  let items = $state([]);
  let total = $state(0);
  let q = $state('');
  let cat = $state('');
  let sort = $state('title');
  let status = $state('');
  let folder = $state('');
  let picking = $state(false);
  let newFolder = $state(null);
  let detail = $state(null);
  let catEdit = $state(null);
  let loading = $state(false);
  let selected = $state(new Set());
  let lastClicked = null;

  const SORTS = [['title', 'Titre'], ['artist', 'Artiste'], ['recent', 'Ajout récent'], ['played', 'Dernière diffusion'], ['duration', 'Durée']];
  const STATUSES = [['', 'Tous les titres'], ['active', 'En rotation'], ['disabled', 'Exclus de la rotation'], ['never', 'Jamais diffusés'], ['pending', 'Pas encore analysés'], ['missing', 'Fichiers manquants'], ['removed', 'Retirés de la bibliothèque']];
  const catOf = (name) => cats.find((c) => c.name === name);
  const count = (name) => stats?.categories.find((c) => c.name === name)?.count || 0;
  const folderCount = (id) => stats?.folders?.find((f) => f.id === id)?.count || 0;
  // Catégories portées par des titres mais absentes de la liste (ancienne configuration…)
  const unknownCats = $derived((stats?.categories || []).filter((c) => c.name && !cats.some((k) => k.name.toLowerCase() === c.name.toLowerCase())));
  const activeFilters = $derived((status ? 1 : 0) + (folder ? 1 : 0) + (sort !== 'title' ? 1 : 0));

  async function loadMeta() {
    [folders, cats, stats] = await Promise.all([docs.list('folders'), docs.list('categories'), get('/library/stats')]);
  }
  async function search(append = false) {
    if (loading && append) return;
    loading = true;
    try {
      const p = new URLSearchParams({ q, category: cat, sort, status, folder, limit: 100, offset: append ? items.length : 0 });
      const r = await get('/tracks?' + p);
      items = append ? [...items, ...r.items] : r.items;
      total = r.total;
      if (!append) selected = new Set();
    } finally {
      loading = false;
    }
  }
  // Défilement infini : la suite se charge en approchant du bas
  let sentinel;
  onMount(() => {
    loadMeta();
    search();
    const io = new IntersectionObserver((e) => { if (e[0].isIntersecting && items.length < total) search(true); }, { rootMargin: '300px' });
    if (sentinel) io.observe(sentinel);
    return () => io.disconnect();
  });
  let t;
  const onq = () => { clearTimeout(t); t = setTimeout(() => search(), 220); };
  const setFilter = (fn) => { fn(); search(); };

  // ---------------------------------------------------------------- Dossiers
  function addFolder(path) {
    picking = false;
    newFolder = { path, category: cats.find((c) => c.kind === 'music')?.name || 'Musique', recursive: true };
  }
  async function createFolder() {
    const f = newFolder;
    newFolder = null;
    await act(() => docs.save('folders', { ...f, enabled: true }), 'Dossier ajouté : indexation en cours…');
    await loadMeta();
    setTimeout(() => { loadMeta(); search(); }, 3000);
  }
  async function saveFolder(f) {
    await act(() => docs.save('folders', f), 'Dossier à jour');
    await loadMeta();
    search();
  }
  async function removeFolder(f) {
    if (!confirm(`Retirer « ${f.path} » de la bibliothèque ? Ses titres seront marqués manquants (les fichiers ne sont pas supprimés du disque).`)) return;
    await act(() => docs.remove('folders', f.id));
    await loadMeta();
    search();
  }
  async function scan() {
    const r = await act(() => post('/library/scan'), 'Réindexation terminée');
    if (r) { await loadMeta(); search(); }
  }

  // ---------------------------------------------------------------- Titres
  async function setCat(tr, c) {
    tr.category = c;
    await act(() => patch(`/tracks/${tr.id}`, { category: c }));
    loadMeta();
  }
  async function toggle(tr) {
    tr.enabled = !tr.enabled;
    await act(() => patch(`/tracks/${tr.id}`, { enabled: tr.enabled }), tr.enabled ? 'Réintégré dans la rotation' : 'Exclu de la rotation');
  }
  const play = (tr, mode) => act(() => post('/player/play', { track_id: tr.id, mode }), mode === 'now' ? 'À l’antenne' : mode === 'next' ? 'Joué juste après' : 'Ajouté à la file');

  // ---------------------------------------------------------------- Sélection multiple
  function pick(e, tr, i) {
    const s = new Set(selected);
    if (e.shiftKey && lastClicked !== null) {
      const [a, b] = [Math.min(lastClicked, i), Math.max(lastClicked, i)];
      const on = !s.has(tr.id);
      for (let k = a; k <= b; k++) on ? s.add(items[k].id) : s.delete(items[k].id);
    } else if (s.has(tr.id)) s.delete(tr.id);
    else s.add(tr.id);
    lastClicked = i;
    selected = s;
  }
  const allShown = $derived(items.length > 0 && items.every((x) => selected.has(x.id)));
  const toggleAll = () => (selected = allShown ? new Set() : new Set(items.map((x) => x.id)));
  async function bulk(body, msg) {
    const ids = [...selected];
    await act(() => post('/tracks/bulk', { ids, ...body }), `${ids.length} titre(s) : ${msg}`);
    for (const tr of items) {
      if (!selected.has(tr.id)) continue;
      if (body.category !== undefined) tr.category = body.category;
      if (body.enabled !== undefined) tr.enabled = body.enabled;
    }
    loadMeta();
  }
  // Supprimer de la bibliothèque : téléchargements effacés, manquants oubliés,
  // fichiers de vos dossiers seulement cachés (jamais effacés du disque).
  async function removeTracks(list) {
    if (!list.length) return;
    const dl = list.filter((t) => /[\\/]cache[\\/]/.test(t.path)).length;
    const msg = list.length === 1 ? `Supprimer « ${list[0].title || basename(list[0].path)} » de la bibliothèque ?` : `Supprimer ${list.length} titre(s) de la bibliothèque ?`;
    if (!confirm(`${msg}\n\n• Ils ne s'affichent plus et ne passent plus à l'antenne.\n• Fichiers téléchargés par Ondaria${dl ? ` (${dl})` : ''} : effacés du disque pour libérer la place.\n• Fichiers manquants : oubliés.\n• Vos propres fichiers restent sur le disque (filtre « Retirés de la bibliothèque » pour les remettre).`)) return;
    const r = await act(() => post('/tracks/remove', { ids: list.map((t) => t.id) }));
    const parts = [];
    if (r.deleted_files) parts.push(`${r.deleted_files} fichier(s) téléchargé(s) effacé(s)`);
    if (r.forgotten) parts.push(`${r.forgotten} manquant(s) oublié(s)`);
    if (r.hidden) parts.push(`${r.hidden} retiré(s) de la bibliothèque`);
    toast(parts.join(' · ') || 'Rien à supprimer');
    const gone = new Set(list.map((t) => t.id));
    items = items.filter((t) => !gone.has(t.id));
    total = Math.max(0, total - gone.size);
    selected = new Set();
    detail = null;
    loadMeta();
  }
  async function restoreTracks(list) {
    const r = await act(() => post('/tracks/restore', { ids: list.map((t) => t.id) }));
    toast(`${r.restored} titre(s) remis dans la bibliothèque`);
    const back = new Set(list.map((t) => t.id));
    items = items.filter((t) => !back.has(t.id));
    selected = new Set();
    loadMeta();
  }
  async function forgetMissing() {
    const r = await get('/tracks?status=missing&limit=1000');
    if (!r.items.length) return;
    await removeTracks(r.items);
  }
  // Touche Suppr : supprimer la sélection (avec confirmation)
  function onKey(e) {
    if (e.key !== 'Delete' || !selected.size || detail || catEdit || newFolder || status === 'removed') return;
    if (['INPUT', 'TEXTAREA', 'SELECT'].includes(e.target?.tagName)) return;
    e.preventDefault();
    const list = items.filter((x) => selected.has(x.id));
    if (status !== 'removed') removeTracks(list);
  }
  async function bulkQueue(mode) {
    const list = items.filter((x) => selected.has(x.id));
    const ordered = mode === 'next' ? [...list].reverse() : list;
    for (const tr of ordered) await post('/player/play', { track_id: tr.id, mode });
    toast(`${list.length} titre(s) ${mode === 'next' ? 'joués juste après' : 'ajoutés à la file'}`);
  }

  async function saveCat() {
    await act(() => docs.save('categories', catEdit), 'Catégorie enregistrée');
    catEdit = null;
    loadMeta();
  }
  async function saveDetail() {
    const d = detail;
    await act(() => patch(`/tracks/${d.id}`, { title: d.title, artist: d.artist, album: d.album, genre: d.genre, category: d.category, cue_in: +d.cue_in, cue_out: +d.cue_out, mix_point: +d.mix_point }), 'Enregistré');
    detail = null;
    search();
    loadMeta();
  }
  const sub = (tr) => [tr.artist, tr.album, tr.play_count ? `${tr.play_count}× · ${tr.last_played?.slice(5, 16).replace('T', ' ')}` : 'jamais diffusé', tr.analyzed && tr.loudness != null ? `${tr.loudness.toFixed(1)} LUFS` : ''].filter(Boolean).join(' · ');
</script>

<svelte:window onkeydown={onKey} />

<div class="page lib">
  <div class="page-head">
    <div>
      <h1>Bibliothèque</h1>
      <p>Vos dossiers sont surveillés : les nouveaux fichiers sont indexés et analysés tout seuls. Un fichier disparu n'est jamais oublié : ses réglages reviennent avec lui.</p>
    </div>
    {#if stats}
      <div class="row right wrap stats">
        <span class="chip">{stats.total} titres · {fmtDur(stats.duration, true)}</span>
        {#if stats.analyzed < stats.total}<button class="chip" onclick={() => setFilter(() => (status = 'pending'))}>{stats.total - stats.analyzed} à analyser</button>{/if}
        {#if stats.missing}<button class="chip warn" onclick={() => setFilter(() => (status = 'missing'))}>{stats.missing} manquants</button>
          {#if status === 'missing'}<button class="chip" onclick={forgetMissing} title="Retirer de la liste tous les fichiers manquants"><Icon name="trash" size={12} /> Tout oublier</button>{/if}{/if}
        {#if stats.removed}<button class="chip" onclick={() => setFilter(() => (status = 'removed'))} title="Titres retirés à la main : les remettre ?">{stats.removed} retiré(s)</button>{/if}
        {#if live.status?.scanning}<span class="chip accent"><span class="dot pulse"></span> indexation…</span>{/if}
      </div>
    {/if}
  </div>

  <!-- Barre d'outils : recherche, filtres, dossiers -->
  <div class="toolbar">
    <div class="search"><Icon name="search" size={16} /><input placeholder="Titre, artiste, album, fichier…" bind:value={q} oninput={onq} />
      {#if q}<button class="ghost icon" onclick={() => { q = ''; search(); }}><Icon name="x" size={13} /></button>{/if}</div>

    <Dropdown width={280} btnClass={activeFilters ? 'on-filter' : ''}>
      {#snippet trigger()}<Icon name="log" size={14} /> Filtres{#if activeFilters} <span class="badge">{activeFilters}</span>{/if} ▾{/snippet}
      {#snippet children(close)}
        <div class="dd-label">Afficher</div>
        {#each STATUSES as [v, l]}<button class="dd-item" class:on={status === v} onclick={() => { close(); setFilter(() => (status = v)); }}>{l}</button>{/each}
        <div class="dd-sep"></div>
        <div class="dd-label">Trier par</div>
        {#each SORTS as [v, l]}<button class="dd-item" class:on={sort === v} onclick={() => { close(); setFilter(() => (sort = v)); }}>{l}</button>{/each}
        {#if folders.length > 1}
          <div class="dd-sep"></div>
          <div class="dd-label">Dossier</div>
          <button class="dd-item" class:on={!folder} onclick={() => { close(); setFilter(() => (folder = '')); }}>Tous les dossiers</button>
          {#each folders as f}<button class="dd-item" class:on={folder === f.id} title={f.path} onclick={() => { close(); setFilter(() => (folder = f.id)); }}><span class="ellipsis">{basename(f.path) || f.path}</span></button>{/each}
        {/if}
        {#if activeFilters}<div class="dd-sep"></div><button class="dd-item" onclick={() => { close(); setFilter(() => { status = ''; folder = ''; sort = 'title'; }); }}><Icon name="x" size={13} /> Tout réinitialiser</button>{/if}
      {/snippet}
    </Dropdown>

    <Dropdown width={420} align="right">
      {#snippet trigger()}<Icon name="folder" size={14} /> Dossiers <span class="badge">{folders.length}</span> ▾{/snippet}
      {#snippet children(close)}
        <div class="row" style="padding:4px 4px 8px">
          <b class="grow">Dossiers surveillés</b>
          <button class="small" onclick={scan} title="Réindexer maintenant"><Icon name="refresh" size={13} /></button>
          <button class="small primary" onclick={() => { close(); picking = true; }}><Icon name="plus" size={13} /> Ajouter</button>
        </div>
        {#each folders as f (f.id)}
          <div class="folder">
            <div class="row" style="gap:6px">
              <span class="mono small ellipsis grow" title={f.path}>{f.path}</span>
              <span class="tiny muted">{folderCount(f.id)} titres</span>
            </div>
            <div class="row" style="gap:6px">
              <select bind:value={f.category} onchange={() => saveFolder(f)} class="small" title="Catégorie de tous les titres de ce dossier">
                {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
              </select>
              <label class="check tiny"><input type="checkbox" bind:checked={f.recursive} onchange={() => saveFolder(f)} /> sous-dossiers</label>
              <button class="ghost icon right" title="N'afficher que ce dossier" onclick={() => { close(); setFilter(() => (folder = f.id)); }}><Icon name="eye" size={13} /></button>
              <button class="ghost icon danger" onclick={() => removeFolder(f)} title="Retirer"><Icon name="x" size={13} /></button>
            </div>
          </div>
        {:else}
          <div class="empty small">Ajoutez votre premier dossier de musique, de jingles ou de pubs.</div>
        {/each}
      {/snippet}
    </Dropdown>
    <span class="muted small count">{total} résultat(s)</span>
  </div>

  <!-- Catégories : une rangée de puces qui défile, jamais plus large que l'écran -->
  <div class="cats">
    <button class="cat" class:on={cat === ''} onclick={() => setFilter(() => (cat = ''))}>Tout <span class="n">{stats?.total || 0}</span></button>
    {#each cats as c (c.id)}
      <button class="cat" class:on={cat === c.name} style="--c:{c.color}" onclick={() => setFilter(() => (cat = c.name))}
        ondblclick={() => (catEdit = { ...c })} title="Double-clic : modifier">
        <span class="dot" style="background:{c.color}"></span>{c.name} <span class="n">{count(c.name)}</span>
      </button>
    {/each}
    {#each unknownCats as c (c.name)}
      <button class="cat unknown" class:on={cat === c.name} onclick={() => setFilter(() => (cat = c.name))}
        ondblclick={() => (catEdit = { name: c.name, color: PALETTE[cats.length % PALETTE.length], kind: 'music' })}
        title="Catégorie inconnue (titres d'une ancienne configuration) : ces titres peuvent passer à l'antenne. Double-clic pour la créer, ou sélectionnez les titres pour les ranger ailleurs.">
        <Icon name="warn" size={12} />{c.name} <span class="n">{c.count}</span>
      </button>
    {/each}
    <button class="cat ghost" onclick={() => (catEdit = { name: '', color: PALETTE[cats.length % PALETTE.length], kind: 'music' })} title="Nouvelle catégorie"><Icon name="plus" size={13} /></button>
    {#if cat && catOf(cat)}<button class="cat ghost" onclick={() => (catEdit = { ...catOf(cat) })} title="Modifier cette catégorie"><Icon name="edit" size={13} /></button>{/if}
  </div>

  <div class="panel tracks">
    {#if selected.size}
      <div class="bulk">
        <b>{selected.size} sélectionné(s)</b>
        <Dropdown width={220}>
          {#snippet trigger()}Catégorie ▾{/snippet}
          {#snippet children(close)}
            {#each cats as c}<button class="dd-item" onclick={() => { close(); bulk({ category: c.name }, `catégorie « ${c.name} »`); }}><span class="dot" style="background:{c.color}"></span>{c.name}</button>{/each}
            <button class="dd-item" onclick={() => { close(); bulk({ category: '' }, 'sans catégorie'); }}>— Aucune</button>
          {/snippet}
        </Dropdown>
        <button class="small" onclick={() => bulkQueue('queue')}><Icon name="plus" size={13} /> File</button>
        <button class="small" onclick={() => bulkQueue('next')}><Icon name="next" size={13} /> Ensuite</button>
        <button class="small" onclick={() => bulk({ enabled: false }, 'exclus de la rotation')}>Exclure</button>
        <button class="small" onclick={() => bulk({ enabled: true }, 'réintégrés')}>Réintégrer</button>
        {#if status === 'removed'}
          <button class="small" onclick={() => restoreTracks(items.filter((x) => selected.has(x.id)))}><Icon name="refresh" size={13} /> Remettre dans la bibliothèque</button>
        {:else}
          <button class="small danger" onclick={() => removeTracks(items.filter((x) => selected.has(x.id)))}><Icon name="trash" size={13} /> Supprimer <span class="tiny muted">(Suppr)</span></button>
        {/if}
        <button class="ghost small right" onclick={() => (selected = new Set())}><Icon name="x" size={13} /> Annuler</button>
      </div>
    {/if}
    <div class="scroll">
      {#if items.length}
        <div class="head">
          <label class="check" title="Tout sélectionner"><input type="checkbox" checked={allShown} onchange={toggleAll} /></label>
          <span></span><span>Titre</span><span class="hide-sm">Catégorie</span><span class="r">Durée</span><span></span>
        </div>
      {/if}
      {#each items as tr, i (tr.id)}
        {@const c = catOf(tr.category)}
        <div class="trk" class:off={!tr.enabled || tr.missing} class:sel={selected.has(tr.id)} ondblclick={() => (detail = { ...tr })} role="row" tabindex="-1">
          <label class="check"><input type="checkbox" checked={selected.has(tr.id)} onclick={(e) => pick(e, tr, i)} /></label>
          <button class="ghost icon playbtn" title="Ajouter à la file (double-clic sur la ligne : détails)" onclick={() => play(tr, 'queue')}><Icon name="plus" size={14} /></button>
          <div class="info">
            <div class="ellipsis"><b>{tr.title || basename(tr.path)}</b>
              {#if tr.missing}<span class="chip warn tiny">manquant</span>{:else if !tr.enabled}<span class="chip tiny">exclu</span>{:else if !tr.analyzed}<span class="tiny muted"> · analyse…</span>{/if}</div>
            <div class="ellipsis tiny muted">{sub(tr)}</div>
          </div>
          <Dropdown width={220} btnClass="ghost catbtn hide-sm" title="Changer la catégorie">
            {#snippet trigger()}<span class="dot" style="background:{c?.color || 'var(--line)'}"></span><span class="ellipsis">{tr.category || '—'}</span>{/snippet}
            {#snippet children(close)}
              {#each cats as k}<button class="dd-item" class:on={tr.category === k.name} onclick={() => { close(); setCat(tr, k.name); }}><span class="dot" style="background:{k.color}"></span>{k.name}</button>{/each}
              <button class="dd-item" onclick={() => { close(); setCat(tr, ''); }}>— Aucune</button>
            {/snippet}
          </Dropdown>
          <span class="num small r">{fmtDur(tr.duration)}</span>
          <Dropdown width={230} align="right" btnClass="ghost icon" title="Actions">
            {#snippet trigger()}<span class="dots">⋯</span>{/snippet}
            {#snippet children(close)}
              <button class="dd-item" onclick={() => { close(); play(tr, 'now'); }}><Icon name="play" size={14} /> Jouer maintenant</button>
              <button class="dd-item" onclick={() => { close(); play(tr, 'next'); }}><Icon name="next" size={14} /> Jouer juste après</button>
              <button class="dd-item" onclick={() => { close(); play(tr, 'queue'); }}><Icon name="plus" size={14} /> Ajouter à la file</button>
              <div class="dd-sep"></div>
              <button class="dd-item" onclick={() => { close(); detail = { ...tr }; }}><Icon name="edit" size={14} /> Détails et calage…</button>
              <button class="dd-item" onclick={() => { close(); toggle(tr); }}><Icon name={tr.enabled ? 'x' : 'check'} size={14} /> {tr.enabled ? 'Exclure de la rotation' : 'Réintégrer dans la rotation'}</button>
              <button class="dd-item" onclick={() => { close(); act(() => post(`/tracks/${tr.id}/reanalyze`), 'Nouvelle analyse programmée'); }}><Icon name="refresh" size={14} /> Réanalyser</button>
              {#if status === 'removed'}
                <button class="dd-item" onclick={() => { close(); restoreTracks([tr]); }}><Icon name="refresh" size={14} /> Remettre dans la bibliothèque</button>
              {:else}
                <button class="dd-item danger" onclick={() => { close(); removeTracks([tr]); }}><Icon name="trash" size={14} /> {tr.missing ? 'Oublier (fichier manquant)' : 'Supprimer de la bibliothèque'}</button>
              {/if}
              <div class="dd-sep"></div>
              <div class="dd-label mono" style="text-transform:none;white-space:normal;word-break:break-all">{tr.path}</div>
            {/snippet}
          </Dropdown>
        </div>
      {/each}
      <div bind:this={sentinel} class="sentinel">{#if loading && items.length}<span class="tiny muted">Chargement…</span>{/if}</div>
      {#if !items.length && !loading}
        <div class="empty">{q || cat || status || folder ? 'Aucun titre ne correspond.' : 'Aucun titre. Ajoutez un dossier (bouton « Dossiers » ci-dessus).'}</div>
      {/if}
    </div>
    {#if items.length}<div class="tiny muted foot">Maj + clic : sélectionner une plage · double-clic : détails · {items.length} affiché(s) sur {total}</div>{/if}
  </div>
</div>

{#if picking}<FilePicker mode="dir" onclose={() => (picking = false)} onpick={addFolder} />{/if}

{#if newFolder}
  <Modal title="Ajouter un dossier" onclose={() => (newFolder = null)} width={460}>
    <div class="mono tiny muted ellipsis" title={newFolder.path}>{newFolder.path}</div>
    <label class="field"><span>Catégorie des fichiers</span>
      <select bind:value={newFolder.category}>
        {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
      </select>
      <small>Appliquée aux titres de ce dossier. Vous pourrez la changer plus tard : elle suivra.</small>
    </label>
    <label class="check"><input type="checkbox" bind:checked={newFolder.recursive} /> inclure les sous-dossiers</label>
    <div class="row">
      <button class="right" onclick={() => (newFolder = null)}>Annuler</button>
      <button class="primary" onclick={createFolder}>Ajouter</button>
    </div>
  </Modal>
{/if}

{#if catEdit}
  <Modal title={catEdit.id ? 'Modifier la catégorie' : 'Nouvelle catégorie'} onclose={() => (catEdit = null)} width={420}>
    <!-- svelte-ignore a11y_autofocus -->
    <label class="field"><span>Nom</span><input bind:value={catEdit.name} autofocus /></label>
    <div class="row">
      <label class="field grow"><span>Type</span>
        <select bind:value={catEdit.kind}>{#each Object.entries(KIND_LABEL) as [k, l]}<option value={k}>{l}</option>{/each}</select>
        <small>Le type règle l'enchaînement : pas de fondu long sur les pubs, émissions enchaînées sèchement…</small>
      </label>
      <label class="field"><span>Couleur</span><input type="color" bind:value={catEdit.color} /></label>
    </div>
    <div class="row">
      {#if catEdit.id}<button class="danger" onclick={async () => { await act(() => docs.remove('categories', catEdit.id)); catEdit = null; loadMeta(); }}>Supprimer</button>{/if}
      <button class="primary right" onclick={saveCat} disabled={!catEdit.name}>Enregistrer</button>
    </div>
  </Modal>
{/if}

{#if detail}
  <Modal title="Détails du titre" onclose={() => (detail = null)} width={560}>
    <div class="mono tiny muted">{detail.path}</div>
    <div class="grid2">
      <label class="field"><span>Titre</span><input bind:value={detail.title} /></label>
      <label class="field"><span>Artiste</span><input bind:value={detail.artist} /></label>
      <label class="field"><span>Album</span><input bind:value={detail.album} /></label>
      <label class="field"><span>Genre</span><input bind:value={detail.genre} /></label>
      <label class="field"><span>Catégorie</span>
        <select bind:value={detail.category}><option value="">—</option>{#each cats as c}<option value={c.name}>{c.name}</option>{/each}</select></label>
      <div class="field"><span>Infos</span>
        <small>{fmtDur(detail.duration)} · {detail.loudness != null ? detail.loudness.toFixed(1) + ' LUFS' : 'pas encore analysé'} · {detail.play_count ? `${detail.play_count} diffusion(s), dernière le ${detail.last_played?.slice(0, 16).replace('T', ' à ')}` : 'jamais diffusé'}</small></div>
    </div>
    <div class="label">Points de calage (secondes) — détectés automatiquement</div>
    <div class="grid3">
      <label class="field"><span>Début (cue in)</span><input type="number" step="0.1" bind:value={detail.cue_in} /></label>
      <label class="field"><span>Enchaînement (mix)</span><input type="number" step="0.1" bind:value={detail.mix_point} /><small>Le titre suivant démarre ici</small></label>
      <label class="field"><span>Fin (cue out)</span><input type="number" step="0.1" bind:value={detail.cue_out} /></label>
    </div>
    <div class="row">
      <button onclick={() => act(() => post(`/tracks/${detail.id}/reanalyze`), 'Nouvelle analyse programmée')}><Icon name="refresh" size={14} /> Réanalyser</button>
      <button class="danger" onclick={() => removeTracks([detail])}><Icon name="trash" size={14} /> Supprimer</button>
      <button class="primary right" onclick={saveDetail}>Enregistrer</button>
    </div>
  </Modal>
{/if}

<style>
  .stats { gap: 6px; }
  .cat.unknown { border-style: dashed; color: var(--warn); }
  .toolbar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; margin-bottom: 10px; }
  .search { flex: 1 1 260px; min-width: 0; display: flex; align-items: center; gap: 8px; border: 1px solid var(--line); border-radius: calc(var(--radius) * .7); padding-left: 10px; background: var(--bg); }
  .search input { flex: 1; min-width: 0; border: 0; background: transparent; outline: none; }
  .badge { background: var(--accent); color: var(--bg); border-radius: 9px; padding: 0 6px; font-size: .7rem; font-weight: 700; }
  :global(button.on-filter) { border-color: var(--accent); color: var(--accent); }
  .count { margin-left: auto; }
  .cats { display: flex; gap: 6px; overflow-x: auto; padding-bottom: 6px; margin-bottom: 8px; scrollbar-width: thin; }
  .cat { flex: none; gap: 6px; border-radius: 999px; padding: 4px 12px; font-size: .85rem; }
  .cat.on { border-color: var(--c, var(--accent)); background: color-mix(in srgb, var(--c, var(--accent)) 18%, transparent); }
  .cat .n { opacity: .6; font-size: .75rem; }
  .dot { width: 9px; height: 9px; border-radius: 50%; flex: none; display: inline-block; }
  .folder { border: 1px solid var(--line); border-radius: 8px; padding: 6px 8px; display: flex; flex-direction: column; gap: 6px; background: var(--bg); }
  .tracks { display: flex; flex-direction: column; padding: 0; overflow: hidden; container-type: inline-size; }
  .scroll { overflow-y: auto; overflow-x: hidden; max-height: calc(100vh - 300px); }
  .bulk { display: flex; gap: 6px; align-items: center; flex-wrap: wrap; padding: 8px 12px; background: rgba(var(--accent-rgb), .12); border-bottom: 1px solid var(--accent); }
  /* une ligne par titre : jamais plus large que la zone, les infos secondaires vont en dessous */
  .head, .trk { display: grid; grid-template-columns: 26px 30px minmax(0, 1fr) minmax(90px, 160px) 52px 32px; gap: 8px; align-items: center; padding: 0 12px; }
  .head { position: sticky; top: 0; z-index: 2; background: var(--bg-2); font-size: .72rem; text-transform: uppercase; letter-spacing: .05em; color: var(--ink-2); height: 32px; border-bottom: 1px solid var(--line); }
  .trk { min-height: 48px; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  .trk:hover { background: color-mix(in srgb, var(--bg-3) 60%, transparent); }
  .trk.sel { background: rgba(var(--accent-rgb), .08); }
  .trk.off .info, .trk.off .r { opacity: .45; }
  .info { min-width: 0; }
  .r { text-align: right; }
  .playbtn { opacity: .35; }
  .trk:hover .playbtn { opacity: 1; }
  .check { display: grid; place-items: center; }
  :global(.catbtn) { justify-content: flex-start; gap: 6px; min-width: 0; max-width: 100%; font-size: .8rem; padding: 4px 8px; overflow: hidden; }
  .dots { font-size: 1.1rem; line-height: 1; letter-spacing: 1px; }
  .sentinel { height: 30px; display: grid; place-items: center; }
  .foot { padding: 6px 12px; border-top: 1px solid var(--line); }
  @container (max-width: 560px) {
    .head, .trk { grid-template-columns: 26px 30px minmax(0, 1fr) 46px 32px; }
    .hide-sm, :global(.catbtn) { display: none; }
  }
</style>
