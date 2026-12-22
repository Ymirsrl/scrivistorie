// L'app sul telefono (docs/mobile.md): la finestra mette `window.__SCRIVISTORIE_TELEFONO__`
// prima che la pagina parta, e `base.html` aggiunge la classe `telefono` a <html>, che nasconde
// ciò che sul telefono non ha senso (`.solo-computer` in app.css).

import { closeDrawers } from './columns.js';

/** Vero nell'app sul telefono. */
export const TELEFONO = typeof window !== 'undefined' && !!window.__SCRIVISTORIE_TELEFONO__;

const ULTIMO = 'cs-ultimo-spazio';
const AVVIATA = 'cs-avviata';

/**
 * Il tasto Indietro di Android (lo chiama `MainActivity.kt`): chiude ciò che sta sopra, uno alla
 * volta — un dialogo, un menu o un elenco a comparsa, un cassetto. Restituisce `false` quando non
 * c'era niente da chiudere: allora l'app torna alla pagina di prima, o va in sfondo.
 */
export function indietro() {
  const dialogs = [...document.querySelectorAll('dialog[open]')];
  const d = dialogs[dialogs.length - 1];
  if (d) {
    // Come Esc: chi ascolta `cancel` può rispondere «no» e chiudere da sé.
    const ev = new Event('cancel', { cancelable: true });
    d.dispatchEvent(ev);
    if (!ev.defaultPrevented && d.open) d.close();
    return true;
  }
  const menus = document.querySelectorAll('.menu.open');
  if (menus.length) {
    menus.forEach((m) => m.classList.remove('open'));
    return true;
  }
  // Il menu ⋮ di una riga, i suggerimenti di `[[`, la ricerca: si chiudono con Esc.
  const popup = document.querySelector('.row-popup, .suggestions:not([hidden]), .mention-list:not([hidden])');
  if (popup) {
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    (document.activeElement || document).dispatchEvent(esc);
    if (popup.isConnected && !popup.hidden && popup.classList.contains('row-popup')) popup.remove();
    return true;
  }
  const columns = document.querySelector('.columns');
  if (columns && (columns.classList.contains('show-left') || columns.classList.contains('show-right'))) {
    closeDrawers(columns);
    return true;
  }
  return false;
}

/**
 * All'avvio sul telefono: in uno spazio lo si ricorda; sulla pagina iniziale, la prima volta dopo
 * che il sistema ha chiuso l'app, si torna all'ultimo spazio (se c'è ancora). Tornare alla pagina
 * iniziale da un menu, dopo, non rimanda indietro.
 */
export function setupTelefono() {
  if (!TELEFONO) return;
  window.scrivistorieIndietro = indietro;
  tieniAcceso();
  let first = false;
  try {
    first = !sessionStorage.getItem(AVVIATA);
    sessionStorage.setItem(AVVIATA, '1');
  } catch (_) { /* niente memoria della sessione: si resta dove si è */ }
  const space = document.getElementById('app')?.dataset.space;
  if (space) {
    try { localStorage.setItem(ULTIMO, space); } catch (_) { /* pazienza */ }
    return;
  }
  if (!first || !document.querySelector('main.home')) return;
  let last = null;
  try { last = localStorage.getItem(ULTIMO); } catch (_) { return; }
  if (!last) return;
  fetch('/api/spaces', { credentials: 'same-origin' })
    .then((r) => (r.ok ? r.json() : []))
    .then((list) => {
      const spaces = Array.isArray(list) ? list : (list.spaces || []);
      if (spaces.some((s) => s.id === last)) window.location.replace(`/s/${last}`);
    })
    .catch(() => {});
}

/**
 * Mentre la sincronizzazione lavora lo schermo resta acceso (21 dicembre 2026): a schermo spento
 * Android toglie la rete all'app, e lo scaricamento di uno spazio grande si fermava a metà.
 * `window.__scrivistorieSincro` lo legge `MainActivity.kt`, che accende o spegne il «tieni
 * acceso» della finestra.
 */
function tieniAcceso() {
  window.__scrivistorieSincro = false;
  const guarda = () => {
    if (document.hidden) return;
    fetch('/api/sincro/attivo', { credentials: 'same-origin' })
      .then((r) => (r.ok ? r.json() : { attivo: false }))
      .then((v) => { window.__scrivistorieSincro = !!v.attivo; })
      .catch(() => { window.__scrivistorieSincro = false; });
  };
  guarda();
  setInterval(guarda, 2000);
}
