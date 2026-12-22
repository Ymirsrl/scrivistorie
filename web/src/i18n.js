// Le traduzioni dell'interfaccia (docs/lingua.md), con Fluent: gli stessi file `locales/*.ftl`
// del server. La lingua è quella della pagina (`<html lang>`, scelta dal server: cookie
// `cs_lang`, poi la lingua del browser, poi l'italiano). Un messaggio che una lingua non ha si
// mostra in italiano; uno che non c'è affatto, con il suo identificativo.
//
// I testi arrivano da `locales.js` (che li incorpora nel pacchetto); le prove del frontend
// possono darli con `setLocales` o farne a meno (allora `t` restituisce l'identificativo).

import { FluentBundle, FluentResource } from '@fluent/bundle';

export const DEFAULT_LANG = 'it';
export const UI_LANGS = [['it', 'Italiano'], ['en', 'English']];
const COOKIE = 'cs_lang';

const bundles = new Map();
/** I pacchetti di lingua installati (dal server, `#ui-texts`): sovrapposti ai testi incorporati. */
const packs = new Map();
let current = DEFAULT_LANG;
let langList = UI_LANGS;

const bundleOf = (l, src) => {
  const b = new FluentBundle(l, { useIsolating: false });
  const errs = b.addResource(new FluentResource(src));
  if (errs.length) console.warn(`${l}.ftl:`, errs);
  return b;
};

/**
 * Carica i testi: `{ it: '…ftl…', en: '…' }` (gli incorporati), e fissa la lingua corrente.
 * `extra` (dal server): `{ tag, fonti: { tag: '…ftl…' }, lingue: [[tag, nome], …] }`: i testi dei
 * pacchetti di lingua, sovrapposti a quelli incorporati, e l'elenco delle lingue per il menu.
 */
export function setLocales(sources, lang, extra) {
  bundles.clear();
  packs.clear();
  for (const [l, src] of Object.entries(sources)) bundles.set(l, bundleOf(l, src));
  const fonti = (extra && extra.fonti) || {};
  for (const [l, src] of Object.entries(fonti)) packs.set(l, bundleOf(l, src));
  langList = extra && Array.isArray(extra.lingue) && extra.lingue.length ? extra.lingue : UI_LANGS;
  // Una lingua senza testi (pagina senza `#ui-texts`): come sul server, l'inglese, poi l'italiano.
  current = bundles.has(lang) || packs.has(lang) ? lang : lang && lang !== DEFAULT_LANG && bundles.has('en') ? 'en' : DEFAULT_LANG;
}

/** La lingua dell'interfaccia. */
export function uiLang() {
  return current;
}

/** Le lingue dell'interfaccia: `[[tag, nome], …]` (quelle incorporate e i pacchetti installati). */
export function uiLangs() {
  return langList;
}

/**
 * Da dove cercare un messaggio: per una lingua aggiunta, il suo pacchetto, poi l'inglese (il
 * pacchetto, poi l'incorporato) e l'italiano; per `it` ed `en` il pacchetto, poi l'incorporato
 * (e per `en` l'italiano).
 */
function chain() {
  const order = current === DEFAULT_LANG ? [packs.get(current), bundles.get(current)] : current === 'en' ? [packs.get('en'), bundles.get('en')] : [packs.get(current), packs.get('en'), bundles.get('en')];
  return [...order, bundles.get(DEFAULT_LANG)].filter(Boolean);
}

/**
 * Un messaggio nella lingua dell'interfaccia: `t('menu-file')`, `t('det-modified', { when })`.
 * `id.attributo` per un attributo del messaggio.
 */
export function t(id, args) {
  const [msgId, attr] = id.split('.');
  for (const b of chain()) {
    const msg = b.getMessage(msgId);
    const pattern = msg && (attr ? msg.attributes[attr] : msg.value);
    if (pattern) return b.formatPattern(pattern, args || null, []);
  }
  return id;
}

const HTML_ALLOWED = ['kbd', 'strong', 'em', 'code'];
/** Il testo con l'escape per l'HTML (`&`, `<`, `>`, virgolette). */
export const escapeHtml = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);

/**
 * Il testo come HTML sicuro: tutto con l'escape, tranne i tag `<kbd>`, `<strong>`, `<em>` e
 * `<code>` esatti (senza attributi), ben annidati. Stessa regola di `cs_i18n::html::sanitize`.
 */
export function sanitizeHtml(text) {
  const tags = [];
  const re = /<(\/?)([a-z]+)>/g;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (HTML_ALLOWED.includes(m[2])) tags.push({ start: m.index, end: re.lastIndex, name: m[2], closing: m[1] === '/', good: false });
  }
  const open = [];
  for (const tag of tags) {
    if (!tag.closing) open.push(tag);
    else if (open.length && open[open.length - 1].name === tag.name) {
      open.pop().good = true;
      tag.good = true;
    }
  }
  let out = '';
  let pos = 0;
  for (const tag of tags.filter((x) => x.good)) {
    out += escapeHtml(text.slice(pos, tag.start)) + text.slice(tag.start, tag.end);
    pos = tag.end;
  }
  return out + escapeHtml(text.slice(pos));
}

/** Un messaggio con un po' di formattazione (`HTML_MESSAGES`), da mostrare con `innerHTML`: solo i tag ammessi. */
export function tHtml(id, args) {
  return sanitizeHtml(t(id, args));
}

/** Un messaggio in tutte le lingue dell'interfaccia (per riconoscere un testo scritto in un'altra). */
export function allTranslations(id) {
  const out = new Set();
  for (const b of [...bundles.values(), ...packs.values()]) {
    const msg = b.getMessage(id);
    if (msg && msg.value) out.add(b.formatPattern(msg.value, null, []));
  }
  return out;
}

/** Cambia la lingua dell'interfaccia: la scelta resta nel cookie, la pagina si ricarica. */
export function setUiLang(lang) {
  document.cookie = `${COOKIE}=${encodeURIComponent(lang)}; path=/; max-age=31536000; samesite=lax`;
  location.reload();
}

/** Le voci del menu Vista → lingua: spunta su quella attiva, clic per cambiarla. */
export function setupUiLang() {
  for (const b of document.querySelectorAll('[data-ui-lang]')) b.setAttribute('aria-checked', String(b.dataset.uiLang === current));
  document.addEventListener('click', (e) => {
    const b = e.target.closest('[data-ui-lang]');
    if (b && b.dataset.uiLang !== current) setUiLang(b.dataset.uiLang);
  });
}
