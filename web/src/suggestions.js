// Suggerimenti nell'editor (vedi docs/revisione.md).
//
// - In modalità revisione le modifiche non si salvano: diventano proposte, una per blocco,
//   inviate con "Invia i suggerimenti" (`opsToProposals`).
// - I suggerimenti aperti si vedono nel testo: il blocco interessato è evidenziato e sotto
//   compare la proposta, con le parole aggiunte e tolte e i pulsanti per decidere
//   (`SuggestionMarks`). I suggerimenti arrivano con i commenti (sono commenti con una
//   `proposta`) e si aggiornano con loro.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { commentsKey } from './comments.js';
import { blockText, wordDiff } from './merge.js';
import { t } from './i18n.js';

export const suggestionsKey = new PluginKey('suggestionMarks');

/**
 * Gli spostamenti tra due ordini di blocchi, come proposte: i blocchi che restano nell'ordine
 * di prima sono la sottosequenza crescente più lunga; gli altri si sono spostati, e quelli
 * vicini formano una proposta sola (per esempio un capitolo con il suo testo), da mettere
 * dopo il blocco fermo che li precede. I blocchi nuovi o tolti non contano.
 */
export function moveProposals(beforeIds, afterIds) {
  const pos = new Map(beforeIds.map((id, i) => [id, i]));
  const kept = afterIds.filter((id) => pos.has(id));
  // Sottosequenza crescente più lunga delle posizioni di prima (O(n log n)).
  const seq = kept.map((id) => pos.get(id));
  const tails = [];
  const tailIdx = [];
  const prev = new Array(seq.length).fill(-1);
  seq.forEach((v, i) => {
    let lo = 0;
    let hi = tails.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (tails[mid] < v) lo = mid + 1;
      else hi = mid;
    }
    tails[lo] = v;
    tailIdx[lo] = i;
    prev[i] = lo > 0 ? tailIdx[lo - 1] : -1;
  });
  const stable = new Set();
  for (let i = tailIdx[tails.length - 1] ?? -1; i >= 0; i = prev[i]) stable.add(kept[i]);
  const out = [];
  let lastStable = null;
  let group = null;
  for (const id of kept) {
    if (stable.has(id)) {
      lastStable = id;
      group = null;
    } else if (group) {
      group.blocchi.push(id);
    } else {
      group = { azione: 'spostamento', blocchi: [id], dopo_il_blocco: lastStable };
      out.push(group);
    }
  }
  return out;
}

/**
 * Le operazioni dell'editor come proposte, una per blocco: modifica, eliminazione,
 * inserimento (i blocchi nuovi uno dopo l'altro vanno in una proposta sola). Con `after` (i
 * blocchi dell'editor) anche gli spostamenti, calcolati da `moveProposals`; senza, gli
 * spostamenti si contano in `skipped`. Restituisce `{ proposte, skipped }`.
 */
export function opsToProposals(ops, blocks, hashes, after) {
  const before = new Map((blocks || []).map((b) => [b.id, b]));
  const proposte = [];
  let skipped = 0;
  for (const op of ops) {
    if (op.op === 'update_block') {
      proposte.push({ azione: 'modifica', blocco: op.id, base: hashes[op.id], prima: before.get(op.id), dopo: op.block });
    } else if (op.op === 'delete_block') {
      proposte.push({ azione: 'eliminazione', blocco: op.id, base: hashes[op.id], prima: before.get(op.id) });
    } else if (op.op === 'insert_block') {
      const last = proposte[proposte.length - 1];
      if (last && last.azione === 'inserimento' && last.nuovi[last.nuovi.length - 1].id === op.after) last.nuovi.push(op.block);
      else proposte.push({ azione: 'inserimento', nuovi: [op.block], dopo_il_blocco: op.after });
    } else if (!after) skipped += 1;
  }
  if (after && ops.some((op) => op.op === 'move_block')) {
    proposte.push(...moveProposals((blocks || []).map((b) => b.id), after.map((b) => b.id)));
  }
  return { proposte, skipped };
}

/** I suggerimenti ancora da decidere, tra i commenti di un documento. */
export function openSuggestions(comments) {
  return (comments || []).filter((c) => c.proposta && c.status === 'aperto' && !c.parent);
}

