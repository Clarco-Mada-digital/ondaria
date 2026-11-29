<script>
  import { onMount } from 'svelte';
  import { get, post, patch, docs, act, live } from '../lib/api.svelte.js';
  import { fmtDur, PALETTE, KIND_LABEL } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';
  import FilePicker from '../components/FilePicker.svelte';
  import Modal from '../components/Modal.svelte';

  let folders = $state([]);
  let cats = $state([]);
  let stats = $state(null);
  let items = $state([]);
  let total = $state(0);
  let q = $state('');
  let cat = $state('');
  let sort = $state('title');
  let onlyMissing = $state(false);
  let picking = $state(false);
  let detail = $state(null);
  let catEdit = $state(null);

  async function loadMeta() {
    [folders, cats, stats] = await Promise.all([docs.list('folders'), docs.list('categories'), get('/library/stats')]);
  }
  async function search(append = false) {
    const p = new URLSearchParams({ q, category: cat, sort, limit: 100, offset: append ? items.length : 0, missing: onlyMissing });
    const r = await get('/tracks?' + p);
    items = append ? [...items, ...r.items] : r.items;
    total = r.total;
  }
  onMount(() => { loadMeta(); search(); });
  let t;
  const onq = () => { clearTimeout(t); t = setTimeout(() => search(), 220); };

  async function addFolder(path) {
    picking = false;
    await act(() => docs.save('folders', { path, category: cats.find((c) => c.kind === 'music')?.name || 'Musique', recursive: true, enabled: true }), 'Dossier ajouté : indexation en cours…');
    await loadMeta();
    setTimeout(() => { loadMeta(); search(); }, 3000);
  }
  async function saveFolder(f) {
    await act(() => docs.save('folders', f));
  }
  async function removeFolder(f) {
    if (!confirm(`Retirer « ${f.path} » de la bibliothèque ? (les fichiers ne sont pas supprimés du disque)`)) return;
    await act(() => docs.remove('folders', f.id));
    loadMeta();
  }
  async function scan() {
    const r = await act(() => post('/library/scan'));
    if (r) { await loadMeta(); search(); }
  }
  async function setCat(tr, c) {
    tr.category = c;
    await act(() => patch(`/tracks/${tr.id}`, { category: c }));
  }
  async function toggle(tr) {
    tr.enabled = !tr.enabled;
    await act(() => patch(`/tracks/${tr.id}`, { enabled: tr.enabled }));
  }
  const play = (tr, mode) => act(() => post('/player/play', { track_id: tr.id, mode }), mode === 'now' ? 'À l’antenne' : mode === 'next' ? 'Joué juste après' : 'Ajouté à la file');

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
  }
  const count = (name) => stats?.categories.find((c) => c.name === name)?.count || 0;
</script>

