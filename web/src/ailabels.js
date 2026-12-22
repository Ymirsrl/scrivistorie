// Gli id dei blocchi che usa l'AI (b1, b2…) a margine del testo (vedi docs/ai-piano.md).
//
// Il modello indica i punti del testo con l'id breve del blocco (paragrafo, titolo, cambio di
// scena, elenco intero) dato quando l'ha letto. Gli id non sono numeri di riga: restano gli
// stessi anche se si aggiungono paragrafi, e continuano da un testo all'altro dello stesso
// dialogo. Per questo accanto a ogni blocco letto si mostra il suo id, così come lo usa l'AI.
//
// Le etichette arrivano con `tr.setMeta(aiLabelsKey, mappa)` (id del blocco → "b2"); `null` le
// toglie.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';

export const aiLabelsKey = new PluginKey('aiLabels');

function build(doc, labels) {
  if (!labels || !labels.size) return DecorationSet.empty;
  const decos = [];
  doc.forEach((node, offset) => {
    const l = node.attrs && node.attrs.id ? labels.get(node.attrs.id) : null;
    if (l) decos.push(Decoration.node(offset, offset + node.nodeSize, { class: 'cs-ai-labelled', 'data-ai-label': l }));
  });
  return DecorationSet.create(doc, decos);
}

export const AiLabels = Extension.create({
  name: 'aiLabels',

  addOptions() {
    return { labels: () => null };
  },

  addProseMirrorPlugins() {
    const opts = this.options;
    return [
      new Plugin({
        key: aiLabelsKey,
        state: {
          init: (_c, state) => build(state.doc, opts.labels()),
          apply: (tr, old, _o, state) => {
            if (tr.getMeta(aiLabelsKey) !== undefined || tr.docChanged) return build(state.doc, opts.labels());
            return old;
          },
        },
        props: { decorations: (state) => aiLabelsKey.getState(state) },
      }),
    ];
  },
});

/** Il blocco di primo livello che contiene la posizione: indice (da 0), totale, id. */
export function blockAt(doc, pos) {
  let found = null;
  let i = 0;
  doc.forEach((node, offset) => {
    if (!found && pos >= offset && pos <= offset + node.nodeSize) found = { index: i, id: node.attrs && node.attrs.id };
    i += 1;
  });
  return found ? { ...found, total: doc.childCount } : null;
}
