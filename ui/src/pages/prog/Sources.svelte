<script>
  import { onMount } from 'svelte';
  import { docs, get, post, api, act, toast } from '../../lib/api.svelte.js';
  import { PALETTE, KIND_LABEL, DAYS, basename, clone } from '../../lib/util.js';
  import Icon from '../../components/Icon.svelte';
  import FilePicker from '../../components/FilePicker.svelte';

  let sources = $state([]);
  let sel = $state(null);
  let preview = $state(null);
  let picking = $state(null);
  let patterns = $state([]);
  let dirty = $state(false);
  let uploading = $state(false);
  let dragOver = $state(false);
  let urlsText = $state('');

  const MODES = [
    { id: 'date', icon: 'calendar', label: 'Par date', desc: 'Le fichier dont le nom contient la date du jour de diffusion (ex. journal_2026-12-01.mp3).' },
    { id: 'sequence', icon: 'log', label: 'Par numéro', desc: 'Épisode 1, puis 2, puis 3… Ondaria se souvient du dernier diffusé, même après un redémarrage.' },
    { id: 'random', icon: 'shuffle', label: 'Aléatoire', desc: 'Au hasard, sans jamais répéter avant d’avoir tout diffusé.' },
    { id: 'newest', icon: 'refresh', label: 'Le plus récent', desc: 'Le dernier fichier déposé dans le dossier.' },
    { id: 'oldest', icon: 'history', label: 'Le plus ancien', desc: 'File d’attente : premier arrivé, premier diffusé.' },
    { id: 'alphabetical', icon: 'library', label: 'Alphabétique', desc: 'Dans l’ordre des noms de fichiers.' },
    { id: 'fixed', icon: 'refresh', label: 'Toujours le même', desc: 'Le même fichier à chaque fois (indicatif, générique, rediffusion…).' },
  ];
  const ADVANCE = [
    { id: 'each_play', label: 'À chaque diffusion', desc: 'un nouveau fichier à chaque fois' },
    { id: 'daily', label: 'Une fois par jour', desc: 'le même toute la journée, le suivant demain' },
    { id: 'every_n', label: 'Toutes les N diffusions', desc: 'le même N fois, puis le suivant' },
  ];
  const MISSING = [
    { id: 'skip', label: 'Ne rien diffuser', desc: 'la grille continue normalement' },
    { id: 'newest', label: 'Le plus récent du dossier', desc: 'rediffusion du dernier' },
    { id: 'random', label: 'Un fichier au hasard', desc: 'dans ce dossier' },
    { id: 'fallback', label: 'Un fichier de secours', desc: 'que vous choisissez' },
  ];
  const ORIGINS = [
    { id: 'folder', icon: 'folder', label: 'Dossier local' },
    { id: 'urls', icon: 'link', label: 'Liens (YouTube, Facebook…)' },
    { id: 'rss', icon: 'rss', label: 'Podcast RSS' },
  ];

  async function load() {
    sources = await docs.list('sources');
    get('/meta').then((m) => (patterns = m.date_patterns));
  }
  onMount(load);

  async function loadPreview() {
    if (!sel?.id) { preview = null; return; }
    preview = await get(`/sources/${sel.id}/preview`).catch(() => null);
  }
  function select(s) {
    sel = clone(s);
    urlsText = (sel.urls || []).join('\n');
    dirty = false;
    loadPreview();
  }
  function create() {
    sel = { name: 'Nouvelle source', color: PALETTE[sources.length % PALETTE.length], origin: 'folder', folder: '', urls: [], rss_url: '', rss_keep: 5, recursive: false, mode: 'date', date_patterns: [], date_offset: 0, missing: 'skip', fallback_path: '', sequence_loop: true, kind: 'show', count: 1, advance: 'each_play', advance_every: 3, repeat_each: 1, random_no_repeat: true, fixed_file: '' };
    urlsText = '';
    preview = null;
    dirty = true;
  }
  async function save() {
    sel.urls = urlsText.split('\n').map((s) => s.trim()).filter(Boolean);
    const { remote_status, ...data } = sel;
    sel = await act(() => docs.save('sources', data), sel.origin === 'folder' ? 'Source enregistrée' : 'Source enregistrée — téléchargement en arrière-plan');
    dirty = false;
    await load();
    loadPreview();
  }
  async function remove() {
    if (!confirm(`Supprimer la source « ${sel.name} » ?`)) return;
    await act(() => docs.remove('sources', sel.id));
    sel = null;
    load();
  }
  function togglePattern(p) {
    sel.date_patterns = sel.date_patterns.includes(p) ? sel.date_patterns.filter((x) => x !== p) : [...sel.date_patterns, p];
    dirty = true;
  }
  async function refresh() {
    const r = await act(() => post(`/sources/${sel.id}/refresh`));
    if (r) toast(`${r.new} nouveau(x) fichier(s) téléchargé(s)`);
    loadPreview();
    load();
  }
  async function upload(files) {
    if (!sel?.id || !files?.length) return;
    uploading = true;
    const fd = new FormData();
    for (const f of files) fd.append('file', f, f.name);
    try {
      const r = await act(() => api(`/upload?target=source:${sel.id}`, { method: 'POST', body: fd }));
      toast(`${r.saved.length} fichier(s) déposé(s)`);
      loadPreview();
    } finally {
      uploading = false;
    }
  }
  const sample = (p) => {
    const d = new Date();
    const pad = (n) => String(n).padStart(2, '0');
    return p.replace('AAAA', d.getFullYear()).replace('AA', String(d.getFullYear()).slice(2)).replace('MM', pad(d.getMonth() + 1)).replace('JJ', pad(d.getDate()));
  };
  const wd = (s) => DAYS[(new Date(s + 'T12:00').getDay() + 6) % 7];