<div class="page">
  <div class="page-head">
    <div>
      <h1>Bibliothèque</h1>
      <p>Vos dossiers sont surveillés : les nouveaux fichiers sont indexés et analysés tout seuls (volume perçu, silences, forme d'onde). Un fichier disparu n'est jamais oublié : ses réglages reviennent avec lui.</p>
    </div>
    {#if stats}
      <div class="row right wrap">
        <span class="chip">{stats.total} titres</span>
        <span class="chip">{fmtDur(stats.duration, true)}</span>
        <span class="chip" class:ok={stats.analyzed >= stats.total}>{stats.analyzed}/{stats.total} analysés</span>
        {#if stats.missing}<button class="chip warn" onclick={() => { onlyMissing = !onlyMissing; search(); }}>{stats.missing} manquants</button>{/if}
        {#if live.status?.scanning}<span class="chip accent"><span class="dot pulse"></span> indexation…</span>{/if}
      </div>
    {/if}
  </div>

  <div class="split">
    <div class="col">
      <div class="panel">
        <div class="row panel-title"><h3 style="margin:0"><Icon name="folder" size={16} /> Dossiers</h3>
          <button class="right" onclick={scan} title="Réindexer maintenant"><Icon name="refresh" size={14} /></button>
          <button class="primary" onclick={() => (picking = true)}><Icon name="plus" size={14} /> Ajouter</button>
        </div>
        <div class="card-list">
          {#each folders as f (f.id)}
            <div class="folder">
              <div class="mono small ellipsis" title={f.path}>{f.path}</div>
              <div class="row wrap">
                <select bind:value={f.category} onchange={() => saveFolder(f)} class="small">
                  {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
                </select>
                <label class="check tiny"><input type="checkbox" bind:checked={f.recursive} onchange={() => saveFolder(f)} /> sous-dossiers</label>
                <button class="ghost icon danger right" onclick={() => removeFolder(f)} title="Retirer"><Icon name="x" size={14} /></button>
              </div>
            </div>
          {:else}
            <div class="empty small">Ajoutez votre premier dossier de musique, de jingles ou de pubs.</div>
          {/each}
        </div>
      </div>
      <div class="panel">
        <div class="row panel-title"><h3 style="margin:0">Catégories</h3>
          <button class="right" onclick={() => (catEdit = { name: '', color: PALETTE[cats.length % PALETTE.length], kind: 'music' })}><Icon name="plus" size={14} /></button>
        </div>
        <div class="card-list">
          <button class="item-card" class:sel={cat === ''} onclick={() => { cat = ''; search(); }}>
            <span class="grow">Tout</span><span class="muted small num">{stats?.total || 0}</span>
          </button>
          {#each cats as c (c.id)}
            <div class="row" style="gap:4px">
              <button class="item-card" class:sel={cat === c.name} onclick={() => { cat = c.name; search(); }}>
                <span class="swatch" style="background:{c.color}"></span>
                <span class="grow">{c.name} <span class="tiny muted">· {KIND_LABEL[c.kind]}</span></span>
                <span class="muted small num">{count(c.name)}</span>
              </button>
              <button class="ghost icon" onclick={() => (catEdit = { ...c })}><Icon name="edit" size={14} /></button>
            </div>
          {/each}
        </div>
      </div>
    </div>

    <div class="panel tracks">
      <div class="row wrap" style="margin-bottom:10px">
        <div class="search grow"><Icon name="search" size={16} /><input class="grow" placeholder="Titre, artiste, album, fichier…" bind:value={q} oninput={onq} /></div>
        <select bind:value={sort} onchange={() => search()}>
          <option value="title">Titre</option><option value="artist">Artiste</option><option value="recent">Ajout récent</option>
          <option value="played">Dernière diffusion</option><option value="duration">Durée</option>
        </select>
        <span class="muted small">{total} résultat(s)</span>
      </div>
      <div class="scroll">
        <table class="list">
          <thead><tr><th></th><th>Titre</th><th>Catégorie</th><th>Durée</th><th>Volume</th><th>Diffusé</th><th></th></tr></thead>
          <tbody>
            {#each items as tr (tr.id)}
              <tr class:off={!tr.enabled || tr.missing}>
                <td style="width:96px">
                  <div class="row" style="gap:0">
                    <button class="ghost icon" title="Jouer maintenant" onclick={() => play(tr, 'now')}><Icon name="play" size={14} /></button>
                    <button class="ghost icon" title="Jouer ensuite" onclick={() => play(tr, 'next')}><Icon name="next" size={14} /></button>
                    <button class="ghost icon" title="Ajouter à la file" onclick={() => play(tr, 'queue')}><Icon name="plus" size={14} /></button>
                  </div>
                </td>
                <td style="max-width:340px">
                  <div class="ellipsis"><b>{tr.title}</b></div>
                  <div class="ellipsis small muted">{tr.artist}{tr.album ? ' · ' + tr.album : ''}</div>
                </td>
                <td>
                  <select class="small" value={tr.category} onchange={(e) => setCat(tr, e.currentTarget.value)}>
                    <option value="">—</option>
                    {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
                  </select>
                </td>
                <td class="num small">{fmtDur(tr.duration)}</td>
                <td class="num small muted">
                  {#if tr.missing}<span class="chip warn">manquant</span>
                  {:else if tr.analyzed}{tr.loudness != null ? tr.loudness.toFixed(1) + ' LUFS' : '✓'}
                  {:else}<span class="tiny">analyse…</span>{/if}
                </td>
                <td class="small muted">{tr.play_count ? `${tr.play_count}× · ${tr.last_played?.slice(5, 16).replace('T', ' ')}` : 'jamais'}</td>
                <td style="width:70px">
                  <button class="ghost icon" title={tr.enabled ? 'Exclure de la rotation' : 'Réintégrer'} onclick={() => toggle(tr)}><Icon name={tr.enabled ? 'eye' : 'x'} size={14} /></button>
                  <button class="ghost icon" title="Détails" onclick={() => (detail = { ...tr })}><Icon name="edit" size={14} /></button>
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        {#if items.length < total}<div class="center" style="padding:12px"><button onclick={() => search(true)}>Afficher plus</button></div>{/if}
        {#if !items.length}<div class="empty">Aucun titre. Ajoutez un dossier à gauche.</div>{/if}
      </div>
    </div>
  </div>
</div>

{#if picking}<FilePicker mode="dir" onclose={() => (picking = false)} onpick={addFolder} />{/if}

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
    </div>
    <div class="label">Points de calage (secondes) — détectés automatiquement</div>
    <div class="grid3">
      <label class="field"><span>Début (cue in)</span><input type="number" step="0.1" bind:value={detail.cue_in} /></label>
      <label class="field"><span>Enchaînement (mix)</span><input type="number" step="0.1" bind:value={detail.mix_point} /><small>Le titre suivant démarre ici</small></label>
      <label class="field"><span>Fin (cue out)</span><input type="number" step="0.1" bind:value={detail.cue_out} /></label>
    </div>
    <div class="row">
      <button onclick={() => act(() => post(`/tracks/${detail.id}/reanalyze`), 'Nouvelle analyse programmée')}><Icon name="refresh" size={14} /> Réanalyser</button>
      <button class="primary right" onclick={saveDetail}>Enregistrer</button>
    </div>
  </Modal>
{/if}

<style>
  .folder { border: 1px solid var(--line); border-radius: var(--radius); padding: 8px 10px; display: flex; flex-direction: column; gap: 6px; background: var(--bg); }
  .tracks { min-height: 60vh; display: flex; flex-direction: column; }
  .scroll { overflow: auto; max-height: calc(100vh - 250px); }
  .search { display: flex; align-items: center; gap: 8px; border: 1px solid var(--line); border-radius: calc(var(--radius) * .7); padding-left: 10px; background: var(--bg); }
  .search input { border: 0; background: transparent; outline: none; }
  tr.off td { opacity: .45; }
  td select { max-width: 140px; }
</style>
