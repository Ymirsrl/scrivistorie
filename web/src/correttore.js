// Il controllo ortografico dell'editor (docs/ortografia.md).
//
// I testi dei paragrafi vanno al server (`POST /api/spell/check`), che li controlla con i
// dizionari Hunspell (quelli di LibreOffice) nella lingua del documento; le parole sbagliate
// tornano come posizioni e qui diventano sottolineature (decorazioni di ProseMirror, che non
// toccano il testo). Si ricontrolla solo il paragrafo cambiato, dopo una breve pausa; i
// risultati restano in memoria per testo e lingua.
//
// Il tasto destro su una parola sottolineata apre i suggerimenti, «Aggiungi al dizionario»
// (il dizionario personale, sul server) e «Ignora» (fino a quando si ricarica la pagina). Il
// controllo del browser è spento: lo fa questo, uguale ovunque.

import { Extension } from '@tiptap/core';
import { Plugin, PluginKey } from '@tiptap/pm/state';
import { Decoration, DecorationSet } from '@tiptap/pm/view';
import { request as api } from './api.js';
import { el } from './people.js';
import { t } from './i18n.js';

export const spellKey = new PluginKey('spellcheck');

const STORE = 'cs-spellcheck';
/** Il controllo è acceso (la scelta del menu Vista, ricordata nel browser). */
export function spellEnabled() {
  try {
    return localStorage.getItem(STORE) !== 'off';
  } catch (_) {
    return true;
  }
}
export function setSpellEnabled(on) {
  try {
    localStorage.setItem(STORE, on ? 'on' : 'off');
  } catch (_) {
    /* resta per questa pagina */
  }
  kickAll();
}

// I risultati per lingua e testo: `${lang}\u0000${text}` → [[start, end]…].
const cache = new Map();
const CACHE_MAX = 20000;
// Le parole ignorate fino al ricaricamento, e le lingue senza dizionario già segnalate.
const ignored = new Set();
const missingNoted = new Set();
// Gli editor con il controllo, per ridisegnarli dopo «Aggiungi», «Ignora», un dizionario nuovo.
const views = new Set();
function kickAll() {
  for (const v of views) if (!v.isDestroyed) v.dispatch(v.state.tr.setMeta(spellKey, { kick: true }).setMeta('addToHistory', false));
}

/** Dimentica i risultati (dopo un dizionario o una parola nuova) e ricontrolla tutto. */
export function respell() {
  cache.clear();
  kickAll();
}

const isCode = (m) => m.type.name === 'code';

/**
 * Il testo di un paragrafo come lo controlla il server: i pezzi in codice diventano spazi, gli
 * elementi senza testo (riferimenti, immagini, segni) un carattere segnaposto, così le
 * posizioni nel testo sono le stesse dell'editor.
 */
export function blockText(node) {
  let s = '';
  node.forEach((child) => {
    if (child.isText) s += child.marks.some(isCode) ? ' '.repeat(child.text.length) : child.text;
    else if (child.type.name === 'hardBreak') s += '\n'.repeat(child.nodeSize);
    else s += '￼'.repeat(child.nodeSize);
  });
  return s;
}

/** I paragrafi da controllare: tutti i blocchi di testo tranne il codice. */
function textblocks(doc) {
  const out = [];
  doc.descendants((node, pos) => {
    if (node.isTextblock) {
      if (node.type.name !== 'codeBlock' && node.content.size) out.push({ node, pos, text: blockText(node) });
      return false;
    }
    return true;
  });
  return out;
}

function langOf(view) {
  return view.dom.getAttribute('lang') || 'it';
}

