// Dialogo "Importa": scelta di una cartella (o di file .md), anteprima ad albero con le
// caselle per escludere, tipi per cartelle e file, destinazione (spazio nuovo o esistente,
// eventualmente dentro un oggetto). I file si caricano una volta: il server conserva il piano
// e la conferma manda solo le scelte.

import { busy, spinner } from './busy.js';
import { t as tr, uiLang } from './i18n.js';

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children) if (c !== null && c !== undefined) e.append(c);
  return e;
}

const isMarkdown = (name) => /\.(md|markdown)$/i.test(name);

/** Percorso con `/`, senza `.`, `..` e barre doppie: come lo normalizza il server. */
function normalizePath(p) {
  const out = [];
  for (const seg of p.replace(/\\/g, '/').split('/')) {
    if (seg === '' || seg === '.') continue;
    if (seg === '..') out.pop();
    else out.push(seg);
  }
  return out.join('/');
}

/** Un numero con il suo nome, al singolare o al plurale: il messaggio `key` (con `n` e `count`). */
function plural(n, key) {
  return tr(key, { n, count: n.toLocaleString(uiLang()) });
}

/**
 * Albero dell'anteprima: caselle annidate; le cartelle si aprono e chiudono. I pezzi di un file
 * diviso (chiave `<file>#<n>`) si mostrano senza casella: seguono il loro file.
 */
function renderTree(node, depth = 0, parentKey = null) {
  if (!node.is_folder && parentKey !== null && node.key.startsWith(parentKey) && /^#\d+$/.test(node.key.slice(parentKey.length))) {
    return el('li', { role: 'treeitem', class: 'import-piece' },
      el('span', { class: 'import-file' }, node.title || tr('untitled')), el('span', { class: 'count' }, plural(node.words, 'imp-words')));
  }
  const box = el('input', { type: 'checkbox', checked: true, 'data-key': node.key });
  const info = node.is_folder
    ? `${plural(node.children ? node.children.length : 0, 'imp-items')}${node.words ? `, ${plural(node.words, 'imp-words')}` : ''}`
    : plural(node.words, 'imp-words');
  const label = el('label', { class: 'import-node' }, box, el('span', { class: node.is_folder ? 'import-folder' : 'import-file' }, node.title || tr('untitled')), el('span', { class: 'count' }, info));
  if (!node.children || !node.children.length) return el('li', { role: 'treeitem' }, label);
  const details = el('details', depth === 0 ? { open: true } : {}, el('summary', {}, label), el('ul', { role: 'group' }, ...node.children.map((c) => renderTree(c, depth + 1, node.key))));
  return el('li', { role: 'treeitem' }, details);
}

export class Importer {
  constructor(app, dialog) {
    this.app = app;
    this.dialog = dialog;
    this.form = dialog.querySelector('form');
    this.planId = null;
    this.rootName = '';
    const f = this.form;
    f.elements.folder.addEventListener('change', (e) => this.load(e.target.files));
    f.elements.files.addEventListener('change', (e) => this.load(e.target.files));
    f.addEventListener('change', (e) => {
      if (e.target.name === 'target') this.updateTarget();
      if (e.target.name === 'space') this.clearParent();
      if (e.target.matches('.import-tree input[type="checkbox"]')) this.cascade(e.target);
      // Cambia il tipo dei file: cambiano i campi a cui portare le chiavi.
      if (e.target.name === 'file_type' && this.report) this.renderFields();
      // Dividere ogni file: l'albero mostra i pezzi (6 dicembre 2026).
      if (e.target.name === 'dividi' && this.planId) this.renderSplit();
    });
    f.addEventListener('submit', (e) => {
      e.preventDefault();
      this.commit();
    });
    this.bindParentSearch();
  }

