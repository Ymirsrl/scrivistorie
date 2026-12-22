import './setup-i18n.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import { allTranslations, escapeHtml, setLocales, t, tHtml, uiLang, uiLangs } from '../src/i18n.js';

test('tHtml fa l\'escape dei tag non ammessi', () => {
  setLocales({ it: 'a = <img src=x onerror=alert(1)>\nb = Scrivi <kbd>[[</kbd>\nc = <em>non chiuso\nd = a & b { $x }' }, 'it');
  assert.equal(tHtml('a'), '&lt;img src=x onerror=alert(1)&gt;');
  assert.equal(tHtml('b'), 'Scrivi <kbd>[[</kbd>');
  assert.equal(tHtml('c'), '&lt;em&gt;non chiuso');
  assert.equal(tHtml('d', { x: '<b>' }), 'a &amp; b &lt;b&gt;');
});

test('catena_lingua_en_it: lingua aggiunta, poi pacchetto en, en incorporato, it', () => {
  const fonti = { de: 'a = Hallo\nb = Falsch { $x }', en: 'c = en-pacchetto' };
  setLocales({ it: 'a = it\nb = it-b\nc = it-c\nd = it-d\ne = it-e', en: 'a = en\nb = en-b\nc = en-c\nd = en-d' }, 'de', { tag: 'de', fonti, lingue: [['it', 'Italiano'], ['de', 'Deutsch']] });
  assert.equal(uiLang(), 'de');
  assert.equal(t('a'), 'Hallo');
  assert.equal(t('b', { x: 1 }), 'Falsch 1');
  assert.equal(t('c'), 'en-pacchetto');
  assert.equal(t('d'), 'en-d');
  assert.equal(t('e'), 'it-e');
  assert.equal(t('zzz'), 'zzz');
  assert.deepEqual(uiLangs(), [['it', 'Italiano'], ['de', 'Deutsch']]);
  assert.deepEqual([...allTranslations('a')].sort(), ['Hallo', 'en', 'it']);
  // tHtml usa la stessa catena.
  setLocales({ it: 'h = <kbd>it</kbd>', en: 'x = y' }, 'de', { tag: 'de', fonti: { de: 'g = <em>ok</em>' } });
  assert.equal(tHtml('g'), '<em>ok</em>');
  assert.equal(tHtml('h'), '<kbd>it</kbd>');
});

test('pacchetto_it_sovrapposto: il pacchetto vince sull\'incorporato, il resto resta', () => {
  setLocales({ it: 'a = it\nb = it-b', en: 'a = en' }, 'it', { tag: 'it', fonti: { it: 'a = it-pacchetto' } });
  assert.equal(t('a'), 'it-pacchetto');
  assert.equal(t('b'), 'it-b');
  setLocales({ it: 'a = it\nb = it-b', en: 'a = en\nc = en-c' }, 'en', { tag: 'en', fonti: { en: 'c = en-pacchetto' } });
  assert.equal(t('c'), 'en-pacchetto');
  assert.equal(t('a'), 'en');
  assert.equal(t('b'), 'it-b');
  assert.deepEqual(uiLangs(), [['it', 'Italiano'], ['en', 'English']]);
});

test('escapeHtml: un testo di un pacchetto non diventa HTML', () => {
  assert.equal(escapeHtml('<img src=x onerror=alert(1)>'), '&lt;img src=x onerror=alert(1)&gt;');
  assert.equal(escapeHtml(`a & "b" 'c'`), 'a &amp; &quot;b&quot; &#39;c&#39;');
});

test('lingua senza testi: inglese, non italiano', () => {
  setLocales({ it: 'a = it', en: 'a = en' }, 'de');
  assert.equal(uiLang(), 'en');
  assert.equal(t('a'), 'en');
  setLocales({ it: 'a = it', en: 'a = en' }, '');
  assert.equal(uiLang(), 'it');
});
