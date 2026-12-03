// Fonctions optionnelles activées (Réglages → Fonctions). Rien n'est actif par défaut.
import { get, put, act } from './api.svelte.js';

export const features = $state({ value: {} });

export async function loadFeatures() {
  const s = await get('/settings').catch(() => null);
  if (s) features.value = s.features || {};
  return features.value;
}

/** Une fonction est-elle activée ? (« logger », « replay »…) */
export function on(key) {
  const v = features.value?.[key];
  return v === true || (v && typeof v === 'object' && v.enabled === true);
}

/** Enregistre une partie des réglages d'une fonction. */
export async function saveFeature(key, value, okText) {
  const s = await act(() => put('/settings', { features: { [key]: value } }), okText);
  if (s) features.value = s.features || {};
  return s;
}
