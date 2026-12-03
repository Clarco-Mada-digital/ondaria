// Notifications : historique (lu / non lu), alertes urgentes à confirmer, et
// la liste « à vérifier maintenant » recalculée par le serveur.
import { get, post, toast } from './api.svelte.js';

export const notes = $state({
  items: [],
  unread: 0,
  /** Ce qui demande l'attention maintenant (disparaît une fois réglé) */
  attention: [],
  /** Urgences non confirmées : bandeau rouge */
  urgent: [],
  open: false,
});

/** Urgences identiques regroupées : un seul bandeau « ×3 », confirmé d'un coup. */
function group(list) {
  const out = [];
  for (const n of list) {
    const g = out.find((x) => x.text === n.text);
    if (g) { if (!g.ids.includes(n.id)) g.ids.push(n.id); } else out.push({ text: n.text, link: n.link, ids: [n.id] });
  }
  return out.slice(0, 3);
}

export async function loadNotes() {
  const r = await get('/notifications').catch(() => null);
  if (r) {
    notes.items = r.items;
    notes.unread = r.unread;
    notes.urgent = group(r.items.filter((n) => n.level === 'critical' && !n.read));
  }
}
export async function loadAttention() {
  notes.attention = (await get('/attention').catch(() => null)) || notes.attention;
}

/** Une alerte arrive en direct (WebSocket). */
export function incoming(n) {
  notes.items = [n, ...notes.items].slice(0, 300);
  if (n.level !== 'info') notes.unread++;
  if (n.level === 'critical') {
    notes.urgent = group([n, ...notes.urgent.flatMap((g) => g.ids.map((id) => ({ ...g, id })))]);
  } else if (n.level === 'warn') {
    toast(n.text, 'warn', 0); // reste affiché jusqu'à ce qu'on le ferme
  } else {
    toast(n.text, 'info', 7000);
  }
  // Fenêtre en arrière-plan : notification du système, si elle est permise
  if ((n.level !== 'info') && typeof document !== 'undefined' && document.hidden && 'Notification' in window && Notification.permission === 'granted') {
    try { new Notification(n.level === 'critical' ? 'Ondaria — urgent' : 'Ondaria — à vérifier', { body: n.text }); } catch {}
  }
  loadAttention();
}

export async function markRead(ids) {
  await post('/notifications/lu', ids ? { ids } : { all: true }).catch(() => {});
  for (const n of notes.items) if (!ids || ids.includes(n.id)) n.read = true;
  notes.urgent = ids ? notes.urgent.filter((g) => !g.ids.some((id) => ids.includes(id))) : [];
  notes.unread = notes.items.filter((n) => !n.read && n.level !== 'info').length;
}

/** Nombre à afficher sur la cloche et dans le titre de la fenêtre. */
export function badgeCount() {
  return notes.unread + notes.attention.filter((a) => a.level !== 'info' && !a.hidden).length;
}

/** Masquer un point « à vérifier » (24 h, ou définitivement), ou le réafficher (hours = 0). */
export async function hideAttention(key, hours) {
  await post('/attention/masquer', { key, hours }).catch(() => {});
  await loadAttention();
}

/** Effacer des notifications (ou tout l'historique déjà lu). */
export async function deleteNotes(ids) {
  await post('/notifications/effacer', ids ? { ids } : { read: true }).catch(() => {});
  notes.items = ids ? notes.items.filter((n) => !ids.includes(n.id)) : notes.items.filter((n) => !n.read && n.level !== 'info');
  notes.urgent = notes.urgent.filter((g) => !ids || !g.ids.some((id) => ids.includes(id)));
  notes.unread = notes.items.filter((n) => !n.read && n.level !== 'info').length;
}

export function askSystemNotifications() {
  try {
    if ('Notification' in window && Notification.permission === 'default') Notification.requestPermission();
  } catch {}
}
