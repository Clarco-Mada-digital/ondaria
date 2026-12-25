<script>
  import VoicePicker from '../components/VoicePicker.svelte';
  // Messages des auditeurs : à valider, puis lus par l'animateur ou par la voix de synthèse.
  import { onMount } from 'svelte';
  import { get, put, del, post, act, toast } from '../lib/api.svelte.js';
  import { features, saveFeature, on } from '../lib/features.svelte.js';
  import Icon from '../components/Icon.svelte';
  import Modal from '../components/Modal.svelte';

  let all = $state([]);
  let tab = $state('nouveau');
  let link = $state(null);
  let meta = $state(null);
  let voiceFor = $state(null); // { m, times: [], from, until, voice, bed, t }
  const f = $derived(features.value?.messages || {});

  const TABS = [
    { id: 'nouveau', label: 'À valider', test: (m) => m.status === 'nouveau' },
    { id: 'lire', label: 'À lire', test: (m) => m.status === 'accepte' && m.mode === 'animateur' },
    { id: 'journal', label: 'Au journal', test: (m) => m.status === 'accepte' && m.mode === 'journal' },
    { id: 'voix', label: 'Programmés', test: (m) => m.status === 'accepte' && m.mode === 'voix' },
    { id: 'diffuse', label: 'Diffusés', test: (m) => m.status === 'diffuse' },
    { id: 'refuse', label: 'Refusés', test: (m) => m.status === 'refuse' },
  ];
  const shown = $derived(all.filter(TABS.find((t) => t.id === tab).test));
  const count = (id) => all.filter(TABS.find((t) => t.id === id).test).length;

  async function load() {
    all = await get('/communiques').catch(() => []);
  }
  onMount(() => {
    load();
    get('/communiques/lien').then((l) => (link = l[0] || null)).catch(() => {});
    get('/studio/meta').then((m) => (meta = m)).catch(() => {});
    const t = setInterval(load, 30000);
    return () => clearInterval(t);
  });

  async function update(m, patch, msg) {
    Object.assign(m, patch);
    await act(() => put(`/communiques/${m.id}`, m), msg);
    load();
  }
  async function remove(m) {
    if (!confirm(`Supprimer définitivement le message de ${m.name} ?`)) return;
    await act(() => del(`/communiques/${m.id}`), 'Message supprimé');
    load();
  }
  async function readOnAir(m) {
    const r = await act(() => post(`/communiques/${m.id}/lu`));
    if (r) toast(r.status === 'diffuse' ? 'Dernier passage : message diffusé ✓' : `Passage ${r.read_count}/${r.passes} noté`);
    load();
  }
  function openVoice(m) {
    const d = m.wanted || new Date().toISOString().slice(0, 10);
    voiceFor = { m, times: ['07:15', '12:15', '18:15'].slice(0, Math.min(3, m.passes || 1)), from: d, until: d, voice: { voice: '', speaker: null, speed: 1, pause: 0.3 }, bed: m.kind === 'Avis de décès' ? 'synth:douce' : '', t: '' };
  }
  async function doVoice() {
    const v = voiceFor;
    await put(`/communiques/${v.m.id}`, v.m).catch(() => {}); // le texte corrigé avant validation
    const r = await act(() => post(`/communiques/${v.m.id}/voix`, { times: v.times, from: v.from, until: v.until, voice: v.voice, bed: v.bed }), 'Fabriqué et programmé ✓');
    if (r) { voiceFor = null; load(); }
  }
  const when = (at) => at.slice(8, 10) + '/' + at.slice(5, 7) + ' ' + at.slice(11, 16);
  const days = (v) => { if (!v.from || !v.until) return 1; return Math.max(1, Math.round((new Date(v.until) - new Date(v.from)) / 86400000) + 1); };
</script>

