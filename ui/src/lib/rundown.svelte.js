// Conducteur en direct : partagé entre la page Antenne et la page Conducteur,
// et mémorisé (changer de page ou recharger ne perd pas le direct).
const KEY = 'ondaria.conducteur.direct';
const load = () => { try { return JSON.parse(localStorage.getItem(KEY) || 'null'); } catch { return null; } };

export const rd = $state({
  /** { rundown, idx, itemStart, showStart } ou null */
  live: load(),
});

function persist() {
  try { localStorage.setItem(KEY, JSON.stringify(rd.live)); } catch {}
}

export function startRundown(rundown) {
  const now = Date.now();
  rd.live = { rundown: JSON.parse(JSON.stringify(rundown)), idx: 0, itemStart: now, showStart: now };
  persist();
}
export function nextItem() {
  if (!rd.live) return;
  if (rd.live.idx < rd.live.rundown.items.length - 1) { rd.live.idx++; rd.live.itemStart = Date.now(); persist(); }
  else stopRundown();
}
export function prevItem() {
  if (!rd.live || rd.live.idx === 0) return;
  rd.live.idx--; rd.live.itemStart = Date.now(); persist();
}
export function stopRundown() {
  rd.live = null;
  persist();
}

export const KINDS = { rubrique: 'Rubrique', titre: 'Titre', jingle: 'Jingle', pub: 'Pub', intervention: 'Intervention', invite: 'Invité', note: 'Note' };
export const mmss = (s) => `${s < 0 ? '-' : ''}${Math.floor(Math.abs(s) / 60)}:${String(Math.floor(Math.abs(s) % 60)).padStart(2, '0')}`;
