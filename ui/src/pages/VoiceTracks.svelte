<script>
  // Interventions préparées (fonction optionnelle) : enregistrer ses interventions
  // à l'avance, hors antenne, puis les diffuser dans l'ordre comme en direct.
  import { onMount } from 'svelte';
  import { get, post, act, toast, getToken, session } from '../lib/api.svelte.js';
  import { preview } from '../lib/cue.svelte.js';
  import Icon from '../components/Icon.svelte';

  let series = $state([]);
  let cur = $state('Matinale');
  let name = $state('');
  let st = $state({ recording: false, seconds: 0, level: 0 });
  let poll;
  let audioSrc = $state('');
  let audioEl = $state(null);
  const isLocal = $derived(session.me?.id === 'local');
  const current = $derived(series.find((s) => s.name === cur));

  async function load() {
    series = await get('/interventions').catch(() => []);
    if (series.length && !series.some((s) => s.name === cur)) cur = series[0].name;
  }
  onMount(() => { load(); return () => clearInterval(poll); });

  async function start() {
    const ok = await act(() => post('/interventions/enregistrer', { series: cur, name }));
    if (ok === undefined) return;
    st = { recording: true, seconds: 0, level: 0 };
    clearInterval(poll);
    poll = setInterval(async () => {
      st = await get('/interventions/etat').catch(() => st);
      if (!st.recording) {
        clearInterval(poll);
        if (st.error) toast(st.error, 'err', 6000);
        else { toast('Intervention enregistrée ✓'); name = ''; }
        load();
      }
    }, 150);
  }
  const stop = () => post('/interventions/stop');
  function onKey(e) {
    // Barre d'espace : démarrer / arrêter (hors champ de saisie)
    if (e.code === 'Space' && !['INPUT', 'TEXTAREA', 'SELECT'].includes(document.activeElement?.tagName)) {
      e.preventDefault();
      st.recording ? stop() : start();
    }
  }
  async function listen(t) {
    const where = await preview(t.path);
    if (where !== 'browser') { audioSrc = ''; return; }
    audioSrc = `/api/studio/fichier?path=${encodeURIComponent(t.path)}&token=${encodeURIComponent(getToken())}`;
    setTimeout(() => audioEl?.play().catch(() => {}), 50);
  }
  async function remove(t) {
    if (!confirm(`Supprimer « ${t.name} » ?`)) return;
    await act(() => post('/interventions/supprimer', { path: t.path }), 'Supprimée');
    load();
  }
  async function makeSource() {
    const r = await act(() => post('/interventions/source', { series: cur }), `Source « Interventions · ${cur} » créée : placez-la dans une horloge ou une automatisation`);
    if (r) location.hash = '#/programmation?t=sources';
  }
  const mmss = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  const newSeries = () => { const n = prompt('Nom de la série (ex. « Matinale du lundi »)'); if (n) { cur = n.trim(); } };
</script>

<svelte:window onkeydown={onKey} />

<div class="page">
  <div class="page-head">
    <div><h1>Interventions préparées</h1><p>Enregistrez vos interventions à l’avance, sans passer à l’antenne. Elles sont numérotées dans l’ordre, puis diffusées entre les titres comme un direct.</p></div>
  </div>

  <div class="grid2" style="align-items:start">
    <div class="panel col">
      <div class="row wrap">
        <label class="field grow"><span>Série</span>
          <select bind:value={cur}>
            {#each series as s}<option value={s.name}>{s.name} ({s.takes.length})</option>{/each}
            {#if !series.some((s) => s.name === cur)}<option value={cur}>{cur} (nouvelle)</option>{/if}
          </select></label>
        <button class="small" style="align-self:flex-end" onclick={newSeries}><Icon name="plus" size={13} /> Nouvelle série</button>
      </div>
      <label class="field"><span>Titre de l’intervention <small>(facultatif)</small></span><input bind:value={name} placeholder="ex. Ouverture, présentation du titre suivant…" disabled={st.recording} /></label>

      {#if !isLocal}
        <div class="chip warn" style="white-space:normal">L’enregistrement utilise le micro de l’ordinateur de la radio. Depuis un autre appareil, vous pouvez réécouter et organiser vos interventions.</div>
      {/if}
      <button class="rec" class:on={st.recording} onclick={() => (st.recording ? stop() : start())} disabled={!isLocal}>
        <span class="dot"></span>{st.recording ? 'Arrêter' : 'Enregistrer'}
        <span class="num">{mmss(st.seconds || 0)}</span>
      </button>
      <div class="meter"><div style="width:{Math.min(100, (st.level || 0) * 120)}%" class:hot={st.level > 0.85}></div></div>
      <small class="muted">Barre d’espace : démarrer / arrêter. Le micro de l’antenne doit être fermé : cet enregistrement ne passe jamais à l’antenne.</small>
    </div>

    <div class="panel col">
      <div class="row"><h3 class="grow" style="margin:0">{cur}</h3>
        <button class="small" onclick={makeSource} disabled={!current?.takes.length}><Icon name="calendar" size={13} /> Diffuser cette série dans l’ordre…</button></div>
      {#each current?.takes || [] as t (t.path)}
        <div class="take">
          <span class="grow ellipsis">{t.name}</span>
          <span class="num tiny muted">{mmss(t.seconds)}</span>
          <button class="ghost icon" title="Réécouter" onclick={() => listen(t)}><Icon name="play" size={13} /></button>
          <button class="ghost icon" title="Passer juste après le titre en cours" onclick={() => act(() => post('/player/play', { path: t.path, mode: 'next' }), 'Passera après le titre en cours')}><Icon name="next" size={13} /></button>
          <button class="ghost icon danger" title="Supprimer" onclick={() => remove(t)}><Icon name="trash" size={13} /></button>
        </div>
      {:else}
        <div class="empty small">Aucune intervention dans cette série.</div>
      {/each}
      {#if audioSrc}<audio bind:this={audioEl} src={audioSrc} controls style="width:100%"></audio>{/if}
      <small class="muted">« Diffuser dans l’ordre » crée une source « Par numéro » : placez-la dans une horloge (entre deux titres) ou une automatisation. Chaque passage prend l’intervention suivante.</small>
    </div>
  </div>
</div>

<style>
  .rec { justify-content: center; gap: 12px; font-size: 1.3rem; font-weight: 700; padding: 22px; border-radius: 16px; }
  .rec .dot { width: 16px; height: 16px; border-radius: 50%; background: var(--err); }
  .rec.on { background: color-mix(in srgb, var(--err) 25%, var(--bg-3)); border-color: var(--err); }
  .rec.on .dot { animation: pulse 1s infinite; }
  .meter { height: 10px; border-radius: 5px; background: var(--bg-3); overflow: hidden; }
  .meter div { height: 100%; background: var(--ok); transition: width .08s; }
  .meter div.hot { background: var(--err); }
  .take { display: flex; gap: 8px; align-items: center; padding: 6px 4px; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
</style>
