// Vista "Tabella": gli elementi di un tipo, una riga per elemento e una colonna per campo.
//
// Il server manda per ogni cella il testo e una chiave d'ordine (vedi `cs-core/src/viste.rs`);
// ordinamento, filtri e colonne nascoste si fanno qui e si ricordano nella scheda
// (`tab.sort`, `tab.desc`, `tab.filter`, `tab.filters`, `tab.hidden`).
//
// Clic su una riga: i dettagli dell'elemento nella colonna destra. Doppio clic: lo apre.

import { t as tr } from './i18n.js';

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

/** Confronta due chiavi d'ordine: numeri con numeri, testi con testi, i vuoti in fondo. */
export function compareSort(a, b) {
  const va = a === undefined || a === null, vb = b === undefined || b === null;
  if (va || vb) return va === vb ? 0 : va ? 1 : -1;
  if (typeof a === 'number' && typeof b === 'number') return a - b;
  return String(a).localeCompare(String(b), 'it', { numeric: true });
}

/** Le righe che passano i filtri, nell'ordine scelto. */
export function visibleRows(table, { sort = '', desc = false, filter = '', filters = {} } = {}) {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = table.rows.filter((r) => {
    for (const [key, want] of Object.entries(filters)) {
      if (!want) continue;
      const cell = r.cells[key];
      if (want === '∅') { if (cell) return false; continue; }
      if (!cell || !(cell.keys || []).includes(want)) return false;
    }
    if (!words.length) return true;
    const text = [r.title, ...Object.values(r.cells).map((c) => c.text)].join(' ').toLowerCase();
    return words.every((w) => text.includes(w));
  });
  const key = (r) => (sort === '' ? (r.title || '').toLowerCase() || null : r.cells[sort] ? r.cells[sort].sort : null);
  rows.sort((a, b) => {
    const c = compareSort(key(a), key(b));
    return desc ? -c : c;
  });
  return rows;
}

export class TableView {
  /**
   * `tab`: la scheda ({kind: 'tabella', space, type}), con lo stato (si modifica qui).
   * `fetchTable()`: la tabella dal server. `onSelect(id)`, `onOpen(id)`, `onChange()`.
   */
  constructor(host, tab, { fetchTable, onSelect, onOpen, onChange }) {
    this.tab = tab;
    this.fetchTable = fetchTable;
    this.onSelect = onSelect;
    this.onOpen = onOpen;
    this.onChange = onChange;
    tab.sort = tab.sort || '';
    tab.filters = tab.filters || {};
    tab.hidden = tab.hidden || [];
    this.table = null;
    this.find = el('input', {
      class: 'table-find',
      type: 'search',
      placeholder: tr('w-filtra-2'),
      'aria-label': tr('w-filtra-righe'),
      value: tab.filter || '',
      oninput: (e) => { tab.filter = e.target.value; this.render(); this.onChange(); },
    });
    this.filtersEl = el('span', { class: 'table-filters' });
    this.columnsBtn = el('details', { class: 'table-columns' });
    this.count = el('span', { class: 'table-count' });
    this.bar = el('div', { class: 'table-bar' }, this.find, this.filtersEl, this.columnsBtn, this.count);
    this.body = el('div', { class: 'table-stage' });
    this.el = el('div', { class: 'table-view' }, this.bar, this.body);
    host.append(this.el);
  }

  async load() {
    try {
      this.table = await this.fetchTable();
    } catch (e) {
      this.body.innerHTML = '';
      this.body.append(el('p', { class: 'empty' }, tr('w-tabella-non-carica', { message: e.message })));
      return;
    }
    this.renderBar();
    this.render();
  }

  refresh() {
    return this.load();
  }

  columns() {
    return this.table.columns.filter((c) => !this.tab.hidden.includes(c.key));
  }

