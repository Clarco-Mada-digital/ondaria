<script>
  import { onMount } from 'svelte';
  import { docs, get, post, act, live, duplicateDoc } from '../lib/api.svelte.js';
  import { fmtBytes, since, clone } from '../lib/util.js';
  import Icon from '../components/Icon.svelte';

  let outs = $state([]);
  let meta = $state(null);
  let sel = $state(null);
  let dirty = $state(false);
  let showPass = $state(false);
  let testing = $state(false);
  let testResult = $state(null);

  async function load() {
    [outs, meta] = await Promise.all([docs.list('streams'), get('/meta')]);
  }
  onMount(load);

  const statusOf = (id) => (live.status?.streams || []).find((s) => s.id === id);
  const isShout = $derived(sel && (sel.protocol === 'shoutcast1' || sel.protocol === 'shoutcast2'));

  function create() {
    sel = { name: outs.length ? `Serveur ${outs.length + 1}` : 'Serveur principal', enabled: true, protocol: 'icecast2', host: '', port: 8000, mount: '/live', user: 'source', password: '', stream_id: 1, codec: 'mp3', bitrate: 128, sample_rate: 44100, channels: 2, quality: 2, public: false, name_override: '', description: '', genre: '', url: '', send_metadata: true, metadata_template: '{artist} - {title}', reconnect_delay: 3 };
    dirty = true;
    testResult = null;
  }
  function select(o) {
    sel = clone(o);
    dirty = false;
    testResult = null;
  }
  async function save() {
    sel = await act(() => docs.save('streams', sel), 'Enregistré — la diffusion redémarre avec ces paramètres');
    dirty = false;
    load();
  }
  async function duplicate() {
    // désactivée : deux connexions sur le même point de montage se gêneraient
    const c = await act(() => duplicateDoc('streams', sel, (x) => (x.enabled = false)), 'Copie créée (désactivée) : changez le serveur ou le point de montage, puis activez-la');
    await load();
    select(c);
  }
  async function remove() {
    if (!confirm(`Supprimer « ${sel.name} » ? (restaurable depuis l'historique des réglages)`)) return;
    await act(() => docs.remove('streams', sel.id));
    sel = null;
    load();
  }
  async function toggle(o) {
    o.enabled = !o.enabled;
    await act(() => docs.save('streams', o), o.enabled ? 'Diffusion activée' : 'Diffusion désactivée');
    load();
  }
  async function test() {
    testing = true;
    testResult = await post('/streams/test', sel).catch((e) => ({ ok: false, message: e.message }));
    testing = false;
  }
  function ch(k, v) { sel[k] = v; dirty = true; }
  function setProtocol(p) {
    sel.protocol = p;
    if (p.startsWith('shoutcast')) sel.user = sel.user === 'source' ? '' : sel.user;
    else if (!sel.user) sel.user = 'source';
    dirty = true;
  }
  const stateClass = (s) => (s === 'connecté' ? 'ok' : s === 'désactivé' ? '' : s === 'connexion' ? 'accent' : 'err');
  const listenUrl = (o) => {
    if (!o.host) return '';
    const h = o.host.replace(/^https?:\/\//, '').replace(/\/$/, '');
    if (o.protocol.startsWith('shoutcast')) return `http://${h}:${o.port}/${o.protocol === 'shoutcast2' ? 'stream/' + o.stream_id + '/' : ';'}`;
    return `http://${h}:${o.port}${o.mount.startsWith('/') ? o.mount : '/' + o.mount}`;
  };
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Diffusion Internet</h1>
      <p>Vos paramètres sont enregistrés et versionnés : <b>ils ne sont jamais effacés</b>, même après une coupure ou un plantage. Si la connexion tombe, Ondaria se reconnecte tout seul, indéfiniment, pendant que l'antenne locale continue.</p></div>
    <button class="primary right" onclick={create}><Icon name="plus" size={15} /> Ajouter un serveur</button>
  </div>

  <div class="outs">
    {#each outs as o (o.id)}
      {@const st = statusOf(o.id)}
      <div class="panel out" class:sel={sel?.id === o.id}>
        <div class="row">
          <span class="chip {stateClass(st?.state)}"><span class="dot" class:pulse={st?.state === 'connecté'}></span>{st?.state || '…'}</span>
          <b class="grow ellipsis">{o.name}</b>
          <button class="ghost icon" title={o.enabled ? 'Désactiver' : 'Activer'} onclick={() => toggle(o)}><Icon name="power" size={15} /></button>
          <button class="ghost icon" onclick={() => select(o)} title="Modifier"><Icon name="edit" size={15} /></button>
        </div>
        <div class="mono small muted ellipsis">{(meta?.protocols.find((p) => p.id === o.protocol)?.label) || o.protocol} · {o.host || '—'}:{o.port}{o.protocol.startsWith('icecast') ? o.mount : ''}</div>
        <div class="small">{o.codec === 'mp3' ? 'MP3' : 'Ogg Vorbis'} {o.bitrate} kb/s · {o.sample_rate / 1000} kHz · {o.channels === 1 ? 'mono' : 'stéréo'}</div>
        {#if st}
          <div class="tiny muted ellipsis" title={st.message}>{st.message}</div>
          <div class="row tiny muted">
            {#if st.state === 'connecté'}<span>depuis {since(st.since)}</span>{/if}
            {#if st.listeners != null}<span><b class="num">{st.listeners}</b> auditeur(s)</span>{/if}
            <span>{fmtBytes(st.bytes_sent)} envoyés</span>
            {#if st.reconnects}<span>{st.reconnects} reconnexion(s)</span>{/if}
          </div>
        {/if}
        {#if listenUrl(o)}<a class="tiny mono ellipsis" href={listenUrl(o)} target="_blank" rel="noreferrer">▶ {listenUrl(o)}</a>{/if}
      </div>
    {:else}
      <div class="empty">Aucun serveur configuré. Ajoutez votre serveur Icecast ou Shoutcast : vous pouvez en ajouter plusieurs (principal, secours, autre qualité…).</div>
    {/each}
  </div>

  {#if sel}
    <div class="panel col editor">
      <div class="row">
        <input class="title-input grow" value={sel.name} oninput={(e) => ch('name', e.currentTarget.value)} />
        <label class="check"><input type="checkbox" checked={sel.enabled} onchange={(e) => ch('enabled', e.currentTarget.checked)} /> Activé</label>
      </div>

      <div class="label">Serveur</div>
      <div class="protos">
        {#each meta?.protocols || [] as p}
          <button class="chip" class:on={sel.protocol === p.id} onclick={() => setProtocol(p.id)}>{p.label}</button>
        {/each}
      </div>
      <div class="grid3">
        <label class="field" style="grid-column: span 2"><span>Adresse du serveur</span><input class="mono" value={sel.host} oninput={(e) => ch('host', e.currentTarget.value)} placeholder="radio.exemple.com ou 1.2.3.4" /></label>
        <label class="field"><span>Port</span><input type="number" value={sel.port} oninput={(e) => ch('port', +e.currentTarget.value)} />{#if isShout}<small>la source se connecte sur le port + 1</small>{/if}</label>
        {#if !isShout}
          <label class="field"><span>Point de montage</span><input class="mono" value={sel.mount} oninput={(e) => ch('mount', e.currentTarget.value)} /></label>
        {/if}
        {#if sel.protocol === 'shoutcast2'}
          <label class="field"><span>Identifiant du flux (SID)</span><input type="number" min="1" value={sel.stream_id} oninput={(e) => ch('stream_id', +e.currentTarget.value)} /></label>
        {/if}
        {#if sel.protocol !== 'shoutcast1' && sel.protocol !== 'icecast1'}
          <label class="field"><span>Utilisateur</span><input value={sel.user} oninput={(e) => ch('user', e.currentTarget.value)} placeholder={isShout ? '(facultatif)' : 'source'} /></label>
        {/if}
        <label class="field"><span>Mot de passe</span>
          <div class="row" style="gap:4px"><input class="grow" type={showPass ? 'text' : 'password'} value={sel.password} oninput={(e) => ch('password', e.currentTarget.value)} /><button class="icon" onclick={() => (showPass = !showPass)}><Icon name="eye" size={14} /></button></div>
        </label>
      </div>

      <div class="label">Format</div>
      <div class="grid3">
        <label class="field"><span>Codec</span>
          <select value={sel.codec} onchange={(e) => ch('codec', e.currentTarget.value)}>{#each meta?.codecs || [] as c}<option value={c.id}>{c.label}</option>{/each}</select>
        </label>
        <label class="field"><span>Débit</span>
          <select value={sel.bitrate} onchange={(e) => ch('bitrate', +e.currentTarget.value)}>{#each meta?.bitrates || [] as b}<option value={b}>{b} kb/s</option>{/each}</select>
        </label>
        <label class="field"><span>Fréquence</span>
          <select value={sel.sample_rate} onchange={(e) => ch('sample_rate', +e.currentTarget.value)}>{#each meta?.sample_rates || [] as r}<option value={r}>{r / 1000} kHz</option>{/each}</select>
        </label>
        <label class="field"><span>Canaux</span>
          <select value={sel.channels} onchange={(e) => ch('channels', +e.currentTarget.value)}><option value={2}>Stéréo</option><option value={1}>Mono</option></select>
        </label>
        {#if sel.codec === 'mp3'}
          <label class="field"><span>Qualité d'encodage : {sel.quality === 0 ? 'maximale' : sel.quality <= 2 ? 'excellente' : sel.quality <= 5 ? 'bonne' : 'rapide'}</span>
            <input type="range" min="0" max="9" value={sel.quality} oninput={(e) => ch('quality', +e.currentTarget.value)} /><small>Plus à gauche = meilleur son, plus de calcul</small></label>
        {/if}
      </div>

      <details>
        <summary class="small muted">Annuaire, métadonnées et reconnexion</summary>
        <div class="col" style="margin-top:10px">
          <div class="grid2">
            <label class="field"><span>Nom affiché <small>(vide = nom de la station)</small></span><input value={sel.name_override} oninput={(e) => ch('name_override', e.currentTarget.value)} /></label>
            <label class="field"><span>Genre</span><input value={sel.genre} oninput={(e) => ch('genre', e.currentTarget.value)} /></label>
            <label class="field"><span>Description</span><input value={sel.description} oninput={(e) => ch('description', e.currentTarget.value)} /></label>
            <label class="field"><span>Site web</span><input value={sel.url} oninput={(e) => ch('url', e.currentTarget.value)} /></label>
          </div>
          <label class="check small"><input type="checkbox" checked={sel.public} onchange={(e) => ch('public', e.currentTarget.checked)} /> Publier dans l'annuaire public du serveur</label>
          <label class="check small"><input type="checkbox" checked={sel.send_metadata} onchange={(e) => ch('send_metadata', e.currentTarget.checked)} /> Envoyer le titre en cours aux auditeurs</label>
          <label class="field"><span>Modèle du titre</span><input class="mono" value={sel.metadata_template} oninput={(e) => ch('metadata_template', e.currentTarget.value)} /><small>{'{artist}'} et {'{title}'} sont remplacés automatiquement</small></label>
          <label class="field"><span>Délai avant reconnexion : {sel.reconnect_delay} s (augmente progressivement jusqu'à 30 s)</span>
            <input type="range" min="1" max="30" value={sel.reconnect_delay} oninput={(e) => ch('reconnect_delay', +e.currentTarget.value)} /></label>
        </div>
      </details>

      {#if testResult}<div class="chip {testResult.ok ? 'ok' : 'err'}" style="white-space:normal;padding:8px 12px">{testResult.message}</div>{/if}
      <div class="row">
        {#if sel.id}<button class="danger" onclick={remove}><Icon name="trash" size={14} /> Supprimer</button>{/if}
        {#if sel.id}<button onclick={duplicate} title="Créer une copie à modifier"><Icon name="copy" size={14} /> Dupliquer</button>{/if}
        <button onclick={test} disabled={testing || !sel.host}><Icon name="bolt" size={14} /> {testing ? 'Test…' : 'Tester la connexion'}</button>
        {#if dirty}<span class="chip warn right">Non enregistré</span>{/if}
        <button class="ghost" class:right={!dirty} onclick={() => (sel = null)}>Fermer</button>
        <button class="primary" onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .outs { display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: var(--gap); margin-bottom: var(--gap); }
  .out { display: flex; flex-direction: column; gap: 6px; }
  .out.sel { border-color: var(--accent); }
  .editor { max-width: 980px; }
  .title-input { font-size: 1.2rem; font-weight: 700; background: transparent; border-color: transparent; }
  .protos { display: flex; flex-wrap: wrap; gap: 6px; }
  .protos .chip { padding: 5px 12px; font-size: .85rem; }
</style>
