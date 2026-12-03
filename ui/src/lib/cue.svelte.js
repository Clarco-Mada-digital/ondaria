// Pré-écoute : où faire entendre un essai (voix, création, fond musical…) sans
// que les auditeurs l'entendent.
//  - depuis un autre appareil (téléphone, autre PC) : sur cet appareil, aucun risque ;
//  - sur l'ordinateur de la radio : sur la carte de pré-écoute si elle est sûre,
//    sinon on prévient d'abord (la carte de l'antenne pourrait le diffuser).
import { get, post, session } from './api.svelte.js';

export const cue = $state({
  /** État renvoyé par le serveur (/preecoute) */
  info: null,
  /** Question en cours : { reason, resolve } */
  ask: null,
  /** Lecture sur la carte de pré-écoute : { label, path, pos, duration } */
  playing: null,
});

let allowedThisSession = false;
let poll;

export const isLocal = () => session.me?.id === 'local';

export async function refreshCue() {
  cue.info = await get('/preecoute').catch(() => null);
  return cue.info;
}

/** Faut-il demander avant d'écouter ici ? */
function ask(reason) {
  return new Promise((resolve) => (cue.ask = { reason, resolve }));
}
export function answer(choice, remember) {
  if (choice === 'browser' && remember) allowedThisSession = true;
  cue.ask?.resolve(choice);
  cue.ask = null;
}

function watch() {
  clearInterval(poll);
  poll = setInterval(async () => {
    const i = await refreshCue();
    const s = i?.state;
    if (!s?.playing) { clearInterval(poll); cue.playing = null; return; }
    if (cue.playing) { cue.playing.pos = s.pos; cue.playing.duration = s.duration; }
  }, 400);
}

/**
 * Prépare l'écoute d'un fichier. Retourne :
 *  - 'cue'     : il joue sur la carte de pré-écoute (rien à faire de plus) ;
 *  - 'browser' : à jouer ici, dans la page ;
 *  - 'cancel'  : l'utilisateur a renoncé.
 */
export async function preview(path) {
  if (!isLocal()) return 'browser';
  const i = await refreshCue();
  if (!i) return 'browser';
  if (i.safe && i.cue) {
    try {
      await post('/preecoute/jouer', { path });
      cue.playing = { label: i.cue_label, path, pos: 0, duration: i.state?.duration || 0 };
      watch();
      return 'cue';
    } catch (e) {
      return (await ask(`La carte de pré-écoute « ${i.cue_label} » ne répond pas (${e.message}). Si vous écoutez ici, le son sortira sur la carte de l'ordinateur.`)) ;
    }
  }
  if (i.safe || allowedThisSession) return 'browser';
  return ask(i.reason);
}

export async function stopCue() {
  clearInterval(poll);
  cue.playing = null;
  await post('/preecoute/stop').catch(() => {});
}
