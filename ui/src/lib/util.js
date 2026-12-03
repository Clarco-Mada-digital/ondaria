export function fmtDur(s, withHours = false) {
  if (s == null || !isFinite(s)) return '–:––';
  const neg = s < 0;
  s = Math.abs(Math.round(s));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const sec = s % 60;
  const p = (n) => String(n).padStart(2, '0');
  const out = h > 0 || withHours ? `${h}:${p(m)}:${p(sec)}` : `${m}:${p(sec)}`;
  return (neg ? '-' : '') + out;
}

export function fmtTime(ms, secs = false) {
  const d = new Date(ms);
  if (ms == null || isNaN(d.getTime())) return '–:––';
  const p = (n) => String(n).padStart(2, '0');
  return `${p(d.getHours())}:${p(d.getMinutes())}${secs ? ':' + p(d.getSeconds()) : ''}`;
}

export function fmtBytes(b) {
  if (!b) return '0 o';
  const u = ['o', 'Ko', 'Mo', 'Go', 'To'];
  const i = Math.min(u.length - 1, Math.floor(Math.log(b) / Math.log(1024)));
  return (b / Math.pow(1024, i)).toFixed(i ? 1 : 0) + ' ' + u[i];
}

export function since(ms) {
  if (!ms) return '';
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return `${Math.round(s)} s`;
  if (s < 3600) return `${Math.round(s / 60)} min`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min`;
  return `${Math.floor(s / 86400)} j`;
}

export const DAYS = ['Lun', 'Mar', 'Mer', 'Jeu', 'Ven', 'Sam', 'Dim'];
export const DAYS_LONG = ['Lundi', 'Mardi', 'Mercredi', 'Jeudi', 'Vendredi', 'Samedi', 'Dimanche'];

/** Heures d'une automatisation pour un jour (0 = lundi) : propres au jour si « heures selon le jour ». */
export const timesOn = (e, d) => (e.day_times && Object.keys(e.day_times).length ? e.day_times[d] || [] : e.times);

export const KIND_LABEL = {
  music: 'Musique',
  jingle: 'Jingle',
  spot: 'Pub',
  show: 'Émission',
  voice: 'Voix',
  other: 'Autre',
};

export const KIND_COLOR = {
  music: 'var(--accent)',
  jingle: '#5fb7a5',
  spot: '#d0574f',
  show: '#8f7ad8',
  voice: '#c9a96e',
  other: 'var(--ink-2)',
};

export function today() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

export function basename(p = '') {
  return p.split(/[\\/]/).pop();
}

export function clone(o) {
  return JSON.parse(JSON.stringify(o));
}

export function minToHHMM(m) {
  const p = (n) => String(n).padStart(2, '0');
  return `${p(Math.floor(m / 60))}:${p(m % 60)}`;
}
export function hhmmToMin(s) {
  const [h, m] = (s || '0:0').split(':').map(Number);
  return (h || 0) * 60 + (m || 0);
}

export const PALETTE = ['#e8a33d', '#d0574f', '#5fb7a5', '#8f7ad8', '#5c9ee8', '#9be15d', '#ff7aa2', '#c9a96e', '#3fd2e0', '#f0d264'];

/** Catégorie donnée automatiquement selon le type (même règle que le serveur). */
const AUTO_CAT = { music: 'Musique', jingle: 'Jingles', spot: 'Pubs', show: 'Émissions', voice: 'Voix & annonces', other: 'Divers' };
export function autoCategory(cats, kind) {
  return (cats || []).find((c) => c.kind === kind)?.name || AUTO_CAT[kind] || 'Divers';
}

/** L'interface tourne-t-elle sur l'ordinateur de la radio ? (« ouvrir le dossier » n'a de sens que là) */
export const onRadioComputer = () =>
  typeof window !== 'undefined' && (!!window.ondariaDesktop || ['localhost', '127.0.0.1', '[::1]'].includes(location.hostname));

/** Dernier dossier choisi pour garder des copies de fichiers téléchargés */
export const saveDir = {
  get: () => { try { return localStorage.getItem('ondaria.saveDir') || ''; } catch { return ''; } },
  set: (d) => { try { localStorage.setItem('ondaria.saveDir', d); } catch {} },
};
