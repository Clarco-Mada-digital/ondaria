<script>
  // Menu déroulant : s'ouvre sous le bouton (ou au-dessus s'il manque de place),
  // jamais coupé par une zone qui défile. Se ferme au clic dehors, Échap ou défilement.
  let { trigger, children, align = 'left', width = 240, btnClass = 'small', title = '', disabled = false } = $props();
  let open = $state(false);
  let btn;
  let pos = $state('');

  function place() {
    const r = btn.getBoundingClientRect();
    const w = Math.min(width, innerWidth - 16);
    let x = align === 'right' ? r.right - w : r.left;
    x = Math.max(8, Math.min(x, innerWidth - w - 8));
    const below = innerHeight - r.bottom - 12;
    const up = below < 260 && r.top > below;
    const maxH = Math.max(160, (up ? r.top : below) - 12);
    pos = `left:${x}px;width:${w}px;max-height:${maxH}px;` + (up ? `bottom:${innerHeight - r.top + 4}px` : `top:${r.bottom + 4}px`);
  }
  function toggle(e) {
    e.stopPropagation();
    if (open) { open = false; return; }
    place();
    open = true;
  }
  export function close() {
    open = false;
  }
  $effect(() => {
    if (!open) return;
    const out = () => (open = false);
    const key = (e) => { if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); open = false; } };
    const scroll = (e) => { if (!e.target?.closest?.('.dd')) open = false; };
    setTimeout(() => window.addEventListener('click', out), 0);
    window.addEventListener('keydown', key, true);
    window.addEventListener('scroll', scroll, true);
    window.addEventListener('resize', out);
    return () => {
      window.removeEventListener('click', out);
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('scroll', scroll, true);
      window.removeEventListener('resize', out);
    };
  });
</script>

<button bind:this={btn} class={btnClass} class:open {title} {disabled} onclick={toggle} aria-haspopup="menu" aria-expanded={open}>{@render trigger()}</button>
{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div class="dd" role="menu" tabindex="-1" style={pos} onclick={(e) => e.stopPropagation()}>
    {@render children(close)}
  </div>
{/if}

<style>
  .dd { position: fixed; z-index: 200; overflow: auto; background: var(--bg-2); border: 1px solid var(--line); border-radius: var(--radius);
    box-shadow: 0 12px 40px rgba(0, 0, 0, .45); padding: 6px; display: flex; flex-direction: column; gap: 2px; }
  button.open { border-color: var(--accent); }
  .dd :global(.dd-item) { justify-content: flex-start; gap: 8px; border: 0; background: transparent; padding: 7px 10px; border-radius: 6px; text-align: left; white-space: nowrap; width: 100%; }
  .dd :global(.dd-item:hover), .dd :global(.dd-item.on) { background: rgba(var(--accent-rgb), .12); }
  .dd :global(.dd-item.on) { color: var(--accent); }
  .dd :global(.dd-item.danger) { color: var(--err); }
  .dd :global(.dd-sep) { height: 1px; background: var(--line); margin: 4px 2px; }
  .dd :global(.dd-label) { font-size: .7rem; text-transform: uppercase; letter-spacing: .06em; color: var(--ink-2); padding: 6px 10px 2px; }
</style>
