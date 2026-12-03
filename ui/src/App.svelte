<script>
  import { onMount } from 'svelte';
  import { session, getToken, setToken, get, connectLive, live, toasts } from './lib/api.svelte.js';
  import { appearance, applyAppearance, DEFAULT_APPEARANCE } from './lib/theme.svelte.js';
  import Icon from './components/Icon.svelte';
  import Palette from './components/Palette.svelte';
  import Guide from './components/Guide.svelte';
  import ShortcutsHelp from './components/ShortcutsHelp.svelte';
  import { actionFor, comboOf, typing, keyOf } from './lib/shortcuts.svelte.js';
  import { post, act, savedFile } from './lib/api.svelte.js';
  import OnAir from './pages/OnAir.svelte';
  import Library from './pages/Library.svelte';
  import Programming from './pages/Programming.svelte';
  import Ads from './pages/Ads.svelte';
  import Streams from './pages/Streams.svelte';
  import Access from './pages/Access.svelte';
  import Settings from './pages/Settings.svelte';
  import Log from './pages/Log.svelte';
  import Studio from './pages/Studio.svelte';
  import CueAsk from './components/CueAsk.svelte';
  import { loadFeatures, on as featureOn } from './lib/features.svelte.js';
  import StudioClock from './pages/StudioClock.svelte';
  import { nextItem } from './lib/rundown.svelte.js';
  import Messages from './pages/Messages.svelte';
  import Dashboard from './pages/Dashboard.svelte';
  import VoiceTracks from './pages/VoiceTracks.svelte';
  import Rundown from './pages/Rundown.svelte';
  import Notifications from './components/Notifications.svelte';
  import { notes, loadNotes, loadAttention, incoming, markRead, badgeCount, askSystemNotifications } from './lib/notify.svelte.js';
  import { hooks, closeToast } from './lib/api.svelte.js';
  import { fmtDur, fmtTime } from './lib/util.js';

  const NAV = [
    { id: 'antenne', label: 'Antenne', icon: 'onair', key: '1' },
    { id: 'bibliotheque', label: 'Bibliothèque', icon: 'library', key: '2' },
    { id: 'programmation', label: 'Programmation', icon: 'grid', key: '3' },
    { id: 'pub', label: 'Pub & spots', icon: 'ads', key: '4' },
    { id: 'diffusion', label: 'Diffusion', icon: 'stream', key: '5' },
    { id: 'journal', label: 'Journal', icon: 'log', key: '6' },
    { id: 'acces', label: 'Accès distant', icon: 'remote', key: '7' },
    { id: 'reglages', label: 'Réglages', icon: 'settings', key: '8' },
    { id: 'studio', label: 'Studio voix', icon: 'sparkle', key: '9' },
    // pages des fonctions optionnelles : visibles seulement si activées
    { id: 'messages', label: 'Messages', icon: 'mail', feature: 'messages' },
    { id: 'tableau', label: 'Tableau de bord', icon: 'chart', feature: 'dashboard' },
    { id: 'interventions', label: 'Interventions', icon: 'mic', feature: 'voice_tracking' },
    { id: 'conducteur', label: 'Conducteur', icon: 'log', feature: 'rundown' },
  ];
  const navShown = $derived(NAV.filter((n) => !n.feature || featureOn(n.feature)));

  let route = $state('antenne');
  let ready = $state(false);
  let checking = $state(true);
  let manualToken = $state('');
  let paletteOpen = $state(false);
  let clock = $state(Date.now());
  let closeAsk = $state(false);
  let guideOpen = $state(false);
  let helpOpen = $state(false);
  let listening = $state(false);
  // Nouvelle version disponible ? (regardé au démarrage puis toutes les heures)
  let update = $state(null);
  const loadUpdate = () => get('/mises-a-jour').then((u) => (update = u)).catch(() => {});
  // Barre latérale repliée (icônes seules) : choix mémorisé ; sans choix, repliée sur écran moyen
  const railPref = (() => { try { return localStorage.getItem('ondaria.rail'); } catch { return null; } })();
  let railMini = $state(railPref ? railPref === 'mini' : typeof window !== 'undefined' && window.innerWidth < 1180);
  function toggleRail() {
    railMini = !railMini;
    try { localStorage.setItem('ondaria.rail', railMini ? 'mini' : 'full'); } catch {}
  }
  // Volume des haut-parleurs : la valeur locale suit le curseur sans attendre le moteur
  let monitorLocal = $state(null);
  let monitorTimer;
  const monitorVol = $derived(monitorLocal ?? live.status?.monitor?.volume ?? 1);
  function setMonitor(body) {
    if (body.volume !== undefined) monitorLocal = body.volume;
    clearTimeout(monitorTimer);
    monitorTimer = setTimeout(async () => {
      await act(() => post('/monitor', body)).catch(() => {});
      // on laisse l'état en direct rattraper la valeur avant de le suivre à nouveau
      setTimeout(() => { if (!monitorTimer) monitorLocal = null; }, 800);
      monitorTimer = null;
    }, body.volume !== undefined ? 60 : 0);
  }
  // Listes à gauche / détail à droite : en choisissant un élément (ou « Nouveau »),
  // le détail s'affiche depuis son début, même si la page était descendue.
  function revealDetail(e) {
    const hit = e.target.closest?.('.split > .col:first-child .item-card, .split > .col:first-child > button.primary');
    if (!hit) return;
    const content = e.currentTarget;
    requestAnimationFrame(() => {
      const split = hit.closest('.split');
      const detail = split?.children[1];
      if (!split || !detail) return;
      const top = content.getBoundingClientRect().top;
      const dTop = detail.getBoundingClientRect().top;
      if (dTop < top || dTop > top + content.clientHeight * 0.5) content.scrollTo({ top: content.scrollTop + split.getBoundingClientRect().top - top - 8 });
      // un panneau de détail qui défile lui-même repart aussi du haut
      detail.querySelectorAll('.panel').forEach((p) => p.scrollHeight > p.clientHeight && (p.scrollTop = 0));
    });
  }
  let micHeld = null;
  $effect(() => {
    const n = badgeCount();
    const base = (live.status?.station?.name || 'Ondaria');
    document.title = n ? `(${n}) ${base}` : base;
  });
  const desktop = typeof window !== 'undefined' && !!window.ondariaDesktop;

  function readRoute() {
    const h = location.hash.replace(/^#\/?/, '');
    const [path, query] = h.split('?');
    if (path === 'connexion') {
      const t = new URLSearchParams(query || '').get('t');
      if (t) setToken(t);
      history.replaceState(null, '', '#/antenne');
      route = 'antenne';
      return true;
    }
    route = NAV.some((n) => n.id === path) || path === 'horloge' ? path : 'antenne';
    return false;
  }

  async function boot() {
    try {
      session.me = await get('/me');
      session.authFailed = false;
      const s = await get('/settings');
      if (s.appearance && Object.keys(s.appearance).length) {
        appearance.value = { ...DEFAULT_APPEARANCE, ...s.appearance };
        applyAppearance();
      }
      connectLive();
      ready = true;
      loadFeatures();
      loadUpdate();
      setInterval(loadUpdate, 3600 * 1000);
      // Notifications : historique, urgences, et « à vérifier » recalculé chaque minute
      hooks.notice = incoming;
      loadNotes();
      loadAttention();
      setInterval(loadAttention, 60 * 1000);
      askSystemNotifications();
      // Premier lancement : le guide s'ouvre tout seul
      if (!localStorage.getItem('ondaria.guide.vu')) {
        guideOpen = true;
        localStorage.setItem('ondaria.guide.vu', '1'); // une seule fois automatiquement
      }
    } catch (e) {
      ready = false;
    }
  }

  function login() {
    let t = manualToken.trim();
    const m = t.match(/[?&]t=([^&]+)/);
    if (m) t = m[1];
    setToken(t);
    boot();
  }

  function go(id) {
    location.hash = '#/' + id;
  }

  onMount(() => {
    // Application de bureau : la croix de la fenêtre demande quoi faire
    window.ondariaCloseRequest = () => (closeAsk = true);
    readRoute();
    window.addEventListener('hashchange', readRoute);
    boot().finally(() => (checking = false));
    const t = setInterval(() => (clock = Date.now()), 1000);
    const run = (id) => {
      const st = live.status;
      switch (id) {
        case 'next': return act(() => post('/player/skip'));
        case 'pause': return act(() => post('/player/pause', { paused: !st?.snapshot?.paused }));
        case 'micToggle': return act(() => post('/mic', { open: !st?.snapshot?.mic_open }));
        case 'speakers': {
          const m = !st?.monitor?.muted;
          return act(() => post('/monitor', { muted: m }), m ? 'Haut-parleurs coupés (la diffusion continue)' : 'Son des haut-parleurs rétabli');
        }
        case 'hour': return act(() => post('/annonces/maintenant'));
        case 'stopCarts':
          // Échap : d'abord le fond d'antenne (et le programme reprend), sinon les jingles
          if (st?.snapshot?.bed) return act(() => post('/player/bed/stop', { resume: true }));
          return act(() => post('/player/stop_overlays'));
        case 'antenna':
          if (st?.on_air === false) return act(() => post('/antenna', { on: true }), 'Antenne lancée');
          if (confirm('Arrêter l’antenne ?')) return act(() => post('/antenna', { on: false }), 'Antenne arrêtée');
          return;
        case 'palette': paletteOpen = !paletteOpen; return;
        case 'rail': toggleRail(); return;
        case 'rundownNext': return nextItem();
        case 'guide': guideOpen = true; return;
        case 'help': helpOpen = !helpOpen; return;
        default:
          if (id.startsWith('go')) go(NAV[+id.slice(2) - 1].id);
      }
    };
    const onKey = (e) => {
      if (!ready || e.repeat) return;
      const combo = comboOf(e);
      const a = actionFor(combo);
      if (!a) return;
      // En tapant du texte, seuls les raccourcis avec Ctrl/Alt restent actifs
      if (typing(e) && !/^(Ctrl|Alt)\+/.test(combo)) return;
      e.preventDefault();
      if (a.hold) {
        if (micHeld) return;
        micHeld = e.key.toLowerCase();
        act(() => post('/mic', { open: true }));
        return;
      }
      run(a.id);
    };
    const onKeyUp = (e) => {
      if (micHeld && e.key.toLowerCase() === micHeld) {
        micHeld = null;
        act(() => post('/mic', { open: false }));
      }
    };
    window.addEventListener('keyup', onKeyUp);
    window.addEventListener('keydown', onKey);
    return () => {
      clearInterval(t);
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('keyup', onKeyUp);
    };
  });

  const st = $derived(live.status);
  const cur = $derived(st?.snapshot?.current);
  const shutdownLeft = $derived(st?.shutdown_at ? Math.max(0, Math.ceil((st.shutdown_at - clock) / 1000)) : 0);
  const cancelShutdown = () => act(() => post('/power/cancel'), 'Extinction annulée');
  const streamsOk = $derived((st?.streams || []).filter((s) => s.state === 'connecté').length);
  const streamsAll = $derived((st?.streams || []).filter((s) => s.state !== 'désactivé').length);
  const remaining = $derived(cur ? Math.max(0, (cur.item.cue_out || cur.item.duration) - cur.pos) : 0);
</script>

{#if !ready}
  <div class="login">
    <div class="login-card panel">
      <div class="brand big">
        <svg viewBox="0 0 64 64" width="46" height="46"><path d="M8 34c6 0 6-12 12-12s6 20 12 20 6-28 12-28 6 20 12 20" fill="none" stroke="var(--accent)" stroke-width="4.5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        <div>
          <div class="brand-name">Ondaria</div>
          <div class="muted small">Automate de diffusion radio</div>
        </div>
      </div>
      {#if checking}
        <p class="muted">Connexion au studio…</p>
      {:else}
        <p class="muted small">
          Vous vous connectez depuis un autre appareil : collez le lien d'accès ou le jeton créé dans
          « Accès distant » sur l'ordinateur de la radio (ou affichez-le avec <span class="mono">ondaria --token</span>).
        </p>
        <form onsubmit={(e) => { e.preventDefault(); login(); }} class="col">
          <!-- svelte-ignore a11y_autofocus -->
          <input placeholder="Lien d'accès ou jeton" bind:value={manualToken} autofocus />
          <button class="primary big" type="submit">Entrer dans le studio</button>
        </form>
        {#if session.authFailed && getToken()}<p class="chip err">Jeton invalide ou révoqué</p>{/if}
      {/if}
    </div>
  </div>
{:else}
  <div class="shell" class:mini={railMini}>
    <nav class="rail">
      <div class="brand">
        <svg viewBox="0 0 64 64" width="30" height="30"><path d="M8 34c6 0 6-12 12-12s6 20 12 20 6-28 12-28 6 20 12 20" fill="none" stroke="var(--accent)" stroke-width="5" stroke-linecap="round" stroke-linejoin="round" /></svg>
        <span class="brand-name">Ondaria</span>
        <button class="ghost icon fold" onclick={toggleRail} title={`${railMini ? 'Déplier' : 'Replier'} la barre (${keyOf('rail')})`} aria-label="Replier ou déplier la barre latérale">
          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d={railMini ? 'M9 6l6 6-6 6' : 'M15 6l-6 6 6 6'} /></svg>
        </button>
      </div>
      {#each navShown as n}
        <a href={'#/' + n.id} class="nav" class:on={route === n.id} title={`${n.label} (${keyOf('go' + n.key)})`}>
          <Icon name={n.icon} size={19} /><span>{n.label}</span>
        </a>
      {/each}
      <div class="rail-foot">
        {#if update?.available}
          <a class="update-btn" href="#/reglages?t=majs" title={`Ondaria ${update.latest} est disponible`}><Icon name="download" size={16} /> <span>Mise à jour {update.latest}</span></a>
        {/if}
        {#if featureOn('studio_clock')}<a class="ghost small palette-btn clockbtn" href="#/horloge" title="Horloge de studio plein écran"><Icon name="clock" size={15} /> <span>Horloge plein écran</span></a>{/if}
        <button class="guide-btn" onclick={() => (guideOpen = true)} title="Guide"><Icon name="eye" size={16} /> <span>Guide</span></button>
        <button class="ghost small palette-btn" onclick={() => (paletteOpen = true)} title="Commandes"><Icon name="search" size={15} /> <span>Commandes</span> <kbd>{keyOf('palette')}</kbd></button>
        <button class="ghost small palette-btn" onclick={() => (helpOpen = true)} title="Raccourcis"><Icon name="key" size={15} /> <span>Raccourcis</span> <kbd>?</kbd></button>
        <div class="tiny muted me">{session.me?.name} · {({ admin: 'Admin', programmer: 'Programmateur', host: 'Animateur', viewer: 'Lecture' })[session.me?.role]}</div>
      </div>
    </nav>

    <main>
      {#if shutdownLeft > 0}
        <div class="shutdown-bar" role="alert">
          <Icon name="power" size={16} />
          <span class="grow">Extinction de l'ordinateur dans <b class="num">{shutdownLeft} s</b></span>
          <button class="primary" onclick={cancelShutdown}>Annuler l'extinction</button>
        </div>
      {/if}
      <header class="topbar">
        <div class="row grow nowrow">
          {#if route !== 'antenne' && cur}
            <button class="ghost mini-now" onclick={() => go('antenne')}>
              <span class="dot pulse" style="color: var(--err)"></span>
              <span class="ellipsis"><b>{cur.item.title}</b> <span class="muted">{cur.item.artist}</span></span>
              <span class="num muted">-{fmtDur(remaining)}</span>
            </button>
          {:else}
            <span class="label">{st?.station?.name || ''}</span>
          {/if}
        </div>
        <div class="row chips">
          <button class="bell" class:has={badgeCount() > 0} class:crit={notes.urgent.length || notes.attention.some((a) => a.level === 'critical')}
            onclick={() => (notes.open = true)} title="Notifications" aria-label="Notifications">
            <Icon name="bell" size={16} />{#if badgeCount() > 0}<span class="count">{badgeCount()}</span>{/if}
          </button>
          <span class="chip" class:ok={live.connected} class:err={!live.connected} title="Liaison avec le moteur">
            <span class="dot"></span>{live.connected ? 'Studio' : 'Reconnexion…'}
          </span>
          {#if streamsAll > 0}
            <button class="chip" class:ok={streamsOk === streamsAll} class:warn={streamsOk > 0 && streamsOk < streamsAll} class:err={streamsOk === 0} onclick={() => go('diffusion')}>
              <Icon name="stream" size={13} /> {streamsOk}/{streamsAll} en ligne
            </button>
          {/if}
          {#if st && st.on_air === false}<span class="chip err"><Icon name="power" size={12} /> Antenne arrêtée</span>
          {:else if st?.snapshot?.paused}<span class="chip warn"><span class="dot pulse"></span> En pause</span>
          {:else if st && !st.automation}<span class="chip warn">Automate en pause</span>{/if}
          {#if st?.monitor?.enabled}
            <span class="chip monitor" class:warn={st.monitor.muted} title="Haut-parleurs de l'ordinateur de la radio. N'agit pas sur la diffusion Internet : les auditeurs entendent toujours l'antenne.">
              <button class="ghost icon" onclick={() => setMonitor({ muted: !st.monitor.muted })} title={(st.monitor.muted ? 'Rétablir le son des haut-parleurs' : 'Couper le son des haut-parleurs') + ` (${keyOf('speakers')})`}>
                <Icon name={st.monitor.muted || monitorVol === 0 ? 'mute' : 'volume'} size={15} />
              </button>
              <input type="range" min="0" max="100" value={Math.round(monitorVol * 100)} oninput={(e) => setMonitor({ volume: e.currentTarget.value / 100, muted: false })} aria-label="Volume des haut-parleurs" />
              <span class="num tiny">{st.monitor.muted ? 'muet' : Math.round(monitorVol * 100) + ' %'}</span>
            </span>
          {/if}
          <button class="chip" class:accent={listening} onclick={() => (listening = !listening)} title="Écouter l'antenne ici (avec quelques secondes de décalage)">
            🎧 {listening ? 'Écoute en cours' : 'Écouter'}{st?.listeners ? ` · ${st.listeners}` : ''}
          </button>
          {#if listening}<audio src={'/ecoute.mp3?token=' + encodeURIComponent(getToken()) + '&t=' + Date.now()} autoplay onerror={() => (listening = false)}></audio>{/if}
          <span class="num clock">{fmtTime(clock, true)}</span>
        </div>
      </header>
      {#each notes.urgent as u, i (u.text + '|' + i)}
        <div class="urgent" role="alert">
          <Icon name="warn" size={17} />
          <span class="grow small"><b>Urgent</b> · {u.text}{#if u.ids.length > 1}&nbsp;<b>×{u.ids.length}</b>{/if}</span>
          {#if u.link}<a class="btn small" href={'#/' + u.link} onclick={() => markRead(u.ids)}>Voir</a>{/if}
          <button class="small" onclick={() => markRead(u.ids)}>J’ai vu</button>
        </div>
      {/each}
      {#if savedFile.path}
        <div class="saved-bar" role="status">
          <Icon name="check" size={15} />
          <span class="grow ellipsis small">Fichier enregistré : <span class="mono">{savedFile.path}</span></span>
          <button class="small" onclick={() => act(() => post('/desktop/montrer', { path: savedFile.path }))}><Icon name="folder" size={13} /> Ouvrir le dossier</button>
          <button class="ghost icon" onclick={() => (savedFile.path = '')} aria-label="Fermer"><Icon name="x" size={13} /></button>
        </div>
      {/if}
      <section class="content" onclickcapture={revealDetail}>
        {#if route === 'antenne'}<OnAir />
        {:else if route === 'bibliotheque'}<Library />
        {:else if route === 'programmation'}<Programming />
        {:else if route === 'pub'}<Ads />
        {:else if route === 'diffusion'}<Streams />
        {:else if route === 'journal'}<Log />
        {:else if route === 'acces'}<Access />
        {:else if route === 'reglages'}<Settings />
        {:else if route === 'studio'}<Studio />
        {:else if route === 'messages'}<Messages />
        {:else if route === 'tableau'}<Dashboard />
        {:else if route === 'interventions'}<VoiceTracks />
        {:else if route === 'conducteur'}<Rundown />
        {:else if route === 'horloge'}{#if featureOn('studio_clock')}<StudioClock />{:else}<div class="page"><div class="empty">L’horloge de studio est désactivée (Réglages → Fonctions).</div></div>{/if}
        {/if}
      </section>
    </main>
  </div>
  <CueAsk />
  <Notifications />
  {#if paletteOpen}<Palette onclose={() => (paletteOpen = false)} {go} nav={navShown} openGuide={() => (guideOpen = true)} />{/if}
  {#if guideOpen}<Guide onclose={() => (guideOpen = false)} {go} />{/if}
  {#if helpOpen}<ShortcutsHelp onclose={() => (helpOpen = false)} {go} />{/if}
{/if}

{#if closeAsk}
  <div class="close-back" role="presentation">
    <div class="panel close-card">
      <h3 style="margin:0">Fermer Ondaria ?</h3>
      <p class="muted small" style="margin:0">La radio peut continuer à diffuser sans la fenêtre. Pour la retrouver, relancez simplement Ondaria.</p>
      <button class="primary big" onclick={() => { closeAsk = false; window.ondariaDesktop?.send('hide'); }}>
        <Icon name="onair" /> Laisser la radio tourner en arrière-plan
      </button>
      <button class="big danger" onclick={() => { if (confirm('Arrêter complètement la radio ? Plus rien ne sera diffusé.')) window.ondariaDesktop?.send('quit'); }}>
        <Icon name="power" /> Arrêter la radio et quitter
      </button>
      <button class="ghost" onclick={() => (closeAsk = false)}>Annuler</button>
    </div>
  </div>
{/if}

<div class="toasts">
  {#each toasts.items as t (t.id)}
    <div class="toast {t.kind}" class:sticky={t.sticky}>
      <span class="grow">{t.text}</span>
      {#if t.sticky}<button class="ghost icon" onclick={() => closeToast(t.id)} aria-label="Fermer"><Icon name="x" size={13} /></button>{/if}
    </div>
  {/each}
</div>

<style>
  .shell { display: grid; grid-template-columns: 220px 1fr; grid-template-rows: 100%; height: 100%; overflow: hidden; transition: grid-template-columns .18s ease; }
  .fold { margin-left: auto; color: var(--ink-2); opacity: .6; }
  .fold:hover { opacity: 1; }
  /* Barre repliée : icônes seules, les noms en infobulle */
  .shell.mini { grid-template-columns: 64px 1fr; }
  .shell.mini .rail { padding: 14px 8px; align-items: stretch; }
  .shell.mini .brand { flex-direction: column; gap: 8px; padding: 4px 0 14px; }
  .shell.mini .brand-name, .shell.mini .nav span, .shell.mini .rail-foot span, .shell.mini kbd, .shell.mini .me { display: none; }
  .shell.mini .fold { margin: 0; }
  .shell.mini .nav { justify-content: center; padding: 10px 0; }
  .shell.mini .nav.on::before { left: -8px; }
  .shell.mini .guide-btn, .shell.mini .palette-btn { justify-content: center; padding: 8px 0; }
  .shutdown-bar {
    display: flex; align-items: center; gap: 10px; padding: 8px 14px;
    background: rgba(232, 163, 61, .12); border-bottom: 1px solid var(--warn);
  }
  .rail {
    background: var(--bg-2); border-right: 1px solid var(--line); display: flex; flex-direction: column; padding: 14px 10px; gap: 2px;
    overflow-y: auto;
  }
  .brand { display: flex; align-items: center; gap: 10px; padding: 4px 8px 18px; }
  .brand-name { font-weight: 800; letter-spacing: -.02em; font-size: 1.2rem; }
  .brand.big .brand-name { font-size: 1.8rem; }
  .nav {
    display: flex; align-items: center; gap: 11px; padding: 9px 11px; border-radius: calc(var(--radius) * .8); color: var(--ink-2);
    text-decoration: none; font-size: .93rem; position: relative;
  }
  .nav:hover { color: var(--ink); background: var(--bg-3); }
  .nav.on { color: var(--ink); background: rgba(var(--accent-rgb), .12); }
  .nav.on::before { content: ''; position: absolute; left: -10px; top: 8px; bottom: 8px; width: 3px; border-radius: 3px; background: var(--accent); }
  .nav.on :global(svg) { color: var(--accent); }
  .update-btn { display: flex; align-items: center; gap: 8px; padding: 8px 10px; border-radius: calc(var(--radius) * .8); text-decoration: none; font-size: .85rem;
    color: var(--bg); background: var(--accent); font-weight: 650; }
  .shell.mini .update-btn { justify-content: center; padding: 8px 0; }
  .shell.mini .update-btn span { display: none; }
  .rail-foot { margin-top: auto; display: flex; flex-direction: column; gap: 8px; padding-top: 12px; }
  .palette-btn { justify-content: flex-start; color: var(--ink-2); }
  .clockbtn { display: flex; align-items: center; gap: 8px; padding: 6px 10px; text-decoration: none; border-radius: 8px; font-size: .85rem; }
  .guide-btn { justify-content: flex-start; border-color: rgba(var(--accent-rgb), .45); color: var(--accent); background: rgba(var(--accent-rgb), .08); }
  kbd { font-family: var(--mono); font-size: .68rem; border: 1px solid var(--line); border-radius: 4px; padding: 1px 4px; margin-left: auto; }
  .me { padding: 0 10px; }
  main { display: flex; flex-direction: column; min-width: 0; height: 100%; min-height: 0; overflow: hidden; }
  .monitor { gap: 4px; padding-left: 2px; }
  .monitor button { padding: 2px 4px; min-height: 0; }
  .monitor input[type='range'] { width: 80px; }
  .monitor .num { min-width: 34px; text-align: right; }
  .topbar { display: flex; align-items: center; gap: 12px; padding: 8px 18px; border-bottom: 1px solid var(--line); min-height: 50px; }
  .nowrow { min-width: 0; }
  .saved-bar { display: flex; align-items: center; gap: 10px; padding: 6px 14px; background: color-mix(in srgb, var(--ok) 12%, transparent); border-bottom: 1px solid color-mix(in srgb, var(--ok) 50%, transparent); min-width: 0; }
  .chips { flex-wrap: nowrap; overflow-x: auto; scrollbar-width: none; min-width: 0; }
  .chips > * { flex: none; }
  .mini-now { max-width: 520px; gap: 10px; }
  .clock { font-size: 1rem; color: var(--ink); letter-spacing: .04em; }
  .content { flex: 1; min-height: 0; overflow-y: auto; overflow-x: hidden; scroll-behavior: smooth; }
  .login { height: 100%; display: grid; place-items: center; padding: 20px;
    background: radial-gradient(1200px 500px at 50% -10%, rgba(var(--accent-rgb), .14), transparent 60%); }
  .login-card { width: min(440px, 100%); display: flex; flex-direction: column; gap: 14px; padding: 28px; }
  .close-back { position: fixed; inset: 0; z-index: 900; background: rgba(0,0,0,.6); display: grid; place-items: center; backdrop-filter: blur(3px); }
  .close-card { width: min(440px, 92vw); display: flex; flex-direction: column; gap: 12px; padding: 24px; }
  .close-card .big { justify-content: center; }
  .toasts { position: fixed; right: 16px; bottom: 16px; display: flex; flex-direction: column; gap: 8px; z-index: 1000; max-width: min(420px, 90vw); }
  .toast { background: var(--bg-3); border: 1px solid var(--line); border-left: 3px solid var(--ok); padding: 10px 14px; border-radius: var(--radius);
    box-shadow: 0 10px 30px rgba(0,0,0,.35); font-size: .9rem; white-space: pre-line; animation: slide .2s ease-out; }
  .toast.err { border-left-color: var(--err); }
  .toast { display: flex; gap: 8px; align-items: flex-start; }
  .toast.warn { border-left-color: var(--warn); }
  .toast.sticky { border-color: var(--warn); }
  .bell { position: relative; padding: 4px 10px; border-radius: 999px; }
  .bell.has { border-color: var(--warn); color: var(--warn); }
  .bell.crit { border-color: var(--err); color: var(--err); animation: pulse 1.2s infinite; }
  .bell .count { position: absolute; top: -6px; right: -6px; min-width: 18px; height: 18px; border-radius: 9px; background: var(--err); color: #fff; font-size: .68rem; font-weight: 700; display: grid; place-items: center; padding: 0 4px; }
  .urgent { display: flex; align-items: center; gap: 10px; padding: 8px 14px; background: color-mix(in srgb, var(--err) 18%, var(--bg)); border-bottom: 1px solid var(--err); color: var(--ink); }
  .urgent :global(svg) { color: var(--err); flex: none; }
  .toast.info { border-left-color: var(--accent); }
  @keyframes slide { from { transform: translateY(8px); opacity: 0; } }
  /* Téléphone et tablette en portrait : menu en bas de l'écran */
  @media (max-width: 900px) {
    .shell, .shell.mini { grid-template-columns: 1fr; grid-template-rows: 1fr auto; }
    .rail, .shell.mini .rail { order: 2; flex-direction: row; padding: 4px 4px calc(4px + env(safe-area-inset-bottom)); border-right: 0; border-top: 1px solid var(--line); overflow-x: auto; gap: 0; scrollbar-width: none; }
    .brand, .rail-foot { display: none; }
    .nav, .shell.mini .nav { flex-direction: column; gap: 2px; font-size: .62rem; padding: 6px 8px; min-width: 64px; text-align: center; }
    .shell.mini .nav span { display: block; }
    .nav.on::before { display: none; }
    .topbar { padding: 6px 10px; gap: 8px; }
    .clock { display: none; }
    .mini-now { max-width: 100%; }
  }
  @media (max-width: 560px) {
    .chips :global(.chip:not(.err):not(.warn):not(.accent)) { display: none; }
  }
</style>
