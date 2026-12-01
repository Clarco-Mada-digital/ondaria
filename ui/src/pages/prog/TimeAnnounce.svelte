<script>
  // Annonce de l'heure : quand, comment, avec quelle voix ou quels fichiers.
  import { onMount } from 'svelte';
  import { get, put, post, act, session, docs } from '../../lib/api.svelte.js';
  import { DAYS, basename, clone, autoCategory } from '../../lib/util.js';
  import { keyOf } from '../../lib/shortcuts.svelte.js';
  import Icon from '../../components/Icon.svelte';
  import FilePicker from '../../components/FilePicker.svelte';

  let s = $state(null);
  let t = $state(null);
  let info = $state(null);
  let dirty = $state(false);
  let picking = $state(null); // 'folder' | 'jingle' | 'HH:MM'
  let customMin = $state('');
  let poll;
  const canEdit = $derived(['admin', 'programmer'].includes(session.me?.role));

  async function load() {
    s = await get('/settings');
    t = clone(s.time_announce);
    await loadInfo();
  }
  let voices = $state([]);
  let cats = $state([]);
  let studio = $state(null);
  async function loadInfo() {
    get('/studio/meta').then((m) => { studio = m; voices = m.voices; }).catch(() => {});
    docs.list('categories').then((c) => (cats = c)).catch(() => {});
    info = await get('/annonces').catch(() => null);
  }
  onMount(() => {
    load();
    return () => clearInterval(poll);
  });

  async function save() {
    s = await act(() => put('/settings', { time_announce: t }), 'Annonce de l’heure enregistrée');
    t = clone(s.time_announce);
    dirty = false;
    loadInfo();
  }
  async function generate() {
    if (dirty) await save();
    await act(() => post('/annonces/generer'), 'Génération lancée : quelques minutes la première fois');
    clearInterval(poll);
    poll = setInterval(async () => {
      await loadInfo();
      if (info?.etat?.startsWith('✓') || info?.etat?.startsWith('✗')) clearInterval(poll);
    }, 2000);
  }
  const test = (time) => act(() => post('/annonces/test', { time }));
  const mark = () => (dirty = true);
  const toggle = (arr, v) => (arr.includes(v) ? arr.filter((x) => x !== v) : [...arr, v].sort((a, b) => a - b));
  const PRESETS = [
    ['Heure pile', [0]],
    ['Toutes les demi-heures', [0, 30]],
    ['Tous les quarts d’heure', [0, 15, 30, 45]],
  ];
  const sameArr = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);
  const exampleText = $derived(t ? (t.voice_text || '').replace('{station}', s?.station_name || '').replace('{heure}', '14 heures').replace('{h}', '14').replace('{m}', '00') : '');
  const ORIGIN = { personnalisé: ['Votre fichier', 'accent'], dossier: ['Votre dossier', 'accent'], voix: ['Voix de synthèse', 'ok'], aucun: ['Rien', 'warn'] };
</script>

