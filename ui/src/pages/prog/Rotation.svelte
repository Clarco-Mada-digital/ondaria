<script>
  // La rotation : comment l'automate choisit la musique, et tous ses réglages.
  import { onMount } from 'svelte';
  import { get, put, docs, act, session } from '../../lib/api.svelte.js';
  import Icon from '../../components/Icon.svelte';

  let { goTab } = $props();
  let s = $state(null);
  let clocks = $state([]);
  let cats = $state([]);
  let stats = $state(null);
  let dirty = $state(false);
  const isAdmin = $derived(session.me?.role === 'admin');

  onMount(async () => {
    [s, clocks, cats, stats] = await Promise.all([get('/settings'), docs.list('clocks'), docs.list('categories'), get('/library/stats')]);
  });
  async function save() {
    s = await act(
      () => put('/settings', {
        artist_separation_min: s.artist_separation_min, title_separation_min: s.title_separation_min,
        default_clock: s.default_clock, fallback_category: s.fallback_category, dead_air_seconds: s.dead_air_seconds,
        crossfade: s.crossfade, automation: s.automation,
      }),
      'Rotation enregistrée',
    );
    dirty = false;
  }
  const mark = () => (dirty = true);
  const count = (n) => stats?.categories.find((c) => c.name === n)?.count || 0;
  const hours = (m) => (m >= 60 ? `${Math.floor(m / 60)} h${m % 60 ? ' ' + (m % 60) + ' min' : ''}` : `${m} min`);
</script>

<div class="how panel">
  <div class="step"><span class="n">1</span><div><b>Catégories</b><p>Chaque titre appartient à une catégorie (Musique, Hits, Jingles, Pubs…), réglée par dossier dans la <a href="#/bibliotheque">Bibliothèque</a>.</p></div></div>
  <Icon name="next" />
  <div class="step"><span class="n">2</span><div><b>Horloges</b><p>Une horloge dit dans quel ordre piocher : « 1 jingle, 3 Musique, 1 écran pub »… <button class="link" onclick={() => goTab('horloges')}>Les horloges</button></p></div></div>
  <Icon name="next" />
  <div class="step"><span class="n">3</span><div><b>Grille</b><p>La semaine dit quelle horloge tourne à quelle heure. <button class="link" onclick={() => goTab('semaine')}>La semaine</button></p></div></div>
  <Icon name="next" />
  <div class="step"><span class="n">4</span><div><b>Règles ci-dessous</b><p>Dans une catégorie, l'automate prend un titre <b>parmi les moins récemment diffusés</b>, au hasard, en respectant les séparations.</p></div></div>
</div>

{#if s}
  <div class="grid2" style="align-items:start">
    <div class="panel col">
      <h3 style="margin:0"><Icon name="shuffle" size={16} /> Règles de rotation</h3>
      <label class="field"><span>Le même artiste au plus une fois toutes les <b>{hours(s.artist_separation_min)}</b></span>
        <input type="range" min="0" max="240" step="5" bind:value={s.artist_separation_min} oninput={mark} disabled={!isAdmin} /></label>
      <label class="field"><span>Le même titre au plus une fois toutes les <b>{hours(s.title_separation_min)}</b></span>
        <input type="range" min="0" max="1440" step="15" bind:value={s.title_separation_min} oninput={mark} disabled={!isAdmin} />
        <small>Si une catégorie est trop petite pour respecter ces règles, elles sont assouplies une à une. Un titre n'est jamais mis deux fois dans la file.</small></label>
      <label class="field"><span>Fondu enchaîné entre deux titres : <b>{s.crossfade} s</b></span>
        <input type="range" min="0" max="12" step="0.5" bind:value={s.crossfade} oninput={mark} disabled={!isAdmin} /></label>
    </div>
    <div class="panel col">
      <h3 style="margin:0"><Icon name="clock" size={16} /> Hors grille et secours</h3>
      <label class="field"><span>Quand aucune plage de la semaine ne s'applique</span>
        <select bind:value={s.default_clock} onchange={mark} disabled={!isAdmin}>
          <option value={null}>Rotation libre : toute la bibliothèque</option>
          {#each clocks as c}<option value={c.id}>Horloge « {c.name} »</option>{/each}
        </select></label>
      <label class="field"><span>En cas de blanc d'antenne, jouer</span>
        <select bind:value={s.fallback_category} onchange={mark} disabled={!isAdmin}>
          <option value="">Toute la bibliothèque</option>
          {#each cats as c}<option value={c.name}>{c.name} ({count(c.name)} titres)</option>{/each}
        </select></label>
      <label class="field"><span>Après <b>{s.dead_air_seconds} s</b> de silence</span>
        <input type="range" min="3" max="60" bind:value={s.dead_air_seconds} oninput={mark} disabled={!isAdmin} /></label>
      <label class="check"><input type="checkbox" bind:checked={s.automation} onchange={mark} disabled={!isAdmin} /> Automate actif (sinon : mode assisté, vous remplissez la file vous-même)</label>
    </div>
  </div>
  {#if isAdmin}
    <div class="row" style="margin-top:var(--gap)">
      {#if dirty}<span class="chip warn">Non enregistré</span>{/if}
      <button class="primary right" disabled={!dirty} onclick={save}><Icon name="check" size={15} /> Enregistrer</button>
    </div>
  {/if}
{/if}

<style>
  .how { display: flex; align-items: center; gap: 10px; margin-bottom: var(--gap); flex-wrap: wrap; }
  .how > :global(svg) { color: var(--ink-2); flex: none; }
  .step { display: flex; gap: 10px; flex: 1; min-width: 190px; }
  .step p { margin: 2px 0 0; font-size: .82rem; color: var(--ink-2); }
  .n { width: 24px; height: 24px; border-radius: 50%; background: var(--accent); color: var(--bg); display: grid; place-items: center; font-weight: 800; font-size: .8rem; flex: none; }
  .link { background: none; border: 0; padding: 0; color: var(--accent); font-size: inherit; text-decoration: underline; cursor: pointer; }
</style>
