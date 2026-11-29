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
    }
  }
  onMount(load);

  async function create() {
    created = await act(() => post('/tokens', { name: name.trim(), role }));
    name = '';
    load();
  }
  async function revoke(t) {
    if (!confirm(`Révoquer l'accès « ${t.name} » ? L'appareil sera déconnecté immédiatement.`)) return;
    await act(() => del(`/tokens/${t.id}`), 'Accès révoqué');
    load();
  }
  async function saveServer() {
    settings = await act(() => put('/settings', { server: settings.server }), 'Enregistré (le changement de port s’applique au prochain démarrage)');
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
        <label class="check small"><input type="checkbox" bind:checked={settings.server.listen_all} /> Accepter les connexions du réseau (sinon : uniquement cet ordinateur)</label>
        <div><button onclick={saveServer}>Enregistrer</button></div>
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
  <Modal title={`Accès créé : ${created.info.name}`} onclose={() => (created = null)} width={720}>
    <p class="small" style="margin:0">Scannez le QR code avec le téléphone, ou envoyez le lien. <b>Il ne sera plus affiché ensuite</b> (il est conservé chiffré).</p>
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
</style>
