<script>
  // Réglages → Fonctions : tout ce qu'Ondaria sait faire en plus, désactivé par
  // défaut. Chacun active ce qui lui sert, et règle chaque fonction ici.
  import { onMount } from 'svelte';
  import { features, loadFeatures, saveFeature } from '../lib/features.svelte.js';
  import { session, get, post, act } from '../lib/api.svelte.js';
  import Icon from './Icon.svelte';
  import FilePicker from './FilePicker.svelte';

  const isAdmin = $derived(session.me?.role === 'admin');
  let picking = $state(null);
  let draft = $state({});

  // Chaque fonction : où elle apparaît une fois activée
  const GROUPS = [
    {
      title: 'Antenne et archives',
      items: [
        { key: 'logger', icon: 'mic', title: 'Enregistreur d’antenne', desc: 'Tout ce qui passe à l’antenne est enregistré, un fichier MP3 par heure, gardé le nombre de jours choisi. Preuve de diffusion pour les annonceurs, réécoute, réclamations.', where: 'Journal → Enregistrements' },
        { key: 'replay', icon: 'history', title: 'Rediffusion des directs', desc: 'Nouvelle action « Enregistrer l’antenne » dans les automatisations : le direct est enregistré avec sa date, puis une source « Par date » le rediffuse quand vous voulez.', where: 'Programmation → Automatisations' },
      ],
    },
    {
      title: 'À distance',
      items: [
        { key: 'telegram', icon: 'remote', title: 'Pilotage par Telegram', desc: 'Le bot qui vous envoie les alertes devient une télécommande : /etat, /verifier, /suivant, /pause, /annonce <texte> (dit à l’antenne par la voix de synthèse)… Seules les conversations autorisées sont écoutées.', where: 'dans Telegram, en écrivant à votre bot' },
      ],
    },
  ];

  onMount(async () => {
    await loadFeatures();
    draft = JSON.parse(JSON.stringify(features.value));
  });
  const isOn = (k) => { const v = draft[k]; return v === true || (v && v.enabled === true); };
  async function toggle(k, on) {
    const cur = draft[k];
    const val = cur && typeof cur === 'object' ? { ...cur, enabled: on } : on;
    draft[k] = val;
    await saveFeature(k, val, on ? 'Fonction activée' : 'Fonction désactivée');
  }
  async function saveSub(k) {
    await saveFeature(k, draft[k], 'Réglage enregistré');
  }
  let tgCmd = $state('/etat');
  let tgReply = $state('');
  async function tgTry() {
    const r = await act(() => post('/telegram/essai', { text: tgCmd }));
    tgReply = r?.reply || '';
  }
  let botOk = $state(false);
  onMount(() => get('/settings').then((s) => (botOk = !!(s.alerts?.telegram_bot_token && s.alerts?.telegram_chat_id))).catch(() => {}));
  const mb = (kbps) => Math.round((kbps * 1000 / 8) * 3600 / 1e6);
</script>

