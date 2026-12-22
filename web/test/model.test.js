import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { canonical, diffOps, fromPM, normalizeBlock, normalizeInline, toPM, isEmptyBody, titleOf } from '../src/model.js';
import { uuidv7 } from '../src/uuid.js';

const anna = uuidv7();
const sample = () => [
  { id: uuidv7(), type: 'heading', level: 2, content: [{ text: 'Il rifugio' }] },
  {
    id: uuidv7(),
    type: 'paragraph',
    content: [
      { text: 'Quando ' },
      { ref: anna, anchor: 'Anna', display: 'static' },
      { text: ' entrò, il fuoco era ' },
      { text: 'già spento', marks: ['em'] },
      { text: '.' },
    ],
  },
  { id: uuidv7(), type: 'scene_break' },
  {
    id: uuidv7(),
    type: 'list',
    ordered: false,
    items: [
      { id: uuidv7(), content: [{ text: 'voce' }], children: [{ id: uuidv7(), type: 'paragraph', content: [{ text: 'figlio' }] }] },
      { id: uuidv7(), content: [] },
    ],
  },
  { id: uuidv7(), type: 'quote', children: [{ id: uuidv7(), type: 'paragraph', content: [{ text: 'citato', marks: ['strong', { type: 'link', href: 'https://example.com' }] }] }] },
  { id: uuidv7(), type: 'image', src: 'assets/a.png', alt: 'x' },
];

test('andata e ritorno con ProseMirror senza perdite', () => {
  const blocks = sample();
  assert.equal(canonical(fromPM(toPM(blocks))), canonical(blocks.map(normalizeBlock)));
});

test('normalizzazione come in cs-model', () => {
  const out = normalizeInline([
    { text: 'il fuoco ' },
    { text: 'era ' },
    { text: '' },
    { text: 'è', marks: ['strong', 'em', 'strong'] },
  ]);
  assert.deepEqual(out, [{ text: 'il fuoco era ' }, { text: 'è', marks: ['em', 'strong'] }]);
  // Mark sconosciuti e link ordinati per nome, come il server.
  const m = normalizeInline([{ text: 'x', marks: ['strong', { type: 'comment', id: 'c1' }, 'em', 'blink'] }]);
  assert.equal(JSON.stringify(m[0].marks.map((x) => (typeof x === 'string' ? x : x.type))), '["blink","comment","em","strong"]');
});

test('nessuna operazione se non cambia nulla', () => {
  const blocks = sample();
  const hashes = Object.fromEntries(blocks.map((b) => [b.id, 'h' + b.id]));
  assert.deepEqual(diffOps(blocks, fromPM(toPM(blocks)), hashes), []);
});

test('operazioni per modifica, inserimento, eliminazione e spostamento', () => {
  const blocks = sample();
  const hashes = Object.fromEntries(blocks.map((b) => [b.id, 'h' + b.id]));
  const [h, p, sb, list, q, img] = blocks;
  const nuovo = { id: uuidv7(), type: 'paragraph', content: [{ text: 'nuovo' }] };
  const p2 = { ...p, content: [{ text: 'cambiato' }] };
  // nuovo ordine: p2, h, nuovo, list, q, img (sb eliminato)
  const after = [p2, h, nuovo, list, q, img];
  const ops = diffOps(blocks, after, hashes);
  assert.deepEqual(ops.map((o) => o.op), ['delete_block', 'update_block', 'move_block', 'insert_block']);
  assert.equal(ops[0].id, sb.id);
  assert.equal(ops[0].base, 'h' + sb.id);
  assert.equal(ops[2].id, p.id);
  assert.equal(ops[2].after, null);
  assert.equal(ops[3].after, h.id);

  // Simula il server e verifica che l'ordine risultante sia quello voluto.
  let order = blocks.map((b) => b.id);
  for (const o of ops) {
    if (o.op === 'delete_block') order = order.filter((id) => id !== o.id);
    if (o.op === 'move_block' || o.op === 'insert_block') {
      const id = o.op === 'move_block' ? o.id : o.block.id;
      order = order.filter((x) => x !== id);
      order.splice(o.after === null ? 0 : order.indexOf(o.after) + 1, 0, id);
    }
  }
  assert.deepEqual(order, after.map((b) => b.id));
});

test('corpo vuoto e titolo', () => {
  assert.ok(isEmptyBody(fromPM({ type: 'doc', content: [{ type: 'paragraph' }] })));
  assert.equal(titleOf({ fields: { nome: ' Anna ' } }), 'Anna');
  assert.equal(titleOf({ fields: {}, body: [{ content: [{ text: 'Inizio' }] }] }), 'Inizio');
});