  async open() {
    const f = this.form;
    this.schema = null; // può essere cambiato da un'importazione precedente
    f.reset();
    this.planId = null;
    f.querySelector('.import-pick').hidden = false;
    f.querySelector('.import-plan').hidden = true;
    f.querySelector('.import-status').textContent = '';
    f.querySelector('.dialog-error').hidden = true;
    f.querySelector('button[type="submit"]').disabled = true;
    this.dialog.showModal();
    // Spazi esistenti, con quello del documento attivo già scelto.
    try {
      const resp = await fetch('/api/spaces');
      const spaces = await resp.json();
      const select = f.elements.space;
      select.innerHTML = '';
      for (const s of spaces) select.append(el('option', { value: s.id }, s.name));
      const tab = this.app.activePane && this.app.activePane.activeTab;
      const current = (tab && tab.space) || this.app.initialSpace;
      if (current && spaces.some((s) => s.id === current)) select.value = current;
      if (!spaces.length) f.querySelector('input[name="target"][value="existing"]').disabled = true;
    } catch (_) {
      /* elenco non disponibile: resta lo spazio nuovo */
    }
  }

  /** Riga di stato sotto i pulsanti di scelta; con `working`, l'icona di attesa davanti. */
  status(text, working = false) {
    const p = this.form.querySelector('.import-status');
    p.replaceChildren(...(text ? (working ? [spinner(), text] : [text]) : []));
  }

  /** Durante caricamento e analisi non si sceglie altro e non si importa. */
  setLoading(on) {
    const f = this.form;
    for (const input of [f.elements.folder, f.elements.files]) {
      input.disabled = on;
      input.closest('label').classList.toggle('disabled', on);
    }
    f.querySelector('button[type="submit"]').disabled = true;
    f.setAttribute('aria-busy', on ? 'true' : 'false');
  }

  error(text) {
    const p = this.form.querySelector('.dialog-error');
    p.textContent = text;
    p.hidden = !text;
  }

