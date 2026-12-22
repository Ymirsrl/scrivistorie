import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { visibleGraph, typeStyle } from '../src/graph.js';

const g = {
  nodes: [
    { id: 'L', type: 'libro', title: 'Libro' },
    { id: 'C', type: 'capitolo', title: 'Capitolo' },
    { id: 'S', type: 'scena', title: 'Scena' },
    { id: 'A', type: 'personaggio', title: 'Anna' },
    { id: 'B', type: 'personaggio', title: 'Bruno' },
    { id: 'P', type: 'luogo', title: 'Porto' },
    { id: 'N', type: 'appunto', title: 'Nota' },
  ],
  edges: [
    { source: 'L', target: 'C', structural: true },
    { source: 'C', target: 'S', structural: true },
    { source: 'S', target: 'A', structural: false },
    { source: 'S', target: 'P', structural: false },
    { source: 'A', target: 'B', structural: false },
  ],
};
const ids = (v) => v.nodes.map((n) => n.id).sort();

test('tutto, senza isolati', () => {
  const v = visibleGraph(g, {});
  assert.deepEqual(ids(v), ['A', 'B', 'C', 'L', 'P', 'S']);
  assert.equal(v.edges.length, 5);
});

test('senza albero e senza un tipo', () => {
  const v = visibleGraph(g, { tree: false, hidden: ['luogo'] });
  assert.deepEqual(ids(v), ['A', 'B', 'S']);
  assert.equal(v.edges.length, 2);
});

test('con gli isolati', () => {
  assert.ok(ids(visibleGraph(g, { isolated: true })).includes('N'));
});

test('la radice del gruppo si vede anche senza collegamenti', () => {
  const v = visibleGraph({ ...g, root: 'N' }, {});
  assert.ok(ids(v).includes('N'));
  assert.ok(!ids(visibleGraph(g, {})).includes('N'));
});

test('stile dei tipi: fisso per il nucleo, stabile per gli altri', () => {
  assert.deepEqual(typeStyle('personaggio'), ['ellipse', '#c8604f']);
  assert.deepEqual(typeStyle('fazione'), typeStyle('fazione'));
});