/** Le decorazioni dai risultati in memoria; i paragrafi ancora da controllare in `todo`. */
function build(state, lang, hideAt) {
  const decos = [];
  const todo = [];
  if (!spellEnabled()) return { set: DecorationSet.empty, todo };
  for (const b of textblocks(state.doc)) {
    const misses = cache.get(`${lang}\u0000${b.text}`);
    if (!misses) {
      todo.push(b.text);
      continue;
    }
    for (const [start, end] of misses) {
      const from = b.pos + 1 + start;
      const to = b.pos + 1 + end;
      const word = b.text.slice(start, end);
      if (ignored.has(word)) continue;
      // La parola che si sta scrivendo (cursore subito dopo) non si segna ancora.
      if (hideAt != null && to === hideAt) continue;
      decos.push(Decoration.inline(from, to, { class: 'cs-misspelled', 'data-word': word }));
    }
  }
  return { set: DecorationSet.create(state.doc, decos), todo };
}

/** Manda al server i testi da controllare (a gruppi) e mette i risultati in memoria. */
async function checkTexts(lang, texts, onMissing) {
  const unique = [...new Set(texts)];
  for (let i = 0; i < unique.length; i += 200) {
    const batch = unique.slice(i, i + 200);
    const res = await api('POST', '/api/spell/check', { lang, texts: batch });
    if (!res.dictionary && !missingNoted.has(lang)) {
      missingNoted.add(lang);
      onMissing(lang);
    }
    if (cache.size > CACHE_MAX) cache.clear();
    batch.forEach((text, j) => cache.set(`${lang}\u0000${text}`, (res.misses[j] || []).map((m) => [m.start, m.end])));
  }
}

export const SpellCheck = Extension.create({
  name: 'spellcheck',

  addOptions() {
    return {
      /** Per una lingua senza dizionario (una volta per lingua). */
      onMissing: () => {},
      /** Il tasto destro su una parola segnata: `(view, {from, to, word, lang}, event)`. */
      onMenu: () => {},
    };
  },

  addProseMirrorPlugins() {
    const opts = this.options;
    return [
      new Plugin({
        key: spellKey,
        state: {
          init: () => ({ set: DecorationSet.empty, lang: null, hideAt: null, kick: 0 }),
          apply: (tr, old, _o, state) => {
            const meta = tr.getMeta(spellKey);
            if (meta && meta.set) return { ...old, set: meta.set, lang: meta.lang };
            if (meta && meta.kick) return { ...old, kick: old.kick + 1 };
            let hideAt = old.hideAt;
            // Scrivendo, la parola sotto il cursore aspetta; spostandosi, si mostra.
            if (tr.docChanged && state.selection.empty) hideAt = state.selection.head;
            else if (tr.selectionSet && !tr.docChanged) hideAt = null;
            const set = tr.docChanged ? old.set.map(tr.mapping, tr.doc) : old.set;
            return { ...old, set, hideAt };
          },
        },
        props: {
          decorations: (state) => spellKey.getState(state).set,
          handleDOMEvents: {
            contextmenu: (view, e) => {
              const target = e.target.closest && e.target.closest('.cs-misspelled');
              if (!target) return false;
              const pos = view.posAtDOM(target, 0);
              const found = spellKey.getState(view.state).set.find(pos - 1, pos + 1)[0];
              if (!found) return false;
              e.preventDefault();
              opts.onMenu(view, { from: found.from, to: found.to, word: view.state.doc.textBetween(found.from, found.to), lang: langOf(view) }, e);
              return true;
            },
          },
        },
        view: (view) => {
          views.add(view);
          let timer = null;
          let running = false;
          let again = false;
          const publish = () => {
            const st = spellKey.getState(view.state);
            const lang = langOf(view);
            const { set, todo } = build(view.state, lang, st.hideAt);
            view.dispatch(view.state.tr.setMeta(spellKey, { set, lang }).setMeta('addToHistory', false));
            return { lang, todo };
          };
          const refresh = async () => {
            if (view.isDestroyed) return;
            if (running) {
              again = true;
              return;
            }
            const { lang, todo } = publish();
            if (!todo.length) return;
            running = true;
            try {
              await checkTexts(lang, todo, opts.onMissing);
            } catch (_) {
              /* il server non risponde: si riprova alla prossima modifica */
            } finally {
              running = false;
            }
            if (view.isDestroyed) return;
            publish();
            if (again) {
              again = false;
              schedule(50);
            }
          };
          const schedule = (ms) => {
            clearTimeout(timer);
            timer = setTimeout(refresh, ms);
          };
          // La lingua del documento è un attributo dell'editor (session.js): cambiandola si
          // ricontrolla.
          const langWatch = new MutationObserver(() => schedule(30));
          langWatch.observe(view.dom, { attributes: true, attributeFilter: ['lang'] });
          schedule(30);
          return {
            update: (v, prev) => {
              const st = spellKey.getState(v.state);
              const before = spellKey.getState(prev);
              if (v.state.doc !== prev.doc) schedule(500);
              else if (st.hideAt !== before.hideAt || st.kick !== before.kick) schedule(30);
            },
            destroy: () => {
              clearTimeout(timer);
              langWatch.disconnect();
              views.delete(view);
            },
          };
        },
      }),
    ];
  },
});

