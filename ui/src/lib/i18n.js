// Langue de l'interface. L'interface est écrite en français ; en malgache, les
// textes affichés sont remplacés au fur et à mesure d'après la liste « mg.js ».
// Le choix est propre à chaque appareil (chacun sa langue dans l'équipe).
import { MG } from './mg.js';

const KEY = 'ondaria.langue';
export const LANGS = [['fr', 'Français'], ['mg', 'Malagasy']];

export function lang() {
  try { return localStorage.getItem(KEY) === 'mg' ? 'mg' : 'fr'; } catch { return 'fr'; }
}
export function setLang(l) {
  try { localStorage.setItem(KEY, l); } catch {}
  location.reload(); // l'interface repart dans la bonne langue
}

const norm = (s) => s.replace(/’/g, "'").replace(/\s+/g, ' ').trim();

export function makeTranslator(list) {
  const dict = new Map();
  for (const l of list.split('\n')) {
    const i = l.indexOf('|');
    if (i > 0) dict.set(norm(l.slice(0, i)), l.slice(i + 1).trim());
  }
  // un bout de texte : tel quel, puis sans les chiffres et signes autour (« 3 titres », « Durée : »)
  const part = (s) => {
    const k = norm(s);
    if (dict.has(k)) return dict.get(k);
    const m = k.match(/^([^\p{L}(]*)(.+?)([^\p{L})]*)$/u);
    if (m && (m[1] || m[3]) && dict.has(m[2])) return m[1] + dict.get(m[2]) + m[3];
    return null;
  };
  /** Texte traduit, ou `null` s'il n'y a rien à changer. */
  return (text) => {
    const whole = part(text);
    let out = whole;
    if (out === null) {
      // « Vitesse : 1.2 », « 12 titres · 3 manquants » : morceau par morceau
      const bits = text.split(/( · | ?: )/);
      if (bits.length < 2) return null;
      let hit = false;
      out = bits.map((b, i) => {
        const t = i % 2 || !b.trim() ? null : part(b);
        if (t === null) return b;
        hit = true;
        return (b.match(/^\s*/)[0] + t + b.match(/\s*$/)[0]);
      }).join('');
      return hit ? out : null;
    }
    // les espaces du bord séparent le texte de ses voisins
    return text.match(/^\s*/)[0] + out + text.match(/\s*$/)[0];
  };
}

// Noms de titres, d'artistes, de fichiers, textes saisis : jamais traduits
const RAW = '.ellipsis, .title, .artist, .mono, .reply, .text, textarea, code, pre, kbd, script, style, [data-brut]';
const ATTRS = ['title', 'placeholder', 'aria-label'];

export function startTranslation() {
  if (lang() !== 'mg') return;
  document.documentElement.lang = 'mg';
  const tr = makeTranslator(MG);
  const done = new WeakMap(); // ce que nous avons écrit nous-mêmes

  const text = (n) => {
    const v = n.nodeValue;
    if (!v || done.get(n) === v || !/\p{L}{2}/u.test(v)) return;
    const el = n.parentElement;
    if (!el || el.closest(RAW)) return;
    // sans « value », la valeur d'un choix EST son texte : ne pas y toucher
    if (el.tagName === 'OPTION' && !el.hasAttribute('value')) return;
    const t = tr(v);
    if (t !== null && t !== v) { done.set(n, t); n.nodeValue = t; }
  };
  const attrs = (el) => {
    if (el.closest('[data-brut]')) return;
    for (const a of ATTRS) {
      const v = el.getAttribute(a);
      const t = v && tr(v);
      if (t && t !== v) el.setAttribute(a, t);
    }
  };
  const walk = (root) => {
    if (root.nodeType === 3) return text(root);
    if (root.nodeType !== 1) return;
    attrs(root);
    const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    while (w.nextNode()) w.currentNode.nodeType === 3 ? text(w.currentNode) : attrs(w.currentNode);
  };
  new MutationObserver((list) => {
    for (const m of list) {
      if (m.type === 'characterData') text(m.target);
      else if (m.type === 'attributes') attrs(m.target);
      else m.addedNodes.forEach(walk);
    }
  }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ATTRS });
  walk(document.body);
  const ask = window.confirm.bind(window);
  window.confirm = (m) => ask(tr(m) ?? m);
}
