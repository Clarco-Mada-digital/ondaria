// Accès à l'API + état en direct (WebSocket) + notifications.

const KEY = 'ondaria.token';

export function getToken() {
  return localStorage.getItem(KEY) || '';
}
export function setToken(t) {
  if (t) localStorage.setItem(KEY, t);
  else localStorage.removeItem(KEY);
}

class Session {
  me = $state(null);
  authFailed = $state(false);
}
export const session = new Session();

export async function api(path, { method = 'GET', body, raw = false } = {}) {
  const headers = { Authorization: 'Bearer ' + getToken() };
  let payload;
  if (body instanceof FormData) payload = body;
  else if (body !== undefined) {
    headers['Content-Type'] = 'application/json';
    payload = JSON.stringify(body);
  }
  const r = await fetch('/api' + path, { method, headers, body: payload });
  if (r.status === 401) {
    session.authFailed = true;
    throw new Error('Accès refusé : jeton invalide');
  }
  if (raw) return r;
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || r.statusText);
  return j;
}

export const get = (p) => api(p);
export const post = (p, body = {}) => api(p, { method: 'POST', body });
export const put = (p, body) => api(p, { method: 'PUT', body });
export const patch = (p, body) => api(p, { method: 'PATCH', body });
export const del = (p) => api(p, { method: 'DELETE' });

/** Collections versionnées côté serveur */
export const docs = {
  list: (kind) => get(`/c/${kind}`),
  save: (kind, obj) => (obj.id ? put(`/c/${kind}/${obj.id}`, obj) : post(`/c/${kind}`, obj)),
  remove: (kind, id) => del(`/c/${kind}/${id}`),
};

/** Téléchargement authentifié (rapports, sauvegardes) */
export async function download(path, fallbackName) {
  const r = await api(path, { raw: true });
  if (!r.ok) throw new Error('Téléchargement impossible');
  const cd = r.headers.get('content-disposition') || '';
  const m = cd.match(/filename="([^"]+)"/);
  const blob = await r.blob();
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = m ? m[1] : fallbackName;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 4000);
}

// ---------------------------------------------------------------- Direct

class Live {
  status = $state.raw(null);
  connected = $state(false);
  /** décalage horloge serveur - horloge locale (ms) */
  offset = 0;
  receivedAt = 0;
}
export const live = new Live();

let ws;
let retry;
export function connectLive() {
  clearTimeout(retry);
  if (ws) ws.close();
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  ws = new WebSocket(`${proto}://${location.host}/api/ws?token=${encodeURIComponent(getToken())}`);
  ws.onopen = () => (live.connected = true);
  ws.onmessage = (e) => {
    const m = JSON.parse(e.data);
    if (m.type === 'status') {
      const now = Date.now();
      live.offset = m.data.snapshot.at - now;
      live.receivedAt = now;
      live.status = m.data;
    } else if (m.type === 'notice') {
      toast(m.data.text, 'info', 7000);
    }
  };
  ws.onclose = () => {
    live.connected = false;
    retry = setTimeout(connectLive, 2000);
  };
}

/** Heure serveur estimée (ms) */
export const serverNow = () => Date.now() + live.offset;

// ---------------------------------------------------------------- Notifications

class Toasts {
  items = $state([]);
}
export const toasts = new Toasts();
let tid = 0;
export function toast(text, kind = 'ok', ms = 3500) {
  const id = ++tid;
  toasts.items = [...toasts.items, { id, text, kind }];
  setTimeout(() => (toasts.items = toasts.items.filter((t) => t.id !== id)), ms);
}

/** Exécute une action et affiche le résultat */
export async function act(fn, okText) {
  try {
    const r = await fn();
    if (okText) toast(okText);
    return r;
  } catch (e) {
    toast(e.message || String(e), 'err', 6000);
    throw e;
  }
}
