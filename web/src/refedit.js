// Modifica di un riferimento già inserito (doppio clic): il testo mostrato, la scelta di
// seguire il titolo dell'oggetto collegato, l'apertura del target e la rimozione del
// collegamento (il testo resta, il riferimento no).

import { t } from './i18n.js';
import { t as tr } from './i18n.js';

let open = null; // il riquadro aperto, uno alla volta

function close() {
  if (!open) return;
  open.el.remove();
  document.removeEventListener('mousedown', open.outside, true);
  open = null;
}

/** Apre il riquadro per il riferimento che sta in `pos` nella vista `view`. */
/** Il testo per l'HTML del riquadro. */
function esc(s) {
  return String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
}

export function openRefEditor(app, view, pos, space) {
  close();
  const node = view.state.doc.nodeAt(pos);
  if (!node || node.type.name !== 'ref') return;
  const { target, anchor, display } = node.attrs;

  const el = document.createElement('div');
  el.className = 'refedit';
  el.setAttribute('role', 'dialog');
  el.setAttribute('aria-label', t('ref-edit'));
  el.innerHTML = `
    <p class="refedit-target">${esc(t('ref-linked-to'))} <a href="#" class="refedit-open">…</a></p>
    <label>${esc(t('comment-text'))}<input class="refedit-anchor" autocomplete="off"></label>
    <label class="check"><input type="checkbox" class="refedit-dynamic"> ${esc(t('ref-follow-title'))}</label>
    <div class="refedit-buttons">
      <button type="button" class="refedit-unlink" title="${esc(t('ref-unlink-title'))}">${esc(t('ref-unlink'))}</button>
      <button type="button" class="btn-primary refedit-apply">${esc(t('ref-apply'))}</button>
    </div>`;
  const input = el.querySelector('.refedit-anchor');
  const dynamic = el.querySelector('.refedit-dynamic');
  const link = el.querySelector('.refedit-open');
  input.value = anchor;
  dynamic.checked = display === 'dynamic';
  let title = '';
  const sync = () => {
    input.disabled = dynamic.checked;
    if (dynamic.checked && title) input.value = title;
  };
  const stop = app.watchTitle(space, target, (t) => {
    title = t;
    link.textContent = t || tr('untitled');
    sync();
  });
  sync();

  // Ritrova il nodo: nel frattempo il documento può essere cambiato (salvataggi, altri pannelli).
  const findPos = () => {
    const at = view.state.doc.nodeAt(pos);
    if (at && at.type.name === 'ref' && at.attrs.target === target) return pos;
    let found = null;
    view.state.doc.descendants((n, p) => {
      if (found === null && n.type.name === 'ref' && n.attrs.target === target && n.attrs.anchor === anchor) found = p;
    });
    return found;
  };
  const done = () => {
    stop();
    close();
    view.focus();
  };
  const apply = () => {
    const p = findPos();
    if (p === null) return done();
    const text = input.value.replace(/\s+/g, ' ').trim();
    const attrs = { ...view.state.doc.nodeAt(p).attrs, display: dynamic.checked ? 'dynamic' : 'static' };
    // Il testo salvato resta utile anche per i dinamici: è quello mostrato se il target sparisce.
    attrs.anchor = dynamic.checked ? title || attrs.anchor : text || attrs.anchor;
    view.dispatch(view.state.tr.setNodeMarkup(p, undefined, attrs));
    done();
  };
  const unlink = () => {
    const p = findPos();
    if (p === null) return done();
    const shown = view.nodeDOM(p)?.textContent || anchor;
    view.dispatch(view.state.tr.replaceWith(p, p + 1, view.state.schema.text(shown)));
    done();
  };

  el.querySelector('.refedit-apply').addEventListener('click', apply);
  el.querySelector('.refedit-unlink').addEventListener('click', unlink);
  dynamic.addEventListener('change', sync);
  link.addEventListener('click', (e) => {
    e.preventDefault();
    done();
    app.openRef(space, target, { newPane: e.ctrlKey || e.metaKey });
  });
  el.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      done();
    } else if (e.key === 'Enter' && e.target.tagName === 'INPUT') {
      e.preventDefault();
      apply();
    }
  });

  document.body.append(el);
  const c = view.coordsAtPos(pos);
  el.style.left = `${Math.round(Math.max(8, Math.min(c.left, window.innerWidth - el.offsetWidth - 8)))}px`;
  el.style.top = `${Math.round(c.bottom + 6)}px`;
  const outside = (e) => {
    if (!el.contains(e.target)) {
      stop();
      close();
    }
  };
  document.addEventListener('mousedown', outside, true);
  open = { el, outside };
  input.focus();
  input.select();
}
