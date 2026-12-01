<script>
  import { onMount } from 'svelte';
  import { get, post, del, put, act, session, toast } from '../lib/api.svelte.js';
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';

  let tokens = $state([]);
  let access = $state(null);
  let settings = $state(null);
  let name = $state('');
  let role = $state('host');
  let created = $state(null);
  let tunnel = $state(null);
  let tunnelBusy = $state(false);
  const isAdmin = $derived(session.me?.role === 'admin');

  const ROLES = [
    { id: 'viewer', label: 'Lecture seule', desc: 'voit l’antenne et la programmation' },
    { id: 'host', label: 'Animateur', desc: 'cartwall, file d’attente, passer un titre' },
    { id: 'programmer', label: 'Programmateur', desc: 'bibliothèque, grille, émissions, pub, envoi de fichiers' },
    { id: 'admin', label: 'Administrateur', desc: 'tout, y compris diffusion et accès' },
  ];

  async function load() {
    access = await get('/access');
    if (isAdmin) {
      tokens = await get('/tokens');
      settings = await get('/settings');
      tunnel = await get('/tunnel').catch(() => null);
    }
  }
  onMount(load);

  async function startTunnel() {
    tunnelBusy = true;
    try {
      await act(() => post('/tunnel/start'));
      // L'adresse publique arrive quelques secondes plus tard (téléchargement
      // de cloudflared au premier usage).
      for (let i = 0; i < 90; i++) {
        await new Promise((r) => setTimeout(r, 1000));
        tunnel = await get('/tunnel').catch(() => tunnel);
        if (!tunnel?.running || tunnel.url || (tunnel.message || '').startsWith('⚠')) break;
      }
    } finally {
      tunnelBusy = false;
      tunnel = await get('/tunnel').catch(() => tunnel);
    }
  }
  async function stopTunnel() {
    tunnelBusy = true;
    try {
      tunnel = await act(() => post('/tunnel/stop'), 'Pont fermé');
    } finally {
      tunnelBusy = false;
      tunnel = await get('/tunnel').catch(() => tunnel);
    }
  }

  async function create() {
    created = await act(() => post('/tokens', { name: name.trim(), role }));
    name = '';
    load();
  }
  // Nouveau jeton, même nom et même rôle (l'ancien lien cesse de fonctionner)
  async function renew(t) {
    if (!confirm(`Renouveler l'accès « ${t.name} » ?\n\nUn nouveau lien est créé avec les mêmes droits. L'ancien lien cesse de fonctionner : l'appareil devra se reconnecter avec le nouveau.`)) return;
    created = { ...(await act(() => post(`/tokens/${t.id}/renew`), 'Nouveau lien créé')), renewed: true };
    load();
  }
  async function revoke(t) {
    if (!confirm(`Révoquer l'accès « ${t.name} » ? L'appareil sera déconnecté immédiatement.`)) return;
    await act(() => del(`/tokens/${t.id}`), 'Accès révoqué');
    load();
  }
  async function saveServer() {
    settings = await act(() => put('/settings', { server: settings.server }), 'Enregistré — redémarrez Ondaria pour appliquer le port et l’accès réseau');
    load();
  }
  function copy(t) {
    navigator.clipboard?.writeText(t).then(() => toast('Copié'));
  }
  const widget = $derived(`<div id="ondaria-np"></div>
<script>
setInterval(async () => {
  const r = await fetch('${access?.urls?.[0] || ''}/public/nowplaying.json');
  const j = await r.json();
  document.getElementById('ondaria-np').textContent = j.now ? j.now.artist + ' – ' + j.now.title : j.station;
}, 10000);
<\/script>`);
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Accès à distance</h1>
      <p>Pilotez la radio depuis n'importe où : téléphone, tablette, autre ordinateur. Chaque personne reçoit son propre lien avec un jeton et des droits précis. Vous pouvez révoquer un accès à tout moment.</p></div>
  </div>

  {#if isAdmin}
    <div class="grid2" style="align-items:start">
      <div class="panel col">
        <h3 style="margin:0"><Icon name="key" size={16} /> Nouvel accès</h3>
        <label class="field"><span>Pour qui ?</span><input bind:value={name} placeholder="ex. Téléphone de Sarah, Studio 2…" /></label>
        <div class="col" style="gap:6px">
          {#each ROLES as r}
            <label class="role" class:on={role === r.id}><input type="radio" bind:group={role} value={r.id} /><span><b>{r.label}</b> <span class="tiny muted">— {r.desc}</span></span></label>
          {/each}
        </div>
        <button class="primary" disabled={!name.trim()} onclick={create}><Icon name="plus" size={15} /> Créer le lien d'accès</button>
      </div>

      <div class="panel col">
        <h3 style="margin:0"><Icon name="remote" size={16} /> Appareils autorisés</h3>
        {#each tokens as t}
          <div class="row tok">
            <div class="grow"><b>{t.name}</b> <span class="chip">{ROLES.find((r) => r.id === t.role)?.label}</span>
              <div class="tiny muted">créé le {t.created_at.slice(0, 10)} · {t.last_used ? 'vu le ' + t.last_used.replace('T', ' à ').slice(0, 19) : 'jamais utilisé'}</div></div>
            {#if t.id !== session.me?.id}
              <button class="ghost" onclick={() => renew(t)} title="Lien perdu ? Crée un nouveau lien avec le même nom et les mêmes droits (l'ancien cesse de fonctionner)."><Icon name="refresh" size={14} /> Renouveler</button>
            {/if}
            {#if t.id !== session.me?.id}<button class="ghost danger" onclick={() => revoke(t)}>Révoquer</button>{:else}<span class="chip accent">vous</span>{/if}
          </div>
        {/each}
      </div>
    </div>

    {#if settings}
      <div class="panel col" style="margin-top:var(--gap)">
        <h3 style="margin:0"><Icon name="link" size={16} /> Atteindre la radio depuis Internet</h3>
        <div class="row wrap">
          {#each access?.urls || [] as u}<span class="chip mono">{u}</span>{/each}
        </div>
        <div class="grid2">
          <label class="field"><span>Adresse publique <small>(utilisée dans les liens et QR codes)</small></span>
            <input class="mono" bind:value={settings.server.public_url} placeholder="https://maradio.exemple.com ou https://xxx.ts.net" /></label>
          <label class="field"><span>Port de l'interface</span><input type="number" bind:value={settings.server.port} /></label>
        </div>
        <label class="check small"><input type="checkbox" bind:checked={settings.server.listen_all} /> Accepter les connexions du réseau (sinon : uniquement cet ordinateur) — à redémarrer pour appliquer</label>
        <div><button onclick={saveServer}>Enregistrer</button></div>
        <div class="tips small">
          <b>Depuis un téléphone sur le même Wi-Fi</b>
          <ul>
            <li>Utilisez l'adresse réseau ci-dessus (<span class="mono">http://…:{settings.server.port}</span>), pas <span class="mono">127.0.0.1</span>.</li>
            <li>Chaque appareil doit passer par un lien d'accès créé plus haut : sans jeton, l'interface affiche l'écran de connexion.</li>
            <li>Si la page ne s'ouvre pas du tout, autorisez le port {settings.server.port} dans le pare-feu de cet ordinateur (sur Linux : <span class="mono">sudo ufw allow {settings.server.port}/tcp</span>).</li>
          </ul>
        </div>
        <div class="tips small">
          <b>Sans ouvrir de port sur votre box</b>, le plus simple et le plus sûr :
          <ul>
            <li><b>Tailscale</b> (gratuit) : installez-le sur l'ordinateur de la radio et sur votre téléphone ; utilisez l'adresse <span class="mono">http://nom-du-pc:{settings.server.port}</span>. Rien n'est exposé publiquement.</li>
            <li><b>Cloudflare Tunnel</b> : <span class="mono">cloudflared tunnel --url http://localhost:{settings.server.port}</span> vous donne une adresse https publique, à coller ci-dessus.</li>
            <li>Ou une redirection de port classique sur la box vers le port {settings.server.port}.</li>
          </ul>
        </div>
      </div>
    {/if}
  {/if}

  {#if isAdmin && tunnel}
    <div class="panel col" style="margin-top:var(--gap)">
      <h3 style="margin:0"><Icon name="link" size={16} /> Pont public (accès depuis Internet)</h3>
      <p class="small muted" style="margin:0">Ouvre une adresse <b>https temporaire</b> joignable depuis n'importe où, sans ouvrir de port sur la box ni compte à créer. Partagez ensuite un lien d'accès (ci-dessus) : le jeton reste obligatoire. C'est l'équivalent d'un « ID de session » d'accès distant, en version web.</p>
      {#if tunnel.running}
        {#if tunnel.url}
          <div class="row wrap">
            <a class="mono small" href={tunnel.url} target="_blank" rel="noreferrer">{tunnel.url}</a>
            <button class="small" onclick={() => copy(tunnel.url)}><Icon name="copy" size={13} /> Copier</button>
          </div>
          {#if tunnel.qr}<div class="qr-small">{@html tunnel.qr}</div>{/if}
        {:else}
          <p class="small">Connexion à Cloudflare… l'adresse apparaîtra ici.</p>
        {/if}
        <div class="row"><button class="danger" disabled={tunnelBusy} onclick={stopTunnel}>Fermer le pont</button></div>
      {:else}
        <div class="row">
          <button class="primary" disabled={tunnelBusy} onclick={startTunnel}><Icon name="link" size={15} /> Ouvrir le pont</button>
          {#if tunnelBusy}<span class="chip warn">Ouverture…</span>{/if}
        </div>
      {/if}
      {#if tunnel.message}<small class="muted">{tunnel.message}</small>{/if}
      <small class="muted">Première utilisation : cloudflared est téléchargé automatiquement (~40 Mo). Créez le lien d'accès <b>pendant que le pont est ouvert</b> pour qu'il pointe vers cette adresse. Fermer Ondaria ferme le pont. Pour un accès privé sans exposition publique, Tailscale reste préférable.</small>
    </div>
  {/if}

  <div class="panel col" style="margin-top:var(--gap)">
    <h3 style="margin:0">🎧 Écoute intégrée</h3>
    <p class="small muted" style="margin:0">Ondaria diffuse lui-même l'antenne en MP3, sans serveur Icecast. Pratique pour écouter depuis un téléphone, ou pour quelques auditeurs en dépannage.
      Le lien s'ouvre dans n'importe quel lecteur (navigateur, VLC, application radio). Pour un grand nombre d'auditeurs, utilisez un serveur Icecast (page Diffusion).</p>
    {#if access?.listen?.length}
      <div class="qrs">
        {#each access.listen as l}
          <div class="qr-card"><div class="qr">{@html l.qr}</div><a class="mono tiny" href={l.url} target="_blank" rel="noreferrer">{l.url}</a>
            <button class="small" onclick={() => copy(l.url)}><Icon name="copy" size={13} /> Copier</button></div>
        {/each}
      </div>
    {:else}
      <p class="small">Sur cet ordinateur : <a class="mono" href="/ecoute.mp3" target="_blank">/ecoute.mp3</a></p>
    {/if}
    {#if settings}
      <label class="check small"><input type="checkbox" bind:checked={settings.server.public_listen} onchange={saveServer} /> Écoute ouverte à tous (sinon : uniquement cet ordinateur et les appareils autorisés)</label>
    {/if}
  </div>

  <div class="panel col" style="margin-top:var(--gap)">
    <h3 style="margin:0">Titre en cours sur votre site web</h3>
    <p class="small muted" style="margin:0">Adresse publique, sans jeton : <span class="mono">/public/nowplaying.json</span> (titre, artiste, prochains titres). Exemple à coller dans votre site :</p>
    <pre class="mono tiny code">{widget}</pre>
    <div><button onclick={() => copy(widget)}><Icon name="copy" size={14} /> Copier</button></div>
  </div>
</div>

{#if created}
  <Modal title={`${created.renewed ? 'Accès renouvelé' : 'Accès créé'} : ${created.info.name}`} onclose={() => (created = null)} width={720}>
    <p class="small" style="margin:0">Scannez le QR code avec le téléphone, ou envoyez le lien.
      <b>Il ne sera plus affiché ensuite</b> (seule son empreinte est conservée) : s'il est perdu, utilisez « Renouveler ».
      {#if created.renewed}<b>L'ancien lien ne fonctionne plus.</b>{/if}
      Gardez-le pour vous : il donne accès à la radio avec les droits « {ROLES.find((r) => r.id === created.info.role)?.label} ».</p>
    <div class="qrs">
      {#each created.links as l}
        <div class="qr-card">
          <div class="qr">{@html l.qr}</div>
          <div class="mono tiny ellipsis" style="max-width:240px" title={l.url}>{l.url.split('/#')[0]}</div>
          <button class="small" onclick={() => copy(l.url)}><Icon name="copy" size={13} /> Copier le lien</button>
        </div>
      {/each}
    </div>
    <div class="field"><span>Jeton seul</span><div class="row"><input class="mono grow" readonly value={created.token} /><button onclick={() => copy(created.token)}><Icon name="copy" size={14} /></button></div></div>
  </Modal>
{/if}

<style>
  .role { display: flex; gap: 10px; align-items: center; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; cursor: pointer; }
  .role.on { border-color: var(--accent); background: rgba(var(--accent-rgb), .08); }
  .tok { padding: 8px 0; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  .tips { background: var(--bg); border-radius: var(--radius); padding: 12px 14px; }
  .tips ul { margin: 6px 0 0; padding-left: 18px; display: flex; flex-direction: column; gap: 4px; }
  .code { background: var(--bg); padding: 12px; border-radius: 8px; overflow: auto; margin: 0; white-space: pre; }
  .qrs { display: flex; gap: 16px; flex-wrap: wrap; justify-content: center; }
  .qr-card { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 12px; background: var(--bg); border-radius: var(--radius); }
  .qr :global(svg) { width: 200px; height: 200px; border-radius: 8px; }
  .qr-small :global(svg) { width: 140px; height: 140px; border-radius: 8px; }
</style>
