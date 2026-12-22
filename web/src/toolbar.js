// Barra degli strumenti di un editor: una per pannello, sopra il testo. Offre solo ciò che il
// formato sa salvare (blocchi e mark di cs-model). I pulsanti non tolgono il fuoco all'editor
// e mostrano lo stato della selezione (grassetto attivo, tipo di blocco corrente).

import { nextEditorWidth } from './theme.js';
import { linkSelection } from './refmenu.js';
import { t } from './i18n.js';

const MAC = /Mac|iPhone|iPad/.test(navigator.platform);
const K = MAC ? '⌘' : 'Ctrl+';

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children) if (c !== null && c !== undefined) e.append(c);
  return e;
}

/** Tipi di blocco del menu a tendina: valore, nome (messaggio), test di attività, comando. */
const BLOCKS = [
  ['p', 'tb-paragraph', (e) => e.isActive('paragraph'), (c) => c.setParagraph()],
  ['h1', 'tb-heading-1', (e) => e.isActive('heading', { level: 1 }), (c) => c.setHeading({ level: 1 })],
  ['h2', 'tb-heading-2', (e) => e.isActive('heading', { level: 2 }), (c) => c.setHeading({ level: 2 })],
  ['h3', 'tb-heading-3', (e) => e.isActive('heading', { level: 3 }), (c) => c.setHeading({ level: 3 })],
];

/**
 * Pulsanti: [chiave, etichetta, titolo, attivo?, comando, classe]. Etichetta e titolo sono
 * identificativi dei messaggi (`locales/*.ftl`), o funzioni che li danno; un'etichetta che non
 * comincia con `tb-` è un simbolo. `null` separa i gruppi.
 */
const BUTTONS = [
  ['undo', '↶', () => t('tb-undo', { key: `${K}Z` }), null, (c) => c.undo()],
  ['redo', '↷', () => t('tb-redo', { key: `${K}${MAC ? '⇧Z' : 'Y'}` }), null, (c) => c.redo()],
  null,
  ['bold', 'tb-bold-label', () => t('tb-bold', { key: `${K}B` }), (e) => e.isActive('bold'), (c) => c.toggleBold(), 'tb-bold'],
  ['italic', 'tb-italic-label', () => t('tb-italic', { key: `${K}I` }), (e) => e.isActive('italic'), (c) => c.toggleItalic(), 'tb-italic'],
  ['underline', 'tb-underline-label', () => t('tb-underline', { key: `${K}U` }), (e) => e.isActive('underline'), (c) => c.toggleUnderline(), 'tb-underline'],
  ['strike', 'ab', () => t('tb-strike', { key: `${K}${MAC ? '⇧' : t('tb-shift')}S` }), (e) => e.isActive('strike'), (c) => c.toggleStrike(), 'tb-strike'],
  ['highlight', '▍', 'tb-highlight', (e) => e.isActive('highlight'), (c) => c.toggleHighlight(), 'tb-highlight'],
  ['code', '‹›', () => t('tb-code', { key: `${K}E` }), (e) => e.isActive('code'), (c) => c.toggleCode(), 'tb-code'],
  ['superscript', 'x²', 'tb-superscript', (e) => e.isActive('superscript'), (c) => c.toggleSuperscript()],
  ['subscript', 'x₂', 'tb-subscript', (e) => e.isActive('subscript'), (c) => c.toggleSubscript()],
  null,
  ['bulletList', '•≡', 'tb-bullet-list', (e) => e.isActive('bulletList'), (c) => c.toggleBulletList()],
  ['orderedList', '1≡', 'tb-ordered-list', (e) => e.isActive('orderedList'), (c) => c.toggleOrderedList()],
  ['blockquote', '❝', 'tb-blockquote', (e) => e.isActive('blockquote'), (c) => c.toggleBlockquote()],
  ['sceneBreak', '⁂', 'tb-scene-break', null, (c) => c.setHorizontalRule()],
  ['table', '▦', 'tb-table', (e) => e.isActive('table'), null],
  ['image', '🖼', 'tb-image', null, null],
  null,
  ['link', '🔗', 'tb-link', (e) => e.isActive('link'), null],
  ['ref', '[[', 'tb-ref', null, null],
  ['date', '📅', 'tb-date', null, null, 'tb-date'],
  null,
  ['comment', '💬', 'tb-comment', null, null],
  ['bookmark', '🔖', 'tb-bookmark', (e) => e.isActive('bookmark'), null],
  ['ai', '✨', 'tb-ai', null, null, 'tb-ai'],
  ['suggest', '✎', 'tb-suggest', null, null],
  null,
  ['find', '🔍', () => t('tb-find', { key: `${K}F` }), null, null, 'tb-find'],
  ['width', '⟷', 'tb-width', null, null, 'tb-width'],
];

