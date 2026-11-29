<script>
  // Guide de prise en main : s'ouvre au premier lancement, toujours accessible depuis le menu.
  // Chaque étape se coche toute seule quand c'est fait.
  import { onMount } from 'svelte';
  import { get, docs, session } from '../lib/api.svelte.js';
  import Icon from './Icon.svelte';

  let { onclose, go } = $props();
  let i = $state(0);
  let st = $state({});

  const STEPS = [
    {
      icon: 'onair', title: 'Bienvenue dans Ondaria',
      text: `Ondaria fait tourner votre radio toute seule, jour et nuit.<br><br>
        Il a deux parties : <b>le moteur</b>, qui lit vos fichiers, mixe et diffuse, et <b>cette fenêtre</b>, qui sert à le piloter.
        Fermer la fenêtre ne coupe pas la radio : Ondaria vous demande s'il doit continuer en arrière-plan.<br><br>
        Tout ce que vous réglez est <b>enregistré immédiatement</b> et archivé. Rien ne se perd, même après une coupure de courant.
        Ce guide vous accompagne pas à pas. Vous pouvez le rouvrir à tout moment avec le bouton <b>Guide</b> du menu.`,
    },
    {
      icon: 'library', title: 'Ajoutez votre musique', page: 'bibliotheque', check: (s) => s.tracks > 0,
      text: `Dans la <b>Bibliothèque</b>, cliquez sur <b>Ajouter</b> et choisissez vos dossiers : musique, jingles, pubs…<br><br>
        Ondaria <b>ne copie rien</b> : il lit vos fichiers là où ils sont, et surveille les dossiers (les nouveaux fichiers apparaissent tout seuls).
        Chaque titre est analysé en arrière-plan : volume, silences de début et de fin, forme d'onde.<br><br>
        Dès qu'il y a de la musique, <b>l'antenne démarre toute seule</b>.`,
    },
    {
      icon: 'grid', title: 'Rangez par catégories', page: 'bibliotheque', check: (s) => s.cats >= 2,
      text: `Chaque dossier reçoit une <b>catégorie</b> : Musique, Jingles, Pubs, Émissions… ou les vôtres (Hits, Nouveautés, Années 80…).<br><br>
        Le <b>type</b> de catégorie règle l'enchaînement : fondu long pour la musique, enchaînement sec pour les émissions et les pubs.
        Un dossier « Jingles » en catégorie Jingles, et les jingles s'intègrent à la rotation.`,
    },
    {
      icon: 'shuffle', title: 'La rotation et les horloges', page: 'programmation?t=rotation', check: (s) => s.clocks > 0,
      text: `<b>Programmation › Rotation</b> explique comment l'automate choisit les titres. Une <b>horloge</b> décrit le déroulé type d'une heure,
        par exemple : 1 jingle, 3 titres Musique, 1 écran pub, 3 titres Musique.<br><br>
        Une horloge « Rotation standard » est déjà prête. Les règles anti-répétition (même artiste, même titre) se règlent dans l'onglet Rotation.`,
    },
    {
      icon: 'calendar', title: 'La semaine', page: 'programmation', check: (s) => s.grid > 0, optional: true,
      text: `<b>Programmation › Semaine</b> : cliquez dans la grille pour dire quelle horloge tourne à quelle heure, par exemple « Matinale » de 6h à 10h en semaine.<br><br>
        En dehors des plages, c'est l'horloge par défaut qui tourne. <i>Facultatif</i> : une seule horloge suffit pour commencer.`,
    },
    {
      icon: 'clock', title: 'Les émissions programmées', page: 'programmation?t=sources', check: (s) => s.events > 0, optional: true,
      text: `Pour une émission enregistrée (journal, chronique, feuilleton…) :<br>
        1. <b>Sources</b> : indiquez le dossier et la règle de choix. <b>Par date</b> prend le fichier dont le nom contient la date du jour (journal_2026-12-01.mp3).
        <b>Par numéro</b> prend l'épisode suivant. On peut aussi choisir au hasard, le plus récent, toujours le même, un podcast RSS, ou des liens <b>YouTube / Facebook</b>.
        Les <b>répétitions</b> sont réglables : même fichier toute la journée, N fois, chaque fichier plusieurs fois d'affilée…<br>
        2. <b>Émissions</b> : choisissez l'heure, les jours et la source.<br><br>
        L'onglet <b>Vérification</b> vous montre ce qui manque pour les 7 prochains jours.`,
    },
    {
      icon: 'clock', title: 'L’annonce de l’heure', page: 'programmation?t=heure', optional: true,
      text: `<b>Programmation › Heure</b> : « Ma Radio, il est 14 heures ». Par défaut, une <b>voix de synthèse</b> française (libre, hors ligne) le dit pour vous.<br><br>
        Vous choisissez les minutes (heure pile, demies, quarts…), les heures, les jours, et si l'annonce se glisse <b>entre deux titres</b> ou <b>par-dessus la musique</b>.
        Vous pouvez aussi utiliser <b>vos propres enregistrements</b> : un dossier (14h.mp3, 14h30.mp3…) ou un fichier par horaire.`,
    },
    {
      icon: 'ads', title: 'La publicité', page: 'pub', check: (s) => s.campaigns > 0, optional: true,
      text: `Dans <b>Pub & spots</b>, créez une campagne : spots, dates, nombre de passages par jour, heures autorisées.
        Ajoutez un <b>écran publicitaire</b> dans vos horloges : les spots y passent automatiquement.<br><br>
        Le <b>rapport de diffusion</b> (CSV, à ouvrir dans Excel) prouve à l'annonceur que ses spots sont passés.`,
    },
    {
      icon: 'stream', title: 'Diffusez sur Internet', page: 'diffusion', check: (s) => s.streams > 0, optional: true,
      text: `Dans <b>Diffusion</b>, ajoutez votre serveur (Icecast ou Shoutcast) : adresse, port, mot de passe, format. Le bouton <b>Tester la connexion</b> vérifie tout.<br><br>
        Vos paramètres ne sont <b>jamais effacés</b>. Si Internet coupe, Ondaria se reconnecte tout seul, sans limite, et la radio continue de jouer.`,
    },
    {
      icon: 'remote', title: 'Pilotez à distance', page: 'acces', check: (s) => s.tokens > 1, optional: true,
      text: `Dans <b>Accès distant</b>, créez un accès par personne (téléphone, animateur, programmateur…) et scannez le <b>QR code</b>.
        Chacun a ses droits, et vous pouvez révoquer un accès à tout moment.<br><br>
        Depuis le téléphone, vous pouvez même <b>déposer l'émission de demain</b> directement dans le bon dossier.`,
    },
    {
      icon: 'bolt', title: 'Au quotidien', page: 'antenne',
      text: `Sur l'écran <b>Antenne</b> :<br>
        • <b>Pause</b> fige l'antenne ; <b>Suivant</b> passe au titre suivant en fondu ; <b>⏻</b> arrête complètement l'antenne (et <b>Lancer l'antenne</b> la redémarre).<br>
        • <b>Micro</b> : cliquez pour parler, ou <b>maintenez la touche M</b> (comme un talkie-walkie). La musique baisse toute seule pendant que vous parlez.<br>
        • La <b>bande</b> défile devant la tête de lecture : faites-la glisser pour regarder plus loin, et zoomez à la molette.<br>
        • Le <b>cartwall</b> lance un jingle au clic ou avec les touches <b>F1 à F12</b>.<br>
        • <b>Ctrl + K</b> ouvre la palette de commandes : une action, une page ou un titre à lancer.<br>
        • <b>?</b> affiche tous les raccourcis (N = suivant, P = pause, H = l'heure…), personnalisables dans Réglages › Raccourcis.`,
    },
  ];

  async function load() {
    const safe = (p) => p.catch(() => []);
    const [stats, cats, clocks, grid, events, campaigns, streams] = await Promise.all([
      get('/library/stats').catch(() => ({ total: 0, categories: [] })),
      safe(docs.list('categories')), safe(docs.list('clocks')), safe(docs.list('grid')),
      safe(docs.list('events')), safe(docs.list('campaigns')), safe(docs.list('streams')),
    ]);
    const tokens = session.me?.role === 'admin' ? await get('/tokens').catch(() => []) : [];
    st = {
      tracks: stats.total, cats: stats.categories.filter((c) => c.name).length, clocks: clocks.length,
      grid: grid.length, events: events.length, campaigns: campaigns.length, streams: streams.length, tokens: tokens.length,
    };
  }
  onMount(load);

  const step = $derived(STEPS[i]);
  const done = (s) => s.check && s.check(st);
  function finish() {
    localStorage.setItem('ondaria.guide.vu', '1');
    onclose();
  }
  function open(page) {
    go(page);
    localStorage.setItem('ondaria.guide.vu', '1');
    localStorage.setItem('ondaria.guide.etape', String(i));
    onclose();
  }
  onMount(() => {
    const last = +localStorage.getItem('ondaria.guide.etape');
    if (last > 0 && last < STEPS.length) i = last;
  });