// Il messaggio per ogni genere di proposta (`sugg-action-…`).
const ACTION = { modifica: 'sugg-action-modifica', eliminazione: 'sugg-action-eliminazione', inserimento: 'sugg-action-inserimento', spostamento: 'sugg-action-spostamento', campo: 'sugg-action-campo', oggetto: 'sugg-action-oggetto' };

function diffNode(segments) {
  const p = document.createElement('p');
  p.className = 'cs-suggestion-diff';
  for (const s of segments) {
    if (s.op === 'eq') p.append(s.text);
    else {
      const e = document.createElement(s.op === 'ins' ? 'ins' : 'del');
      e.textContent = s.text;
      p.append(e);
    }
  }
  return p;
}

/** Un'eliminazione di più blocchi insieme (da «Dividi…»), non di un blocco solo. */
const isRange = (p) => p.azione === 'eliminazione' && (p.blocchi || []).length > 0;

/** Il riquadro di una proposta sotto il blocco. */
function widget(c, currentText, opts) {
  const p = c.proposta;
  const box = document.createElement('div');
  box.className = `cs-suggestion cs-suggestion-${p.azione}`;
  box.contentEditable = 'false';
  box.dataset.suggestion = c.id;
  const head = document.createElement('p');
  head.className = 'cs-suggestion-head';
  // In locale l'autore sei tu (`you`, «Tu»): «Hai proposto di…».
  const via = c.via_ai ? t('w-ai', { via_ai: c.via_ai }) : '';
  // Un intervallo da eliminare (da «Dividi…», 6 dicembre 2026): quanti blocchi, e dove sono copiati.
  const range = isRange(p);
  const n = (p.blocchi || []).length;
  const action = range
    ? (p.copiati_in && p.etichetta ? t('sugg-action-range-copied', { n, title: p.etichetta }) : t('sugg-action-range', { n }))
    : ACTION[p.azione] ? t(ACTION[p.azione]) : p.azione;
  head.textContent = c.autore_nome === t('you')
    ? t('sugg-head-you', { via, action })
    : t('sugg-head', { who: c.autore_nome || t('sugg-someone'), via, action });
  box.append(head);
  if (range) { /* i blocchi sono evidenziati nel testo: basta la riga in testa */ }
  else if (p.azione === 'modifica') box.append(diffNode(wordDiff(currentText, blockText(p.dopo))));
  else if (p.azione === 'eliminazione') box.append(diffNode([{ op: 'del', text: currentText }]));
  else if (p.azione === 'spostamento') {
    const n = (p.blocchi || []).length;
    const what = n > 2 ? t('w-questo-blocco-seguono', { v0: n - 1 }) : n === 2 ? t('w-questo-blocco-quello-segue') : t('w-questo-blocco');
    const where = p.dopo_il_blocco ? (p.etichetta_dove ? t('w-dopo', { etichetta_dove: p.etichetta_dove }) : t('w-piu-avanti-testo')) : t('w-all-inizio-testo');
    const line = document.createElement('p');
    line.className = 'cs-suggestion-diff cs-suggestion-move';
    line.textContent = `↕ ${what} ${where}`;
    box.append(line);
  }
  else box.append(...(p.nuovi || []).map((b) => diffNode([{ op: 'ins', text: blockText(b) }])));
  const actions = document.createElement('div');
  actions.className = 'cs-suggestion-actions';
  const button = (label, action, cls) => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = `btn-small ${cls || ''}`;
    b.textContent = label;
    b.dataset.suggestionAction = action;
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', (e) => {
      e.preventDefault();
      opts.onAction(action, c.id);
    });
    actions.append(b);
  };
  // Il figlio con la copia, da aprire accanto per confrontare.
  if (range && p.copiati_in) button(p.etichetta ? t('sugg-open-copy', { title: p.etichetta }) : t('sugg-open-copy-untitled'), 'open-copy');
  if (opts.canDecide()) {
    button(t('det-accept'), 'accept', 'btn-accept');
    button(t('det-reject'), 'reject');
  }
  // Chi l'ha proposta può ritirarla: la proposta si cancella.
  if (c.mio && opts.canWithdraw()) button(t('det-withdraw-change'), 'withdraw');
  // Una proposta dell'AI, per chi l'ha chiesta: il dialogo da cui viene, e rifarla.
  if (c.mio && c.dialogo_ai && opts.aiAvailable()) {
    button(t('det-open-dialog'), 'open-dialog');
    button(t('det-redo'), 'redo');
  }
  if (actions.childNodes.length) box.append(actions);
  return box;
}