/** Le azioni su una tabella: [etichetta, comando, disponibile?]. */
const TABLE_ACTIONS = [
  ['tb-row-above', (c) => c.addRowBefore()],
  ['tb-row-below', (c) => c.addRowAfter()],
  ['tb-col-left', (c) => c.addColumnBefore()],
  ['tb-col-right', (c) => c.addColumnAfter()],
  null,
  ['tb-header-row', (c) => c.toggleHeaderRow()],
  null,
  ['tb-delete-row', (c) => c.deleteRow()],
  ['tb-delete-col', (c) => c.deleteColumn()],
  ['tb-delete-table', (c) => c.deleteTable(), 'danger'],
];

/** Il menu del pulsante ▦ dentro una tabella. */
function tableMenu(editor, button) {
  document.querySelector('.tb-table-menu')?.remove();
  const menu = el('div', { class: 'tb-table-menu row-popup', role: 'menu' });
  for (const a of TABLE_ACTIONS) {
    if (!a) { menu.append(el('hr')); continue; }
    const [label, run, cls] = a;
    const item = el('button', { type: 'button', role: 'menuitem', class: cls || '' }, t(label));
    item.disabled = !run(editor.can().chain().focus()).run();
    item.addEventListener('mousedown', (e) => e.preventDefault());
    item.addEventListener('click', () => {
      close();
      run(editor.chain().focus()).run();
      // Subito: `focus()` di Tiptap arriva al fotogramma dopo, e i tasti premuti nel frattempo
      // andrebbero persi.
      editor.view.focus();
    });
    menu.append(item);
  }
  const r = button.getBoundingClientRect();
  menu.style.position = 'fixed';
  menu.style.left = `${Math.round(r.left)}px`;
  menu.style.top = `${Math.round(r.bottom + 4)}px`;
  const onDown = (e) => { if (!menu.contains(e.target)) close(); };
  const onKey = (e) => { if (e.key === 'Escape') { close(); editor.commands.focus(); } };
  function close() {
    menu.remove();
    document.removeEventListener('mousedown', onDown, true);
    document.removeEventListener('keydown', onKey, true);
  }
  document.addEventListener('mousedown', onDown, true);
  document.addEventListener('keydown', onKey, true);
  document.body.append(menu);
  menu.querySelector('button:not([disabled])')?.focus();
}

/**
 * Crea la barra per `editor` e la restituisce con `destroy()`. Si aggiorna a ogni
 * transazione e a ogni cambio di selezione. `hooks.onComment` viene chiamato dal
 * pulsante 💬 (attivo solo con una selezione di testo), `hooks.onImage` dal pulsante 🖼,
 * `hooks.onAi(pulsante)` dal pulsante ✨ (azioni rapide; c'è se `hooks.hasAi()`).
 */
