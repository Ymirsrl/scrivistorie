// Tema chiaro o scuro. "auto" segue il sistema. La scelta sta nel browser (`cs-theme`) e si
// applica come `data-theme` sull'elemento <html>; il CSS usa le stesse variabili per i due temi.
// Uno script in `base.html` la applica già prima del primo disegno, per evitare il lampo.

import { t } from './i18n.js';

const KEY = 'cs-theme';
const dark = window.matchMedia('(prefers-color-scheme: dark)');

export function getTheme() {
  try {
    const t = localStorage.getItem(KEY);
    return t === 'light' || t === 'dark' ? t : 'auto';
  } catch (_) {
    return 'auto';
  }
}

/** Il tema effettivo, risolvendo "auto". */
export function effectiveTheme() {
  const t = getTheme();
  return t === 'auto' ? (dark.matches ? 'dark' : 'light') : t;
}

export function setTheme(theme) {
  try {
    if (theme === 'auto') localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, theme);
  } catch (_) {
    /* archiviazione non disponibile: vale fino al ricaricamento */
  }
  apply(theme);
}

function apply(theme) {
  const root = document.documentElement;
  if (theme === 'auto') delete root.dataset.theme;
  else root.dataset.theme = theme;
  // Stato dei comandi: voce del menu spuntata, icona del pulsante rapido.
  for (const b of document.querySelectorAll('[data-theme-set]')) b.setAttribute('aria-checked', String(b.dataset.themeSet === theme));
  const eff = theme === 'auto' ? (dark.matches ? 'dark' : 'light') : theme;
  for (const b of document.querySelectorAll('[data-theme-toggle]')) {
    b.textContent = eff === 'dark' ? '☀' : '☾';
    b.title = eff === 'dark' ? t('theme-to-light') : t('theme-to-dark');
  }
}

// --- larghezza dell'area di scrittura --------------------------------------------------------

const WIDTH_KEY = 'cs-editor-width';
export const WIDTHS = ['stretta', 'media', 'piena'];
const WIDTH_LABEL = { stretta: 'width-narrow', media: 'width-medium', piena: 'width-full' };

export function getEditorWidth() {
  try {
    const w = localStorage.getItem(WIDTH_KEY);
    return WIDTHS.includes(w) ? w : 'stretta';
  } catch (_) {
    return 'stretta';
  }
}

export function setEditorWidth(w) {
  if (!WIDTHS.includes(w)) return;
  try {
    if (w === 'stretta') localStorage.removeItem(WIDTH_KEY);
    else localStorage.setItem(WIDTH_KEY, w);
  } catch (_) {
    /* vale fino al ricaricamento */
  }
  applyWidth(w);
}

/** La larghezza dopo (stretta → media → piena → stretta), per il pulsante della barra. */
export function nextEditorWidth() {
  const i = WIDTHS.indexOf(getEditorWidth());
  setEditorWidth(WIDTHS[(i + 1) % WIDTHS.length]);
}

function applyWidth(w) {
  const root = document.documentElement;
  if (w === 'stretta') delete root.dataset.editorWidth;
  else root.dataset.editorWidth = w;
  for (const b of document.querySelectorAll('[data-width-set]')) b.setAttribute('aria-checked', String(b.dataset.widthSet === w));
  for (const b of document.querySelectorAll('[data-cmd="width"]')) b.title = t('tb-width-current', { width: t(WIDTH_LABEL[w]) });
}

/** Collega i comandi del tema presenti nella pagina. */
export function setupTheme() {
  apply(getTheme());
  applyWidth(getEditorWidth());
  dark.addEventListener('change', () => apply(getTheme()));
  document.addEventListener('click', (e) => {
    const set = e.target.closest('[data-theme-set]');
    if (set) return setTheme(set.dataset.themeSet);
    const width = e.target.closest('[data-width-set]');
    if (width) return setEditorWidth(width.dataset.widthSet);
    if (e.target.closest('[data-theme-toggle]')) setTheme(effectiveTheme() === 'dark' ? 'light' : 'dark');
  });
}