<div class="col">
  <div class="panel small muted intro">
    <Icon name="sparkle" size={16} />
    <span>Ondaria sait faire beaucoup plus que l’essentiel. <b>Rien n’est activé d’office</b> : activez ce qui vous sert, chaque fonction se règle ici et apparaît à l’endroit indiqué.</span>
  </div>

  {#each GROUPS as g}
    <div class="label">{g.title}</div>
    {#each g.items as f}
      <div class="panel feat" class:on={isOn(f.key)}>
        <div class="row" style="align-items:flex-start">
          <span class="ico"><Icon name={f.icon} size={18} /></span>
          <div class="grow" style="min-width:0">
            <b>{f.title}</b>
            <div class="small muted">{f.desc}</div>
            <div class="tiny" style="margin-top:4px">{isOn(f.key) ? '✓ Activée' : 'Une fois activée'} : <i>{f.where}</i></div>
          </div>
          <label class="switch-l"><input type="checkbox" checked={isOn(f.key)} disabled={!isAdmin} onchange={(e) => toggle(f.key, e.currentTarget.checked)} /></label>
        </div>

        {#if isOn(f.key) && f.key === 'telegram' && draft.telegram}
          <div class="sub col">
            {#if !botOk}
              <div class="chip warn" style="white-space:normal">Configurez d’abord le bot dans <a href="#/reglages?t=alertes">Réglages → Alertes</a> (jeton du bot et numéro de conversation).</div>
            {/if}
            <label class="check"><input type="checkbox" bind:checked={draft.telegram.actions} onchange={() => saveSub('telegram')} />
              Autoriser les commandes qui agissent sur l’antenne (suivant, pause, annonce, heure). Sinon : consultation seulement.</label>
            <label class="field"><span>Autres conversations autorisées <small>(en plus de celle des alertes ; numéros séparés par des virgules)</small></span>
              <input class="mono small" value={(draft.telegram.chats || []).join(', ')} placeholder="ex. 123456789, -100987654321"
                onchange={(e) => { draft.telegram.chats = e.currentTarget.value.split(',').map((x) => x.trim()).filter(Boolean); saveSub('telegram'); }} />
              <small>Quelqu’un d’autre écrit au bot ? Il reçoit son numéro de conversation, à ajouter ici si vous l’autorisez.</small></label>
            <div class="field"><span>Essayer une commande ici</span>
              <div class="row"><input class="grow mono small" bind:value={tgCmd} onkeydown={(e) => e.key === 'Enter' && tgTry()} /><button class="small" onclick={tgTry}>Essayer</button></div>
              {#if tgReply}<pre class="reply">{tgReply}</pre>{/if}</div>
          </div>
        {/if}
        {#if isOn(f.key) && f.key === 'logger' && draft.logger}
          <div class="sub grid2">
            <label class="field"><span>Garder {draft.logger.keep_days} jours</span>
              <input type="range" min="1" max="365" bind:value={draft.logger.keep_days} onchange={() => saveSub('logger')} />
              <small>Environ {mb(draft.logger.bitrate) * 24 * draft.logger.keep_days / 1000 | 0} Go au total ({mb(draft.logger.bitrate)} Mo par heure).</small></label>
            <label class="field"><span>Qualité : {draft.logger.bitrate} kb/s</span>
              <select bind:value={draft.logger.bitrate} onchange={() => saveSub('logger')}>
                <option value={32}>32 kb/s — voix, très léger</option>
                <option value={64}>64 kb/s — bon compromis</option>
                <option value={128}>128 kb/s — qualité musique</option>
              </select></label>
            <div class="field" style="grid-column:1/-1"><span>Dossier</span>
              <div class="row"><input class="grow mono small" value={draft.logger.folder} readonly placeholder="dans les données d’Ondaria (enregistrements)" />
                <button class="small" onclick={() => (picking = 'logger')}>Choisir</button>
                {#if draft.logger.folder}<button class="small ghost" onclick={() => { draft.logger.folder = ''; saveSub('logger'); }}>✕</button>{/if}</div>
              <small>Un disque externe ou un second disque est une bonne idée pour une longue durée.</small></div>
          </div>
        {/if}
      </div>
    {/each}
  {/each}
</div>

{#if picking === 'logger'}<FilePicker mode="dir" onclose={() => (picking = null)} onpick={(p) => { draft.logger.folder = p; picking = null; saveSub('logger'); }} />{/if}

<style>
  .intro { display: flex; gap: 10px; align-items: center; }
  .feat { display: flex; flex-direction: column; gap: 10px; }
  .feat.on { border-color: color-mix(in srgb, var(--accent) 60%, var(--line)); }
  .ico { width: 34px; height: 34px; border-radius: 9px; display: grid; place-items: center; background: var(--bg-3); flex: none; }
  .feat.on .ico { background: rgba(var(--accent-rgb), .15); color: var(--accent); }
  .reply { white-space: pre-wrap; font-family: var(--mono); font-size: .8rem; background: var(--bg); border: 1px solid var(--line); border-radius: 8px; padding: 8px 10px; margin: 6px 0 0; }
  .sub { padding: 10px 0 0 44px; border-top: 1px solid var(--line); }
  @media (max-width: 600px) { .sub { padding-left: 0; } }
</style>
