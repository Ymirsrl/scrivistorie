import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { moveProposals, opsToProposals } from '../src/suggestions.js';
import { diffOps } from '../src/model.js';

const ids = (s) => s.split('');

test('uno spostamento in avanti è il blocco che si sposta, non gli altri', () => {
  // A in fondo: non «B e C all'inizio».
  assert.deepEqual(moveProposals(ids('ABC'), ids('BCA')), [{ azione: 'spostamento', blocchi: ['A'], dopo_il_blocco: 'C' }]);
  // C all'inizio.
  assert.deepEqual(moveProposals(ids('ABC'), ids('CAB')), [{ azione: 'spostamento', blocchi: ['C'], dopo_il_blocco: null }]);
});

test('un capitolo con il suo testo è una proposta sola', () => {
  // H1 a b | H2 c d | e  →  H2 c d spostati prima di H1.
  assert.deepEqual(moveProposals(ids('HabKcde'), ids('KcdHabe')), [{ azione: 'spostamento', blocchi: ['K', 'c', 'd'], dopo_il_blocco: null }]);
  // Due spostamenti separati.
  assert.deepEqual(moveProposals(ids('ABCDEF'), ids('BACDFE')).length, 2);
});

test('blocchi nuovi e tolti non contano; senza spostamenti niente', () => {
  assert.deepEqual(moveProposals(ids('ABC'), ids('AXBC')), []);
  assert.deepEqual(moveProposals(ids('ABC'), ids('AC')), []);
  // Dopo un blocco nuovo: l'arrivo è il blocco fermo prima.
  assert.deepEqual(moveProposals(ids('ABC'), ids('AXCB')), [{ azione: 'spostamento', blocchi: ['C'], dopo_il_blocco: 'A' }]);
});

test('le operazioni dell\'editor diventano proposte, spostamenti compresi', () => {
  const p = (id, text) => ({ id, type: 'paragraph', content: [{ text }] });
  const before = [p('a', 'uno'), p('b', 'due'), p('c', 'tre')];
  const after = [p('b', 'due'), p('c', 'tre!'), p('a', 'uno')];
  const ops = diffOps(before, after, { a: 'ha', b: 'hb', c: 'hc' });
  const { proposte, skipped } = opsToProposals(ops, before, { a: 'ha', b: 'hb', c: 'hc' }, after);
  assert.equal(skipped, 0);
  assert.deepEqual(proposte.map((x) => x.azione), ['modifica', 'spostamento']);
  assert.deepEqual(proposte[1], { azione: 'spostamento', blocchi: ['a'], dopo_il_blocco: 'c' });
  // Senza l'ordine dell'editor gli spostamenti si contano e basta.
  assert.equal(opsToProposals(ops, before, {}).skipped > 0, true);
});
