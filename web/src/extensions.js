// Estensioni di Tiptap per il modello di Scrivistorie.

import { Extension, Mark, Node } from '@tiptap/core';
import { NodeSelection, Plugin, PluginKey } from '@tiptap/pm/state';
import { Fragment, Slice } from '@tiptap/pm/model';
import { Table, TableCell, TableHeader, TableRow } from '@tiptap/extension-table';
import { uuidv7 } from './uuid.js';
import { t as tr } from './i18n.js';

/** Tipi di nodo che sono blocchi del modello e quindi hanno un id stabile. */
export const BLOCK_TYPES = ['paragraph', 'heading', 'blockquote', 'bulletList', 'orderedList', 'listItem', 'horizontalRule', 'image', 'table', 'tableCell', 'tableHeader', 'unknownBlock'];

/**
 * Tabelle: le celle hanno testo (inline) e non blocchi, come nel modello (`cs-model`,
 * `BlockKind::Table`); niente celle unite né larghezze delle colonne.
 */
export const CsTable = Table.configure({ resizable: false, allowTableNodeSelection: true, HTMLAttributes: { class: 'cs-table' } });
export const CsTableRow = TableRow;
export const CsTableCell = TableCell.extend({ content: 'inline*' });
export const CsTableHeader = TableHeader.extend({ content: 'inline*' });

/** Il primo paragrafo di una voce di lista è il testo della voce: niente id proprio. */
function isListItemText(parent, index) {
  return parent && parent.type.name === 'listItem' && index === 0;
}

/** Copia di un frammento senza gli id dei blocchi (i nodi di testo restano come sono). */
export function stripIds(fragment) {
  const nodes = [];
  fragment.forEach((node) => {
    if (node.isText) {
      nodes.push(node);
      return;
    }
    const attrs = 'id' in node.attrs ? { ...node.attrs, id: null } : node.attrs;
    nodes.push(node.type.create(attrs, stripIds(node.content), node.marks));
  });
  return Fragment.from(nodes);
}

/**
 * Due paragrafi uniti con il primo vuoto (Canc su una riga vuota, ← dopo una riga vuota): a
 * volte (secondo come arriva il tasto) il nodo che resta è quello vuoto, che riceve il testo
 * dell'altro. Il blocco che resta deve tenere l'id di quello con il testo, così commenti e
 * riferimenti restano attaccati. Restituisce: id del blocco rimasto → id da tenere. (Con due
 * paragrafi pieni resta l'id del primo; i commenti del secondo li sposta il nucleo.)
 */
function mergedIds(oldDoc, newDoc) {
  const textsOf = (doc) => {
    const m = new Map();
    doc.descendants((n) => {
      if (BLOCK_TYPES.includes(n.type.name) && n.attrs.id) m.set(n.attrs.id, n.textContent);
      return true;
    });
    return m;
  };
  const before = textsOf(oldDoc);
  const after = textsOf(newDoc);
  const out = new Map();
  for (const [id, text] of before) {
    if (after.has(id) || text === '') continue;
    const empties = [...after].filter(([s, t]) => before.get(s) === '' && t === text && !out.has(s));
    if (empties.length === 1) out.set(empties[0][0], id);
  }
  return out;
}

/**
 * Id dei blocchi. Regole (come nel documento del formato):
 * - Invio a metà paragrafo: la prima parte tiene l'id, la seconda ne riceve uno nuovo;
 * - copia e incolla: i blocchi incollati ricevono id nuovi;
 * - due paragrafi uniti con il primo vuoto: resta l'id di quello con il testo;
 * - un id mancante o ripetuto viene sostituito.
 */