// --- menu del tasto destro -------------------------------------------------------

let openMenu = null;
function closeMenu() {
  if (openMenu) openMenu.remove();
  openMenu = null;
}
document.addEventListener('mousedown', (e) => {
  if (openMenu && !openMenu.contains(e.target)) closeMenu();
});
document.addEventListener('keydown', (e) => {
  if (openMenu && e.key === 'Escape') {
    closeMenu();
    e.preventDefault();
  }
});

/**
 * Il menu su una parola segnata: suggerimenti (sostituiscono la parola), «Aggiungi al
 * dizionario», «Ignora», «Dizionari…».
 */
export async function spellMenu(view, { from, to, word, lang }, e, { toast, openDictionaries }) {
  closeMenu();
  const menu = el('div', { class: 'row-popup spell-menu', role: 'menu' });
  const add = (label, fn, cls = '') => {
    const b = el('button', { type: 'button', role: 'menuitem', class: cls }, label);
    b.addEventListener('click', (ev) => {
      ev.stopPropagation();
      closeMenu();
      fn();
    });
    menu.append(b);
    return b;
  };
  const loading = el('div', { class: 'spell-loading' }, t('spell-loading'));
  menu.append(loading);
  menu.append(el('hr', { role: 'separator' }));
  add(t('spell-add', { word }), async () => {
    try {
      await api('POST', '/api/spell/words', { word });
      respell();
      toast(t('spell-added', { word }));
    } catch (err) {
      toast(err.message, 'error');
    }
  });
  add(t('spell-ignore'), () => {
    ignored.add(word);
    kickAll();
  });
  menu.append(el('hr', { role: 'separator' }));
  add(t('spell-dictionaries'), () => openDictionaries());
  document.body.append(menu);
  const place = () => {
    menu.style.left = `${Math.round(Math.min(e.clientX, window.innerWidth - menu.offsetWidth - 8))}px`;
    menu.style.top = `${Math.round(Math.min(e.clientY, window.innerHeight - menu.offsetHeight - 8))}px`;
  };
  place();
  openMenu = menu;
  let suggestions = [];
  try {
    ({ suggestions } = await api('POST', '/api/spell/suggest', { lang, word }));
  } catch (_) {
    suggestions = [];
  }
  if (openMenu !== menu) return;
  const items = suggestions.length
    ? suggestions.map((s) => {
        const b = el('button', { type: 'button', role: 'menuitem', class: 'spell-suggestion' }, s);
        b.disabled = !view.editable;
        b.addEventListener('click', (ev) => {
          ev.stopPropagation();
          closeMenu();
          if (view.isDestroyed || view.state.doc.textBetween(from, to) !== word) return;
          view.dispatch(view.state.tr.insertText(s, from, to));
          view.focus();
        });
        return b;
      })
    : [el('div', { class: 'spell-loading' }, t('spell-no-suggestions'))];
  loading.replaceWith(...items);
  place();
  (menu.querySelector('.spell-suggestion:not([disabled])') || menu.querySelector('button')).focus();
}

// --- dizionari -----------------------------------------------------------------

