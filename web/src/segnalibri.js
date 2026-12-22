// Segnalibri nel testo (docs/segnalibri.md, `cs_model::Bookmark`).
//
// Un segnalibro su una parola (o un pezzo di testo selezionato) è un mark; uno sulla
// posizione del cursore è un piccolo segno ⚑ nel testo (un nodo inline senza testo). Tutti e
// due hanno `id`, `title` (facoltativo) e `color`, uno dei colori di `BOOKMARK_COLORS`. Nel
// modello sono `{"type": "segnalibro", "id", "titolo", "colore"}` (vedi model.js).
// L'elenco sta nella colonna di destra (details.html); da lì si va al segnalibro, si
// cambiano titolo e colore, si toglie.

import { Mark, Node, mergeAttributes } from '@tiptap/core';
import { uuidv7 } from './uuid.js';
import { el } from './people.js';
import { t } from './i18n.js';
import { request } from './api.js';

/** I colori, nell'ordine in cui si assegnano (come `cs_model::BOOKMARK_COLORS`). */
export const BOOKMARK_COLORS = ['giallo', 'verde', 'azzurro', 'viola', 'rosa', 'arancio'];

const colorOf = (c) => (BOOKMARK_COLORS.includes(c) ? c : BOOKMARK_COLORS[0]);

const attrs = () => ({
  id: { default: '' },
  title: { default: '' },
  color: { default: BOOKMARK_COLORS[0] },
});

const domAttrs = (a, cls) => ({
  class: `${cls} bm-${colorOf(a.color)}`,
  'data-bookmark': a.id,
  title: a.title || t('det-bookmark-point'),
});

/** Segnalibro su un pezzo di testo. Scrivendo ai suoi bordi il testo nuovo non entra. */
export const BookmarkMark = Mark.create({
  name: 'bookmark',
  inclusive: false,
  // Con gli altri mark sì; con un altro segnalibro no (un pezzo di testo ne ha uno solo).
  excludes: 'bookmark',
  addAttributes: attrs,
  renderHTML({ mark, HTMLAttributes }) {
    return ['span', mergeAttributes(HTMLAttributes, domAttrs(mark.attrs, 'cs-bookmark')), 0];
  },
  // Niente parseHTML: un testo incollato da fuori non porta segnalibri.
});

/** Segnalibro su un punto del testo: un segno ⚑ che non si scrive né si conta. */
export const BookmarkPoint = Node.create({
  name: 'bookmarkPoint',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: false,
  addAttributes: attrs,
  renderHTML({ node }) {
    return ['span', { ...domAttrs(node.attrs, 'cs-bookmark-point'), contenteditable: 'false' }, '⚑'];
  },
});

/**
 * I segnalibri del documento, nell'ordine del testo: `{id, title, color, point, from, to}`
 * (per un testo segnato, l'intervallo del primo pezzo).
 */
export function findBookmarks(doc) {
  const byId = new Map();
  doc.descendants((node, pos) => {
    if (node.type.name === 'bookmarkPoint' && node.attrs.id) {
      if (!byId.has(node.attrs.id)) byId.set(node.attrs.id, { ...node.attrs, point: true, from: pos, to: pos + 1 });
      return false;
    }
    if (node.isText) {
      const m = node.marks.find((x) => x.type.name === 'bookmark' && x.attrs.id);
      if (m) {
        const b = byId.get(m.attrs.id);
        if (!b) byId.set(m.attrs.id, { ...m.attrs, point: false, from: pos, to: pos + node.nodeSize });
        else if (!b.point && b.to === pos) b.to = pos + node.nodeSize;
      }
    }
    return true;
  });
  return [...byId.values()];
}

/** Il colore per un segnalibro nuovo: il meno usato nel documento (a pari, il primo). */
export function nextColor(doc) {
  const count = new Map(BOOKMARK_COLORS.map((c) => [c, 0]));
  for (const b of findBookmarks(doc)) count.set(colorOf(b.color), (count.get(colorOf(b.color)) || 0) + 1);
  return BOOKMARK_COLORS.reduce((best, c) => (count.get(c) < count.get(best) ? c : best), BOOKMARK_COLORS[0]);
}

/**
 * Aggiunge un segnalibro: sulla selezione se c'è del testo selezionato, altrimenti un punto
 * dove sta il cursore. Restituisce l'id.
 */
export function addBookmark(editor, { title = '', color }) {
  const { state } = editor;
  const id = uuidv7();
  const a = { id, title: title.trim(), color: colorOf(color) };
  const { from, to, empty } = state.selection;
  const tr = state.tr;
  if (empty) tr.insert(from, state.schema.nodes.bookmarkPoint.create(a));
  else tr.addMark(from, to, state.schema.marks.bookmark.create(a));
  editor.view.dispatch(tr.scrollIntoView());
  return id;
}