test('uuidv7 crescenti', () => {
  const ids = Array.from({ length: 5000 }, uuidv7);
  for (let i = 1; i < ids.length; i++) assert.ok(ids[i - 1] < ids[i]);
  assert.match(ids[0], /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
});

test('immagini: andata e ritorno con didascalia e campi facoltativi', () => {
  const full = { id: uuidv7(), type: 'image', src: 'media/ab.jpg', alt: 'Mappa', caption: [{ text: 'La ' }, { text: 'valle', marks: ['em'] }], size: 'full', width: 300, height: 200, name: 'mappa.jpg' };
  const bare = { id: uuidv7(), type: 'image', src: 'Pictures/x.png', alt: 'x' };
  const back = fromPM(toPM([full, bare]));
  assert.deepEqual(back, [full, bare]);
  // La forma canonica non scrive i campi vuoti o predefiniti.
  assert.deepEqual(normalizeBlock({ id: bare.id, type: 'image', src: 'a', alt: '', caption: [], size: 'medium', width: null }), { id: bare.id, type: 'image', src: 'a' });
  // Cambiare la didascalia è una modifica del blocco.
  const pm = toPM([full]);
  pm.content[0].content = [{ type: 'text', text: 'Altra' }];
  const ops = diffOps([full], fromPM(pm), { [full.id]: 'h' });
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'update_block');
  assert.deepEqual(ops[0].block.caption, [{ text: 'Altra' }]);
});

test('il paragrafo vuoto che l\'editor tiene in fondo non si salva', () => {
  const img = { id: uuidv7(), type: 'image', src: 'media/a.png' };
  const pm = toPM([img]);
  pm.content.push({ type: 'paragraph', attrs: { id: uuidv7() } });
  assert.deepEqual(fromPM(pm), [img]);
  // Dopo un paragrafo invece sì (è un a capo voluto); e un paragrafo scritto resta.
  const p = { id: uuidv7(), type: 'paragraph', content: [{ text: 'a' }] };
  const pm2 = toPM([p]);
  pm2.content.push({ type: 'paragraph', attrs: { id: uuidv7() } });
  assert.equal(fromPM(pm2).length, 2);
});

test('tabella: andata e ritorno con ProseMirror, intestazione e id delle celle', () => {
  const cell = (text) => ({ id: uuidv7(), content: text ? [{ text }] : [] });
  const t = { id: uuidv7(), type: 'table', header: true, rows: [[cell('Nome'), cell('Ruolo')], [cell('Anna'), cell('')]] };
  const pm = toPM([t]);
  assert.equal(pm.content[0].type, 'table');
  assert.deepEqual(pm.content[0].content[0].content.map((c) => c.type), ['tableHeader', 'tableHeader']);
  assert.deepEqual(pm.content[0].content[1].content.map((c) => c.type), ['tableCell', 'tableCell']);
  assert.equal(canonical(fromPM(pm)), canonical([normalizeBlock(t)]));
  // Senza intestazione: `header` non si scrive (come in cs-model).
  const plain = normalizeBlock({ ...t, header: false });
  assert.equal('header' in plain, false);
  assert.equal(canonical(fromPM(toPM([plain]))), canonical([plain]));
});

test('segnalibri: mark e punti fanno andata e ritorno; con altre chiavi restano intatti', () => {
  const blocks = [
    {
      id: uuidv7(),
      type: 'paragraph',
      content: normalizeInline([
        { text: 'Il ghiaione ' },
        { text: 'di notte', marks: ['em', { type: 'segnalibro', id: 'b1', colore: 'rosa', titolo: 'La frana' }] },
        { text: ', poi ' },
        { type: 'segnalibro', id: 'b2', colore: 'verde' },
        { text: 'tutti uscirono.' },
        { type: 'segnalibro', id: 'b3', colore: 'verde', altro: 1 },
      ]),
    },
  ];
  const pm = toPM(blocks);
  const inl = pm.content[0].content;
  assert.equal(inl[1].marks.find((m) => m.type === 'bookmark').attrs.title, 'La frana');
  assert.equal(inl[3].type, 'bookmarkPoint');
  assert.deepEqual(inl[3].attrs, { id: 'b2', color: 'verde', title: '' });
  assert.equal(inl[5].type, 'unknownInline');
  assert.equal(canonical(fromPM(pm)), canonical(blocks));
});
