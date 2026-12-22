import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cartelle } from '../src/cartelle.js';

test('cartelle editoriali: una cifra decimale, mai zero se c\'è del testo', () => {
  assert.equal(cartelle(0, 1800), '0');
  assert.equal(cartelle(5, 1800), '0,1');
  assert.equal(cartelle(3600, 1800), '2,0');
  assert.equal(cartelle(4500, 1800), '2,5');
  assert.equal(cartelle(3600, 1500), '2,4');
  assert.equal(cartelle(180000, 1800), '100');
  assert.equal(cartelle(19000, 1800), '10,6');
});
