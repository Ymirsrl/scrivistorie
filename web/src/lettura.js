// Il punto di lettura di ogni documento: dove si era arrivati (il blocco in cima al pannello
// e di quanto) e dove stava il cursore. Riaprendo il documento, anche dopo aver chiuso e
// riavviato l'app, si torna lì.
//
// Si ricorda per blocco (id) e non in pixel: se nel frattempo il testo sopra è cambiato (un
// altro computer, un'altra persona) si torna comunque allo stesso paragrafo. Sta nel browser
// (`localStorage`, una voce per spazio, al più MAX documenti per spazio, i più recenti): è
// di chi legge su quel computer, non del documento.
import { TextSelection } from '@tiptap/pm/state';

const KEY = (space) => `cs-lettura:${space}`;
const MAX = 300;

function readAll(space) {
  try {
    return JSON.parse(localStorage.getItem(KEY(space)) || '{}') || {};
  } catch (_) {
    return {};
  }
}

/** Il punto salvato di un documento, o `null`. */
export function loadPoint(space, id) {
  const p = readAll(space)[id];
  return p && typeof p === 'object' ? p : null;
}

/** Salva il punto di un documento (`null`: lo dimentica). */
export function savePoint(space, id, point) {
  const all = readAll(space);
  if (point) all[id] = { ...point, t: Date.now() };
  else delete all[id];
  const ids = Object.keys(all);
  if (ids.length > MAX) {
    ids.sort((a, b) => (all[a].t || 0) - (all[b].t || 0));
    for (const old of ids.slice(0, ids.length - MAX)) delete all[old];
  }
  try {
    localStorage.setItem(KEY(space), JSON.stringify(all));
  } catch (_) {
    /* archiviazione non disponibile o piena: il punto non si ricorda */
  }
}

/** Il blocco (il più interno, con un id) che sta in cima all'area visibile. */
function topBlock(editor, scroller) {
  const top = scroller.getBoundingClientRect().top;
  let found = null;
  let next = null;
  for (const el of editor.view.dom.querySelectorAll('[data-id]')) {
    const r = el.getBoundingClientRect();
    if (r.height === 0) continue;
    if (r.top <= top + 1 && r.bottom > top + 1) found = el; // i blocchi dentro vengono dopo
    else if (!found && !next && r.top > top) next = el;
    else if (r.top > top + scroller.clientHeight) break;
  }
  const el = found || next;
  return el ? { b: el.dataset.id, y: Math.round(el.getBoundingClientRect().top - top) } : null;
}

/** Il blocco del cursore (il più interno con un id) e la posizione dentro di lui. */
function caret(editor) {
  const { from } = editor.state.selection;
  const $pos = editor.state.doc.resolve(from);
  for (let d = $pos.depth; d > 0; d--) {
    const node = $pos.node(d);
    if (node.attrs && node.attrs.id) return { c: node.attrs.id, co: from - $pos.before(d) - 1 };
  }
  return null;
}

/** Il punto attuale: blocco in cima, distanza, cursore. */
export function capture(editor, scroller) {
  if (!editor || editor.isDestroyed) return null;
  const at = topBlock(editor, scroller);
  if (!at && scroller.scrollTop < 2) return null;
  // `f`: si stava scrivendo (l'editor aveva il fuoco): riaprendo, il fuoco torna lì.
  return { ...(at || {}), ...(caret(editor) || {}), ...(editor.view.hasFocus() ? { f: 1 } : {}) };
}

/**
 * Torna al punto: scorre fino al blocco e rimette il cursore; con `focus` l'editor prende
 * anche il fuoco (senza scorrere), così si riprende a scrivere da lì. `trackReading` lo dà
 * solo se si stava scrivendo, nel pannello attivo e se nient'altro ha il fuoco (per esempio
 * l'albero, da cui si è appena aperto il documento con la tastiera).
 */
export function restore(editor, scroller, point, focus = false) {
  if (!point || !editor || editor.isDestroyed) return false;
  let ok = false;
  if (point.b) {
    const el = editor.view.dom.querySelector(`[data-id="${CSS.escape(point.b)}"]`);
    if (el) {
      const delta = el.getBoundingClientRect().top - scroller.getBoundingClientRect().top - (point.y || 0);
      scroller.scrollTop += delta;
      ok = true;
    }
  }
  if (point.c) {
    let at = null;
    editor.state.doc.descendants((node, pos) => {
      if (at == null && node.attrs && node.attrs.id === point.c) at = { pos, node };
      return at == null;
    });
    if (at) {
      const inside = Math.max(0, Math.min(point.co || 0, at.node.content.size));
      const pos = Math.min(at.pos + 1 + inside, editor.state.doc.content.size);
      const tr = editor.state.tr.setSelection(TextSelection.near(editor.state.doc.resolve(pos)));
      tr.setMeta('addToHistory', false);
      editor.view.dispatch(tr);
      if (focus) {
        const top = scroller.scrollTop;
        editor.view.dom.focus({ preventScroll: true });
        scroller.scrollTop = top;
      }
    }
  }
  return ok;
}

/**
 * Segue il punto di lettura di un editor in un pannello che scorre: lo rimette all'apertura
 * e lo salva mentre si legge. Restituisce la funzione che smette (e salva un'ultima volta).
 */
export function trackReading({ editor, scroller, space, id, focus = () => false }) {
  let ready = false;
  let timer = null;
  const save = () => {
    clearTimeout(timer);
    timer = null;
    if (!ready || editor.isDestroyed) return;
    const p = capture(editor, scroller);
    if (p) savePoint(space, id, p);
  };
  const later = () => {
    if (!ready) return;
    clearTimeout(timer);
    timer = setTimeout(save, 400);
  };
  // Il primo gesto di chi legge: da lì in poi si salva (prima, lo scorrimento è quello
  // dell'apertura).
  const start = () => { ready = true; };
  const point = loadPoint(space, id);
  // Due volte: subito, e quando immagini e caratteri hanno preso il loro posto. Si smette se
  // nel frattempo chi legge si è mosso.
  let moved = false;
  const onGesture = () => { moved = true; start(); };
  requestAnimationFrame(() => {
    if (!moved) restore(editor, scroller, point, !!(point && point.f) && focus());
    setTimeout(() => {
      if (!moved && point) restore(editor, scroller, { b: point.b, y: point.y });
      start();
    }, 450);
  });
  const hidden = () => { if (document.visibilityState === 'hidden') save(); };
  scroller.addEventListener('scroll', later, { passive: true });
  editor.view.dom.addEventListener('cs-goto', onGesture);
  for (const ev of ['wheel', 'pointerdown', 'keydown', 'touchstart']) scroller.addEventListener(ev, onGesture, { passive: true, capture: true });
  editor.on('selectionUpdate', later);
  document.addEventListener('visibilitychange', hidden);
  window.addEventListener('pagehide', save);
  return () => {
    save();
    scroller.removeEventListener('scroll', later);
    for (const ev of ['wheel', 'pointerdown', 'keydown', 'touchstart']) scroller.removeEventListener(ev, onGesture, { capture: true });
    editor.off('selectionUpdate', later);
    if (!editor.isDestroyed) editor.view.dom.removeEventListener('cs-goto', onGesture);
    document.removeEventListener('visibilitychange', hidden);
    window.removeEventListener('pagehide', save);
  };
}
