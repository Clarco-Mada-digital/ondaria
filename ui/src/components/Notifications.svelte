<script>
  // Panneau des notifications : ce qui demande l'attention maintenant, puis l'historique.
  import { notes, markRead, loadNotes, loadAttention, hideAttention, deleteNotes } from '../lib/notify.svelte.js';
  import Icon from './Icon.svelte';

  let filter = $state('important'); // 'important' | 'tout'
  const LEVEL = { critical: ['Urgent', 'err'], warn: ['À vérifier', 'warn'], info: ['Info', ''] };
  let showHidden = $state(false);
  const visibleAtt = $derived(notes.attention.filter((a) => !a.hidden));
  const hiddenAtt = $derived(notes.attention.filter((a) => a.hidden));
  const shown = $derived(notes.items.filter((n) => filter === 'tout' || n.level !== 'info'));
  const when = (at) => {
    const d = new Date(at);
    const today = new Date().toDateString() === d.toDateString();
    return today ? at.slice(11, 16) : `${at.slice(8, 10)}/${at.slice(5, 7)} ${at.slice(11, 16)}`;
  };
  function go(link, ids) {
    if (ids) markRead(ids);
    if (link) location.hash = '#/' + link;
    notes.open = false;
  }
  $effect(() => { if (notes.open) { loadNotes(); loadAttention(); } });
</script>

{#if notes.open}
  <div class="back" role="presentation" onclick={() => (notes.open = false)}></div>
  <aside class="panel drawer" aria-label="Notifications">
    <div class="row">
      <h3 class="grow" style="margin:0"><Icon name="bell" size={17} /> Notifications</h3>
      <button class="ghost icon" onclick={() => (notes.open = false)} aria-label="Fermer"><Icon name="x" size={15} /></button>
    </div>

    <div class="label">À vérifier maintenant</div>
    {#each visibleAtt as a, i (a.key + '|' + i)}
      <div class="att {a.level}">
        <button class="attmain" onclick={() => go(a.link)}>
          <span class="lv">{LEVEL[a.level][0]}</span>
          <span class="grow txt">{a.text}</span>
          <Icon name="next" size={13} />
        </button>
        <div class="row attacts">
          <button class="small ghost" onclick={() => hideAttention(a.key, 24)} title="Le masquer jusqu’à demain">Masquer 24 h</button>
          <button class="small ghost" onclick={() => hideAttention(a.key, 87600)} title="Ne plus le compter (il revient s’il change)">Ne plus afficher</button>
        </div>
      </div>
    {:else}
      <div class="ok small"><Icon name="check" size={14} /> Rien à signaler.</div>
    {/each}
    {#if hiddenAtt.length}
      <button class="small ghost" style="width:fit-content" onclick={() => (showHidden = !showHidden)}>{showHidden ? 'Cacher' : 'Voir'} les {hiddenAtt.length} point(s) masqué(s)</button>
      {#if showHidden}
        {#each hiddenAtt as a, i (a.key + '|' + i)}
          <div class="row small muted"><span class="grow txt">{a.text}</span><button class="small ghost" onclick={() => hideAttention(a.key, 0)}>Réafficher</button></div>
        {/each}
      {/if}
    {/if}

    <div class="row" style="margin-top:6px">
      <div class="label grow" style="margin:0">Historique</div>
      <div class="seg">
        <button class:on={filter === 'important'} onclick={() => (filter = 'important')}>Importantes</button>
        <button class:on={filter === 'tout'} onclick={() => (filter = 'tout')}>Tout</button>
      </div>
      {#if notes.unread}<button class="small ghost" onclick={() => markRead()}>Tout marquer lu</button>{/if}
      <button class="small ghost" onclick={() => confirm('Effacer toutes les notifications déjà lues ?') && deleteNotes()} title="Effacer l’historique déjà lu"><Icon name="trash" size={13} /></button>
    </div>
    <div class="list">
      {#each shown as n (n.id)}
        <div class="item" class:unread={!n.read && n.level !== 'info'}>
          <span class="dot {LEVEL[n.level]?.[1]}"></span>
          <div class="grow" style="min-width:0">
            <div class="small txt">{n.text}</div>
            <div class="tiny muted">{when(n.at)} · {LEVEL[n.level]?.[0]}</div>
          </div>
          {#if n.link}<button class="small ghost" onclick={() => go(n.link, [n.id])}>Voir</button>{/if}
          {#if !n.read && n.level !== 'info'}<button class="small ghost" title="Marquer comme lu" onclick={() => markRead([n.id])}><Icon name="check" size={13} /></button>{/if}
          <button class="small ghost" title="Effacer" onclick={() => deleteNotes([n.id])}><Icon name="x" size={13} /></button>
        </div>
      {:else}
        <div class="empty small">Aucune notification.</div>
      {/each}
    </div>
  </aside>
{/if}

<style>
  .back { position: fixed; inset: 0; z-index: 400; background: rgba(0,0,0,.25); }
  .drawer { position: fixed; top: 0; right: 0; bottom: 0; width: min(440px, 100vw); z-index: 401; display: flex; flex-direction: column; gap: 8px;
    border-radius: 0; border-width: 0 0 0 1px; box-shadow: -20px 0 50px rgba(0,0,0,.4); overflow: hidden; }
  .att { display: flex; flex-direction: column; gap: 2px; border-left: 3px solid var(--line); border-radius: 6px; padding: 4px; }
  .attmain { display: flex; gap: 8px; align-items: center; justify-content: flex-start; text-align: left; white-space: normal; padding: 6px; border: 0; background: transparent; width: 100%; }
  .attacts { justify-content: flex-end; gap: 2px; }
  .att.critical { border-left-color: var(--err); background: color-mix(in srgb, var(--err) 10%, transparent); }
  .att.warn { border-left-color: var(--warn); background: color-mix(in srgb, var(--warn) 8%, transparent); }
  .att .lv { font-size: .7rem; font-weight: 700; text-transform: uppercase; flex: none; width: 70px; }
  .att.critical .lv { color: var(--err); }
  .att.warn .lv { color: var(--warn); }
  .txt { white-space: pre-line; overflow-wrap: anywhere; }
  .ok { display: flex; gap: 8px; align-items: center; color: var(--ok); padding: 6px 2px; }
  .list { flex: 1; overflow-y: auto; display: flex; flex-direction: column; gap: 2px; min-height: 0; }
  .item { display: flex; gap: 8px; align-items: flex-start; padding: 7px 4px; border-bottom: 1px solid color-mix(in srgb, var(--line) 50%, transparent); }
  .item.unread { background: rgba(var(--accent-rgb), .06); }
  .item .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--line); margin-top: 6px; flex: none; }
  .dot.err { background: var(--err); }
  .dot.warn { background: var(--warn); }
</style>