/** Cambia titolo e colore del segnalibro `id` (tutti i suoi pezzi). */
export function updateBookmark(editor, id, { title, color }) {
  const { state } = editor;
  const tr = state.tr;
  const a = { id, title: (title || '').trim(), color: colorOf(color) };
  state.doc.descendants((node, pos) => {
    if (node.type.name === 'bookmarkPoint' && node.attrs.id === id) tr.setNodeMarkup(pos, null, a);
    else if (node.isText) {
      const m = node.marks.find((x) => x.type.name === 'bookmark' && x.attrs.id === id);
      if (m) {
        tr.removeMark(pos, pos + node.nodeSize, m);
        tr.addMark(pos, pos + node.nodeSize, state.schema.marks.bookmark.create(a));
      }
    }
    return true;
  });
  if (tr.docChanged) editor.view.dispatch(tr);
}

/** Toglie il segnalibro `id`: il testo resta, il segno ⚑ di un punto sparisce. */
export function removeBookmark(editor, id) {
  const { state } = editor;
  const tr = state.tr;
  const points = [];
  state.doc.descendants((node, pos) => {
    if (node.type.name === 'bookmarkPoint' && node.attrs.id === id) points.push(pos);
    else if (node.isText) {
      const m = node.marks.find((x) => x.type.name === 'bookmark' && x.attrs.id === id);
      if (m) tr.removeMark(pos, pos + node.nodeSize, m);
    }
    return true;
  });
  // Dal fondo, così le posizioni prima restano valide.
  for (const p of points.reverse()) tr.delete(p, p + 1);
  if (tr.docChanged) editor.view.dispatch(tr);
}

/** Porta il cursore al segnalibro `id` e lo mostra. Restituisce `false` se non c'è. */
export function goToBookmark(editor, id) {
  const b = findBookmarks(editor.state.doc).find((x) => x.id === id);
  if (!b) return false;
  editor.chain().focus().setTextSelection(b.point ? b.to : { from: b.from, to: b.to }).scrollIntoView().run();
  const dom = editor.view.dom.querySelector(`[data-bookmark="${CSS.escape(id)}"]`);
  if (dom) {
    dom.scrollIntoView({ block: 'center', behavior: 'smooth' });
    dom.classList.remove('bm-flash');
    void dom.offsetWidth;
    dom.classList.add('bm-flash');
  }
  return true;
}

/**
 * Il dialogo del segnalibro: titolo (facoltativo) e colore. `quote` è il testo segnato, se
 * c'è. Restituisce `{title, color}`, `{remove: true}` (solo se `canRemove`) o `null`.
 */
export function bookmarkDialog({ title = '', color, quote = '', isNew = true, canRemove = false }) {
  return new Promise((resolve) => {
    const input = el('input', { type: 'text', name: 'title', value: title, placeholder: t('bm-title-placeholder'), autocomplete: 'off' });
    const swatches = el(
      'div',
      { class: 'bm-swatches', role: 'radiogroup', 'aria-label': t('bm-color') },
      ...BOOKMARK_COLORS.map((c) =>
        el(
          'label',
          { class: `bm-swatch bm-${c}`, title: t(`bm-color-${c}`) },
          el('input', { type: 'radio', name: 'color', value: c, 'aria-label': t(`bm-color-${c}`), checked: c === colorOf(color) }),
          el('span', { class: 'bm-dot', 'aria-hidden': 'true' }),
        ),
      ),
    );
    const form = el(
      'form',
      { method: 'dialog' },
      el('h2', {}, isNew ? t('bm-new') : t('bm-edit')),
      quote ? el('p', { class: 'bm-quote' }, `«${quote}»`) : el('p', { class: 'bm-quote muted' }, t('bm-point-hint')),
      el('label', { class: 'field' }, el('span', {}, t('bm-title')), input),
      el('div', { class: 'field' }, el('span', {}, t('bm-color')), swatches),
      el(
        'div',
        { class: 'dialog-buttons' },
        canRemove ? el('button', { type: 'button', value: 'remove', class: 'btn-danger bm-remove' }, t('det-bookmark-remove')) : '',
        el('button', { type: 'button', value: 'cancel' }, t('menu-undo')),
        el('button', { type: 'submit', value: 'ok', class: 'btn-primary' }, isNew ? t('bm-add') : t('bm-save')),
      ),
    );
    const d = el('dialog', { class: 'dialog bookmark-dialog' }, form);
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      done({ title: input.value, color: form.elements.color.value || colorOf(color) });
    });
    form.addEventListener('click', (e) => {
      const b = e.target.closest('button[type="button"]');
      if (!b) return;
      done(b.value === 'remove' ? { remove: true } : null);
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(null);
    });
    document.body.append(d);
    d.showModal();
    input.focus();
  });
}

/**
 * Il dialogo «Collega…» di un segnalibro: relazione (quelle della sezione Relazioni a cui si
 * può aggiungere, oppure una a nome libero), documento (ricerca per titolo e testo, con
 * `search(testo, tipi) -> [{id, title, type}]`) e segnalibro di arrivo nel testo di quel
 * documento (o nessuno: tutto il testo). Restituisce `{ rel, side, target, altro }` o `null`.
 */
