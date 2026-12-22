// Cerca e sostituisci nel documento aperto: i punti trovati si evidenziano nel testo, ↑ ↓ (o
// Invio, Maiusc+Invio) passano dall'uno all'altro.
//
// Senza opzioni la ricerca è come quella generale: accenti e maiuscole non contano, e più
// parole si cercano ognuna per conto suo («pelle rossa» evidenzia «pelle» e «rossa»). Con una
// opzione accesa, o con la sostituzione aperta, il testo si cerca tutto intero:
// - **Aa**: maiuscole e accenti contano («Città» non trova «citta»);
// - **parola intera**: solo dove il testo non è dentro una parola più lunga;
// - **.\***: un'espressione regolare (JavaScript, con Unicode; `\w` e `\b` valgono anche per le
//   lettere accentate); nella sostituzione `$1`, `$&`, `$<nome>` e `$$`.
// Un riferimento [[…]] dentro il testo non si cerca e non si sostituisce.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey, TextSelection } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { el } from './people.js';
import { t } from './i18n.js';

export const findKey = new PluginKey('csFind');

/** Il segnaposto di un elemento non di testo (un riferimento) nel testo di un blocco. */
const OBJ = '￼';

/** Senza accenti, in minuscolo: «Città» → «citta». */
const fold = (s) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

/** Le parole da cercare (ricerca semplice). */
export function findTerms(query) {
  return (query || '').split(/\s+/).map((w) => fold(w.replace(/^["'«“]+|["'»”]+$/g, ''))).filter(Boolean);
}

/** Le opzioni sono tutte spente? Allora vale la ricerca semplice per parole. */
const simple = (opts) => !opts.caso && !opts.parola && !opts.regex && !opts.frase;

/**
 * `\w`, `\W`, `\b` e `\B` delle espressioni di JavaScript valgono solo per le lettere
 * inglesi: «città\b» non trova «città ». Qui valgono per tutte le lettere (accentate comprese).
 */
export function unicodeWords(src) {
  const W = '\\p{L}\\p{N}_';
  const B = `(?:(?<=[${W}])(?![${W}])|(?<![${W}])(?=[${W}]))`;
  const NB = `(?:(?<=[${W}])(?=[${W}])|(?<![${W}])(?![${W}]))`;
  let out = '';
  let inClass = false;
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === '\\' && i + 1 < src.length) {
      const n = src[i + 1];
      i += 1;
      if (n === 'w') out += inClass ? W : `[${W}]`;
      else if (n === 'W') out += inClass ? '\\W' : `[^${W}]`;
      else if (n === 'b' && !inClass) out += B;
      else if (n === 'B' && !inClass) out += NB;
      else out += c + n;
      continue;
    }
    if (c === '[' && !inClass) inClass = true;
    else if (c === ']' && inClass) inClass = false;
    out += c;
  }
  return out;
}

/**
 * L'espressione regolare per la ricerca con le opzioni (o un errore: `{error}`). Il testo su
 * cui gira è quello del blocco così com'è (con Aa) o piegato (senza accenti e in minuscolo).
 */
export function buildPattern(query, opts = {}) {
  if (!query) return null;
  let source;
  if (opts.regex) {
    source = unicodeWords(query);
  } else {
    const text = opts.caso ? query : fold(query);
    source = text.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&');
  }
  if (opts.parola) source = `(?<![\\p{L}\\p{N}_])(?:${source})(?![\\p{L}\\p{N}_])`;
  // In una regex senza Aa le maiuscole non contano (gli accenti sì: il testo non si piega).
  const flags = `gu${opts.regex && !opts.caso ? 'i' : ''}`;
  try {
    const re = new RegExp(source, flags);
    if (re.test('')) return { error: t('w-espressione-trova-anche-testo-vuoto') };
    return { re };
  } catch (e) {
    return { error: t('w-espressione-non-valida', { v0: e.message.replace(/^Invalid regular expression: (\/.*\/[a-z]*: )?/, '') }) };
  }
}

/**
 * Il testo di un blocco, con la posizione nel documento di ogni carattere (`at`) e, se
 * `folded`, piegato carattere per carattere.
 */
function blockText(node, pos, folded) {
  let text = '';
  const at = [];
  node.forEach((child, offset) => {
    const base = pos + 1 + offset;
    if (!child.isText) {
      text += OBJ; // un riferimento: non si cerca dentro
      at.push(base);
      return;
    }
    let i = 0;
    for (const ch of child.text) {
      for (const c of folded ? fold(ch) : ch) {
        text += c;
        at.push(base + i);
      }
      i += ch.length;
    }
  });
  return { text, at, end: pos + 1 + node.content.size };
}

/**
 * I punti del documento: `[{from, to, groups?}]`, in ordine. `query` è una stringa (con le
 * parole della ricerca semplice, `words`) e `opts` le opzioni.
 */
export function findMatches(doc, words, opts = {}, query = '') {
  const plain = simple(opts);
  if (plain ? !words.length : !query) return [];
  const pattern = plain ? null : buildPattern(query, opts);
  if (pattern && pattern.error) return [];
  const out = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const { text, at, end } = blockText(node, pos, plain || !(opts.caso || opts.regex));
    const posOf = (k) => (k < at.length ? at[k] : end);
    if (plain) {
      for (const w of words) {
        for (let k = text.indexOf(w); k >= 0; k = text.indexOf(w, k + w.length)) {
          out.push({ from: at[k], to: posOf(k + w.length) });
        }
      }
    } else {
      const re = pattern.re;
      re.lastIndex = 0;
      for (let m = re.exec(text); m; m = re.exec(text)) {
        if (m[0].includes(OBJ)) continue;
        out.push({ from: at[m.index], to: posOf(m.index + m[0].length), match: [...m], named: m.groups || null });
      }
    }
    return false;
  });
  out.sort((a, b) => a.from - b.from || a.to - b.to);
  return out.filter((m, i) => i === 0 || m.from >= out[i - 1].to);
}