</script>

<div class="split">
  <div class="col">
    <button class="primary" onclick={create}><Icon name="plus" size={15} /> Nouvelle source</button>
    <div class="card-list">
      {#each sources as s (s.id)}
        <button class="item-card" class:sel={sel?.id === s.id} onclick={() => select(s)}>
          <span class="swatch" style="background:{s.color}"></span>
          <span class="grow" style="min-width:0">
            <b class="ellipsis" style="display:block">{s.name}</b>
            <span class="tiny muted">{MODES.find((m) => m.id === s.mode)?.label} · {ORIGINS.find((o) => o.id === s.origin)?.label}</span>
            {#if s.remote_status}<span class="tiny" style="display:block;color:{s.remote_status.ok ? 'var(--ok)' : 'var(--warn)'}">{s.remote_status.files} en cache · {s.remote_status.message}</span>{/if}
          </span>
        </button>
      {:else}
        <div class="empty small">Une source est un dossier « intelligent » : Ondaria sait quel fichier y prendre selon la règle choisie.</div>
      {/each}
    </div>
  </div>

  {#if sel}
    <div class="col">
      <div class="panel col">
        <div class="row">
          <input class="title-input grow" bind:value={sel.name} oninput={() => (dirty = true)} />
          <input type="color" bind:value={sel.color} oninput={() => (dirty = true)} />
        </div>

        <div class="label">Provenance</div>
        <div class="seg">
          {#each ORIGINS as o}<button class:on={sel.origin === o.id} onclick={() => { sel.origin = o.id; dirty = true; }}><Icon name={o.icon} size={14} /> {o.label}</button>{/each}
        </div>
        {#if sel.origin === 'folder'}
          <div class="row">
            <input class="grow mono small" bind:value={sel.folder} placeholder="Dossier…" oninput={() => (dirty = true)} />
            <button onclick={() => (picking = 'dir')}><Icon name="folder" size={14} /> Parcourir</button>
          </div>
          <label class="check small"><input type="checkbox" bind:checked={sel.recursive} onchange={() => (dirty = true)} /> Inclure les sous-dossiers</label>
        {:else if sel.origin === 'urls'}
          <label class="field"><span>Liens (un par ligne)</span>
            <textarea rows="4" class="mono small" bind:value={urlsText} oninput={() => (dirty = true)} placeholder={'https://exemple.com/emission.mp3\nhttps://www.youtube.com/watch?v=…\nhttps://www.youtube.com/playlist?list=…\nhttps://www.facebook.com/…/videos/…'}></textarea>
            <small>Liens directs vers un fichier audio, mais aussi <b>YouTube</b> (vidéos et playlists), <b>Facebook</b>, SoundCloud, Vimeo, Dailymotion, Mixcloud, TikTok… (plus de 1000 sites, grâce à l'outil libre yt-dlp, installé automatiquement).
              Le son est téléchargé à l'avance, gardé sur le disque, et nommé avec sa date de publication : la diffusion marche même sans Internet.
              Pour les playlists, Ondaria garde les {sel.rss_keep} plus récents.
              <br />⚠ N'utilisez que des contenus que vous avez le droit de diffuser.</small>
          </label>
          <label class="field"><span>Éléments gardés par playlist : {sel.rss_keep}</span><input type="range" min="1" max="50" bind:value={sel.rss_keep} oninput={() => (dirty = true)} /></label>
        {:else}
          <label class="field"><span>Adresse du flux RSS</span><input class="mono small" bind:value={sel.rss_url} oninput={() => (dirty = true)} placeholder="https://…/feed.xml" /></label>
          <label class="field"><span>Épisodes gardés en cache : {sel.rss_keep}</span><input type="range" min="1" max="30" bind:value={sel.rss_keep} oninput={() => (dirty = true)} />
            <small>Les épisodes sont renommés avec leur date de publication : le mode « Par date » fonctionne aussi avec les podcasts.</small></label>
        {/if}
        {#if sel.origin !== 'folder' && sel.id}
          <button onclick={refresh}><Icon name="download" size={14} /> Télécharger maintenant</button>
        {/if}

        <div class="label">Règle de choix</div>
        <div class="modes">
          {#each MODES as m}
            <button class="mode" class:on={sel.mode === m.id} onclick={() => { sel.mode = m.id; dirty = true; }}>
              <span class="row" style="gap:6px"><Icon name={m.icon} size={16} /><b>{m.label}</b></span>
              <span class="tiny muted">{m.desc}</span>
            </button>
          {/each}
        </div>

        {#if sel.mode === 'date'}
          <div class="field"><span>Format de la date dans le nom <small>(rien de coché = détection automatique)</small></span>
            <div class="row wrap" style="gap:6px">
              {#each patterns as p}<button class="chip mono" class:on={sel.date_patterns.includes(p)} onclick={() => togglePattern(p)} title={'ex. ' + sample(p)}>{p}</button>{/each}
            </div>
          </div>
          <label class="field"><span>Décalage : {sel.date_offset === 0 ? 'fichier du jour même' : sel.date_offset < 0 ? `fichier d'il y a ${-sel.date_offset} jour(s) (rediffusion)` : `fichier de dans ${sel.date_offset} jour(s)`}</span>
            <input type="range" min="-7" max="7" bind:value={sel.date_offset} oninput={() => (dirty = true)} /></label>
        {/if}
        {#if sel.mode === 'sequence'}
          <label class="check small"><input type="checkbox" bind:checked={sel.sequence_loop} onchange={() => (dirty = true)} /> Reprendre au premier épisode après le dernier</label>
        {/if}
        {#if sel.mode === 'random'}
          <label class="check small"><input type="checkbox" bind:checked={sel.random_no_repeat} onchange={() => (dirty = true)} /> Ne rien répéter avant d'avoir tout diffusé (sinon : hasard total, jamais deux fois de suite)</label>
        {/if}
        {#if sel.mode === 'fixed'}
          <div class="row"><input class="grow small" value={basename(sel.fixed_file)} readonly placeholder="premier fichier du dossier" /><button onclick={() => (picking = 'fixed')}>Choisir</button>{#if sel.fixed_file}<button class="ghost" onclick={() => { sel.fixed_file = ''; dirty = true; }}>✕</button>{/if}</div>
        {/if}

        <div class="label">Répétitions</div>
        {#if !['date', 'fixed'].includes(sel.mode)}
          <div class="field"><span>Passer au fichier suivant…</span>
            <div class="modes small-modes">
              {#each ADVANCE as a}
                <button class="mode" class:on={sel.advance === a.id} onclick={() => { sel.advance = a.id; dirty = true; }}><b>{a.label}</b><span class="tiny muted">{a.desc}</span></button>
              {/each}
            </div>
          </div>
          {#if sel.advance === 'every_n'}
            <label class="field"><span>Même fichier pendant {sel.advance_every} diffusion(s)</span><input type="range" min="2" max="30" bind:value={sel.advance_every} oninput={() => (dirty = true)} /></label>
          {/if}
        {/if}
        <label class="field"><span>Jouer chaque fichier {sel.repeat_each} fois d'affilée</span><input type="range" min="1" max="10" bind:value={sel.repeat_each} oninput={() => (dirty = true)} />
          <small>Ex. : un épisode le matin, rediffusé midi et soir → « Par numéro » + « Une fois par jour », avec l'émission programmée à 3 heures dans la journée.</small></label>

        <div class="grid2">
          <label class="field"><span>Type d'élément</span>
            <select bind:value={sel.kind} onchange={() => (dirty = true)}>{#each Object.entries(KIND_LABEL) as [k, l]}<option value={k}>{l}</option>{/each}</select>
          </label>
          <label class="field"><span>Fichiers à enchaîner</span><input type="number" min="1" max="20" bind:value={sel.count} oninput={() => (dirty = true)} /></label>
        </div>

        <div class="label">Si aucun fichier ne correspond</div>
        <div class="modes small-modes">
          {#each MISSING as m}
            <button class="mode" class:on={sel.missing === m.id} onclick={() => { sel.missing = m.id; dirty = true; }}><b>{m.label}</b><span class="tiny muted">{m.desc}</span></button>
          {/each}
        </div>
        {#if sel.missing === 'fallback'}
          <div class="row"><input class="grow small" value={basename(sel.fallback_path)} readonly placeholder="Fichier de secours" /><button onclick={() => (picking = 'fallback')}>Choisir</button></div>
        {/if}

        <div class="row">
          {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
          {#if dirty}<span class="chip warn right">Non enregistré</span>{/if}
          <button class="primary" class:right={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
        </div>
      </div>

      {#if sel.id && preview}
        <div class="panel col">
          <h3 style="margin:0"><Icon name="eye" size={16} /> Aperçu : ce qui sera diffusé</h3>
          <div class="week-prev">
            {#each preview.week as w}
              <div class="wp" class:bad={!w.ok}>
                <span class="mono small">{wd(w.date)} {w.date.slice(8)}/{w.date.slice(5, 7)}</span>
                <span class="grow ellipsis small">{w.files.length ? w.files.map(basename).join(', ') : '—'}</span>
                <span class="tiny" style="color:{w.ok ? 'var(--ok)' : 'var(--warn)'}">{w.ok ? '✓' : '⚠'} {w.reason}</span>
              </div>
            {/each}
          </div>
          <div
            class="drop" class:over={dragOver} role="region" aria-label="Déposer des fichiers"
            ondragover={(e) => { e.preventDefault(); dragOver = true; }} ondragleave={() => (dragOver = false)}
            ondrop={(e) => { e.preventDefault(); dragOver = false; upload(e.dataTransfer.files); }}>
            <Icon name="upload" size={22} />
            <div><b>{uploading ? 'Envoi en cours…' : 'Déposez ici l’émission de demain'}</b>
              <div class="tiny muted">Même depuis votre téléphone, à distance. Les fichiers vont dans : <span class="mono">{preview.dir}</span></div></div>
            <label class="btn right">Parcourir<input type="file" multiple accept="audio/*" hidden onchange={(e) => upload(e.currentTarget.files)} /></label>
          </div>
          <details><summary class="small muted">{preview.files.length} fichier(s) dans le dossier</summary>
            <div class="mono tiny files">{#each preview.files as f}<div>{f}</div>{/each}</div>
          </details>
        </div>
      {/if}
    </div>
  {:else}
    <div class="empty">Sélectionnez ou créez une source</div>
  {/if}
</div>

{#if picking === 'dir'}<FilePicker mode="dir" start={sel.folder} onclose={() => (picking = null)} onpick={(p) => { sel.folder = p; picking = null; dirty = true; }} />{/if}
{#if picking === 'fixed'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.fixed_file = p; picking = null; dirty = true; }} />{/if}
{#if picking === 'fallback'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { sel.fallback_path = p; picking = null; dirty = true; }} />{/if}

<style>
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .title-input:hover, .title-input:focus { border-color: var(--line); }
  .modes { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: 8px; }
  .mode { flex-direction: column; align-items: flex-start; gap: 4px; white-space: normal; text-align: left; padding: 10px 12px; }
  .mode.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
  .mode.on :global(svg) { color: var(--accent); }
  .week-prev { display: flex; flex-direction: column; gap: 4px; }
  .wp { display: flex; gap: 10px; align-items: center; padding: 6px 10px; border-radius: 6px; background: var(--bg); border-left: 3px solid var(--ok); }
  .wp.bad { border-left-color: var(--warn); }
  .drop { display: flex; align-items: center; gap: 14px; padding: 16px; border: 2px dashed var(--line); border-radius: var(--radius); transition: .15s; }
  .drop.over { border-color: var(--accent); background: rgba(var(--accent-rgb), .08); }
  .files { max-height: 200px; overflow: auto; margin-top: 6px; color: var(--ink-2); }
</style>
