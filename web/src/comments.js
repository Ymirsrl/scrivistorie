// Evidenziazione nel testo dei commenti aperti.
//
// Un commento indica un blocco e, di solito, un intervallo (`from`/`to`, in punti di codice:
// un riferimento vale 1) con la citazione del testo. Il testo intanto può cambiare, quindi
// a ogni modifica del documento l'intervallo si ricalcola:
// 1. se lì c'è ancora la citazione, si usa l'intervallo salvato;
// 2. altrimenti si cerca la citazione nel blocco (l'occorrenza più vicina a quella originale);
// 3. se non si trova, o il commento è sull'intero blocco, si segna il blocco intero.
// I commenti risolti, le risposte e quelli staccati non si evidenziano.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';

export const commentsKey = new PluginKey('commentMarks');

/**
 * Le unità del contenuto inline di un blocco, come le conta il commento: un punto di codice
 * per carattere, uno per riferimento (con il suo testo, come nella citazione). `pos[i]` è la
 * posizione ProseMirror dell'unità `i` relativa all'inizio del contenuto; `pos[n]` la fine.
 */
export function blockUnits(block) {
  const units = [];
  const pos = [];
  let p = 0;
  block.content.forEach((child) => {
    if (child.isText) {
      for (const ch of child.text) {
        units.push(ch);
        pos.push(p);
        p += ch.length;
      }
    } else {
      units.push((child.attrs && child.attrs.anchor) || '￼');
      pos.push(p);
      p += child.nodeSize;
    }
  });
  pos.push(p);
  return { units, pos };
}

/** Le occorrenze di `quote` che iniziano e finiscono al confine di un'unità: [inizio, fine). */
function occurrences(units, quote) {
  const out = [];
  for (let i = 0; i < units.length; i++) {
    let s = '';
    let j = i;
    while (j < units.length && s.length < quote.length) {
      s += units[j++];
      if (!quote.startsWith(s)) break;
    }
    if (s === quote) out.push([i, j]);
  }
  return out;
}

/**
 * Dove sta ora il testo commentato nel blocco: [da, a) in posizioni relative al contenuto,
 * oppure `null` se non si ritrova.
 */
export function locate(block, from, to, quote) {
  const { units, pos } = blockUnits(block);
  const n = units.length;
  const valid = Number.isInteger(from) && Number.isInteger(to) && from >= 0 && to > from && to <= n;
  if (!quote) return valid ? [pos[from], pos[to]] : null;
  if (valid && units.slice(from, to).join('') === quote) return [pos[from], pos[to]];
  const found = occurrences(units, quote);
  if (!found.length) return null;
  const near = Number.isInteger(from) ? from : 0;
  found.sort((x, y) => Math.abs(x[0] - near) - Math.abs(y[0] - near));
  return [pos[found[0][0]], pos[found[0][1]]];
}

/** Decorazioni e posizioni (per id) dei commenti nel documento. */
export function buildMarks(doc, comments) {
  const byBlock = new Map();
  for (const c of comments || []) {
    // I suggerimenti hanno le loro evidenziazioni (suggestions.js) finché sono aperti; accettati
    // o rifiutati non sono più commenti sul testo: il blocco torna testo normale.
    if (c.proposta || c.status === 'risolto' || c.parent || c.detached || !c.block) continue;
    if (!byBlock.has(c.block)) byBlock.set(c.block, []);
    byBlock.get(c.block).push(c);
  }
  const decos = [];
  const ranges = new Map();
  if (byBlock.size) {
    doc.descendants((node, p) => {
      const list = node.attrs && node.attrs.id && byBlock.get(node.attrs.id);
      if (!list) return true;
      for (const c of list) {
        const r = node.inlineContent ? locate(node, c.from, c.to, c.quote) : null;
        if (r && r[1] > r[0]) {
          const range = { from: p + 1 + r[0], to: p + 1 + r[1] };
          decos.push(Decoration.inline(range.from, range.to, { class: 'cs-comment-mark', 'data-comment': c.id }));
          ranges.set(c.id, range);
        } else {
          decos.push(Decoration.node(p, p + node.nodeSize, { class: 'cs-comment-block', 'data-comment': c.id }));
          ranges.set(c.id, { from: p, to: p + node.nodeSize, block: true });
        }
      }
      return true;
    });
  }
  return { deco: DecorationSet.create(doc, decos), ranges };
}

/**
 * Estensione Tiptap. `comments()` dà i commenti iniziali; poi si aggiornano con
 * `tr.setMeta(commentsKey, elenco)`.
 */
export const CommentMarks = Extension.create({
  name: 'commentMarks',
  addOptions() {
    return { comments: () => [] };
  },
  addProseMirrorPlugins() {
    const initial = this.options.comments;
    return [
      new Plugin({
        key: commentsKey,
        state: {
          init: (_, state) => {
            const comments = initial() || [];
            return { comments, ...buildMarks(state.doc, comments) };
          },
          apply: (tr, old, _oldState, state) => {
            const meta = tr.getMeta(commentsKey);
            if (meta) return { comments: meta, ...buildMarks(state.doc, meta) };
            if (tr.docChanged) return { comments: old.comments, ...buildMarks(state.doc, old.comments) };
            return old;
          },
        },
        props: {
          decorations: (state) => commentsKey.getState(state).deco,
        },
      }),
    ];
  },
});