/** Il testo che prende il posto di un punto trovato: `$1`, `$&`, `$<nome>`, `$$` con la regex. */
export function expandReplacement(repl, m, regex) {
  if (!regex || !m.match) return repl;
  return repl.replace(/\$(\$|&|<([^>]+)>|(\d{1,2}))/g, (all, what, name, num) => {
    if (what === '$') return '$';
    if (what === '&') return m.match[0];
    if (name !== undefined) return m.named && name in m.named ? m.named[name] ?? '' : all;
    const i = Number(num);
    return i < m.match.length ? m.match[i] ?? '' : all;
  });
}

const empty = { query: '', words: [], opts: {}, matches: [], current: -1, error: '' };

/** L'estensione: tiene la ricerca nello stato dell'editor e disegna le evidenziazioni. */
export const FindHighlight = Extension.create({
  name: 'csFind',
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: findKey,
        state: {
          init: () => empty,
          apply(tr, prev, _old, state) {
            const meta = tr.getMeta(findKey);
            if (meta) {
              const query = meta.query ?? prev.query;
              const opts = meta.opts ?? prev.opts;
              const words = findTerms(query);
              const changed = meta.query !== undefined || meta.opts !== undefined;
              const error = changed && !simple(opts) && query ? buildPattern(query, opts)?.error || '' : changed ? '' : prev.error;
              const matches = changed ? findMatches(state.doc, words, opts, query) : prev.matches;
              let current = meta.current ?? prev.current;
              if (meta.near != null) current = Math.max(0, matches.findIndex((m) => m.to > meta.near));
              if (!matches.length) current = -1;
              else current = Math.min(Math.max(current, 0), matches.length - 1);
              return { query, words, opts, matches, current, error };
            }
            if (tr.docChanged && prev.query) {
              const matches = findMatches(state.doc, prev.words, prev.opts, prev.query);
              return { ...prev, matches, current: matches.length ? Math.min(Math.max(prev.current, 0), matches.length - 1) : -1 };
            }
            return prev;
          },
        },
        props: {
          decorations(state) {
            const f = findKey.getState(state);
            if (!f.matches.length) return null;
            return DecorationSet.create(state.doc, f.matches.map((m, i) => Decoration.inline(m.from, m.to, {
              class: i === f.current ? 'cs-find cs-find-current' : 'cs-find',
            })));
          },
        },
      }),
    ];
  },
});

function reveal(view) {
  const f = findKey.getState(view.state);
  const m = f.matches[f.current];
  if (!m) return;
  // La selezione sul punto trovato: si vede, e si può scrivere da lì chiudendo la ricerca.
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, m.from, m.to)).scrollIntoView());
  const dom = view.domAtPos(m.from);
  const node = dom.node.nodeType === 1 ? dom.node : dom.node.parentElement;
  node?.scrollIntoView?.({ block: 'center' });
  // Un punto preciso: il punto di lettura salvato non si rimette (`lettura.js`).
  view.dom.dispatchEvent(new CustomEvent('cs-goto'));
}

/** Cerca `query` con le opzioni; con `near` (una posizione) il primo punto è quello dopo `near`. */
export function setFind(view, query, near = null, opts = undefined) {
  view.dispatch(view.state.tr.setMeta(findKey, { query, near, opts }).setMeta('addToHistory', false));
  return findKey.getState(view.state);
}

