<script>
  // Avant d'écouter un essai sur l'ordinateur de la radio, quand il risque de
  // passer à l'antenne ; et la petite barre de pré-écoute en cours.
  import { cue, answer, stopCue } from '../lib/cue.svelte.js';
  import { fmtDur } from '../lib/util.js';
  import Modal from './Modal.svelte';
  import Icon from './Icon.svelte';

  let remember = $state(false);
  const oneCard = $derived((cue.info?.cards || 0) < 2);
</script>

{#if cue.ask}
  <Modal title="Vos auditeurs pourraient entendre cet essai" onclose={() => answer('cancel')} width={520}>
    <div class="warnbox">
      <Icon name="warn" size={22} />
      <div>
        <p style="margin:0">{cue.ask.reason}.</p>
        {#if cue.info?.local_output}
          <p class="small" style="margin:6px 0 0">Antenne sur : <b>{cue.info.air_label}</b>. Ce qui sort sur cette carte part vers l'émetteur FM ou la console, si elle y est branchée.</p>
        {/if}
      </div>
    </div>
    <p class="small muted" style="margin:0">
      La diffusion Internet n'est <b>jamais</b> concernée : vos essais n'entrent pas dans le son de l'antenne. Seule la carte son de l'ordinateur pourrait les faire entendre.
    </p>
    <p class="small" style="margin:0">
      {#if oneCard}
        <b>Solution :</b> branchez un casque USB ou une petite carte son USB, peu coûteuse, puis choisissez-la comme <b>carte de pré-écoute</b> dans Réglages → Son.
      {:else}
        <b>Solution :</b> choisissez une autre carte son (casque, carte USB…) comme <b>carte de pré-écoute</b> dans Réglages → Son.
      {/if}
    </p>
    <label class="check small"><input type="checkbox" bind:checked={remember} /> Ne plus me le demander jusqu'à la fermeture</label>
    <div class="row wrap">
      <button class="ghost" onclick={() => answer('cancel')}>Annuler</button>
      <a class="btn right" href="#/reglages?t=audio" onclick={() => answer('cancel')}><Icon name="settings" size={14} /> Choisir une carte de pré-écoute</a>
      <button class="danger" onclick={() => answer('browser', remember)}>Écouter quand même ici</button>
    </div>
  </Modal>
{/if}

{#if cue.playing}
  <div class="cuebar panel" role="status">
    <span class="dot pulse"></span>
    <div class="grow" style="min-width:0">
      <div class="small ellipsis"><b>Pré-écoute</b> sur {cue.playing.label}</div>
      <div class="tiny muted num">{fmtDur(cue.playing.pos)} / {fmtDur(cue.playing.duration)} · les auditeurs n'entendent pas</div>
    </div>
    <button class="small" onclick={stopCue}><Icon name="stop" size={13} /> Arrêter</button>
  </div>
{/if}

<style>
  .warnbox { display: flex; gap: 12px; align-items: flex-start; padding: 12px; border-radius: var(--radius); background: color-mix(in srgb, var(--warn) 12%, transparent); border: 1px solid var(--warn); color: var(--ink); }
  .warnbox :global(svg) { color: var(--warn); flex: none; }
  .cuebar { position: fixed; left: 50%; transform: translateX(-50%); bottom: 18px; z-index: 60; display: flex; align-items: center; gap: 10px; padding: 8px 12px; width: min(440px, 92vw);
    box-shadow: 0 10px 30px rgba(0,0,0,.4); border-color: var(--ok); }
  .cuebar .dot { width: 9px; height: 9px; border-radius: 50%; background: var(--ok); flex: none; }
</style>
