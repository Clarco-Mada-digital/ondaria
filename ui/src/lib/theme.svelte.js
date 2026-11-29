// Thèmes et apparence. L'apparence est enregistrée côté serveur (elle vous suit
// sur tous vos appareils) et en local (affichage instantané au démarrage).

export const THEMES = {
  ambre: {
    name: 'Encre & Ambre',
    desc: 'Le studio de nuit, chaleureux. Thème par défaut.',
    bg: '#14110d', bg2: '#1c1813', bg3: '#26211a', line: '#3a3227', ink: '#f3e9d8', ink2: '#a89a85', accent: '#e8a33d', tape: '#221d16', dark: true,
  },
  minuit: {
    name: 'Minuit',
    desc: 'Bleu nuit profond, cyan électrique.',
    bg: '#0a0f1d', bg2: '#111a2e', bg3: '#18233d', line: '#263457', ink: '#e4ebff', ink2: '#8d9bc0', accent: '#4fc3ff', tape: '#0f172a', dark: true,
  },
  vinyle: {
    name: 'Vinyle',
    desc: 'Bois sombre, crème et rouge étiquette.',
    bg: '#191110', bg2: '#231816', bg3: '#2e201d', line: '#46302b', ink: '#f6e6d6', ink2: '#b39b8a', accent: '#e2513b', tape: '#201513', dark: true,
  },
  neon: {
    name: 'Néon',
    desc: 'Rose et cyan, ambiance club.',
    bg: '#0c0616', bg2: '#150b26', bg3: '#1f1236', line: '#35215a', ink: '#f6ecff', ink2: '#a691c7', accent: '#ff3fa4', accent2: '#3ff2ff', tape: '#12091f', dark: true,
  },
  foret: {
    name: 'Forêt',
    desc: 'Vert sous-bois, lumière tilleul.',
    bg: '#0d130f', bg2: '#141d17', bg3: '#1c2820', line: '#2b3c30', ink: '#e4f0e6', ink2: '#93a898', accent: '#9be15d', tape: '#111a14', dark: true,
  },
  studio: {
    name: 'Studio',
    desc: 'Gris neutre professionnel, orange signal.',
    bg: '#161719', bg2: '#1e2023', bg3: '#272a2e', line: '#373b41', ink: '#ececed', ink2: '#9a9ea6', accent: '#ff6b35', tape: '#1b1d20', dark: true,
  },
  papier: {
    name: 'Papier',
    desc: 'Clair, encre et cuivre. Idéal en plein jour.',
    bg: '#f3eee4', bg2: '#fbf7f0', bg3: '#ebe4d6', line: '#d8cdb9', ink: '#221c14', ink2: '#6f6556', accent: '#c25f1a', tape: '#e9e1d2', dark: false,
  },
  contraste: {
    name: 'Contraste élevé',
    desc: 'Lisibilité maximale.',
    bg: '#000000', bg2: '#0b0b0b', bg3: '#161616', line: '#5a5a5a', ink: '#ffffff', ink2: '#d0d0d0', accent: '#ffd400', tape: '#0a0a0a', dark: true,
  },
};

export const FONTS = {
  humaniste: { name: 'Humaniste', css: 'ui-sans-serif, system-ui, "Segoe UI", Roboto, Ubuntu, Cantarell, "Noto Sans", sans-serif' },
  geometrique: { name: 'Géométrique', css: '"Avenir Next", Avenir, Montserrat, "Century Gothic", "Futura", ui-sans-serif, system-ui, sans-serif' },
  editoriale: { name: 'Éditoriale', css: '"Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Georgia, serif' },
  technique: { name: 'Technique', css: 'ui-monospace, "Cascadia Code", "JetBrains Mono", "SF Mono", Menlo, Consolas, monospace' },
};

export const DEFAULT_APPEARANCE = {
  theme: 'ambre',
  accent: '',
  font: 'humaniste',
  scale: 100,
  radius: 10,
  density: 'confort',
  grain: true,
  animations: true,
  tapeZoom: 10,
  waveforms: true,
  tapeStyle: 'bande',
  bigClock: true,
};

class Appearance {
  value = $state({ ...DEFAULT_APPEARANCE, ...(JSON.parse(localStorage.getItem('ondaria.appearance') || '{}')) });
}
export const appearance = new Appearance();

function hexToRgb(h) {
  const m = h.replace('#', '').match(/.{2}/g);
  if (!m) return [0, 0, 0];
  return m.map((x) => parseInt(x, 16));
}

export function applyAppearance(a = appearance.value) {
  const t = THEMES[a.theme] || THEMES.ambre;
  const r = document.documentElement.style;
  const accent = a.accent || t.accent;
  r.setProperty('--bg', t.bg);
  r.setProperty('--bg-2', t.bg2);
  r.setProperty('--bg-3', t.bg3);
  r.setProperty('--line', t.line);
  r.setProperty('--ink', t.ink);
  r.setProperty('--ink-2', t.ink2);
  r.setProperty('--accent', accent);
  r.setProperty('--accent-rgb', hexToRgb(accent).join(','));
  r.setProperty('--accent-2', t.accent2 || accent);
  r.setProperty('--tape', t.tape);
  r.setProperty('--font', (FONTS[a.font] || FONTS.humaniste).css);
  r.setProperty('--radius', a.radius + 'px');
  r.setProperty('--scale', a.scale / 100);
  document.documentElement.style.fontSize = (a.scale / 100) * 15 + 'px';
  document.documentElement.dataset.density = a.density;
  document.documentElement.dataset.grain = a.grain ? '1' : '0';
  document.documentElement.dataset.anim = a.animations ? '1' : '0';
  document.documentElement.dataset.dark = t.dark ? '1' : '0';
  document.querySelector('meta[name=theme-color]')?.setAttribute('content', t.bg);
  localStorage.setItem('ondaria.appearance', JSON.stringify(a));
}
