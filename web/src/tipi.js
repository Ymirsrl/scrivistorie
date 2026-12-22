// Vista Tipi: raggruppare gli elementi di un tipo per opzione di un campo di scelta
// («Scene per stato»). Il server mette in ogni voce le opzioni scelte (`data-values`:
// `campo=opzione …`) e nel menu le opzioni del campo; qui si dividono le voci in gruppi, nell'ordine
// delle opzioni, con «senza valore» in fondo. Con una scelta multipla una voce sta in più gruppi.
// La scelta si ricorda per tipo.

import { t as tr } from './i18n.js';

const KEY = 'cs-tipi-gruppo';

function load() {
  try {
    return JSON.parse(localStorage.getItem(KEY) || '{}') || {};
  } catch (_) {
    return {};
  }
}

function save(type, field) {
  const all = load();
  if (field) all[type] = field;
  else delete all[type];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch (_) {
    /* niente */
  }
}

/** Divide le voci di un gruppo della vista Tipi per le opzioni del campo `field` (vuoto: niente gruppi). */
export function regroup(section, field) {
  const list = section.querySelector(':scope > ul.flat-list');
  if (!list) return;
  if (!section.originalItems) section.originalItems = [...list.children].filter((li) => li.matches('li[data-values]'));
  list.innerHTML = '';
  const sel = section.querySelector('.type-group-by');
  if (sel) sel.value = field || '';
  if (!field) {
    list.classList.remove('grouped');
    for (const li of section.originalItems) list.append(li);
    return;
  }
  const opt = sel && [...sel.options].find((o) => o.value === field);
  const options = (opt ? opt.dataset.options || '' : '').split('\n').filter(Boolean).map((l) => {
    const i = l.indexOf('=');
    return [l.slice(0, i), l.slice(i + 1)];
  });
  const valuesOf = (li) => (li.dataset.values || '').split(' ').filter((v) => v.startsWith(`${field}=`)).map((v) => v.slice(field.length + 1));
  list.classList.add('grouped');
  const groups = [...options, ['', tr('w-senza-valore-2')]];
  for (const [key, label] of groups) {
    const items = section.originalItems.filter((li) => {
      const vs = valuesOf(li);
      return key === '' ? vs.length === 0 : vs.includes(key);
    });
    if (!items.length) continue;
    const head = document.createElement('li');
    head.className = 'type-subgroup';
    head.textContent = `${label} `;
    const count = document.createElement('span');
    count.className = 'count';
    count.textContent = items.length;
    head.append(count);
    list.append(head);
    // Una voce in più gruppi (scelta multipla): dal secondo in poi, una copia.
    for (const li of items) list.append(li.isConnected ? li.cloneNode(true) : li);
  }
}

/** Rimette i gruppi ricordati dopo che la vista Tipi è stata ricaricata. */
export function restoreGroups(root = document) {
  const saved = load();
  for (const section of root.querySelectorAll('.type-group[data-type]')) {
    const field = saved[section.dataset.type];
    const sel = section.querySelector('.type-group-by');
    if (field && sel && [...sel.options].some((o) => o.value === field)) regroup(section, field);
  }
}

export function setupTypeGroups() {
  document.addEventListener('change', (e) => {
    if (!e.target.matches || !e.target.matches('.type-group-by')) return;
    const section = e.target.closest('.type-group');
    save(section.dataset.type, e.target.value);
    // Lo stesso tipo può comparire in più spazi (vista di tutti gli spazi): tutti uguali.
    for (const s of document.querySelectorAll(`.type-group[data-type="${CSS.escape(section.dataset.type)}"]`)) regroup(s, e.target.value);
  });
  document.body.addEventListener('htmx:afterSwap', (e) => {
    const t = e.detail.target;
    if (t && t.isConnected && t.querySelector && t.querySelector('.type-group')) restoreGroups(t);
  });
}
