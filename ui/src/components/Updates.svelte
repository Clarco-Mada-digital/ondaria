<script>
  // Mises à jour : version actuelle, nouveautés, installation (maintenant ou à l'heure creuse).
  import { onMount } from 'svelte';
  import { get, post, put, act, toast, session } from '../lib/api.svelte.js';
  import Icon from './Icon.svelte';

  let st = $state(null);
  let s = $state(null);
  let checking = $state(false);
  let poll;
  const isAdmin = $derived(session.me?.role === 'admin');
  const busy = $derived(!!st?.progress);

  const KIND = {
    portable: ['Version portable', 'se remplace toute seule puis redémarre'],
    appimage: ['AppImage', 'se remplace toute seule puis redémarre'],
    msi: ['Installée sous Windows', 'l’installateur de la nouvelle version est lancé'],
    deb: ['Paquet .deb (Debian, Ubuntu, Mint…)', 'le paquet est téléchargé ; installez-le avec le gestionnaire de logiciels'],
    rpm: ['Paquet .rpm (Fedora, openSUSE…)', 'le paquet est téléchargé ; installez-le avec le gestionnaire de logiciels'],
    flatpak: ['Flatpak', 'le paquet est téléchargé ; installez-le avec le gestionnaire de logiciels'],
    macos: ['Application macOS', 'l’image disque (.dmg) est téléchargée ; glissez Ondaria dans Applications'],
    dev: ['Version de développement', 'pas de mise à jour automatique (lancée depuis le code source)'],
  };

  async function load() {
    [st, s] = await Promise.all([get('/mises-a-jour'), get('/settings')]);
    if (st.progress && !poll) watch();
  }
  onMount(() => {
    load();
    return () => clearInterval(poll);
  });
  async function check() {
    checking = true;
    try {
      st = await act(() => post('/mises-a-jour/verifier'));
      if (st && !st.available) toast(`Ondaria est à jour (${st.current})`);
    } finally {
      checking = false;
    }
  }
  function watch() {
    clearInterval(poll);
    poll = setInterval(async () => {
      // pendant le redémarrage, le serveur ne répond plus quelques secondes : c'est normal
      const n = await get('/mises-a-jour').catch(() => null);
      if (!n) return;
      if (n.current !== st?.current) { clearInterval(poll); poll = null; toast(`Ondaria ${n.current} est installé ✓`); setTimeout(() => location.reload(), 800); return; }
      st = n;
      if (!n.progress) { clearInterval(poll); poll = null; }
    }, 1500);
  }
  async function install() {
    const auto = st.can_self_install;
    if (auto && !confirm(`Installer Ondaria ${st.latest} maintenant ?\nL’antenne s’interrompt quelques secondes pendant le redémarrage, puis reprend là où elle était.`)) return;
    await act(() => post('/mises-a-jour/installer'));
    watch();
  }
  async function setU(k, v) {
    s.updates = { ...s.updates, [k]: v };
    s = await act(() => put('/settings', { updates: s.updates }), 'Préférence enregistrée');
  }
  const fmt = (d) => (d ? d.replace('T', ' à ').slice(0, 18).replace('Z', '') : '');

  // Notes de version (Markdown simple) → HTML sûr : le texte est échappé avant mise en forme.
  function md(src) {
    const esc = (t) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    const inline = (t) => esc(t)
      .replace(/\*\*(.+?)\*\*/g, '<b>$1</b>')
      .replace(/`([^`]+)`/g, '<code>$1</code>')
      .replace(/\[([^\]]+)\]\((https:\/\/[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>');
    let html = '', list = false;
    for (const raw of (src || '').split('\n')) {
      const l = raw.trimEnd();
      const li = l.match(/^\s*[-*] (.*)/);
      if (li) { if (!list) { html += '<ul>'; list = true; } html += `<li>${inline(li[1])}</li>`; continue; }
      if (list) { html += '</ul>'; list = false; }
      const h = l.match(/^(#{1,4}) (.*)/);
      if (h) html += `<h${Math.min(h[1].length + 2, 6)}>${inline(h[2])}</h${Math.min(h[1].length + 2, 6)}>`;
      else if (l.trim()) html += `<p>${inline(l)}</p>`;
    }
    if (list) html += '</ul>';
    return html;
  }
</script>

{#if st}
  <div class="col">
    <div class="panel col">
      <div class="row wrap">
        <div class="grow">
          <div class="label" style="margin:0">Version installée</div>
          <div class="big num">Ondaria {st.current}</div>
          <div class="small muted">{KIND[st.install_kind]?.[0] || st.install_kind} — {KIND[st.install_kind]?.[1] || ''}</div>
        </div>
        <button onclick={check} disabled={checking || busy}><Icon name="refresh" size={14} /> {checking ? 'Vérification…' : 'Vérifier maintenant'}</button>
      </div>
      {#if st.checked_at}<div class="tiny muted">Dernière vérification : {fmt(st.checked_at)}</div>{/if}
      {#if st.error}<div class="chip warn" style="white-space:normal">⚠ {st.error}</div>{/if}
    </div>

    {#if st.available}
      <div class="panel col new">
        <div class="row wrap">
          <Icon name="download" size={20} />
          <div class="grow"><b>Ondaria {st.latest} est disponible</b>
            <div class="tiny muted">publiée le {fmt(st.published_at)}{st.asset ? ` · ${st.asset.name} · ${(st.asset.size / 1e6).toFixed(0)} Mo` : ''}</div></div>
          {#if isAdmin && st.asset && st.install_kind !== 'dev'}
            <button class="primary" onclick={install} disabled={busy}><Icon name={busy ? 'refresh' : 'download'} size={15} /> {busy ? st.progress : st.can_self_install ? 'Installer et redémarrer' : 'Télécharger'}</button>
          {:else if st.page}
            <a class="btn" href={st.page} target="_blank" rel="noopener">Voir sur GitHub</a>
          {/if}
        </div>
        {#if st.downloaded}
          <div class="row wrap small">
            <span class="grow">✓ Téléchargé : <span class="mono">{st.downloaded}</span></span>
            <button class="small" onclick={() => act(() => post('/mises-a-jour/ouvrir'))}>Ouvrir l’installateur</button>
          </div>
        {/if}
        {#if !st.asset && st.install_kind !== 'dev'}<div class="small muted">Aucun fichier de cette version pour cet ordinateur : voyez la page de la version.</div>{/if}
        {#if st.notes}
          <div class="label">Nouveautés</div>
          <div class="notes">{@html md(st.notes)}</div>
        {/if}
      </div>
    {:else if st.latest}
      <div class="panel row"><Icon name="check" size={18} /> <span>Vous avez la dernière version.</span></div>
    {/if}

    {#if s && isAdmin}
      <div class="panel col">
        <h3 style="margin:0">Automatique</h3>
        <label class="check"><input type="checkbox" checked={s.updates?.auto_check} onchange={(e) => setU('auto_check', e.currentTarget.checked)} /> Vérifier s’il existe une nouvelle version (toutes les 6 heures), et me prévenir</label>
        <label class="check"><input type="checkbox" checked={s.updates?.auto_install} disabled={!s.updates?.auto_check} onchange={(e) => setU('auto_install', e.currentTarget.checked)} />
          Installer toute seule la nouvelle version, à une heure creuse :
          <input type="time" value={s.updates?.install_at} onchange={(e) => setU('install_at', e.currentTarget.value)} style="width:110px" /></label>
        <small class="muted">Le redémarrage coupe l’antenne quelques secondes, puis la lecture reprend là où elle était. Choisissez un moment calme (nuit, rediffusion…).
          {#if st.install_kind && !['portable', 'appimage', 'msi'].includes(st.install_kind)}<br />Avec ce type d’installation ({KIND[st.install_kind]?.[0]}), Ondaria prévient et télécharge, mais l’installation se fait avec les outils du système.{/if}</small>
      </div>
    {/if}
  </div>
{/if}

<style>
  .big { font-size: 1.4rem; font-weight: 700; }
  .new { border-color: var(--accent); background: rgba(var(--accent-rgb), .06); }
  .notes { max-height: 50vh; overflow: auto; padding: 4px 12px; border: 1px solid var(--line); border-radius: 8px; background: var(--bg); line-height: 1.5; }
  .notes :global(h3), .notes :global(h4), .notes :global(h5) { margin: 14px 0 6px; }
  .notes :global(ul) { margin: 4px 0; padding-left: 20px; }
  .notes :global(code) { font-family: var(--mono); font-size: .85em; background: var(--bg-3); padding: 1px 4px; border-radius: 4px; }
</style>