/**
 * I dizionari: quelli disponibili (dell'app o del sistema), il catalogo di LibreOffice da cui
 * scaricarli, le parole aggiunte. `highlight`: la lingua per cui manca il dizionario.
 */
export async function dictionariesDialog({ toast, highlight = null } = {}) {
  let data;
  let words;
  try {
    [data, { words }] = await Promise.all([api('GET', '/api/spell/dictionaries'), api('GET', '/api/spell/words')]);
  } catch (err) {
    toast(err.message, 'error');
    return;
  }
  const want = highlight ? highlight.split('-')[0].toLowerCase() : null;
  const list = el('ul', { class: 'dict-list' });
  const render = () => {
    list.replaceChildren(
      ...data.catalogue.map((d) => {
        const mine = want && d.name.split('_')[0].toLowerCase() === want;
        const status = d.installed === 'app' ? t('spell-dict-installed') : d.installed === 'system' ? t('spell-dict-system') : '';
        const actions = [];
        if (d.installed !== 'app') {
          const b = el('button', { type: 'button', class: mine ? 'btn-small btn-primary' : 'btn-small', 'data-download': d.name }, t('spell-dict-download'));
          b.addEventListener('click', async () => {
            b.disabled = true;
            b.textContent = t('spell-dict-downloading');
            try {
              await api('POST', `/api/spell/dictionaries/${encodeURIComponent(d.name)}/download`);
              d.installed = 'app';
              respell();
              toast(t('spell-dict-done', { name: d.label }));
            } catch (err) {
              toast(err.message, 'error');
            }
            render();
          });
          actions.push(b);
        }
        if (d.installed === 'app') {
          const b = el('button', { type: 'button', class: 'btn-small', 'data-remove': d.name }, t('spell-dict-remove'));
          b.addEventListener('click', async () => {
            try {
              await api('DELETE', `/api/spell/dictionaries/${encodeURIComponent(d.name)}`);
              const fresh = await api('GET', '/api/spell/dictionaries');
              data = fresh;
              respell();
            } catch (err) {
              toast(err.message, 'error');
            }
            render();
          });
          actions.push(b);
        }
        return el(
          'li',
          { class: mine ? 'dict-wanted' : '', 'data-dict': d.name },
          el('span', { class: 'dict-label' }, d.label, el('small', {}, ` ${d.name}`)),
          el('span', { class: 'dict-status' }, status),
          el('span', { class: 'dict-actions' }, ...actions),
        );
      }),
    );
  };
  render();
  const wordList = el(
    'ul',
    { class: 'dict-words' },
    ...(words.length ? words : []).map((w) => {
      const x = el('button', { type: 'button', class: 'icon-btn', title: t('spell-word-remove'), 'aria-label': t('spell-word-remove') }, '×');
      const li = el('li', {}, el('span', {}, w), x);
      x.addEventListener('click', async () => {
        try {
          await api('POST', '/api/spell/words', { word: w, add: false });
          li.remove();
          respell();
        } catch (err) {
          toast(err.message, 'error');
        }
      });
      return li;
    }),
  );
  const d = el(
    'dialog',
    { class: 'dialog dictionaries-dialog' },
    el(
      'form',
      { method: 'dialog' },
      el('h2', {}, t('spell-dictionaries-title')),
      el('p', { class: 'muted' }, t('spell-dictionaries-intro')),
      list,
      el('p', { class: 'muted small' }, t('spell-dictionaries-where', { dir: data.dir })),
      el('h3', {}, t('spell-words-title')),
      words.length ? wordList : el('p', { class: 'muted' }, t('spell-words-none')),
      el('div', { class: 'dialog-buttons' }, el('button', { type: 'submit', class: 'btn-primary' }, t('spell-close'))),
    ),
  );
  d.addEventListener('close', () => d.remove());
  document.body.append(d);
  d.showModal();
  const wanted = d.querySelector('.dict-wanted');
  if (wanted) wanted.scrollIntoView({ block: 'center' });
}
