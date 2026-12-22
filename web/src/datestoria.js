// Le date della storia dei paragrafi, a margine del testo (vedi docs/calendari.md).
//
// Un paragrafo con una data mostra un segno 📅 con la data (nel calendario in cui è scritta).
// Le date arrivano con `tr.setMeta(blockDatesKey, mappa)` (id del blocco → testo); `null` le
// toglie. Si cambiano dal pulsante 📅 della barra degli strumenti.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { t } from './i18n.js';

export const blockDatesKey = new PluginKey('blockDates');

function build(doc, dates) {
  if (!dates || !dates.size) return DecorationSet.empty;
  const decos = [];
  doc.descendants((node, pos) => {
    const d = node.attrs && node.attrs.id ? dates.get(node.attrs.id) : null;
    if (d && node.isBlock) decos.push(Decoration.node(pos, pos + node.nodeSize, { class: 'cs-dated', 'data-story-date': d, title: t('w-data-storia', { d }) }));
    return node.type.name !== 'paragraph' && node.type.name !== 'heading';
  });
  return DecorationSet.create(doc, decos);
}

export const BlockDates = Extension.create({
  name: 'blockDates',

  addOptions() {
    return { dates: () => null };
  },

  addProseMirrorPlugins() {
    const opts = this.options;
    return [
      new Plugin({
        key: blockDatesKey,
        state: {
          init: (_c, state) => build(state.doc, opts.dates()),
          apply: (tr, old, _o, state) => {
            if (tr.getMeta(blockDatesKey) !== undefined) return build(state.doc, opts.dates());
            return tr.docChanged ? old.map(tr.mapping, tr.doc) : old;
          },
        },
        props: { decorations: (state) => blockDatesKey.getState(state) },
      }),
    ];
  },
});

/** L'id del paragrafo (o titolo, o voce di elenco) che contiene la posizione. */
export function textBlockAt(state, pos) {
  const $pos = state.doc.resolve(pos);
  for (let d = $pos.depth; d > 0; d -= 1) {
    const node = $pos.node(d);
    if (node.attrs && node.attrs.id && node.isBlock) return { id: node.attrs.id, text: node.textContent };
  }
  return null;
}