export const BlockIds = Extension.create({
  name: 'blockIds',

  addGlobalAttributes() {
    return [
      {
        types: BLOCK_TYPES,
        attributes: {
          id: {
            default: null,
            keepOnSplit: false,
            parseHTML: (el) => el.getAttribute('data-id'),
            renderHTML: (attrs) => (attrs.id ? { 'data-id': attrs.id } : {}),
          },
        },
      },
    ];
  },

  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: new PluginKey('blockIds'),
        props: {
          // Un blocco spostato con la maniglia tiene il suo id (commenti e riferimenti lo seguono).
          transformPasted: (slice, view) => (view && view.dragging && view.dragging.csBlockMove
            ? slice
            : new Slice(stripIds(slice.content), slice.openStart, slice.openEnd)),
        },
        appendTransaction: (transactions, old, state) => {
          if (!transactions.some((tr) => tr.docChanged)) return null;
          const rename = state.doc.content.size < old.doc.content.size ? mergedIds(old.doc, state.doc) : null;
          const seen = new Set();
          let tr = null;
          state.doc.descendants((node, pos, parent, index) => {
            if (!BLOCK_TYPES.includes(node.type.name)) return true;
            let want = (rename && rename.get(node.attrs.id)) || node.attrs.id;
            if (isListItemText(parent, index)) {
              want = null;
            } else if (!want || seen.has(want)) {
              want = uuidv7();
            }
            if (want) seen.add(want);
            if (want !== node.attrs.id) {
              tr = tr || state.tr;
              tr.setNodeMarkup(pos, undefined, { ...node.attrs, id: want });
            }
            return true;
          });
          if (tr) tr.setMeta('addToHistory', false);
          return tr;
        },
      }),
    ];
  },
});

/**
 * Riferimento atomico a un oggetto o a un blocco. Il testo mostrato è `anchor`; con
 * `display: dynamic` è invece il titolo attuale del target, chiesto a `options.title(id, cb)`:
 * la funzione restituisce subito il titolo se lo conosce, e chiama `cb(titolo)` quando arriva
 * o cambia. Restituisce una funzione per smettere di ascoltare.
 */
export const RefNode = Node.create({
  name: 'ref',
  group: 'inline',
  inline: true,
  atom: true,
  selectable: true,

  addOptions() {
    return { title: () => () => {} };
  },

  addAttributes() {
    return {
      target: { default: null },
      anchor: { default: '' },
      display: { default: 'static' },
    };
  },

  parseHTML() {
    return [
      {
        tag: 'span[data-ref]',
        getAttrs: (el) => ({ target: el.getAttribute('data-ref'), anchor: el.getAttribute('data-anchor') ?? el.textContent, display: el.getAttribute('data-display') || 'static' }),
      },
    ];
  },

  renderHTML({ node }) {
    return [
      'span',
      { 'data-ref': node.attrs.target, 'data-display': node.attrs.display, 'data-anchor': node.attrs.anchor, class: 'cs-ref' },
      node.attrs.anchor || '…',
    ];
  },

  renderText({ node }) {
    return node.attrs.anchor;
  },

  addNodeView() {
    const titleOf = this.options.title;
    return ({ node }) => {
      const dom = document.createElement('span');
      dom.className = 'cs-ref';
      let current = node;
      let stop = null;
      const show = (n, title) => {
        dom.textContent = (n.attrs.display === 'dynamic' && title) || n.attrs.anchor || '…';
        dom.dataset.ref = n.attrs.target || '';
        dom.dataset.display = n.attrs.display;
        dom.title = n.attrs.display === 'dynamic' ? tr('w-segue-titolo-clic-aprire-doppio') : tr('w-clic-aprire-doppio-clic-modificare');
      };
      const listen = (n) => {
        if (stop) stop();
        stop = null;
        show(n, null);
        if (n.attrs.display === 'dynamic' && n.attrs.target) {
          stop = titleOf(n.attrs.target, (t) => show(current, t));
        }
      };
      listen(node);
      return {
        dom,
        update: (n) => {
          if (n.type !== current.type) return false;
          const changed = n.attrs.display !== current.attrs.display || n.attrs.target !== current.attrs.target;
          current = n;
          if (changed) listen(n);
          else show(n, n.attrs.display === 'dynamic' ? dom.textContent : null);
          return true;
        },
        destroy: () => stop && stop(),
      };
    };
  },
});