/** Il punto dopo (`+1`) o prima (`-1`). */
export function stepFind(view, dir) {
  const f = findKey.getState(view.state);
  if (!f.matches.length) return f;
  const current = (f.current + dir + f.matches.length) % f.matches.length;
  view.dispatch(view.state.tr.setMeta(findKey, { current }).setMeta('addToHistory', false));
  reveal(view);
  return findKey.getState(view.state);
}

/** Mette `text` al posto di un punto trovato, tenendo la formattazione del suo inizio. */
function replaceIn(tr, m, text) {
  if (text) tr.insertText(text, m.from, m.to);
  else tr.delete(m.from, m.to);
}

/**
 * Sostituisce il punto attuale e passa al successivo. Se la selezione non è sul punto attuale
 * (per esempio la ricerca è appena aperta) prima ci va soltanto.
 */
export function replaceCurrent(view, repl) {
  const f = findKey.getState(view.state);
  const m = f.matches[f.current];
  if (!m) return { f, replaced: 0 };
  const { from, to } = view.state.selection;
  if (from !== m.from || to !== m.to) {
    reveal(view);
    return { f: findKey.getState(view.state), replaced: 0 };
  }
  const text = expandReplacement(repl, m, f.opts.regex);
  const tr = view.state.tr;
  replaceIn(tr, m, text);
  view.dispatch(tr);
  // Il prossimo punto è il primo dopo il testo appena messo.
  const after = m.from + text.length;
  const g = findKey.getState(view.state);
  const next = g.matches.findIndex((x) => x.from >= after);
  view.dispatch(view.state.tr.setMeta(findKey, { current: next < 0 ? 0 : next }).setMeta('addToHistory', false));
  if (findKey.getState(view.state).matches.length) reveal(view);
  return { f: findKey.getState(view.state), replaced: 1 };
}

/** Sostituisce tutti i punti, in un passo solo (un solo «Annulla»). */
export function replaceAll(view, repl) {
  const f = findKey.getState(view.state);
  if (!f.matches.length) return { f, replaced: 0 };
  const tr = view.state.tr;
  // Dall'ultimo al primo: le posizioni di quelli prima non cambiano.
  for (let i = f.matches.length - 1; i >= 0; i--) {
    const m = f.matches[i];
    replaceIn(tr, m, expandReplacement(repl, m, f.opts.regex));
  }
  view.dispatch(tr.scrollIntoView());
  return { f: findKey.getState(view.state), replaced: f.matches.length };
}

/** Le opzioni ricordate nel browser tra una ricerca e l'altra. */
const OPTS_KEY = 'cs-find-opts';
function loadOpts() {
  try {
    const o = JSON.parse(localStorage.getItem(OPTS_KEY) || '{}');
    return { caso: !!o.caso, parola: !!o.parola, regex: !!o.regex };
  } catch (_) {
    return { caso: false, parola: false, regex: false };
  }
}
function saveOpts(o) {
  try { localStorage.setItem(OPTS_KEY, JSON.stringify({ caso: o.caso, parola: o.parola, regex: o.regex })); } catch (_) { /* niente */ }
}

/**
 * La barra «Cerca e sostituisci» di un pannello. `open(query, block, {replace})`: con un
 * blocco, il primo punto è in quel blocco (o dopo); con `replace` si apre anche la riga della
 * sostituzione (non dove il testo è in sola lettura).
 */
