import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { blockText, conflictCount, merge3, planBlock, resolveBlock, tokenize, untokenize, wordDiff } from '../src/merge.js';
import { uuidv7 } from '../src/uuid.js';

const id = uuidv7();
const p = (text, extra = {}) => ({ id, type: 'paragraph', content: [{ text }], ...extra });

test('parole e segni tornano segmenti uguali', () => {
  const content = [{ text: 'Il ' }, { text: 'gatto', marks: ['em'] }, { ref: uuidv7(), anchor: 'Anna', display: 'static' }, { text: ' dorme.' }];
  const back = untokenize(tokenize(content));
  assert.deepEqual(back, content);
});

test('confronto per parole', () => {
  const d = wordDiff('il gatto nero dorme', 'il cane nero dorme sempre');
  assert.deepEqual(d.filter((s) => s.op === 'del').map((s) => s.text.trim()), ['gatto']);
  assert.deepEqual(d.filter((s) => s.op === 'ins').map((s) => s.text.trim()).join(' ').split(/\s+/), ['cane', 'sempre']);
});

test('modifiche in punti diversi si uniscono da sole', () => {
  const plan = planBlock(p('Anna entrò nel rifugio. Il fuoco era spento.'), p('Anna entrò piano nel rifugio. Il fuoco era spento.'), p('Anna entrò nel rifugio. Il fuoco era ormai spento.'));
  assert.equal(plan.kind, 'clean');
  assert.equal(blockText(plan.block), 'Anna entrò piano nel rifugio. Il fuoco era ormai spento.');
});

test('stessa parola cambiata da entrambi: un conflitto da scegliere', () => {
  const plan = planBlock(p('Il fuoco era spento.'), p('Il fuoco era acceso.'), p('Il fuoco era morto.'));
  assert.equal(plan.kind, 'words');
  assert.equal(conflictCount(plan), 1);
  assert.equal(blockText(resolveBlock(plan, ['mine'])), 'Il fuoco era acceso.');
  assert.equal(blockText(resolveBlock(plan, ['theirs'])), 'Il fuoco era morto.');
  assert.equal(blockText(resolveBlock(plan, ['both'])), 'Il fuoco era acceso morto.');
});

test('uguali, o cambiati da uno solo', () => {
  const base = p('uno due');
  assert.equal(blockText(planBlock(base, p('uno tre'), p('uno tre')).block), 'uno tre');
  assert.equal(blockText(planBlock(base, base, p('uno quattro')).block), 'uno quattro');
  assert.equal(blockText(planBlock(base, p('uno cinque'), base).block), 'uno cinque');
});

test('eliminato dall\'altro dopo una mia modifica: si sceglie per intero', () => {
  const plan = planBlock(p('uno'), p('uno due'), null);
  assert.equal(plan.kind, 'whole');
  assert.equal(plan.reason, 'deleted');
  assert.equal(resolveBlock(plan, ['theirs']), null);
  assert.equal(blockText(resolveBlock(plan, ['mine'])), 'uno due');
  // Eliminato dall'altro senza che io lo toccassi: si accetta.
  assert.equal(planBlock(p('uno'), p('uno'), null).block, null);
});

test('titolo da una parte, parole dall\'altra', () => {
  const plan = planBlock(p('Capitolo uno'), { id, type: 'heading', level: 2, content: [{ text: 'Capitolo uno' }] }, p('Capitolo primo'));
  assert.equal(plan.kind, 'clean');
  assert.equal(plan.block.type, 'heading');
  assert.equal(blockText(plan.block), 'Capitolo primo');
});

test('merge3 con inserimenti ai due capi', () => {
  const t = (s) => tokenize([{ text: s }]);
  const chunks = merge3(t('b c'), t('a b c'), t('b c d'));
  assert.ok(chunks.every((c) => c.ok));
  assert.equal(chunks.flatMap((c) => c.ok).map((x) => x.t).join(''), 'a b c d');
});

test('ribasamento: le mie modifiche sopra quelle salvate, senza annullare le loro', async () => {
  const { rebase, rebaseConflicts, applyRebase } = await import('../src/merge.js');
  const a = { id: uuidv7(), type: 'paragraph', content: [{ text: 'Uno.' }] };
  const b = { id: uuidv7(), type: 'paragraph', content: [{ text: 'Due.' }] };
  const c = { id: uuidv7(), type: 'paragraph', content: [{ text: 'Tre.' }] };
  const mineNew = { id: uuidv7(), type: 'paragraph', content: [{ text: 'Mio nuovo.' }] };
  const theirNew = { id: uuidv7(), type: 'paragraph', content: [{ text: 'Loro nuovo.' }] };
  const base = [a, b, c];
  // Io: cambio A, aggiungo un blocco dopo B. Loro: cambiano C, ne aggiungono uno all'inizio, eliminano B.
  const mine = [{ ...a, content: [{ text: 'Uno, mio.' }] }, b, mineNew, c];
  const theirs = [theirNew, a, { ...c, content: [{ text: 'Tre, loro.' }] }];
  const r = rebase(base, mine, theirs);
  assert.equal(rebaseConflicts(r), 0);
  const out = applyRebase(r).map((x) => blockText(x));
  assert.deepEqual(out, ['Loro nuovo.', 'Uno, mio.', 'Mio nuovo.', 'Tre, loro.']);
  // Lo stesso blocco cambiato da entrambi: un conflitto.
  const r2 = rebase(base, [{ ...a, content: [{ text: 'Uno A.' }] }, b, c], [{ ...a, content: [{ text: 'Uno B.' }] }, b, c]);
  assert.equal(rebaseConflicts(r2), 1);
  assert.equal(blockText(applyRebase(r2, { [a.id]: ['theirs'] })[0]), 'Uno B.');
});
