// Le cartelle editoriali nei conteggi del testo (pannello dei dettagli).
//
// Una cartella vale 1800 caratteri, spazi inclusi, se non si sceglie altro (Vista →
// Caratteri per cartella…). La scelta è di chi legge e resta in questo browser.

import { el, dialog } from './people.js';
import { t, uiLang } from './i18n.js';

const KEY = 'cs-caratteri-per-cartella';
export const DEFAULT_CARTELLA = 1800;

export function caratteriPerCartella() {
  try {
    const n = parseInt(localStorage.getItem(KEY), 10);
    return n >= 100 && n <= 100000 ? n : DEFAULT_CARTELLA;
  } catch {
    return DEFAULT_CARTELLA;
  }
}

function salva(n) {
  try {
    if (n === DEFAULT_CARTELLA) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, String(n));
  } catch {
    // Senza memoria del browser vale solo per questa pagina.
  }
  current = n;
}

let current = null;

/** Il numero di cartelle di un testo: una cifra decimale, ma mai 0 se c'è del testo. */
export function cartelle(chars, perCartella) {
  if (!chars) return '0';
  const v = chars / perCartella;
  const shown = v < 0.1 ? 0.1 : v;
  return shown.toLocaleString(uiLang(), { maximumFractionDigits: 1, minimumFractionDigits: v >= 10 ? 0 : 1 });
}

/** Aggiorna le cartelle mostrate dentro `root`. */
export function aggiornaCartelle(root = document) {
  const per = current || caratteriPerCartella();
  for (const dd of root.querySelectorAll('[data-stat="cartelle"][data-chars]')) {
    dd.textContent = cartelle(Number(dd.dataset.chars), per);
    const dt = dd.previousElementSibling;
    if (dt) dt.textContent = t('pages-with-chars', { n: per.toLocaleString(uiLang()) });
  }
}

/** La finestra per scegliere quanti caratteri vale una cartella. */
export function apriCaratteriPerCartella() {
  const input = el('input', { type: 'number', name: 'caratteri', min: 100, max: 100000, step: 50, value: current || caratteriPerCartella(), required: true });
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const form = el('form', {
    onsubmit: (e) => {
      e.preventDefault();
      const n = parseInt(input.value, 10);
      if (!(n >= 100 && n <= 100000)) {
        err.textContent = t('w-scegli-numero-tra-100-100000');
        err.hidden = false;
        return;
      }
      salva(n);
      aggiornaCartelle();
      d.close();
    },
  },
  el('label', {}, t('w-caratteri-cartella-spazi-inclusi'), input),
  el('p', { class: 'meta' }, t('w-cartella-editoriale-standard-caratteri-30', { DEFAULT_CARTELLA })),
  err,
  el('div', { class: 'dialog-buttons' },
    el('button', { type: 'button', onclick: () => { input.value = DEFAULT_CARTELLA; } }, t('w-torna', { DEFAULT_CARTELLA })),
    el('button', { type: 'submit', class: 'btn-primary' }, t('w-salva'))));
  const d = dialog('cartella-dialog', t('w-caratteri-cartella'), form);
  input.focus();
  input.select();
}