  renderBar() {
    const t = this.table;
    // Un filtro per ogni colonna di scelta.
    this.filtersEl.innerHTML = '';
    for (const c of t.columns.filter((c) => c.kind === 'select' || c.kind === 'multi_select')) {
      const sel = el('select', {
        'aria-label': tr('w-filtra', { label: c.label }),
        onchange: (e) => { this.tab.filters[c.key] = e.target.value; this.render(); this.onChange(); },
      }, el('option', { value: '' }, tr('w-tutti-2', { label: c.label })));
      for (const [k, l] of c.options) sel.append(el('option', { value: k }, l));
      sel.append(el('option', { value: '∅' }, tr('w-senza-valore', { label: c.label })));
      sel.value = this.tab.filters[c.key] || '';
      this.filtersEl.append(sel);
    }
    // Colonne da mostrare.
    this.columnsBtn.innerHTML = '';
    this.columnsBtn.append(el('summary', { class: 'btn-small' }, tr('w-colonne')));
    const list = el('div', { class: 'table-columns-list' });
    for (const c of t.columns) {
      const input = el('input', {
        type: 'checkbox',
        onchange: (e) => {
          this.tab.hidden = e.target.checked ? this.tab.hidden.filter((k) => k !== c.key) : [...this.tab.hidden, c.key];
          this.render();
          this.onChange();
        },
      });
      input.checked = !this.tab.hidden.includes(c.key);
      list.append(el('label', { class: 'check' }, input, ` ${c.label}`));
    }
    this.columnsBtn.append(list);
  }

  setSort(key) {
    if (this.tab.sort === key) this.tab.desc = !this.tab.desc;
    else {
      this.tab.sort = key;
      this.tab.desc = false;
    }
    this.render();
    this.onChange();
  }

  render() {
    const t = this.table;
    if (!t) return;
    const cols = this.columns();
    const rows = visibleRows(t, this.tab);
    this.count.textContent = rows.length === t.rows.length ? `${t.rows.length} ${t.rows.length === 1 ? t.label.toLowerCase() : t.plural.toLowerCase()}` : tr('w-testo-2', { length: rows.length, length1: t.rows.length });
    const arrow = (key) => (this.tab.sort === key ? (this.tab.desc ? ' ↓' : ' ↑') : '');
    const th = (key, label, kind) =>
      el('th', { scope: 'col', class: `col-${kind}`, 'aria-sort': this.tab.sort === key ? (this.tab.desc ? 'descending' : 'ascending') : null },
        el('button', { type: 'button', class: 'table-sort', title: tr('w-ordina', { label }), onclick: () => this.setSort(key) }, label + arrow(key)));
    const titleLabel = t.title_field ? tr('title') : tr('w-elemento');
    const head = el('tr', {}, th('', titleLabel, 'title'), ...cols.map((c) => th(c.key, c.label, c.kind)));
    const tbody = el('tbody');
    for (const r of rows) {
      const tr = el('tr', {
        'data-id': r.id,
        class: this.selected === r.id ? 'selected' : '',
        tabindex: '0',
        onclick: () => this.select(r.id),
        ondblclick: () => this.onOpen(r.id),
        onkeydown: (e) => { if (e.key === 'Enter') this.onOpen(r.id); },
      });
      tr.append(el('td', { class: 'col-title' }, r.title || el('em', {}, tr('untitled'))));
      for (const c of cols) {
        const cell = r.cells[c.key];
        tr.append(el('td', { class: `col-${c.kind}` }, cell ? cell.text : ''));
      }
      tbody.append(tr);
    }
    this.body.innerHTML = '';
    if (!t.rows.length) {
      this.body.append(el('p', { class: 'empty' }, tr('w-ancora-nessun-elemento-tipo-questo', { v0: t.label.toLowerCase() })));
      return;
    }
    this.body.append(el('table', { class: 'type-table' }, el('thead', {}, head), tbody));
  }

  select(id) {
    this.selected = id;
    this.tab.selected = id;
    for (const tr of this.body.querySelectorAll('tr[data-id]')) tr.classList.toggle('selected', tr.dataset.id === id);
    this.onSelect(id);
  }

  destroy() {
    this.el.remove();
  }
}