/** Blocco di un tipo che questa versione non conosce: conservato e mostrato come segnaposto. */
export const UnknownBlock = Node.create({
  name: 'unknownBlock',
  group: 'block',
  atom: true,
  addAttributes() {
    return { raw: { default: '{}' } };
  },
  parseHTML() {
    return [{ tag: 'div[data-unknown-block]', getAttrs: (el) => ({ raw: el.getAttribute('data-raw') }) }];
  },
  renderHTML({ node }) {
    let type = '?';
    try {
      type = JSON.parse(node.attrs.raw).type;
    } catch (_) {
      /* ignora */
    }
    return ['div', { 'data-unknown-block': '', 'data-raw': node.attrs.raw, class: 'cs-unknown' }, tr('w-blocco-non-supportato-questa-versione', { type })];
  },
});

/** Segmento inline sconosciuto. */
export const UnknownInline = Node.create({
  name: 'unknownInline',
  group: 'inline',
  inline: true,
  atom: true,
  addAttributes() {
    return { raw: { default: '{}' } };
  },
  renderHTML({ node }) {
    return ['span', { class: 'cs-unknown-inline', 'data-raw': node.attrs.raw, title: tr('w-contenuto-non-supportato-questa-versione') }, '◆'];
  },
});

/** Mark sconosciuto. */
export const UnknownMark = Mark.create({
  name: 'unknownMark',
  addAttributes() {
    return { raw: { default: '""' } };
  },
  renderHTML({ mark }) {
    return ['span', { class: 'cs-unknown-mark', 'data-raw': mark.attrs.raw }, 0];
  },
});

/**
 * La maniglia ⠿ a sinistra del blocco sotto il mouse: si prende e si trascina per spostare il
 * blocco (paragrafo, titolo, elenco, citazione, immagine). È un trascinamento di ProseMirror
 * con il blocco intero selezionato: al rilascio il blocco va dove cade e sparisce da dov'era,
 * con lo stesso id. `options.enabled()` dice se si può (non in sola lettura né in modalità
 * revisione).
 */
