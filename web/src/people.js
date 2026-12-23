// Pezzi comuni alle pagine dell'app e a quelle dell'account sul server: elementi, dialoghi,
// campi per nomi e indirizzi, ruoli, dimensioni.

import { t } from './i18n.js';

export function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === false || v == null) continue;
    if (k === 'class') e.className = v;
    else if (k === 'value') e.value = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children.flat()) if (c != null) e.append(c);
  return e;
}

/**
 * Per i campi con un indirizzo di rete, e per quelli con un nome utente o una mail: senza, la
 * tastiera del telefono li crede frasi, e dopo un punto mette uno spazio e una maiuscola.
 * `inputmode` e non `type`: un indirizzo si scrive anche senza `https://`, e dove va una mail va
 * bene anche il nome utente.
 */
const SENZA_CORREZIONI = { autocapitalize: 'none', autocorrect: 'off', spellcheck: 'false' };
export const PER_INDIRIZZI = { inputmode: 'url', ...SENZA_CORREZIONI };
export const PER_NOMI_UTENTE = { inputmode: 'email', ...SENZA_CORREZIONI };

/** Il ruolo permette di modificare? (In locale il ruolo è sempre «proprietario».) */
export function roleCanEdit(role) {
  return role === 'proprietario' || role === 'editor';
}

/** Il ruolo permette di commentare? */
export function roleCanComment(role) {
  return roleCanEdit(role) || role === 'commentatore';
}

export const fmtBytes = (n) => {
  if (!n) return '0 MB';
  const mb = n / (1024 * 1024);
  if (mb < 1) return `${Math.max(1, Math.round(n / 1024))} KB`;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
};

/** Un dialogo modale che si toglie dalla pagina alla chiusura. */
export function dialog(id, title, ...content) {
  document.getElementById(id)?.remove();
  const d = el('dialog', { id, class: 'dialog people-dialog' },
    el('div', { class: 'dialog-title-row' },
      el('h2', {}, title),
      el('button', { type: 'button', class: 'icon-btn', 'aria-label': t('close'), onclick: () => d.close() }, '✕'),
    ),
    ...content,
  );
  d.addEventListener('close', () => d.remove());
  document.body.append(d);
  d.showModal();
  return d;
}
