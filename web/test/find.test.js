import './setup-i18n.js';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Schema } from '@tiptap/pm/model';
import { EditorState } from '@tiptap/pm/state';
import { FindHighlight, buildPattern, expandReplacement, findMatches, findTerms, findKey, replaceAll, setFind } from '../src/find.js';

const schema = new Schema({
  nodes: {
    doc: { content: 'block+' },
    paragraph: { group: 'block', content: 'inline*' },
    ref: { group: 'inline', inline: true, atom: true },
    text: { group: 'inline' },
  },
  marks: { em: {} },
});
const p = (...parts) => schema.node('paragraph', null, parts.map((x) => (typeof x === 'string' ? schema.text(x) : x)));
const doc = (...ps) => schema.node('doc', null, ps);
const texts = (d, ms) => ms.map((m) => d.textBetween(m.from, m.to));

const d = doc(
  p('La Città di Città, e la città vecchia.'),
  p('Cittadella: ', schema.text('città', [schema.mark('em')]), ' 2024 e 1999.'),
);

test('senza opzioni: accenti e maiuscole non contano, parole separate', () => {
  assert.deepEqual(texts(d, findMatches(d, findTerms('citta'), {})), ['Città', 'Città', 'città', 'Citta', 'città']);
});

test('maiuscole e accenti, parola intera', () => {
  assert.deepEqual(texts(d, findMatches(d, [], { caso: true }, 'Città')), ['Città', 'Città']);
  assert.deepEqual(texts(d, findMatches(d, [], { parola: true }, 'citta')), ['Città', 'Città', 'città', 'città']);
  assert.deepEqual(texts(d, findMatches(d, [], { caso: true, parola: true }, 'città')), ['città', 'città']);
  // Con la sostituzione aperta il testo si cerca intero.
  assert.deepEqual(texts(d, findMatches(d, [], { frase: true }, 'la citta')), ['La Città', 'la città']);
});

test('espressioni regolari, con gruppi nella sostituzione', () => {
  const ms = findMatches(d, [], { regex: true }, '(\\d{2})(\\d{2})');
  assert.deepEqual(texts(d, ms), ['2024', '1999']);
  assert.equal(expandReplacement('$2/$1 [$&] $$', ms[0], true), '24/20 [2024] $');
  const named = findMatches(d, [], { regex: true }, '(?<anno>\\d{4})');
  assert.equal(expandReplacement('anno $<anno>', named[1], true), 'anno 1999');
  // Senza regex la sostituzione è letterale.
  assert.equal(expandReplacement('$1', ms[0], false), '$1');
  // Senza Aa le maiuscole non contano, gli accenti sì.
  assert.deepEqual(texts(d, findMatches(d, [], { regex: true }, 'CITTÀ')), ['Città', 'Città', 'città', 'città']);
  // \b e \w valgono anche per le lettere accentate.
  assert.deepEqual(texts(d, findMatches(d, [], { regex: true }, 'citt\\w\\b')), ['Città', 'Città', 'città', 'città']);
  assert.deepEqual(texts(d, findMatches(d, [], { regex: true }, '\\bdi\\b')), ['di']);
  assert.deepEqual(texts(d, findMatches(d, [], { regex: true }, '[\\w]+della')), ['Cittadella']);
  assert.match(buildPattern('(', { regex: true }).error, /non valida/);
  assert.match(buildPattern('x*', { regex: true }).error, /vuoto/);
});

test('un riferimento non si cerca e non si sostituisce', () => {
  const r = doc(p('prima ', schema.node('ref'), ' dopo'));
  assert.deepEqual(findMatches(r, [], { regex: true }, 'prima.+dopo'), []);
  assert.equal(findMatches(r, [], { regex: true }, 'dopo').length, 1);
});

test('sostituisci tutti: un passo solo, la formattazione resta', () => {
  let state = EditorState.create({ doc: d, plugins: FindHighlight.config.addProseMirrorPlugins.call({}) });
  const view = { get state() { return state; }, dispatch(tr) { state = state.apply(tr); }, isDestroyed: false };
  setFind(view, 'città', null, { parola: true, caso: true });
  assert.equal(findKey.getState(view.state).matches.length, 2);
  const { replaced } = replaceAll(view, 'paese');
  assert.equal(replaced, 2);
  assert.equal(view.state.doc.child(0).textContent, 'La Città di Città, e la paese vecchia.');
  assert.equal(view.state.doc.child(1).textContent, 'Cittadella: paese 2024 e 1999.');
  // Il corsivo di «città» passa a «paese».
  let em = '';
  view.state.doc.child(1).forEach((n) => { if (n.marks.length) em += n.text; });
  assert.equal(em, 'paese');
  assert.equal(findKey.getState(view.state).matches.length, 0);
});