export const BlockDrag = Extension.create({
  name: 'blockDrag',

  addOptions() {
    return { enabled: () => true };
  },

  addProseMirrorPlugins() {
    const enabled = () => this.options.enabled();
    const ours = (view) => !!(view.dragging && view.dragging.csBlockMove);
    let line = null; // la linea che mostra dove cadrà il blocco
    // Il blocco di primo livello sotto il puntatore (o il più vicino) e se si va prima o dopo.
    const dropTarget = (view, e) => {
      const kids = [...view.dom.children];
      if (!kids.length) return null;
      let el = kids.find((k) => k.getBoundingClientRect().bottom >= e.clientY) || kids[kids.length - 1];
      const r = el.getBoundingClientRect();
      const before = e.clientY < r.top + r.height / 2;
      let pos;
      try {
        pos = view.posAtDOM(el, 0);
      } catch {
        return null;
      }
      const $p = view.state.doc.resolve(Math.min(pos, view.state.doc.content.size));
      const start = $p.depth >= 1 ? $p.before(1) : pos;
      const node = view.state.doc.nodeAt(start);
      if (!node) return null;
      return { at: before ? start : start + node.nodeSize, el, before };
    };
    return [
      new Plugin({
        key: new PluginKey('blockDrag'),
        props: {
          handleDOMEvents: {
            dragover: (view, e) => {
              if (!ours(view) || !line) return false;
              const t = dropTarget(view, e);
              if (!t) return false;
              const host = view.dom.parentElement;
              const hr = host.getBoundingClientRect();
              const r = t.el.getBoundingClientRect();
              const gap = parseFloat(getComputedStyle(t.el).marginTop) || 0;
              line.style.top = `${(t.before ? r.top - gap / 2 : r.bottom + 4) - hr.top + host.scrollTop - 1}px`;
              line.style.left = `${r.left - hr.left}px`;
              line.style.width = `${r.width}px`;
              line.hidden = false;
              return false;
            },
          },
          // Il blocco va prima o dopo il blocco su cui cade (metà alta o bassa), non dove
          // sceglierebbe ProseMirror (spesso dopo un titolo).
          handleDrop: (view, e) => {
            if (!ours(view)) return false;
            const sel = view.state.selection;
            const t = dropTarget(view, e);
            if (!(sel instanceof NodeSelection) || !t) return false;
            e.preventDefault();
            const from = sel.from;
            const to = from + sel.node.nodeSize;
            if (t.at >= from && t.at <= to) return true; // dov'era
            const tr = view.state.tr.delete(from, to);
            const at = tr.mapping.map(t.at);
            tr.insert(at, sel.node);
            tr.setSelection(NodeSelection.create(tr.doc, at));
            view.dispatch(tr.setMeta('uiEvent', 'drop').scrollIntoView());
            view.focus();
            return true;
          },
        },
        view: (view) => {
          const host = view.dom.parentElement;
          host.classList.add('cs-drag-host');
          const handle = document.createElement('div');
          handle.className = 'cs-drag-handle';
          handle.draggable = true;
          handle.hidden = true;
          handle.contentEditable = 'false';
          handle.title = tr('w-trascina-spostare-blocco');
          handle.setAttribute('aria-hidden', 'true');
          handle.textContent = '⠿';
          host.append(handle);
          line = document.createElement('div');
          line.className = 'cs-drop-line';
          line.hidden = true;
          host.append(line);
          let current = null; // { pos, dom } del blocco di primo livello sotto il mouse

          const topBlock = (target) => {
            let el = target instanceof Element ? target : target && target.parentElement;
            while (el && el.parentElement !== view.dom) el = el.parentElement;
            if (!el || el.parentElement !== view.dom) return null;
            let pos;
            try {
              pos = view.posAtDOM(el, 0);
            } catch {
              return null;
            }
            const $p = view.state.doc.resolve(Math.min(pos, view.state.doc.content.size));
            const start = $p.depth >= 1 ? $p.before(1) : pos;
            const node = view.state.doc.nodeAt(start);
            return node ? { pos: start, dom: el } : null;
          };
          const show = (b) => {
            current = b;
            const hr = host.getBoundingClientRect();
            const br = b.dom.getBoundingClientRect();
            handle.style.top = `${br.top - hr.top + host.scrollTop}px`;
            handle.style.left = `${Math.max(0, br.left - hr.left + host.scrollLeft - 22)}px`;
            handle.hidden = false;
          };
          const hide = () => {
            handle.hidden = true;
            current = null;
          };
          const onMove = (e) => {
            if (!view.editable || !enabled()) return hide();
            if (e.target === handle) return;
            const b = topBlock(e.target);
            if (b) show(b);
          };
          const onLeave = (e) => {
            if (!host.contains(e.relatedTarget)) hide();
          };
          const onDragStart = (e) => {
            if (!current || !view.editable || !enabled()) {
              e.preventDefault();
              return;
            }
            const sel = NodeSelection.create(view.state.doc, current.pos);
            view.dispatch(view.state.tr.setSelection(sel));
            view.dragging = { slice: sel.content(), move: true, csBlockMove: true };
            e.dataTransfer.effectAllowed = 'move';
            e.dataTransfer.clearData();
            e.dataTransfer.setData('text/plain', sel.node.textContent);
            e.dataTransfer.setData('text/html', current.dom.outerHTML);
            e.dataTransfer.setDragImage(current.dom, 0, 0);
            host.classList.add('cs-dragging');
          };
          const onDragEnd = () => {
            host.classList.remove('cs-dragging');
            line.hidden = true;
            if (view.dragging && view.dragging.csBlockMove) view.dragging = null;
            hide();
          };
          host.addEventListener('mousemove', onMove);
          host.addEventListener('mouseleave', onLeave);
          handle.addEventListener('dragstart', onDragStart);
          handle.addEventListener('dragend', onDragEnd);
          return {
            destroy() {
              host.removeEventListener('mousemove', onMove);
              host.removeEventListener('mouseleave', onLeave);
              handle.remove();
              line.remove();
            },
          };
        },
      }),
    ];
  },
});