<div class="page">
  <div class="page-head">
    <div><h1>Messages des auditeurs</h1><p>Communiqués, annonces, dédicaces, avis… envoyés depuis un téléphone. Rien ne passe à l’antenne sans votre validation.</p></div>
  </div>

  <div class="panel row wrap linkbar">
    {#if link}
      <div class="qr">{@html link.qr}</div>
      <div class="grow" style="min-width:220px">
        <b>Formulaire pour les auditeurs</b>
        <div class="mono small"><a href={link.url} target="_blank" rel="noopener">{link.url}</a></div>
        <div class="tiny muted">À partager (réseaux sociaux, affiche avec le QR code). Joignable depuis Internet seulement si une adresse publique est configurée (Accès distant).</div>
      </div>
    {/if}
    <label class="check"><input type="checkbox" checked={f.open} onchange={(e) => saveFeature('messages', { ...f, open: e.currentTarget.checked }, e.currentTarget.checked ? 'Formulaire ouvert' : 'Formulaire fermé')} /> Formulaire ouvert</label>
  </div>

  <div class="tabs">
    {#each TABS.filter((t) => t.id !== 'journal' || on('bulletin') || count('journal')) as t}<button class:on={tab === t.id} onclick={() => (tab = t.id)}>{t.label}{#if count(t.id)} <span class="badge">{count(t.id)}</span>{/if}</button>{/each}
  </div>

  <div class="list">
    {#each shown as m (m.id)}
      <div class="panel msg" class:deces={m.kind === 'Avis de décès'}>
        <div class="row wrap">
          <span class="chip">{m.kind}</span>
          <b>{m.name}</b>
          {#if m.contact}<span class="small muted">· {m.contact}</span>{/if}
          <span class="tiny muted right">reçu le {when(m.at)}</span>
        </div>
        {#if tab === 'nouveau'}
          <textarea rows="4" bind:value={m.text}></textarea>
        {:else}
          <div class="text" class:big={tab === 'lire'}>{m.text}</div>
        {/if}
        <div class="row wrap small">
          <span>{m.passes} passage(s){m.wanted ? ` · souhaité le ${m.wanted.split('-').reverse().join('/')}` : ''}</span>
          {#if m.price}
            <span class="chip" class:ok={m.paid}>{m.price} {f.currency || ''}</span>
            <label class="check tiny"><input type="checkbox" checked={m.paid} onchange={(e) => update(m, { paid: e.currentTarget.checked }, e.currentTarget.checked ? 'Marqué payé' : 'Marqué non payé')} /> payé</label>
          {/if}
          {#if m.pay_method}
            <span class="chip" class:warn={!m.paid} class:ok={m.paid} title="Comparez avec le SMS reçu sur le téléphone de la radio avant de cocher « payé »">
              {m.paid ? '✓' : '⏳'} {m.pay_method}{m.pay_from ? ` · ${m.pay_from}` : ''} · réf. <b class="num" style="user-select:all">{m.pay_ref}</b>
            </span>
          {:else if m.price && !m.paid}
            <span class="tiny muted">paiement à la radio</span>
          {/if}
          {#if tab === 'lire' || tab === 'journal'}<span class="muted">lu {m.read_count}/{m.passes}</span>{/if}
        </div>
        <div class="row wrap">
          {#if tab === 'nouveau'}
            <button onclick={() => update(m, { status: 'accepte', mode: 'animateur' }, 'Accepté : il apparaît dans « À lire »')}><Icon name="mic" size={14} /> Lu par l’animateur</button>
            {#if on('bulletin')}<button onclick={() => update(m, { status: 'accepte', mode: 'journal' }, 'Accepté : il sera lu dans le prochain journal parlé')}><Icon name="clock" size={14} /> Lire dans le journal parlé</button>{/if}
            <button class="primary" onclick={() => openVoice(m)}><Icon name="sparkle" size={14} /> Voix de synthèse et programmation…</button>
            <button class="ghost right" onclick={() => update(m, { status: 'refuse' }, 'Message refusé')}>Refuser</button>
          {:else if tab === 'lire'}
            <button class="primary" onclick={() => readOnAir(m)}><Icon name="check" size={14} /> Lu à l’antenne</button>
            <button class="ghost" onclick={() => update(m, { status: 'nouveau', mode: '' })}>Remettre à valider</button>
          {:else if tab === 'journal'}
            <span class="small muted grow">{m.wanted ? 'Lu dans les journaux parlés à partir de la date souhaitée' : 'Lu dans les prochains journaux parlés'}, jusqu’au nombre de passages demandé.</span>
            <button class="ghost" onclick={() => update(m, { status: 'nouveau', mode: '' })}>Remettre à valider</button>
          {:else if tab === 'voix'}
            <span class="small muted grow">Programmé : voir l’automatisation « Communiqué · {m.name} ».</span>
            <button class="ghost" onclick={() => update(m, { status: 'diffuse' }, 'Classé comme diffusé')}>Classer diffusé</button>
          {:else if tab === 'refuse'}
            <button class="ghost" onclick={() => update(m, { status: 'nouveau' })}>Remettre à valider</button>
          {/if}
          <button class="ghost icon danger" title="Supprimer" onclick={() => remove(m)}><Icon name="trash" size={14} /></button>
        </div>
      </div>
    {:else}
      <div class="empty">Aucun message ici.</div>
    {/each}
  </div>
</div>

{#if voiceFor}
  <Modal title={`Voix de synthèse · ${voiceFor.m.kind} de ${voiceFor.m.name}`} onclose={() => (voiceFor = null)} width={520}>
    <div class="small muted">Le texte est lu par la voix de synthèse (création du Studio), puis diffusé aux heures choisies, après le titre en cours.</div>
    <div class="field"><span>Heures de passage</span>
      <div class="row wrap" style="gap:6px">
        {#each voiceFor.times as t, i}<span class="chip accent mono">{t}<button class="ghost icon" style="padding:0 2px" onclick={() => (voiceFor.times = voiceFor.times.filter((_, k) => k !== i))}>✕</button></span>{/each}
        <input type="time" bind:value={voiceFor.t} style="width:110px" />
        <button class="small" onclick={() => { if (voiceFor.t && !voiceFor.times.includes(voiceFor.t)) voiceFor.times = [...voiceFor.times, voiceFor.t].sort(); }}>Ajouter</button>
      </div></div>
    <div class="grid2">
      <label class="field"><span>Du</span><input type="date" bind:value={voiceFor.from} /></label>
      <label class="field"><span>Au</span><input type="date" bind:value={voiceFor.until} /></label>
      <VoicePicker bind:v={voiceFor.voice} voices={meta?.voices || []} defaultVoice={meta?.default_voice} />
      <label class="field"><span>Fond musical</span><select bind:value={voiceFor.bed}><option value="">Aucun</option>{#each meta?.styles || [] as st}<option value={'synth:' + st.id}>{st.label}</option>{/each}</select></label>
    </div>
    <div class="small">{voiceFor.times.length} heure(s) × {days(voiceFor)} jour(s) = <b>{voiceFor.times.length * days(voiceFor)} passage(s)</b> (demandés : {voiceFor.m.passes})</div>
    <div class="row">
      <button class="ghost" onclick={() => (voiceFor = null)}>Annuler</button>
      <button class="primary right" disabled={!voiceFor.times.length} onclick={doVoice}><Icon name="check" size={14} /> Fabriquer et programmer</button>
    </div>
  </Modal>
{/if}

<style>
  .linkbar { gap: 16px; align-items: center; margin-bottom: 12px; }
  .qr { width: 96px; height: 96px; background: #fff; border-radius: 8px; padding: 4px; flex: none; }
  .qr :global(svg) { width: 100%; height: 100%; }
  .list { display: flex; flex-direction: column; gap: 10px; }
  .msg { display: flex; flex-direction: column; gap: 8px; }
  .msg.deces { border-left: 3px solid var(--ink-2); }
  .text { white-space: pre-wrap; line-height: 1.5; }
  .text.big { font-size: 1.15rem; line-height: 1.6; }
  .badge { background: var(--accent); color: var(--bg); border-radius: 9px; padding: 0 6px; font-size: .72rem; font-weight: 700; }
  textarea { width: 100%; }
</style>