export async function linkBookmarkDialog({ space, id, bookmark, search }) {
  let sections = [];
  try {
    sections = (await request('GET', `/api/spaces/${space}/objects/${id}/relation-view`)).sections || [];
  } catch (_) {
    /* senza l'elenco resta la relazione libera */
  }
  // Il collegamento predefinito (`collegamento` = `cs_schema::REL_COLLEGAMENTO`, relazione del nucleo) sta per primo ed è la relazione scelta all'apertura.
  const usable = sections
    .filter((s) => s.can_add && ['out', 'sym', 'in'].includes(s.side))
    .sort((x, y) => (y.key === 'collegamento') - (x.key === 'collegamento'));
  return new Promise((resolve) => {
    const relation = el(
      'select',
      { name: 'relation' },
      ...usable.map((s) => el('option', { value: `${s.key}|${s.side}` }, s.label)),
      el('option', { value: '__free' }, t('det-free-relation-option')),
    );
    const free = el('input', { type: 'text', name: 'free', placeholder: t('det-relation-name-optional'), autocomplete: 'off', hidden: usable.length > 0 });
    const syncFree = () => {
      free.hidden = relation.value !== '__free';
    };
    relation.addEventListener('change', syncFree);
    syncFree();
    const query = el('input', { type: 'text', class: 'rel-search', placeholder: t('det-link-search'), autocomplete: 'off', 'aria-label': t('det-bookmark-link-target') });
    const results = el('ul', { class: 'bm-link-results', role: 'listbox', hidden: true });
    const altro = el('select', { name: 'altro', disabled: true }, el('option', { value: '' }, t('det-bookmark-link-none')));
    let target = '';
    let timer = null;
    const types = () => {
      const [key, side] = relation.value.split('|');
      const sec = usable.find((x) => x.key === key && x.side === side);
      return sec ? sec.types || [] : [];
    };
    const find = async () => {
      const q = query.value.trim();
      if (!q) {
        results.hidden = true;
        return;
      }
      let hits = [];
      try {
        const allowed = types();
        hits = (await search(q)).filter((h) => h.id !== id && (!allowed.length || allowed.includes(h.type))).slice(0, 8);
      } catch (_) {
        /* ricerca non riuscita: elenco vuoto */
      }
      if (query.value.trim() !== q) return;
      results.innerHTML = '';
      for (const [i, h] of hits.entries()) {
        const li = el('li', { role: 'option', class: i === 0 ? 'active' : '' }, h.title || t('untitled'));
        li.dataset.id = h.id;
        li.dataset.title = h.title || '';
        results.append(li);
      }
      if (!hits.length) results.append(el('li', { class: 'empty' }, t('w-nessun-elemento-trovato')));
      results.hidden = false;
    };
    const choose = async (li) => {
      target = li.dataset.id;
      query.value = li.dataset.title;
      results.hidden = true;
      altro.innerHTML = '';
      altro.append(el('option', { value: '' }, t('det-bookmark-link-none')));
      altro.disabled = true;
      try {
        const list = await request('GET', `/api/spaces/${space}/objects/${target}/bookmarks`);
        if (target !== li.dataset.id) return;
        for (const b of list) {
          const label = b.title || b.text || t('det-bookmark-point');
          altro.append(el('option', { value: b.id }, label));
        }
      } catch (_) {
        /* niente elenco: resta «tutto il testo» */
      }
      altro.disabled = false;
    };
    query.addEventListener('input', () => {
      target = '';
      clearTimeout(timer);
      timer = setTimeout(find, 150);
    });
    query.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        const li = results.querySelector('li.active[data-id]') || results.querySelector('li[data-id]');
        if (li && !results.hidden) choose(li);
      }
    });
    results.addEventListener('mousedown', (e) => {
      const li = e.target.closest('li[data-id]');
      if (li) {
        e.preventDefault();
        choose(li);
      }
    });
    const form = el(
      'form',
      { method: 'dialog' },
      el('h2', {}, t('det-bookmark-link-title')),
      el('label', { class: 'field' }, el('span', {}, t('det-bookmark-link-relation')), relation, free),
      el('div', { class: 'field rel-target' }, el('span', {}, t('det-bookmark-link-target')), query, results),
      el('label', { class: 'field' }, el('span', {}, t('det-bookmark-link-other')), altro),
      el(
        'div',
        { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'cancel' }, t('cancel')),
        el('button', { type: 'submit', value: 'ok', class: 'btn-primary' }, t('det-link')),
      ),
    );
    const d = el('dialog', { class: 'dialog bm-link-dialog' }, form);
    const done = (v) => {
      clearTimeout(timer);
      d.close();
      d.remove();
      resolve(v);
    };
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      if (!target) {
        query.focus();
        return;
      }
      let rel;
      let side = 'out';
      if (relation.value === '__free') rel = free.value.trim();
      else [rel, side] = relation.value.split('|');
      // Nome vuoto: il core usa il collegamento predefinito.
      done({ rel, side, target, altro: altro.value, qui: bookmark });
    });
    form.addEventListener('click', (e) => {
      if (e.target.closest('button[type="button"]')) done(null);
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(null);
    });
    document.body.append(d);
    d.showModal();
    query.focus();
  });
}
