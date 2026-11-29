<script>
  import Modal from './Modal.svelte';
  import { ACTIONS, keyOf } from '../lib/shortcuts.svelte.js';
  let { onclose, go } = $props();
  const groups = [...new Set(ACTIONS.map((a) => a.group))];
</script>

<Modal title="Raccourcis clavier" {onclose} width={640}>
  <div class="grid">
    {#each groups as g}
      <div class="col" style="gap:4px">
        <div class="label">{g}</div>
        {#each ACTIONS.filter((a) => a.group === g) as a}
          <div class="row line"><span class="grow small">{a.label}</span><kbd>{keyOf(a.id) || '—'}</kbd></div>
        {/each}
        {#if g === 'Cartwall'}<div class="row line"><span class="grow small">Lancer un jingle</span><kbd>F1 … F12</kbd></div>{/if}
      </div>
    {/each}
  </div>
  <div class="row">
    <span class="tiny muted grow">Les raccourcis sans Ctrl/Alt sont ignorés pendant que vous tapez du texte.</span>
    <button onclick={() => { go('reglages?t=raccourcis'); onclose(); }}>Personnaliser</button>
  </div>
</Modal>

<style>
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(260px, 1fr)); gap: 18px; }
  .line { padding: 5px 0; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  kbd { font-family: var(--mono); font-size: .75rem; border: 1px solid var(--line); border-bottom-width: 2px; border-radius: 5px; padding: 2px 7px; background: var(--bg); white-space: nowrap; }
</style>
