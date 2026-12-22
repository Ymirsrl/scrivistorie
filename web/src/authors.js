// "Mostra gli autori": ogni blocco ha il bordo del colore di chi ne ha scritto la versione
// attuale, con nome e data al passaggio del mouse. Solo per chi può modificare (la cronologia
// è sua). Gli autori arrivano da `GET …/objects/{id}/authors` e si passano all'editor con
// `tr.setMeta(authorsKey, mappa)`; `null` toglie i colori.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { uiLang } from './i18n.js';

export const authorsKey = new PluginKey('authorMarks');

/** Un colore stabile per utente: la tinta viene dall'id. */
export function authorColor(id) {
  let h = 0;
  for (const c of String(id)) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return `hsl(${h % 360} 65% 50%)`;
}

function when(at) {
  const d = new Date(at);
  return Number.isNaN(d.getTime())
    ? ''
    : d.toLocaleString(uiLang(), { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });
}

/** Le decorazioni: una per blocco con un autore noto. */
export function buildAuthorMarks(doc, authors) {
  if (!authors) return DecorationSet.empty;
  const decos = [];
  doc.descendants((node, pos) => {
    const a = node.attrs && node.attrs.id && authors[node.attrs.id];
    if (a) {
      decos.push(
        Decoration.node(pos, pos + node.nodeSize, {
          class: 'cs-author',
          style: `--author-color: ${authorColor(a.by)}`,
          title: `${a.name} · ${when(a.at)}`,
        }),
      );
    }
    return true;
  });
  return DecorationSet.create(doc, decos);
}

export const AuthorMarks = Extension.create({
  name: 'authorMarks',

  addOptions() {
    return { authors: () => null };
  },

  addProseMirrorPlugins() {
    const initial = () => this.options.authors();
    return [
      new Plugin({
        key: authorsKey,
        state: {
          init: (_config, state) => {
            const authors = initial();
            return { authors, deco: buildAuthorMarks(state.doc, authors) };
          },
          apply: (tr, old, _oldState, state) => {
            const meta = tr.getMeta(authorsKey);
            if (meta !== undefined) return { authors: meta, deco: buildAuthorMarks(state.doc, meta) };
            if (!tr.docChanged || !old.authors) return old;
            // Si scrive: i blocchi toccati restano colorati finché non arrivano gli autori nuovi.
            return { authors: old.authors, deco: old.deco.map(tr.mapping, tr.doc) };
          },
        },
        props: {
          decorations: (state) => authorsKey.getState(state)?.deco,
        },
      }),
    ];
  },
});
