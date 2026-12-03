// Raccourcis clavier : valeurs par défaut, personnalisation (enregistrée avec
// l'apparence, donc elle suit l'utilisateur), et détection des touches.
import { appearance } from './theme.svelte.js';

export const ACTIONS = [
  { id: 'next', label: 'Passer au titre suivant', def: 'N', group: 'Antenne' },
  { id: 'pause', label: 'Pause / reprise', def: 'P', group: 'Antenne' },
  { id: 'micHold', label: 'Micro tant que la touche est enfoncée', def: 'M', group: 'Micro', hold: true },
  { id: 'micToggle', label: 'Ouvrir / fermer le micro', def: 'Shift+M', group: 'Micro' },
  { id: 'speakers', label: 'Couper / rétablir le son des haut-parleurs (pas la diffusion)', def: 'V', group: 'Antenne' },
  { id: 'hour', label: 'Annoncer l’heure maintenant', def: 'H', group: 'Antenne' },
  { id: 'rundownNext', label: 'Conducteur : rubrique suivante', def: 'Ctrl+ArrowRight', group: 'Antenne' },
  { id: 'stopCarts', label: 'Arrêter le fond d’antenne (le programme reprend) ou les jingles', def: 'Escape', group: 'Cartwall' },
  { id: 'antenna', label: 'Arrêter / lancer l’antenne', def: 'Ctrl+Shift+X', group: 'Antenne' },
  { id: 'palette', label: 'Palette de commandes', def: 'Ctrl+K', group: 'Navigation' },
  { id: 'rail', label: 'Replier / déplier la barre latérale', def: 'Ctrl+B', group: 'Navigation' },
  { id: 'guide', label: 'Ouvrir le guide', def: 'G', group: 'Navigation' },
  { id: 'help', label: 'Afficher les raccourcis', def: 'Shift+?', group: 'Navigation' },
  { id: 'go1', label: 'Page Antenne', def: 'Alt+1', group: 'Navigation' },
  { id: 'go2', label: 'Page Bibliothèque', def: 'Alt+2', group: 'Navigation' },
  { id: 'go3', label: 'Page Programmation', def: 'Alt+3', group: 'Navigation' },
  { id: 'go4', label: 'Page Pub & spots', def: 'Alt+4', group: 'Navigation' },
  { id: 'go5', label: 'Page Diffusion', def: 'Alt+5', group: 'Navigation' },
  { id: 'go6', label: 'Page Journal', def: 'Alt+6', group: 'Navigation' },
  { id: 'go7', label: 'Page Accès distant', def: 'Alt+7', group: 'Navigation' },
  { id: 'go8', label: 'Page Réglages', def: 'Alt+8', group: 'Navigation' },
  { id: 'go9', label: 'Page Studio voix', def: 'Alt+9', group: 'Navigation' },
];

/** Touche → texte lisible : « Ctrl+Shift+K », « F3 », « Espace »… */
export function comboOf(e) {
  const k = e.key;
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(k)) return '';
  let key = k.length === 1 ? k.toUpperCase() : k;
  if (k === ' ') key = 'Espace';
  // Alt+chiffre : on se fie au code physique (les claviers AZERTY donnent « & é " »…)
  if (e.altKey && /^Digit\d$/.test(e.code)) key = e.code.slice(5);
  if (/^Key[A-Z]$/.test(e.code) && (e.ctrlKey || e.altKey || e.metaKey)) key = e.code.slice(3);
  const mods = [];
  if (e.ctrlKey || e.metaKey) mods.push('Ctrl');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey && (k.length > 1 || mods.length || /[A-Z]/i.test(k) || k === '?')) mods.push('Shift');
  return [...mods, key].join('+');
}

export function keyOf(id) {
  const custom = appearance.value.shortcuts?.[id];
  if (custom !== undefined) return custom;
  return ACTIONS.find((a) => a.id === id)?.def || '';
}

export function actionFor(combo) {
  if (!combo) return null;
  return ACTIONS.find((a) => keyOf(a.id) && keyOf(a.id).toLowerCase() === combo.toLowerCase()) || null;
}

/** Faut-il ignorer les raccourcis simples (on tape du texte) ? */
export function typing(e) {
  const t = e.target;
  return t && (['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName) || t.isContentEditable);
}
