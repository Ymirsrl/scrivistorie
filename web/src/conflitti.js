// I conflitti di sincronizzazione nel testo (vedi docs/sincronizzazione.md, `cs_core::unione`).
//
// Quando due computer cambiano lo stesso paragrafo, l'unione tiene tutte e due le versioni:
// quella di questo computer, una nota «⚠ Conflitto di sincronizzazione…» e quella arrivata.
// Qui la nota si riconosce (il suo testo in una qualunque lingua dell'interfaccia) e i due
// paragrafi intorno si colorano: una linea e uno sfondo per la versione di questo computer,
// altri per quella arrivata. Sulla nota, tre pulsanti risolvono il conflitto: tenere una delle
// due versioni o tutte e due. Togliendo la nota (con i pulsanti o a mano) i paragrafi tornano
// normali: lo stato del conflitto è la nota stessa, non c'è altro da ripulire.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { allTranslations, t } from './i18n.js';

export const conflictsKey = new PluginKey('syncConflicts');

let marks = null;
/** I testi della nota, in tutte le lingue. */
function markTexts() {
  if (!marks) marks = allTranslations('sync-conflict-mark');
  return marks;
}

/** `true` se il blocco è la nota di un conflitto. */
export function isConflictMark(node) {
  return node.type.name === 'paragraph' && markTexts().has(node.textContent.trim());
}

/** I conflitti del documento: per ognuno le posizioni della nota e dei blocchi prima e dopo. */
export function findConflicts(doc) {
  const blocks = [];
  doc.forEach((node, offset) => blocks.push({ node, from: offset, to: offset + node.nodeSize }));
  const out = [];
  blocks.forEach((b, i) => {
    if (!isConflictMark(b.node)) return;
    const local = i > 0 && !isConflictMark(blocks[i - 1].node) ? blocks[i - 1] : null;
    const remote = i + 1 < blocks.length && !isConflictMark(blocks[i + 1].node) ? blocks[i + 1] : null;
    out.push({ mark: b, local, remote });
  });
  return out;
}

/**
 * Risolve il conflitto la cui nota contiene la posizione `markPos`: `keep` è 'local', 'remote'
 * o 'both'.
 * Restituisce la transazione, o `null` se lì non c'è una nota.
 */
export function resolveConflict(state, markPos, keep) {
  const c = findConflicts(state.doc).find((x) => x.mark.from <= markPos && markPos < x.mark.to);
  if (!c) return null;
  const drop = [c.mark];
  if (keep === 'local' && c.remote) drop.push(c.remote);
  if (keep === 'remote' && c.local) drop.push(c.local);
  const tr = state.tr;
  // Dal fondo, così le posizioni prima restano valide.
  for (const r of drop.sort((a, b) => b.from - a.from)) tr.delete(r.from, r.to);
  return tr;
}

function build(doc, editable, onResolved) {
  const decos = [];
  for (const c of findConflicts(doc)) {
    decos.push(Decoration.node(c.mark.from, c.mark.to, { class: 'cs-conflict-note' }));
    if (c.local) decos.push(Decoration.node(c.local.from, c.local.to, { class: 'cs-conflict cs-conflict-local', 'data-conflict': t('conflict-local') }));
    if (c.remote) decos.push(Decoration.node(c.remote.from, c.remote.to, { class: 'cs-conflict cs-conflict-remote', 'data-conflict': t('conflict-remote') }));
    if (editable) {
      // In fondo alla nota, dopo il testo.
      const at = c.mark.from;
      decos.push(Decoration.widget(c.mark.to - 1, (view, getPos) => buttons(view, getPos, onResolved, !!c.local, !!c.remote), { side: 1, key: `conflict-${at}-${!!c.local}-${!!c.remote}`, ignoreSelection: true, stopEvent: () => true }));
    }
  }
  return DecorationSet.create(doc, decos);
}

/** I pulsanti sulla nota. */
function buttons(view, getPos, onResolved, hasLocal, hasRemote) {
  const box = document.createElement('span');
  box.className = 'cs-conflict-actions';
  box.contentEditable = 'false';
  const add = (keep, label, ok) => {
    if (!ok) return;
    const b = document.createElement('button');
    b.type = 'button';
    b.className = `btn-small cs-conflict-btn-${keep}`;
    b.dataset.conflictKeep = keep;
    b.textContent = label;
    // Il clic non sposta il cursore; la nota si trova dalla posizione del pulsante.
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', (e) => {
      e.preventDefault();
      const pos = getPos();
      if (pos == null || !view.editable) return;
      const tr = resolveConflict(view.state, pos, keep);
      if (tr) {
        view.dispatch(tr);
        view.focus();
        onResolved();
      }
    });
    box.append(b);
  };
  add('local', t('conflict-keep-local'), hasLocal);
  add('remote', t('conflict-keep-remote'), hasRemote);
  add('both', t('conflict-keep-both'), hasLocal || hasRemote);
  return box;
}

export const SyncConflicts = Extension.create({
  name: 'syncConflicts',

  addOptions() {
    return { onResolved: () => {} };
  },

  addProseMirrorPlugins() {
    const opts = this.options;
    return [
      new Plugin({
        key: conflictsKey,
        state: {
          init: (_c, state) => ({ editable: true, set: build(state.doc, true, opts.onResolved) }),
          apply: (tr, old, _o, state) => {
            const editable = tr.getMeta(conflictsKey)?.editable ?? old.editable;
            if (tr.docChanged || editable !== old.editable) return { editable, set: build(state.doc, editable, opts.onResolved) };
            return old;
          },
        },
        props: {
          decorations: (state) => conflictsKey.getState(state).set,
        },
        view: (view) => {
          // Senza permesso di scrivere i pulsanti non ci sono (i colori sì).
          const sync = () => {
            if (conflictsKey.getState(view.state).editable !== view.editable) {
              view.dispatch(view.state.tr.setMeta(conflictsKey, { editable: view.editable }).setMeta('addToHistory', false));
            }
          };
          queueMicrotask(sync);
          return { update: () => queueMicrotask(sync) };
        },
      }),
    ];
  },
});
