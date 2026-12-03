<script>
  import Week from './prog/Week.svelte';
  import Events from './prog/Events.svelte';
  import Sources from './prog/Sources.svelte';
  import Clocks from './prog/Clocks.svelte';
  import Forecast from './prog/Forecast.svelte';
  import Rotation from './prog/Rotation.svelte';
  import TimeAnnounce from './prog/TimeAnnounce.svelte';
  import Icon from '../components/Icon.svelte';

  const TABS = [
    { id: 'semaine', label: 'Semaine', icon: 'calendar', desc: 'La grille : quelle horloge musicale tourne à quel moment.' },
    { id: 'emissions', label: 'Automatisations', icon: 'clock', desc: 'Les rendez-vous à heure fixe : ouverture et fermeture de l’antenne, journal, chronique, émission enregistrée…' },
    { id: 'sources', label: 'Sources', icon: 'folder', desc: 'Les dossiers intelligents : par date dans le nom du fichier, par numéro d’épisode, au hasard, podcast RSS…' },
    { id: 'rotation', label: 'Rotation', icon: 'shuffle', desc: 'Comment l’automate choisit la musique : catégories → horloges → grille, et les règles anti-répétition.' },
    { id: 'heure', label: 'Heure', icon: 'clock', desc: 'L’annonce de l’heure : voix de synthèse par défaut, ou vos propres enregistrements.' },
    { id: 'horloges', label: 'Horloges', icon: 'wave', desc: 'Le format d’une heure type : jingle, 3 titres, écran pub…' },
    { id: 'verification', label: 'Vérification', icon: 'check', desc: 'Simulation des prochains jours : ce qui va passer, et ce qui manque.' },
  ];
  import { onMount } from 'svelte';
  const fromHash = () => new URLSearchParams(location.hash.split('?')[1] || '').get('t');
  // (un onglet inconnu — vieux lien, faute de frappe — ne doit pas tout faire planter)
  const valid = (t) => (TABS.some((x) => x.id === t) ? t : 'semaine');
  let tab = $state(valid(fromHash()));
  onMount(() => {
    const h = () => { const t = fromHash(); if (t) tab = valid(t); };
    window.addEventListener('hashchange', h);
    return () => window.removeEventListener('hashchange', h);
  });
  const cur = $derived(TABS.find((t) => t.id === tab) || TABS[0]);
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Programmation</h1><p>{cur.desc}</p></div>
  </div>
  <div class="tabs">
    {#each TABS as t}<button class:on={tab === t.id} onclick={() => (tab = t.id)}><Icon name={t.icon} size={15} /> {t.label}</button>{/each}
  </div>
  {#if tab === 'semaine'}<Week />
  {:else if tab === 'emissions'}<Events />
  {:else if tab === 'sources'}<Sources />
  {:else if tab === 'rotation'}<Rotation goTab={(t) => (tab = t)} />
  {:else if tab === 'heure'}<TimeAnnounce />
  {:else if tab === 'horloges'}<Clocks />
  {:else}<Forecast />{/if}
</div>
