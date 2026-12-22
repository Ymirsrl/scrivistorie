import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { inlineOffset, selectionAnchor } from '../src/model.js';

// Nodi ProseMirror finti ( bastano le proprietà che usa model.js): un testo conta i
// caratteri, un atomo (per esempio un riferimento) vale 1.
const textNode = (text) => ({ isText: true, text, nodeSize: text.length, attrs: {} });
const refNode = (anchor) => ({ isText: false, nodeSize: 1, attrs: { anchor } });
const blockNode = (children, id = 'b1') => ({
  type: { name: 'paragraph' },
  attrs: { id },
  content: { forEach: (f) => children.forEach(f) },
});

test('inlineOffset conta i punti di codice, i riferimenti valgono 1', () => {
  // "Quando " (7) + rif (1) + " entrò" (6) = 14; gli emoji fuori dal BMP valgono 1, non 2.
  const b = blockNode([textNode('Quando '), refNode('Anna'), textNode(' entrò 😀!')]);
  assert.equal(inlineOffset(b, 0), 0);
  assert.equal(inlineOffset(b, 7), 7); // prima del riferimento
  assert.equal(inlineOffset(b, 8), 8); // il riferimento vale 1
  assert.equal(inlineOffset(b, 14), 14);
  assert.equal(inlineOffset(b, 15), 15); // 😀 conta 1 punto di codice, non 2 unità UTF-16
  assert.equal(inlineOffset(b, 100), 17); // oltre la fine: si ferma alla lunghezza (7 + 1 + 9)
});

function mockState(children, from, to) {
  const block = blockNode(children);
  const doc = {
    textBetween: () => 'citazione di prova',
    resolve: () => ({
      depth: 1,
      node: (d) => (d === 1 ? block : { type: { name: 'doc' }, attrs: {} }),
      before: (d) => (d === 1 ? 0 : -1),
    }),
  };
  return { doc, selection: { from, to, empty: from === to } };
}

test('selectionAnchor: intervallo dentro il blocco di testo', () => {
  const children = [textNode('Quando '), refNode('Anna'), textNode(' entrò, il fuoco era spento.')];
  // posizioni PM: il contenuto del blocco inizia a 1; "Anna" è il riferimento a posizione 8.
  const a = selectionAnchor(mockState(children, 1 + 7, 1 + 8));
  assert.deepEqual(a, { block: 'b1', da: 7, a: 8, citazione: 'citazione di prova' });
});

test('selectionAnchor: senza selezione o fuori da un blocco → null o ancora senza intervallo', () => {
  const children = [textNode('testo')];
  assert.equal(selectionAnchor(mockState(children, 3, 3)), null);
  // selezione che esce dal blocco: gli offset si tagliano alla fine del blocco
  const a = selectionAnchor(mockState(children, 1 + 2, 1 + 99));
  assert.deepEqual(a, { block: 'b1', da: 2, a: 5, citazione: 'citazione di prova' });
});

// --- evidenziazione nel testo (comments.js) ---
import { blockUnits, locate } from '../src/comments.js';

const para = (children) => ({ content: { forEach: (f) => children.forEach(f) } });

test('blockUnits: un punto di codice per carattere, un riferimento vale 1 con il suo testo', () => {
  const { units, pos } = blockUnits(para([textNode('Ciao 😀 '), refNode('Anna'), textNode('!')]));
  assert.deepEqual(units, ['C', 'i', 'a', 'o', ' ', '😀', ' ', 'Anna', '!']);
  // 😀 occupa due unità UTF-16 in ProseMirror.
  assert.deepEqual(pos, [0, 1, 2, 3, 4, 5, 7, 8, 9, 10]);
});

test('locate: intervallo salvato, citazione ritrovata dopo una modifica, citazione sparita', () => {
  const b = para([textNode('Quando Anna entrò, il fuoco era spento.')]);
  assert.deepEqual(locate(b, 7, 11, 'Anna'), [7, 11]);
  // Testo aggiunto prima: l'intervallo salvato non torna, la citazione sì.
  const b2 = para([textNode('Era notte. Quando Anna entrò, il fuoco era spento.')]);
  assert.deepEqual(locate(b2, 7, 11, 'Anna'), [18, 22]);
  // Due occorrenze: la più vicina a quella originale.
  const b3 = para([textNode('Anna e poi ancora Anna')]);
  assert.deepEqual(locate(b3, 17, 21, 'Anna'), [18, 22]);
  // La citazione non c'è più: null (si segna il blocco intero).
  assert.equal(locate(para([textNode('Tutt\'altro testo')]), 0, 4, 'Anna'), null);
  // Senza citazione vale l'intervallo, se sta nel blocco.
  assert.deepEqual(locate(b, 0, 6, ''), [0, 6]);
  assert.equal(locate(b, 0, 600, ''), null);
  // Con un riferimento nella citazione.
  const b4 = para([textNode('Vide '), refNode('Anna'), textNode(' tardi')]);
  assert.deepEqual(locate(b4, 5, 6, 'Anna'), [5, 6]);
});