export function createFindBar(editor) {
  const view = editor.view;
  const opts = loadOpts();
  const input = el('input', { type: 'search', class: 'find-input', placeholder: t('menu-find'), 'aria-label': t('menu-find'), autocomplete: 'off', spellcheck: 'false' });
  const replaceInput = el('input', { type: 'text', class: 'find-input find-replace-input', placeholder: t('w-sostituisci'), 'aria-label': t('w-sostituisci'), autocomplete: 'off', spellcheck: 'false' });
  const count = el('span', { class: 'find-count', 'aria-live': 'polite' });
  const btn = (label, title, fn, cls = '') => el('button', { type: 'button', class: `find-btn ${cls}`, title, 'aria-label': title, onclick: fn }, label);
  const toggle = (key, label, title) => {
    const b = btn(label, title, () => {
      opts[key] = !opts[key];
      saveOpts(opts);
      sync();
      search();
    }, 'find-opt');
    b.dataset.opt = key;
    return b;
  };
  const caseBtn = toggle('caso', 'Aa', t('w-maiuscole-accenti-contano-alt-c'));
  const wordBtn = toggle('parola', 'ab|', t('w-parola-intera-alt-w'));
  const regexBtn = toggle('regex', '.*', t('w-espressione-regolare-alt-r'));
  const replaceToggle = btn('⇄', t('w-sostituisci-ctrl-h'), () => setReplace(replaceRow.hidden), 'find-replace-toggle');
  const replaceOne = btn(t('det-replace'), t('w-sostituisci-questo-passa-successivo-invio'), () => doReplace(false), 'find-text-btn');
  const replaceEvery = btn(t('w-tutti'), t('w-sostituisci-tutti-ctrl-alt-invio'), () => doReplace(true), 'find-text-btn');
  const replaceRow = el('div', { class: 'find-row find-replace-row', hidden: true }, replaceInput, replaceOne, replaceEvery);
  const bar = el('div', { class: 'find-bar', hidden: true, role: 'search' },
    el('div', { class: 'find-row' },
      replaceToggle, input, caseBtn, wordBtn, regexBtn, count,
      btn('↑', t('w-precedente-maiusc-invio'), () => show(stepFind(view, -1))),
      btn('↓', t('w-successivo-invio'), () => show(stepFind(view, 1))),
      btn('×', t('w-chiudi-esc'), () => close())),
    replaceRow);

  /** Le opzioni per la ricerca: con la sostituzione aperta il testo si cerca intero. */
  const current = () => ({ ...opts, frase: !replaceRow.hidden });
  const sync = () => {
    for (const b of [caseBtn, wordBtn, regexBtn]) {
      const on = !!opts[b.dataset.opt];
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-pressed', on ? 'true' : 'false');
    }
    replaceToggle.classList.toggle('is-active', !replaceRow.hidden);
    replaceToggle.hidden = !editor.isEditable;
    input.placeholder = simple(current()) ? t('menu-find') : opts.regex ? t('w-espressione-regolare') : t('w-cerca-testo');
  };
  const show = (f, note) => {
    const words = simple(f.opts || {}) ? f.words.length : f.query ? 1 : 0;
    count.textContent = f.error ? f.error : note || (!words ? '' : f.matches.length ? t('w-testo', { v0: f.current + 1, length: f.matches.length }) : 'nessuno');
    count.title = count.textContent;
    bar.classList.toggle('find-none', !!f.error || (!!words && !f.matches.length));
    replaceOne.disabled = replaceEvery.disabled = !f.matches.length || !editor.isEditable;
  };
  const search = (reveal_ = true) => {
    const f = setFind(view, input.value, view.state.selection.from, current());
    show(f);
    if (reveal_ && f.matches.length) reveal(view);
  };
  const setReplace = (on) => {
    replaceRow.hidden = !on || !editor.isEditable;
    sync();
    search(false);
    (replaceRow.hidden ? input : replaceInput).focus();
  };
  const doReplace = (all) => {
    if (!editor.isEditable) return;
    // Il testo cercato appena scritto (la ricerca aspetta un attimo): prima si cerca quello.
    if (timer || findKey.getState(view.state).query !== input.value) {
      clearTimeout(timer);
      timer = null;
      search();
      if (!all) return;
    }
    const { f, replaced } = all ? replaceAll(view, replaceInput.value) : replaceCurrent(view, replaceInput.value);
    show(f, all ? (replaced === 1 ? t('w-1-sostituito') : `${replaced} sostituiti`) : undefined);
  };

  let timer = null;
  input.addEventListener('input', () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      search();
    }, 120);
  });
  const keys = (e) => {
    if (e.altKey && !e.ctrlKey && !e.metaKey) {
      const k = { c: caseBtn, w: wordBtn, r: regexBtn }[e.key.toLowerCase()];
      if (k) {
        e.preventDefault();
        k.click();
        return;
      }
    }
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'h') {
      e.preventDefault();
      setReplace(replaceRow.hidden);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      close();
      editor.commands.focus();
    }
  };
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      show(stepFind(view, e.shiftKey ? -1 : 1));
    } else keys(e);
  });
  replaceInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') {
      e.preventDefault();
      doReplace((e.ctrlKey || e.metaKey) && e.altKey);
    } else keys(e);
  });
  const close = () => {
    bar.hidden = true;
    if (!view.isDestroyed) setFind(view, '');
  };
  const open = (query, block = null, { replace = false } = {}) => {
    bar.hidden = false;
    if (replace) replaceRow.hidden = !editor.isEditable;
    sync();
    if (query != null) input.value = query;
    let near = view.state.selection.from;
    if (block) {
      view.state.doc.descendants((node, pos) => {
        if (node.attrs && node.attrs.id === block) {
          near = pos;
          return false;
        }
        return true;
      });
    }
    const f = setFind(view, input.value, near, current());
    show(f);
    if (f.matches.length) reveal(view);
    const target = replace && !replaceRow.hidden && input.value ? replaceInput : input;
    target.focus();
    target.select();
  };
  return { el: bar, open, close, isOpen: () => !bar.hidden, isReplacing: () => !bar.hidden && !replaceRow.hidden };
}
