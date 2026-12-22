import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compareSort, visibleRows } from '../src/tabella.js';
import { gapFor } from '../src/tempo.js';

const table = {
  columns: [
    { key: 'stato', kind: 'select', options: [['bozza', 'Bozza'], ['finita', 'Finita']] },
    { key: 'parole', kind: 'number' },
  ],
  rows: [
    { id: 'a', title: 'Il porto', cells: { stato: { text: 'Finita', sort: 1, keys: ['finita'] }, parole: { text: '1.200', sort: 1200 } } },
    { id: 'b', title: 'Alba', cells: { stato: { text: 'Bozza', sort: 0, keys: ['bozza'] } } },
    { id: 'c', title: 'Il bosco', cells: { parole: { text: '30', sort: 30 } } },
  ],
};

test('ordinamento: numeri, testi, vuoti in fondo', () => {
  assert.ok(compareSort(2, 10) < 0);
  assert.ok(compareSort('scena 2', 'scena 10') < 0, 'i numeri nei testi contano come numeri');
  assert.ok(compareSort(null, 1) > 0 && compareSort(1, null) < 0);
  assert.deepEqual(visibleRows(table).map((r) => r.id), ['b', 'c', 'a'], 'per titolo');
  assert.deepEqual(visibleRows(table, { sort: 'parole' }).map((r) => r.id), ['c', 'a', 'b']);
  assert.deepEqual(visibleRows(table, { sort: 'parole', desc: true }).map((r) => r.id), ['b', 'a', 'c']);
});

test('filtri: testo e opzione', () => {
  assert.deepEqual(visibleRows(table, { filter: 'il' }).map((r) => r.id), ['c', 'a']);
  assert.deepEqual(visibleRows(table, { filters: { stato: 'bozza' } }).map((r) => r.id), ['b']);
  assert.deepEqual(visibleRows(table, { filters: { stato: '∅' } }).map((r) => r.id), ['c']);
  assert.deepEqual(visibleRows(table, { filter: 'finita' }).map((r) => r.id), ['a'], 'anche nel testo delle celle');
});

test('la barra del tempo si allunga piano con la distanza', () => {
  assert.equal(gapFor(0), 0);
  assert.ok(gapFor(1) > 0 && gapFor(1) < gapFor(365));
  assert.ok(gapFor(365 * 1000) <= 80);
});