export function createToolbar(editor, hooks = {}) {
  const select = el('select', { class: 'tb-block', title: t('tb-block') });
  for (const [value, label] of BLOCKS) select.append(el('option', { value }, t(label)));
  select.append(el('option', { value: '', hidden: true }, '—'));
  select.addEventListener('change', () => {
    const b = BLOCKS.find(([v]) => v === select.value);
    if (b) b[3](editor.chain().focus()).run();
  });

  // Campo del collegamento: compare nella barra al posto di un dialogo.
  const linkInput = el('input', { class: 'tb-link-input', type: 'url', placeholder: 'https://…', hidden: true });
  const closeLink = (apply) => {
    if (apply) {
      const href = linkInput.value.trim();
      const chain = editor.chain().focus().extendMarkRange('link');
      (href ? chain.setLink({ href }) : chain.unsetLink()).run();
    } else editor.commands.focus();
    linkInput.hidden = true;
  };
  linkInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); closeLink(true); }
    if (e.key === 'Escape') { e.preventDefault(); closeLink(false); }
  });
  linkInput.addEventListener('blur', () => { if (!linkInput.hidden) linkInput.hidden = true; });

  const buttons = [];
  const bar = el('div', { class: 'toolbar', role: 'toolbar', 'aria-label': t('tb-toolbar') }, select);
  let group = el('span', { class: 'tb-group' });
  bar.append(group);
  for (const b of BUTTONS) {
    if (!b) { group = el('span', { class: 'tb-group' }); bar.append(group); continue; }
    const [key, symbol, msg, active, run, cls] = b;
    const label = symbol.startsWith('tb-') ? t(symbol) : symbol;
    const title = typeof msg === 'function' ? msg() : t(msg);
    const button = el('button', { type: 'button', class: `tb-button ${cls || ''}`, title, 'aria-label': title, 'data-cmd': key }, label);
    // mousedown: impedisce che il pulsante prenda il fuoco e faccia perdere la selezione.
    button.addEventListener('mousedown', (e) => e.preventDefault());
    button.addEventListener('click', () => {
      if (key === 'ref') {
        // Con del testo selezionato lo collega; altrimenti apre il menu come `[[`.
        editor.commands.focus();
        if (!linkSelection(editor.view)) editor.chain().focus().insertContent('[[').run();
        return;
      }
      if (key === 'link') {
        linkInput.value = editor.getAttributes('link').href || '';
        linkInput.hidden = false;
        linkInput.focus();
        linkInput.select();
        return;
      }
      if (key === 'comment') {
        if (hooks.onComment) hooks.onComment();
        return;
      }
      if (key === 'bookmark') {
        if (hooks.onBookmark) hooks.onBookmark();
        return;
      }
      if (key === 'ai') {
        if (hooks.onAi) hooks.onAi(button);
        return;
      }
      if (key === 'image') {
        if (hooks.onImage) hooks.onImage();
        return;
      }
      if (key === 'suggest') {
        if (hooks.onSuggest) hooks.onSuggest();
        return;
      }
      if (key === 'find') {
        if (hooks.onFind) hooks.onFind();
        return;
      }
      if (key === 'date') {
        if (hooks.onDate) hooks.onDate(button);
        return;
      }
      if (key === 'width') {
        nextEditorWidth();
        return;
      }
      if (key === 'table') {
        if (editor.isActive('table')) tableMenu(editor, button);
        else editor.chain().focus().insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run();
        return;
      }
      run(editor.chain().focus()).run();
    });
    buttons.push({ key, button, active });
    group.append(button);
  }
  bar.append(linkInput);

  const update = () => {
    const current = BLOCKS.find(([, , is]) => is(editor));
    select.value = current ? current[0] : '';
    for (const { key, button, active } of buttons) {
      if (active) button.classList.toggle('is-active', active(editor));
      if (key === 'undo') button.disabled = !editor.can().undo();
      if (key === 'redo') button.disabled = !editor.can().redo();
      if (key === 'comment' || key === 'ai') button.disabled = editor.state.selection.empty;
      if (key === 'ai') button.hidden = !hooks.onAi || (hooks.hasAi && !hooks.hasAi());
      if (key === 'bookmark') button.hidden = !hooks.onBookmark;
      if (key === 'suggest') button.classList.toggle('is-active', !!(hooks.isSuggesting && hooks.isSuggesting()));
      if (key === 'find') button.classList.toggle('is-active', !!(hooks.isFinding && hooks.isFinding()));
      if (key === 'date') {
        button.hidden = !hooks.onDate;
        button.classList.toggle('is-active', !!(hooks.isDated && hooks.isDated()));
      }
    }
  };
  editor.on('transaction', update);
  editor.on('selectionUpdate', update);
  editor.on('focus', update);
  update();

  return {
    el: bar,
    update,
    destroy() {
      editor.off('transaction', update);
      editor.off('selectionUpdate', update);
      editor.off('focus', update);
      bar.remove();
    },
  };
}