</script>

<svelte:window onkeydown={(e) => { if (e.key === 'Escape') finish(); if (e.key === 'ArrowRight') i = Math.min(STEPS.length - 1, i + 1); if (e.key === 'ArrowLeft') i = Math.max(0, i - 1); }} />

<div class="back" role="presentation">
  <div class="guide panel">
    <aside>
      <div class="label" style="padding:4px 8px 10px">Prise en main</div>
      {#each STEPS as s, k}
        <button class="st" class:on={k === i} onclick={() => (i = k)}>
          <span class="mark" class:ok={done(s)}>{#if done(s)}<Icon name="check" size={12} />{:else}{k}{/if}</span>
          <span class="ellipsis">{s.title}</span>
        </button>
      {/each}
    </aside>
    <section>
      <div class="row">
        <span class="big-icon"><Icon name={step.icon} size={26} /></span>
        <div class="grow">
          <div class="label">Étape {i} sur {STEPS.length - 1}{step.optional ? ' · facultatif' : ''}</div>
          <h2>{step.title}</h2>
        </div>
        <button class="ghost icon" onclick={finish} aria-label="Fermer"><Icon name="x" /></button>
      </div>
      {#if step.check}
        <div class="chip {done(step) ? 'ok' : ''}" style="width:fit-content">{done(step) ? '✓ C’est fait' : 'Pas encore fait'}</div>
      {/if}
      <p class="text">{@html step.text}</p>
      <div class="dots">{#each STEPS as _, k}<span class:on={k === i}></span>{/each}</div>
      <div class="row foot">
        <button class="ghost" disabled={i === 0} onclick={() => i--}>← Précédent</button>
        {#if step.page}<button onclick={() => open(step.page)}><Icon name="next" size={15} /> Aller à cette page</button>{/if}
        {#if i < STEPS.length - 1}
          <button class="primary right" onclick={() => i++}>Suivant →</button>
        {:else}
          <button class="primary right" onclick={finish}><Icon name="check" size={15} /> C'est parti !</button>
        {/if}
      </div>
    </section>
  </div>
</div>

<style>
  .back { position: fixed; inset: 0; z-index: 700; background: rgba(0, 0, 0, .6); display: grid; place-items: center; padding: 14px; backdrop-filter: blur(4px); }
  .guide { width: min(940px, 100%); max-height: 92vh; display: grid; grid-template-columns: 250px 1fr; padding: 0; overflow: hidden; box-shadow: 0 40px 100px rgba(0,0,0,.6); }
  aside { background: var(--bg); border-right: 1px solid var(--line); padding: 14px 8px; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; }
  .st { border: 0; background: transparent; justify-content: flex-start; gap: 10px; padding: 8px; font-size: .88rem; color: var(--ink-2); }
  .st.on { background: rgba(var(--accent-rgb), .12); color: var(--ink); }
  .mark { width: 22px; height: 22px; border-radius: 50%; border: 1px solid var(--line); display: grid; place-items: center; font-size: .72rem; flex: none; }
  .mark.ok { background: var(--ok); border-color: var(--ok); color: var(--bg); }
  section { padding: 26px 28px; display: flex; flex-direction: column; gap: 14px; overflow-y: auto; }
  h2 { margin: 2px 0 0; font-size: 1.5rem; letter-spacing: -.02em; }
  .big-icon { width: 52px; height: 52px; border-radius: 14px; background: rgba(var(--accent-rgb), .14); color: var(--accent); display: grid; place-items: center; flex: none; }
  .text { line-height: 1.65; margin: 0; font-size: .97rem; }
  .text :global(b) { color: var(--accent); font-weight: 650; }
  .dots { display: flex; gap: 6px; margin-top: auto; }
  .dots span { width: 7px; height: 7px; border-radius: 50%; background: var(--line); transition: .2s; }
  .dots span.on { background: var(--accent); width: 22px; border-radius: 4px; }
  .foot { padding-top: 12px; border-top: 1px solid var(--line); }
  @media (max-width: 760px) { .guide { grid-template-columns: 1fr; } aside { display: none; } }
</style>
