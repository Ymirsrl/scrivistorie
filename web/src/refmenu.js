// Menu dei riferimenti. Si apre in due modi:
//
// - scrivendo `[[` seguito da qualche lettera: il testo dopo `[[` è la ricerca, e Invio
//   inserisce il riferimento con il titolo dell'oggetto, oppure con l'alias trovato
//   ("Smith" per John Smith, se "Smith" è tra i suoi alias);
// - selezionando del testo e premendo `[` (o il pulsante `[[` della barra): il menu ha un
//   campo di ricerca che parte dal testo selezionato, e il testo selezionato diventa il
//   riferimento così com'è ("John entrò": "John" punta a John Smith).
//
// In fondo all'elenco ci sono le voci per creare al volo un nuovo oggetto.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { menuItems } from './names.js';
import { t } from './i18n.js';

export const refMenuKey = new PluginKey('refMenu');

const TRIGGER = /\[\[([^[\]\n￼]{0,60})$/;

/** Tipi proposti per la creazione al volo. */
const CREATE_TYPES = [
  ['personaggio', 'personaggio'],
  ['luogo', 'luogo'],
  ['oggetto', 'oggetto'],
  ['appunto', 'appunto'],
];

function computeState(tr, prev, state) {
  const meta = tr.getMeta(refMenuKey);
  // Modo "selezione": resta aperto finché il documento e la selezione non cambiano.
  if (meta && meta.selection) return { active: true, mode: 'selection', ...meta.selection };
  if (prev.mode === 'selection') {
    if (meta && meta.close) return { active: false };
    if (!tr.docChanged && !tr.selectionSet) return prev;
    return { active: false };
  }
  const sel = state.selection;
  if (!sel.empty) return { active: false };
  const $from = sel.$from;
  if (!$from.parent.isTextblock) return { active: false };
  const before = $from.parent.textBetween(0, $from.parentOffset, undefined, '￼');
  const m = TRIGGER.exec(before);
  if (!m) return { active: false };
  const from = $from.pos - m[0].length;
  const dismissedAt = meta && meta.dismiss ? from : prev.dismissedAt;
  if (dismissedAt === from) return { active: false, dismissedAt };
  return { active: true, mode: 'typed', from, to: $from.pos, query: m[1] };
}

/**
 * Apre il menu per collegare il testo selezionato. Restituisce `false` se la selezione è
 * vuota, sta su più paragrafi o contiene già un riferimento.
 */
export function linkSelection(view) {
  const { from, to, $from, $to, empty } = view.state.selection;
  if (empty || !$from.sameParent($to) || !$from.parent.isTextblock) return false;
  let hasRef = false;
  view.state.doc.nodesBetween(from, to, (n) => {
    if (n.type.name === 'ref') hasRef = true;
  });
  if (hasRef) return false;
  const anchor = view.state.doc.textBetween(from, to, ' ').replace(/\s+/g, ' ').trim();
  if (!anchor) return false;
  view.dispatch(view.state.tr.setMeta(refMenuKey, { selection: { from, to, anchor, query: anchor } }));
  return true;
}

/**
 * `search(query)` → Promise di [{id, title, type, aliases}];
 * `create(type, title)` → Promise dell'id del nuovo oggetto.
 */
export const RefMenu = Extension.create({
  name: 'refMenu',

  addOptions() {
    return { search: async () => [], create: async () => null };
  },

  addProseMirrorPlugins() {
    const options = this.options;
    let popup = null;
    let list = null;
    let input = null;
    let items = [];
    let selected = 0;
    let lastQuery = null;
    let shownFor = null; // il menu "selezione" aperto ora (per accorgersi di una nuova apertura)
    let timer = null;
    let requestSeq = 0;
    let currentView = null;

    const render = (view) => {
      if (!list) return;
      list.innerHTML = '';
      if (!items.length) {
        const empty = document.createElement('div');
        empty.className = 'refmenu-empty';
        empty.textContent = t('w-scrivi-cercare-elemento');
        list.append(empty);
      }
      items.forEach((it, i) => {
        const row = document.createElement('div');
        row.className = 'refmenu-item' + (i === selected ? ' selected' : '') + (it.kind === 'create' ? ' create' : '');
        const title = document.createElement('span');
        title.className = 'refmenu-title';
        title.textContent = it.label;
        const type = document.createElement('span');
        type.className = 'refmenu-type';
        type.textContent = it.typeLabel || '';
        row.append(title, type);
        row.addEventListener('mousedown', (e) => {
          e.preventDefault();
          pick(view, i);
        });
        list.append(row);
      });
    };

    const hide = () => {
      if (popup) popup.hidden = true;
      lastQuery = null;
      shownFor = null;
    };

    const position = (view, from) => {
      const c = view.coordsAtPos(from);
      popup.style.left = `${Math.round(Math.min(c.left, window.innerWidth - 380))}px`;
      popup.style.top = `${Math.round(c.bottom + 4)}px`;
    };

    const load = (view, query) => {
      clearTimeout(timer);
      const seq = ++requestSeq;
      timer = setTimeout(async () => {
        let found = [];
        if (query.trim()) {
          try {
            found = await options.search(query.trim());
          } catch (_) {
            found = [];
          }
        }
        if (seq !== requestSeq) return;
        items = menuItems(found, query).slice(0, 10);
        if (query.trim()) {
          for (const [type, label] of CREATE_TYPES) {
            items.push({ kind: 'create', type, label: t('w-crea', { v0: query.trim() }), typeLabel: t('w-nuovo', { label }) });
          }
        }
        selected = 0;
        render(view);
      }, 120);
    };

    const close = (view) => {
      const st = refMenuKey.getState(view.state);
      if (st && st.mode === 'selection') view.dispatch(view.state.tr.setMeta(refMenuKey, { close: true }));
      else view.dispatch(view.state.tr.setMeta(refMenuKey, { dismiss: true }));
      view.focus();
    };

    const pick = async (view, index) => {
      const st = refMenuKey.getState(view.state);
      const it = items[index];
      if (!st || !st.active || !it) return;
      const query = st.mode === 'selection' ? input.value.trim() : st.query.trim();
      let target = it.id;
      // Dal testo selezionato il riferimento mostra proprio quel testo.
      let anchor = st.mode === 'selection' ? st.anchor : it.anchor;
      if (it.kind === 'create') {
        target = await options.create(it.type, query);
        if (!target) return;
        if (st.mode !== 'selection') anchor = query;
      }
      const now = refMenuKey.getState(view.state);
      if (!now || !now.active) return;
      const { schema } = view.state;
      const node = schema.nodes.ref.create({ target, anchor, display: 'static' });
      const nodes = now.mode === 'selection' ? [node] : [node, schema.text(' ')];
      view.dispatch(view.state.tr.replaceWith(now.from, now.to, nodes).setMeta(refMenuKey, { close: true }).scrollIntoView());
      view.focus();
      hide();
    };

    const onKey = (view, event) => {
      if (event.key === 'Escape') {
        close(view);
        return true;
      }
      if (!items.length) return false;
      if (event.key === 'ArrowDown') {
        selected = (selected + 1) % items.length;
        render(view);
        return true;
      }
      if (event.key === 'ArrowUp') {
        selected = (selected - 1 + items.length) % items.length;
        render(view);
        return true;
      }
      if (event.key === 'Enter' || event.key === 'Tab') {
        pick(view, selected);
        return true;
      }
      return false;
    };

    return [
      new Plugin({
        key: refMenuKey,
        state: {
          init: () => ({ active: false }),
          apply: (tr, prev, _old, state) => computeState(tr, prev, state),
        },
        view: (view) => {
          currentView = view;
          popup = document.createElement('div');
          popup.className = 'refmenu';
          popup.hidden = true;
          // Campo di ricerca, usato solo nel modo "selezione".
          input = document.createElement('input');
          input.className = 'refmenu-input';
          input.placeholder = t('w-cerca-elemento-collegare');
          input.setAttribute('aria-label', t('det-link-target'));
          input.addEventListener('input', () => load(currentView, input.value));
          input.addEventListener('keydown', (e) => {
            if (onKey(currentView, e)) e.preventDefault();
          });
          input.addEventListener('blur', () => {
            // Clic fuori dal menu: si chiude. I clic sulle voci non tolgono il fuoco (mousedown).
            setTimeout(() => {
              const st = currentView && !currentView.isDestroyed && refMenuKey.getState(currentView.state);
              if (st && st.mode === 'selection' && document.activeElement !== input) {
                currentView.dispatch(currentView.state.tr.setMeta(refMenuKey, { close: true }));
              }
            }, 0);
          });
          list = document.createElement('div');
          popup.append(input, list);
          document.body.append(popup);
          return {
            update: (v) => {
              currentView = v;
              const st = refMenuKey.getState(v.state);
              if (!st.active) return hide();
              popup.hidden = false;
              position(v, st.from);
              if (st.mode === 'selection') {
                input.hidden = false;
                const key = `${st.from}:${st.to}`;
                if (shownFor !== key) {
                  shownFor = key;
                  input.value = st.query;
                  load(v, st.query);
                  setTimeout(() => {
                    input.focus();
                    input.select();
                  }, 0);
                }
                return;
              }
              input.hidden = true;
              if (st.query !== lastQuery) {
                lastQuery = st.query;
                load(v, st.query);
              }
            },
            destroy: () => {
              clearTimeout(timer);
              popup.remove();
              popup = null;
            },
          };
        },
        props: {
          // Con del testo selezionato, `[` apre il menu invece di sostituire la selezione.
          handleTextInput: (view, _from, _to, text) => {
            if (text !== '[' || view.state.selection.empty) return false;
            return linkSelection(view);
          },
          handleKeyDown: (view, event) => {
            const st = refMenuKey.getState(view.state);
            if (!st.active || st.mode === 'selection') return false;
            return onKey(view, event);
          },
        },
      }),
    ];
  },
});
