import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { matchesName, menuItems } from '../src/names.js';

test('la ricerca corrisponde all\'inizio delle parole, senza accenti e maiuscole', () => {
  assert.ok(matchesName('John Smith', 'smi'));
  assert.ok(matchesName('il signor Smith', 'sig smi'));
  assert.ok(matchesName('Niccolò', 'nicco'));
  assert.ok(matchesName("L'Aquila", 'aqu'));
  assert.ok(!matchesName('John Smith', 'ohn'));
  assert.ok(!matchesName('John', ''));
});

test('alias trovati: una voce in più con l\'alias come testo', () => {
  const found = [{ id: 'j', title: 'John Smith', aliases: ['John', 'Smith', 'il signor Smith'] }];
  assert.deepEqual(
    menuItems(found, 'smi').map((i) => [i.label, i.anchor, i.typeLabel]),
    [
      ['John Smith', 'John Smith', ''],
      ['Smith', 'Smith', '→ John Smith'],
      ['il signor Smith', 'il signor Smith', '→ John Smith'],
    ],
  );
  // Solo l'alias corrisponde: niente voce con il titolo.
  assert.deepEqual(menuItems([{ id: 'a', title: 'Annabella', aliases: ['Bella'] }], 'bel').map((i) => i.anchor), ['Bella']);
  // Trovato per il testo e non per il nome: la voce con il titolo resta.
  assert.deepEqual(menuItems([{ id: 'x', title: 'Porto', aliases: [] }], 'nave').map((i) => i.anchor), ['Porto']);
});