  /**
   * Legge i file scelti e li manda al server a lotti di qualche MB (una cartella di testi può
   * pesare decine di MB: leggerla e spedirla tutta insieme pesa sul browser), poi chiede
   * l'analisi.
   */
  async load(fileList) {
    const files = [...(fileList || [])];
    if (!files.length) return;
    this.error('');
    const md = files.filter((f) => isMarkdown(f.name));
    const post = async (url, body) => {
      const resp = await fetch(url, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: body ? JSON.stringify(body) : undefined });
      const data = await resp.json();
      if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
      return data;
    };
    let analysis;
    this.setLoading(true);
    this.status(tr('imp-reading', { files: plural(md.length, 'imp-files') }), true);
    try {
      const { id } = await post('/api/import/uploads');
      // Gli altri file servono solo al resoconto: il contenuto non si legge.
      let batch = files.filter((f) => !isMarkdown(f.name)).map((f) => ({ path: f.webkitRelativePath || f.name, text: '' }));
      let size = 0;
      let done = 0;
      const BATCH_BYTES = 4 * 1024 * 1024;
      for (const f of md) {
        batch.push({ path: f.webkitRelativePath || f.name, text: await f.text() });
        size += f.size;
        done += 1;
        if (size >= BATCH_BYTES) {
          this.status(tr('imp-uploading', { done: done.toLocaleString(uiLang()), files: plural(md.length, 'imp-files') }), true);
          await post(`/api/import/uploads/${id}`, { files: batch });
          batch = [];
          size = 0;
        }
      }
      if (batch.length) await post(`/api/import/uploads/${id}`, { files: batch });
      this.status(tr('imp-analysing', { files: plural(md.length, 'imp-files') }), true);
      analysis = await post(`/api/import/uploads/${id}/analyze`);
      // Le immagini citate dai testi: si mandano quelle che ci sono tra i file scelti.
      const byPath = new Map(files.map((f) => [normalizePath(f.webkitRelativePath || f.name), f]));
      const wanted = (analysis.images || []).filter((p) => byPath.has(p));
      analysis.imagesFound = 0;
      for (const [i, p] of wanted.entries()) {
        this.status(tr('imp-uploading-images', { done: (i + 1).toLocaleString(uiLang()), images: plural(wanted.length, 'imp-images') }), true);
        const resp = await fetch(`/api/import/${analysis.id}/images`, {
          method: 'POST',
          headers: { 'X-File-Path': encodeURIComponent(p), 'Content-Type': 'application/octet-stream' },
          body: byPath.get(p),
        });
        if (!resp.ok) {
          const data = await resp.json().catch(() => ({}));
          throw new Error(data.message || tr('w-errore', { status: resp.status }));
        }
        analysis.imagesFound += 1;
      }
    } catch (e) {
      this.status('');
      return this.error(tr('w-caricamento-non-riuscito', { message: e.message }));
    } finally {
      this.setLoading(false);
    }
    this.status('');
    this.show(analysis);
  }

  show(a) {
    const f = this.form;
    this.planId = a.id;
    this.rootName = a.root.title;
    f.querySelector('.import-pick').hidden = true;
    f.querySelector('.import-plan').hidden = false;
    const r = a.report;
    f.querySelector('.import-summary').innerHTML = '';
    f.querySelector('.import-summary').append(
      tr('imp-from') + ' ',
      el('strong', {}, a.root.title),
      tr('imp-summary', { files: plural(r.notes, 'imp-files'), folders: plural(r.folders, 'imp-folders'), items: plural(a.total, 'imp-items') }),
    );
    this.drawTree(a.root);
    f.elements.space_name.value = a.root.title;
    f.querySelector('.import-wrap-label').textContent = tr('w-crea-elemento-importa-tutto-dentro', { title: a.root.title });
    // Resoconto delle conversioni.
    const lines = [];
    if (r.links_resolved) lines.push(tr('imp-r-links', { what: plural(r.links_resolved, 'imp-links') }));
    if (r.links_unresolved) lines.push(tr('imp-r-links-unresolved', { what: plural(r.links_unresolved, 'imp-links-unresolved') }));
    if (r.images) {
      const found = a.imagesFound || 0;
      const local = (a.images || []).length;
      const parts = [tr('imp-r-found', { what: plural(found, 'imp-found') })];
      if (local > found) parts.push(tr('imp-r-missing', { what: plural(local - found, 'imp-missing-files') }));
      if (r.images_remote) parts.push(tr('imp-r-remote', { what: plural(r.images_remote, 'imp-web-addresses') }));
      lines.push(`${plural(r.images, 'imp-images')}: ${parts.join(', ')}`);
    }
    if (r.tables) lines.push(plural(r.tables, 'imp-tables'));
    if (r.code_blocks) lines.push(tr('imp-r-code', { what: plural(r.code_blocks, 'imp-code-blocks') }));
    if (r.fences_repaired) lines.push(tr('imp-r-fences', { what: plural(r.fences_repaired, 'imp-fences') }));
    if (r.indented_as_text) lines.push(tr('imp-r-indented', { what: plural(r.indented_as_text, 'imp-indented') }));
    if (r.html_blocks) lines.push(tr('imp-r-html', { what: plural(r.html_blocks, 'imp-html') }));
    if (r.skipped_count) lines.push(tr('imp-r-skipped', { what: plural(r.skipped_count, 'imp-skipped') }) + (r.skipped.length ? `: ${r.skipped.slice(0, 5).join(', ')}${r.skipped_count > 5 ? '…' : ''}` : ''));
    const report = f.querySelector('.import-report');
    report.querySelector('ul').innerHTML = '';
    for (const l of lines) report.querySelector('ul').append(el('li', {}, l));
    report.hidden = !lines.length;
    // Campi delle intestazioni: per ognuno, che cosa diventa (vedi `renderFields`).
    this.report = r;
    this.renderFields();
    this.updateTarget();
    f.querySelector('button[type="submit"]').disabled = false;
  }

  /**
   * I campi delle intestazioni YAML, uno per riga, con che cosa diventano nei file:
   * - un campo del tipo scelto per i file (proposto se la chiave o il nome corrispondono);
   * - un campo nuovo del tipo, con il genere indovinato dai valori;
   * - un campo libero, com'è;
   * - niente (proposto per le date scritte dal programma di partenza).
   * Le scelte si ricordano quando si cambia il tipo dei file.
   */
  async renderFields() {
    const f = this.form;
    const r = this.report;
    const box = f.querySelector('.import-fields');
    const list = box.querySelector('.import-field-list');
    const names = Object.keys(r.fields || {});
    box.hidden = !names.length;
    if (!names.length) return;
    // Lo schema di destinazione: quello dello spazio scelto (del suo proprietario), o il
    // proprio per uno spazio nuovo.
    const existing = f.elements.target?.value !== 'new_space' && f.elements.space?.value;
    const url = existing ? `/api/schema?space=${f.elements.space.value}` : '/api/schema';
    if (this.schemaUrl !== url) {
      try {
        this.schema = await (await fetch(url)).json();
      } catch (_) {
        this.schema = { types: [] };
      }
      this.schemaUrl = url;
    }
    const fileType = f.elements.file_type.value;
    const type = (this.schema.types || []).find((t) => t.key === fileType);
    const fields = type ? type.fields.filter((x) => !x.deprecated && x.key !== type.title_field && x.kind !== 'aliases') : [];
    const kindName = { text: 'testo', long_text: tr('w-testo-lungo'), number: 'numero', boolean: tr('w-si-no'), date: 'data', select: 'scelta', multi_select: tr('w-scelta-multipla'), tags: 'etichette', url: tr('w-indirizzo-web'), image: 'immagine' };
    const norm = (s) => s.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, '_');
    const previous = {};
    // Si ricordano solo le scelte fatte a mano; le proposte si rifanno per il tipo nuovo.
    for (const s of list.querySelectorAll('select[data-field][data-touched]')) previous[s.dataset.field] = s.value;
    list.innerHTML = '';
    for (const name of names) {
      const guess = (r.field_guess || {})[name] || { kind: 'text', samples: [] };
      const sel = el('select', { 'data-field': name, 'aria-label': tr('w-cosa-diventa', { name }) });
      if (previous[name] !== undefined) sel.dataset.touched = '1';
      sel.addEventListener('change', () => (sel.dataset.touched = '1'));
      for (const x of fields) sel.append(el('option', { value: x.key }, `→ ${x.label} (${kindName[x.kind] || x.kind})`));
      const taken = fields.some((x) => x.key === name);
      if (!taken) sel.append(el('option', { value: '+' }, tr('w-campo-nuovo', { name, v1: kindName[guess.kind] || guess.kind })));
      sel.append(el('option', { value: '' }, tr('w-campo-libero-com')));
      sel.append(el('option', { value: '-' }, tr('w-non-importare-2')));
      const match = fields.find((x) => x.key === name || norm(x.label) === norm(name));
      const system = ['date', 'lastmod', 'updated', 'created'].includes(name);
      sel.value = previous[name] !== undefined && [...sel.options].some((o) => o.value === previous[name])
        ? previous[name]
        : match ? match.key : system ? '-' : '';
      const samples = (guess.samples || []).join(' · ');
      list.append(
        el(
          'div',
          { class: 'import-field' },
          el('span', { class: 'import-field-name' }, name, ' ', el('span', { class: 'count' }, `(${r.fields[name]})`)),
          sel,
          samples ? el('span', { class: 'import-field-samples', title: samples }, samples) : null,
        ),
      );
    }
  }

  /** Disegna l'albero dell'anteprima, tenendo le spunte tolte a mano. */
  drawTree(root) {
    const tree = this.form.querySelector('.import-tree');
    const off = new Set([...tree.querySelectorAll('input[type="checkbox"]:not(:checked)')].map((b) => b.dataset.key));
    tree.innerHTML = '';
    tree.append(el('ul', {}, ...(root.children || []).map((c) => renderTree(c, 0, root.key))));
    for (const b of tree.querySelectorAll('input[type="checkbox"]')) {
      if (off.has(b.dataset.key)) {
        b.checked = false;
        this.cascade(b);
      }
    }
  }

  /** L'albero con ogni file diviso allo stacco scelto: lo calcola il server, senza consumare il piano. */
  async renderSplit() {
    const f = this.form;
    const plan = this.planId;
    try {
      const resp = await fetch(`/api/import/${plan}/dividi`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ dividi: f.elements.dividi.value || null }) });
      const data = await resp.json();
      if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
      if (this.planId === plan) this.drawTree(data);
    } catch (e) {
      this.error(e.message);
    }
  }

  /** Togliere la spunta a una cartella la toglie a tutto il suo contenuto. */
  cascade(box) {
    const li = box.closest('li');
    for (const inner of li.querySelectorAll('input[type="checkbox"]')) {
      if (inner !== box) {
        inner.checked = box.checked;
        inner.disabled = !box.checked;
      }
    }
  }

  updateTarget() {
    const f = this.form;
    const existing = f.elements.target.value === 'existing';
    f.querySelector('.import-new').hidden = existing;
    f.querySelector('.import-existing').hidden = !existing;
  }

  clearParent() {
    this.form.elements.parent.value = '';
    this.form.querySelector('.parent-search').value = '';
  }

  /** Ricerca dell'oggetto genitore, come quella delle relazioni. */
  bindParentSearch() {
    const f = this.form;
    const input = f.querySelector('.parent-search');
    const list = f.querySelector('.import-parent .rel-results');
    let timer = null;
    input.addEventListener('input', () => {
      f.elements.parent.value = '';
      clearTimeout(timer);
      timer = setTimeout(async () => {
        const q = input.value.trim();
        if (!q) {
          list.hidden = true;
          return;
        }
        const hits = (await this.app.searchObjects(f.elements.space.value, q).catch(() => [])).slice(0, 8);
        list.innerHTML = '';
        for (const h of hits) {
          const li = el('li', { role: 'option' }, h.title || tr('untitled'));
          li.dataset.id = h.id;
          list.append(li);
        }
        if (!hits.length) list.append(el('li', { class: 'empty' }, tr('w-nessun-elemento-trovato')));
        list.hidden = false;
      }, 150);
    });
    list.addEventListener('mousedown', (e) => {
      const li = e.target.closest('li[data-id]');
      if (!li) return;
      e.preventDefault();
      f.elements.parent.value = li.dataset.id;
      input.value = li.textContent;
      list.hidden = true;
    });
    input.addEventListener('blur', () => setTimeout(() => (list.hidden = true), 150));
  }

  async commit() {
    const f = this.form;
    if (!this.planId) return;
    this.error('');
    const exclude = [...f.querySelectorAll('.import-tree input[type="checkbox"]:not(:checked):not(:disabled)')].map((b) => b.dataset.key);
    const field_map = {};
    for (const s of f.querySelectorAll('.import-fields select[data-field]')) field_map[s.dataset.field] = s.value;
    const body = { folder_type: f.elements.folder_type.value, file_type: f.elements.file_type.value, exclude, field_map };
    // Dividere ogni file in figli a ogni titolo di un livello o cambio di scena (6 dicembre 2026).
    if (f.elements.dividi?.value) Object.assign(body, { dividi: f.elements.dividi.value, tipo_pezzi: f.elements.tipo_pezzi.value || null });
    if (f.elements.target.value === 'existing') {
      Object.assign(body, { target: 'existing', space: f.elements.space.value, parent: f.elements.parent.value || null, wrap: f.elements.wrap.checked });
    } else {
      const name = f.elements.space_name.value.trim();
      if (!name) return this.error(tr('w-scrivi-nome-nuovo-spazio'));
      Object.assign(body, { target: 'new_space', name });
    }
    const button = f.querySelector('button[type="submit"]');
    button.disabled = true;
    const count = f.querySelectorAll('.import-tree input[type="checkbox"]:checked:not(:disabled)').length;
    try {
      const data = await busy(tr('imp-importing', { items: plural(count, 'imp-items') }), async () => {
        const resp = await fetch(`/api/import/${this.planId}`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
        const data = await resp.json();
        if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
        return data;
      });
      this.dialog.close();
      this.app.imported(data.space, data.created, data.images || 0, data.images_missing || 0, data.fields_created || 0, data.fields_unconverted || 0);
    } catch (e) {
      this.error(tr('w-importazione-non-riuscita', { message: e.message }));
    } finally {
      button.disabled = false;
    }
  }
}
