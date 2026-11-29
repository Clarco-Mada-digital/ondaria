<script>
  let { title = '', onclose, children, width = 620, footer } = $props();
  function key(e) {
    if (e.key === 'Escape') onclose?.();
  }
</script>

<svelte:window onkeydown={key} />
<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose?.()}>
  <div class="modal panel" style="width:min({width}px, 96vw)" role="dialog" aria-label={title}>
    <div class="row head">
      <h3 class="grow">{title}</h3>
      <button class="ghost icon" onclick={onclose} aria-label="Fermer">✕</button>
    </div>
    <div class="body">{@render children?.()}</div>
    {#if footer}<div class="row foot">{@render footer()}</div>{/if}
  </div>
</div>

<style>
  .backdrop { position: fixed; inset: 0; background: rgba(0, 0, 0, .55); display: grid; place-items: center; z-index: 500; padding: 12px;
    backdrop-filter: blur(3px); animation: fade .12s ease-out; }
  .modal { max-height: 90vh; display: flex; flex-direction: column; box-shadow: 0 30px 80px rgba(0, 0, 0, .5); }
  .head h3 { margin: 0; font-size: 1.05rem; }
  .body { overflow: auto; margin-top: 12px; display: flex; flex-direction: column; gap: 12px; }
  .foot { justify-content: flex-end; margin-top: 14px; padding-top: 12px; border-top: 1px solid var(--line); }
  @keyframes fade { from { opacity: 0; } }
</style>