/** Il segno nel punto in cui andrebbero i blocchi di uno spostamento. */
function moveMarker(p) {
  const m = document.createElement('div');
  m.className = 'cs-move-target';
  m.contentEditable = 'false';
  m.textContent = t('sugg-move-here', { label: p.etichetta || t('sugg-moved-block') });
  return m;
}

/** Le decorazioni dei suggerimenti aperti. */
export function buildSuggestionMarks(doc, comments, opts) {
  const list = openSuggestions(comments);
  if (!list.length) return DecorationSet.empty;
  const pos = new Map();
  doc.forEach((node, offset) => {
    if (node.attrs && node.attrs.id) pos.set(node.attrs.id, { from: offset, to: offset + node.nodeSize, node });
  });
  const decos = [];
  for (const c of list) {
    const p = c.proposta;
    const anchor = pos.get(c.block);
    if (!anchor) continue;
    const text = anchor.node.textContent;
    if (p.azione === 'spostamento') {
      // I blocchi da spostare evidenziati; il riquadro dopo l'ultimo; un segno nel punto d'arrivo.
      const moved = (p.blocchi || []).map((id) => pos.get(id)).filter(Boolean);
      for (const m of moved) decos.push(Decoration.node(m.from, m.to, { class: 'cs-suggested cs-suggested-move' }));
      const lastMoved = moved[moved.length - 1] || anchor;
      decos.push(Decoration.widget(lastMoved.to, () => widget(c, '', opts), { side: 1, key: `s-${c.id}`, stopEvent: () => true, ignoreSelection: true }));
      const target = p.dopo_il_blocco ? pos.get(p.dopo_il_blocco) : null;
      if (target || !p.dopo_il_blocco) {
        const at = target ? target.to : 0;
        decos.push(Decoration.widget(at, () => moveMarker(p), { side: target ? 1 : -1, key: `m-${c.id}`, ignoreSelection: true }));
      }
      continue;
    }
    if (isRange(p)) {
      // Come lo spostamento: tutti i blocchi evidenziati, il riquadro dopo l'ultimo.
      const gone = p.blocchi.map((id) => pos.get(id)).filter(Boolean);
      for (const m of gone) decos.push(Decoration.node(m.from, m.to, { class: 'cs-suggested cs-suggested-delete' }));
      const last = gone[gone.length - 1] || anchor;
      decos.push(Decoration.widget(last.to, () => widget(c, '', opts), { side: 1, key: `s-${c.id}-${gone.length}`, stopEvent: () => true, ignoreSelection: true }));
      continue;
    }
    if (p.azione === 'modifica' || p.azione === 'eliminazione') {
      decos.push(Decoration.node(anchor.from, anchor.to, { class: p.azione === 'eliminazione' ? 'cs-suggested cs-suggested-delete' : 'cs-suggested' }));
      decos.push(Decoration.widget(anchor.to, () => widget(c, text, opts), { side: 1, key: `s-${c.id}-${text.length}`, stopEvent: () => true, ignoreSelection: true }));
    } else {
      // Un inserimento all'inizio va prima del primo blocco; gli altri dopo il loro blocco.
      const at = p.dopo_il_blocco ? anchor.to : anchor.from;
      decos.push(Decoration.widget(at, () => widget(c, '', opts), { side: p.dopo_il_blocco ? 1 : -1, key: `s-${c.id}`, stopEvent: () => true, ignoreSelection: true }));
    }
  }
  return DecorationSet.create(doc, decos);
}

export const SuggestionMarks = Extension.create({
  name: 'suggestionMarks',

  addOptions() {
    return { comments: () => [], canDecide: () => false, canWithdraw: () => false, aiAvailable: () => false, onAction: () => {} };
  },

  addProseMirrorPlugins() {
    const opts = this.options;
    return [
      new Plugin({
        key: suggestionsKey,
        state: {
          init: (_c, state) => buildSuggestionMarks(state.doc, opts.comments(), opts),
          apply: (tr, old, _o, state) => {
            if (tr.getMeta(commentsKey) !== undefined || tr.getMeta(suggestionsKey) !== undefined || tr.docChanged) {
              return buildSuggestionMarks(state.doc, opts.comments(), opts);
            }
            return old;
          },
        },
        props: { decorations: (state) => suggestionsKey.getState(state) },
      }),
    ];
  },
});