{#if t}
  <div class="grid2" style="align-items:start">
    <div class="col">
      <div class="panel col">
        <div class="row">
          <h3 style="margin:0" class="grow"><Icon name="clock" size={17} /> Annonce de l'heure</h3>
          <label class="switch-l"><input type="checkbox" bind:checked={t.enabled} onchange={mark} disabled={!canEdit} /> <b>{t.enabled ? 'Activée' : 'Désactivée'}</b></label>
        </div>
        <p class="small muted" style="margin:0">Par défaut, une voix dit « {exampleText} ». Vous pouvez enregistrer vos propres annonces : avec votre voix, un jingle chanté…</p>

        <div class="label">Quand</div>
        <div class="row wrap" style="gap:6px">
          {#each PRESETS as [label, mins]}<button class="chip" class:on={sameArr(t.minutes, mins)} onclick={() => { t.minutes = [...mins]; mark(); }}>{label}</button>{/each}
        </div>
        <div class="row wrap" style="gap:6px">
          <span class="small muted">Minutes :</span>
          {#each t.minutes as m}<span class="chip accent mono">:{String(m).padStart(2, '0')}<button class="ghost icon" style="padding:0 2px" onclick={() => { t.minutes = t.minutes.filter((x) => x !== m); mark(); }}>✕</button></span>{/each}
          <input type="number" min="0" max="59" placeholder="ex. 55" bind:value={customMin} style="width:80px" />
          <button class="small" onclick={() => { const v = +customMin; if (customMin !== '' && v >= 0 && v < 60 && !t.minutes.includes(v)) { t.minutes = [...t.minutes, v].sort((a, b) => a - b); mark(); } customMin = ''; }}>Ajouter</button>
        </div>
        <div class="field"><span>Heures <small>(aucune cochée = toutes)</small></span>
          <div class="hours">{#each Array(24) as _, h}<button class="chip mono" class:on={t.hours.includes(h)} onclick={() => { t.hours = toggle(t.hours, h); mark(); }}>{h}h</button>{/each}</div>
        </div>
        <div class="field"><span>Jours <small>(aucun = tous)</small></span>
          <div class="row wrap" style="gap:6px">{#each DAYS as d, i}<button class="chip" class:on={t.days.includes(i)} onclick={() => { t.days = toggle(t.days, i); mark(); }}>{d}</button>{/each}</div>
        </div>

        <div class="label">Comment</div>
        <div class="opts">
          <button class="opt" class:on={t.mode === 'between'} onclick={() => { t.mode = 'between'; mark(); }}>
            <b>Entre deux titres</b><span class="tiny muted">Glissée à la fin d'un titre proche de l'heure (± {t.window_s} s) ; sinon, par-dessus la musique.</span></button>
          <button class="opt" class:on={t.mode === 'overlay'} onclick={() => { t.mode = 'overlay'; mark(); }}>
            <b>Pile à l'heure</b><span class="tiny muted">Par-dessus la musique, qui baisse pendant l'annonce.</span></button>
        </div>
        {#if t.mode === 'between'}
          <label class="field"><span>Écart toléré autour de l'heure : ± {t.window_s} s</span><input type="range" min="10" max="180" step="5" bind:value={t.window_s} oninput={mark} /></label>
          <div class="field"><span>Jingle juste avant l'annonce</span>
            <div class="row"><input class="grow small" value={basename(t.jingle_before)} readonly placeholder="aucun" /><button onclick={() => (picking = 'jingle')}>Choisir</button>{#if t.jingle_before}<button class="ghost" onclick={() => { t.jingle_before = ''; mark(); }}>✕</button>{/if}</div>
          </div>
        {/if}
        <label class="field"><span>Baisse de la musique quand l'annonce passe dessus : {Math.abs(t.duck_db)} dB</span><input type="range" min="-30" max="0" step="1" bind:value={t.duck_db} oninput={mark} /></label>
        <small class="muted">L'annonce ne passe jamais par-dessus une émission ou une pub.</small>
      </div>

      {#if canEdit}
        <div class="row">
          {#if dirty}<span class="chip warn">Non enregistré</span>{/if}
          <button class="primary right" disabled={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
        </div>
      {/if}
    </div>

    <div class="col">
      <div class="panel col">
        <h3 style="margin:0"><Icon name="wave" size={16} /> Voix de synthèse (par défaut)</h3>
        <label class="check"><input type="checkbox" bind:checked={t.use_voice} onchange={mark} /> Utiliser la voix quand vous n'avez pas fourni de fichier</label>
        <label class="field"><span>Texte</span><input bind:value={t.voice_text} oninput={mark} />
          <small><b>{'{station}'}</b> = nom de la radio · <b>{'{heure}'}</b> = « 14 heures 30 », « midi », « minuit et quart » · <b>{'{h}'}</b> et <b>{'{m}'}</b> = chiffres seuls · <b>{'{date}'}</b>, <b>{'{jour}'}</b> = date du jour (annonces refaites chaque nuit)</small></label>
        <div class="grid2">
          <label class="field"><span>Voix</span>
            <select bind:value={t.voice} onchange={() => { t.speaker = null; mark(); }}>
              <option value="">Française par défaut (Siwis)</option>
              {#each voices as v}{#if v.key !== 'fr_FR-siwis-medium'}<option value={v.key}>{v.key}</option>{/if}{/each}
            </select>
            <small><a href="#/studio?t=voix">+ d’autres voix…</a></small></label>
          <label class="field"><span>Vitesse : {Math.round((t.speed || 1) * 100)} %</span><input type="range" min="0.6" max="1.6" step="0.05" bind:value={t.speed} oninput={mark} /></label>
          <label class="field"><span>Juste avant la voix</span>
            <select bind:value={t.chime} onchange={mark}>
              <option value="">Rien</option>
              {#each studio?.effects || [] as fx}<option value={fx.id}>{fx.label}</option>{/each}
            </select></label>
          <label class="field"><span>Fond musical sous la voix</span>
            <select bind:value={t.bed} onchange={mark}>
              <option value="">Aucun</option>
              {#each studio?.styles || [] as st}<option value={'synth:' + st.id}>{st.label}</option>{/each}
            </select></label>
          <label class="field"><span>Catégorie dans la bibliothèque</span>
            <select bind:value={t.category} onchange={mark}>
              <option value="">Automatique : {autoCategory(cats, 'voice')}</option>
              {#each cats as c}<option value={c.name}>{c.name}</option>{/each}
            </select></label>
        </div>
        <div class="row wrap">
          <button class="primary" onclick={generate} disabled={!canEdit}><Icon name="refresh" size={15} /> Générer les annonces</button>
          <span class="small muted grow">{info?.etat || 'Pas encore générées'}</span>
        </div>
        <small class="muted">Voix libres Piper, hors ligne, intégrées à Ondaria (rien à installer). À regénérer si vous changez le texte, la voix, les horaires ou le nom de la radio. La première fois, une connexion Internet est nécessaire pour télécharger la voix.</small>
      </div>

      <div class="panel col">
        <h3 style="margin:0"><Icon name="folder" size={16} /> Vos propres annonces</h3>
        <div class="field"><span>Dossier d'annonces</span>
          <div class="row"><input class="grow mono small" value={t.folder} readonly placeholder="aucun" /><button onclick={() => (picking = 'folder')}>Choisir</button>{#if t.folder}<button class="ghost" onclick={() => { t.folder = ''; mark(); }}>✕</button>{/if}</div>
          <small>Nommez les fichiers par horaire : <span class="mono">14h.mp3</span>, <span class="mono">14h30.mp3</span>, <span class="mono">1430.mp3</span>, <span class="mono">14-30.mp3</span>… Ou attribuez un fichier à un horaire précis ci-dessous.</small>
        </div>
        {#if info}
          <div class="slots">
            {#each info.slots as sl}
              {@const o = ORIGIN[sl.origin] || ORIGIN.aucun}
              <div class="slot">
                <span class="mono">{sl.time}</span>
                <span class="chip {o[1]}">{o[0]}</span>
                <span class="grow ellipsis tiny muted" title={sl.file || sl.text}>{sl.file ? basename(sl.file) : sl.text}</span>
                <button class="ghost icon" title="Écouter à l'antenne maintenant" disabled={!sl.file} onclick={() => test(sl.time)}><Icon name="play" size={13} /></button>
                <button class="ghost icon" title="Attribuer un fichier à cet horaire" onclick={() => (picking = sl.time)}><Icon name="file" size={13} /></button>
                {#if t.custom[sl.time]}<button class="ghost icon" title="Retirer le fichier attribué" onclick={() => { const c = { ...t.custom }; delete c[sl.time]; t.custom = c; mark(); }}><Icon name="x" size={13} /></button>{/if}
              </div>
            {/each}
          </div>
        {/if}
        <small class="muted">Astuce : la touche <kbd>{keyOf('hour')}</kbd> annonce l'heure à tout moment.</small>
      </div>
    </div>
  </div>
{/if}

{#if picking === 'folder'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { t.folder = p; picking = null; mark(); }} />
{:else if picking === 'jingle'}<FilePicker onclose={() => (picking = null)} onpick={(p) => { t.jingle_before = p; picking = null; mark(); }} />
{:else if picking}<FilePicker title={`Annonce de ${picking}`} onclose={() => (picking = null)} onpick={(p) => { t.custom = { ...t.custom, [picking]: p }; picking = null; mark(); }} />{/if}

<style>
  .hours { display: grid; grid-template-columns: repeat(12, 1fr); gap: 4px; }
  .hours .chip { justify-content: center; padding: 3px 0; }
  .opts { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
  .opt { flex-direction: column; align-items: flex-start; gap: 3px; white-space: normal; text-align: left; padding: 10px; }
  .opt.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .1); }
  .switch-l { display: flex; gap: 8px; align-items: center; cursor: pointer; }
  .slots { max-height: 340px; overflow-y: auto; display: flex; flex-direction: column; border: 1px solid var(--line); border-radius: var(--radius); }
  .slot { display: flex; align-items: center; gap: 8px; padding: 4px 8px; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  kbd { font-family: var(--mono); font-size: .75rem; border: 1px solid var(--line); border-radius: 4px; padding: 1px 5px; }
</style>
