// I modelli di impaginazione (PDF e Typst) dall'app: elenco, modifica del sorgente con
// anteprima, nuovo modello come copia di un altro, ripristino di quelli forniti con l'app, e i
// caratteri della cartella `modelli/caratteri/`. Vedi docs/esportazione.md, «Modelli dall'app».

import { request } from './api.js';
import { el, dialog } from './people.js';
import { confirmDialog } from './conferma.js';
import { t as tr } from './i18n.js';

const api = {
  list: () => request('GET', '/api/export/templates'),
  get: (key) => request('GET', `/api/export/templates/${encodeURIComponent(key)}`),
  save: (key, body) => request('PUT', `/api/export/templates/${encodeURIComponent(key)}`, body),
  create: (body) => request('POST', '/api/export/templates', body),
  remove: (key) => request('DELETE', `/api/export/templates/${encodeURIComponent(key)}`),
  restore: (key) => request('POST', `/api/export/templates/${encodeURIComponent(key)}/ripristina`),
  preview: (body) => request('POST', '/api/export/anteprima', body),
  fonts: () => request('GET', '/api/export/caratteri'),
  removeFont: (name) => request('DELETE', `/api/export/caratteri/${encodeURIComponent(name)}`),
};

/** Aggiunge un file di caratteri: il corpo è il file, il nome nell'intestazione. */
async function addFont(file) {
  const resp = await fetch('/api/export/caratteri', {
    method: 'POST',
    headers: { 'X-File-Name': encodeURIComponent(file.name), 'Content-Type': 'application/octet-stream' },
    body: file,
  });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
  return data;
}

/** Chiede il nome di un modello nuovo, con un piccolo dialogo; `null` se si annulla. */
function askName(initial) {
  return new Promise((resolve) => {
    const input = el('input', { value: initial, required: true, autocomplete: 'off' });
    const form = el('form', { method: 'dialog' },
      el('h2', {}, tr('w-modello-nuovo')),
      el('label', {}, tr('name'), input),
      el('p', { class: 'hint' }, tr('w-modello-nuovo-parte-come-copia')),
      el('div', { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'no' }, tr('menu-undo')),
        el('button', { type: 'submit', class: 'btn-primary' }, tr('create')),
      ),
    );
    const d = el('dialog', { class: 'dialog confirm-dialog' }, form);
    let result = null;
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      result = input.value.trim() || null;
      d.close();
    });
    form.querySelector('button[value="no"]').addEventListener('click', () => d.close());
    d.addEventListener('close', () => {
      d.remove();
      resolve(result);
    });
    document.body.append(d);
    d.showModal();
    input.select();
  });
}

/** La riga citata in un messaggio di Typst («nel modello «X», riga 12: …»). */
export function lineOf(message) {
  const m = /riga (\d+)/.exec(message || '');
  return m ? Number(m[1]) : null;
}

/** Seleziona la riga `n` (da 1) di una textarea e la porta in vista. */
export function selectLine(textarea, n) {
  const lines = textarea.value.split('\n');
  if (n < 1 || n > lines.length) return;
  let start = 0;
  for (let i = 0; i < n - 1; i++) start += lines[i].length + 1;
  textarea.focus();
  textarea.setSelectionRange(start, start + lines[n - 1].length);
  const lineHeight = parseFloat(getComputedStyle(textarea).lineHeight) || 18;
  textarea.scrollTop = Math.max(0, (n - 4) * lineHeight);
}

/**
 * Il dialogo dei modelli. `opts.selected`: il modello da aprire; `opts.space` e
 * `opts.object`: un documento per l'anteprima (oltre a quello d'esempio); `opts.onClose`:
 * dopo la chiusura (per esempio per ricaricare l'elenco del dialogo di esportazione).
 */
export async function openTemplatesDialog(opts = {}) {
  let list = [];
  let current = null; // il modello aperto, come dal server
  let dirty = false;
  const urls = [];

  const listEl = el('ul', { class: 'tpl-list', role: 'listbox', 'aria-label': tr('w-modelli') });
  const nameIn = el('input', { name: 'name', autocomplete: 'off', required: true });
  const descIn = el('input', { name: 'description', autocomplete: 'off' });
  const code = el('textarea', { class: 'tpl-code', spellcheck: 'false', autocomplete: 'off', wrap: 'off', 'aria-label': tr('w-sorgente-typst-modello') });
  const badge = el('span', { class: 'tpl-badge' });
  const messages = el('ul', { class: 'tpl-messages', 'aria-live': 'polite' });
  const status = el('p', { class: 'hint tpl-status', 'aria-live': 'polite' });
  const pages = el('div', { class: 'tpl-pages' });
  const pagesNote = el('p', { class: 'hint' });
  const docSel = el('select', { 'aria-label': tr('w-documento-dell-anteprima') },
    el('option', { value: '' }, tr('w-documento-d-esempio')),
    ...(opts.space && opts.object ? [el('option', { value: 'doc' }, opts.title ? `«${opts.title}»` : tr('w-documento-attivo'))] : []),
  );

  const saveBtn = el('button', { type: 'button', class: 'btn-primary' }, tr('w-salva'));
  const previewBtn = el('button', { type: 'button' }, tr('w-anteprima'));
  const dupBtn = el('button', { type: 'button' }, tr('w-duplica'));
  const restoreBtn = el('button', { type: 'button' }, tr('w-ripristina-originale'));
  const deleteBtn = el('button', { type: 'button', class: 'btn-danger' }, tr('det-delete'));
  const newBtn = el('button', { type: 'button', class: 'btn-small' }, tr('w-nuovo-modello'));
  const fontsBtn = el('button', { type: 'button', class: 'btn-small' }, tr('w-caratteri'));

  const setMessages = (errors, warnings) => {
    const item = (m, cls) => {
      const li = el('li', { class: cls }, m);
      const n = lineOf(m);
      if (n) {
        li.classList.add('tpl-goto');
        li.title = tr('w-vai-riga', { n });
        li.addEventListener('click', () => selectLine(code, n));
      }
      return li;
    };
    messages.replaceChildren(...(errors || []).map((m) => item(m, 'tpl-error')), ...(warnings || []).map((m) => item(m, 'tpl-warning')));
  };

  const clearPages = () => {
    while (urls.length) URL.revokeObjectURL(urls.pop());
    pages.replaceChildren();
    pagesNote.textContent = '';
  };

  const setDirty = (v) => {
    dirty = v;
    status.textContent = v ? tr('w-modifiche-non-salvate') : '';
  };

  const renderList = () => {
    listEl.replaceChildren(...list.map((t) => {
      const li = el('li', {
        role: 'option',
        tabindex: '0',
        class: current && current.key === t.key ? 'selected' : '',
        'aria-selected': current && current.key === t.key ? 'true' : 'false',
        title: t.description || '',
      }, el('span', { class: 'tpl-name' }, t.name),
      t.builtin ? el('small', {}, t.modified ? tr('w-fornito-modificato') : tr('w-fornito-app')) : el('small', {}, 'tuo'));
      const pick = () => select(t.key);
      li.addEventListener('click', pick);
      li.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); pick(); } });
      return li;
    }));
  };

  const fill = (t) => {
    current = t;
    nameIn.value = t.name;
    descIn.value = t.description || '';
    code.value = t.source;
    badge.textContent = t.builtin ? (t.modified ? tr('w-fornito-app-modificato') : tr('w-fornito-app-2')) : '';
    restoreBtn.hidden = !(t.builtin && t.modified);
    deleteBtn.hidden = t.builtin;
    setMessages([], []);
    setDirty(false);
    clearPages();
    renderList();
  };

  const confirmLeave = async () => !dirty || confirmDialog(tr('w-modifiche-modello-non-sono-salvate'), tr('w-lascia-modifiche'));

  const select = async (key) => {
    if (current && key === current.key) return;
    if (!(await confirmLeave())) return;
    try {
      fill(await api.get(key));
    } catch (e) {
      setMessages([e.message], []);
    }
  };

  const reloadList = async () => {
    list = await api.list();
    renderList();
  };

  const preview = async () => {
    previewBtn.disabled = true;
    const old = previewBtn.textContent;
    previewBtn.textContent = tr('w-composizione');
    try {
      const body = { source: code.value, name: nameIn.value, pages: 8 };
      if (docSel.value === 'doc') Object.assign(body, { space: opts.space, object: opts.object });
      const r = await api.preview(body);
      setMessages(r.errors, r.warnings);
      clearPages();
      for (const svg of r.pages) {
        const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml' }));
        urls.push(url);
        pages.append(el('img', { src: url, alt: tr('w-pagina', { length: urls.length }), class: 'tpl-page' }));
      }
      if (r.total) pagesNote.textContent = r.total > r.pages.length ? tr('w-prime-pagine', { length: r.pages.length, total: r.total }) : (r.total === 1 ? tr('w-1-pagina') : tr('w-pagine', { total: r.total }));
    } catch (e) {
      setMessages([e.message], []);
    } finally {
      previewBtn.disabled = false;
      previewBtn.textContent = old;
    }
  };

  const save = async () => {
    if (!current) return;
    if (!nameIn.value.trim()) {
      setMessages([tr('w-dai-nome-modello')], []);
      nameIn.focus();
      return;
    }
    saveBtn.disabled = true;
    try {
      const r = await api.save(current.key, { name: nameIn.value, description: descIn.value, source: code.value });
      const keep = code.selectionStart;
      fill(r.template);
      code.setSelectionRange(keep, keep);
      setMessages(r.errors, r.warnings);
      status.textContent = r.errors.length ? tr('w-salvato-ma-non-compone-correggi') : tr('w-salvato');
      await reloadList();
    } catch (e) {
      setMessages([e.message], []);
    } finally {
      saveBtn.disabled = false;
    }
  };

  /** Un modello nuovo, copia di quello aperto (o del predefinito). */
  const createFrom = async (from) => {
    if (!(await confirmLeave())) return;
    const base = list.find((t) => t.key === from);
    const name = await askName(base ? tr('w-copia-2', { name: base.name }) : tr('w-mio-modello'));
    if (!name) return;
    try {
      const t = await api.create({ name: name.trim(), description: base ? base.description : '', from });
      await reloadList();
      fill(t);
      code.focus();
    } catch (e) {
      setMessages([e.message], []);
    }
  };

  const fontsPanel = async () => {
    const famList = el('p', { class: 'hint tpl-families' });
    const files = el('ul', { class: 'tpl-font-files' });
    const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
    const showErr = (m) => { err.textContent = m || ''; err.hidden = !m; };
    const show = (data) => {
      famList.textContent = tr('w-famiglie-disponibili', { length: data.families.length, v1: data.families.join(', ') });
      files.replaceChildren(...(data.files.length ? data.files.map((f) => el('li', {},
        el('span', {}, `${f.name} `), el('small', { class: 'meta' }, `${Math.max(1, Math.round(f.size / 1024))} kB `),
        el('button', {
          type: 'button',
          class: 'btn-small',
          onclick: async () => {
            if (!(await confirmDialog(tr('w-togliere-dalla-cartella-caratteri-modelli', { name: f.name }), tr('det-image-remove')))) return;
            try { show(await api.removeFont(f.name)); showErr(''); } catch (e) { showErr(e.message); }
          },
        }, tr('det-image-remove')),
      )) : [el('li', { class: 'empty' }, tr('w-nessun-carattere-aggiunto-modelli-usano'))]));
    };
    const input = el('input', { type: 'file', accept: '.ttf,.otf,.ttc,.otc', multiple: true, hidden: true });
    input.addEventListener('change', async () => {
      showErr('');
      for (const f of input.files) {
        try { show(await addFont(f)); } catch (e) { showErr(`${f.name}: ${e.message}`); }
      }
      input.value = '';
    });
    const d = dialog('templates-fonts-dialog', tr('w-caratteri-modelli'),
      el('p', { class: 'hint' }, (tr('w-modelli-possono-usare-caratteri-incorporati') + ' '), el('code', {}, `#set text(font: "${tr('tpl-family-name')}")`), '.'),
      el('h3', {}, tr('w-aggiunti')),
      files,
      el('div', { class: 'dialog-buttons' }, el('label', { class: 'btn-file' }, tr('w-aggiungi-carattere'), input)),
      err,
      el('details', {}, el('summary', {}, tr('w-tutte-famiglie-disponibili')), famList),
    );
    d.classList.add('dialog-wide');
    try { show(await api.fonts()); } catch (e) { showErr(e.message); }
  };

  code.addEventListener('input', () => setDirty(true));
  nameIn.addEventListener('input', () => setDirty(true));
  descIn.addEventListener('input', () => setDirty(true));
  // Tab rientra di due spazi invece di uscire dal campo (Esc e poi Tab per uscire).
  let escaped = false;
  code.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') { escaped = true; return; }
    if ((e.ctrlKey || e.metaKey) && e.key === 's') { e.preventDefault(); save(); return; }
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') { e.preventDefault(); preview(); return; }
    if (e.key !== 'Tab' || escaped || e.shiftKey) { escaped = false; return; }
    e.preventDefault();
    code.setRangeText('  ', code.selectionStart, code.selectionEnd, 'end');
    setDirty(true);
  });
  saveBtn.addEventListener('click', save);
  previewBtn.addEventListener('click', preview);
  dupBtn.addEventListener('click', () => createFrom(current ? current.key : undefined));
  newBtn.addEventListener('click', () => createFrom(current ? current.key : undefined));
  fontsBtn.addEventListener('click', fontsPanel);
  restoreBtn.addEventListener('click', async () => {
    if (!current) return;
    if (!(await confirmDialog(tr('w-rimettere-com-era-quando-arrivato', { name: current.name }), tr('schema-restore')))) return;
    try {
      fill(await api.restore(current.key));
      await reloadList();
      status.textContent = tr('w-ripristinato-2');
    } catch (e) { setMessages([e.message], []); }
  });
  deleteBtn.addEventListener('click', async () => {
    if (!current) return;
    if (!(await confirmDialog(tr('w-eliminare-modello-file-cancella-dalla', { name: current.name }), tr('det-delete')))) return;
    try {
      await api.remove(current.key);
      current = null;
      dirty = false;
      await reloadList();
      if (list.length) fill(await api.get(list[0].key));
    } catch (e) { setMessages([e.message], []); }
  });

  const d = dialog('templates-dialog', tr('w-modelli-impaginazione'),
    el('p', { class: 'hint' }, (tr('w-modelli-decidono-aspetto-pdf-pagina') + ' '), el('code', {}, 'documento(titolo:, tipo:, metadati:, body)'), ' e ', el('code', {}, 'cambio-scena()'), '. ',
      el('a', { href: 'https://typst.app/docs/', target: '_blank', rel: 'noopener' }, tr('w-guida-typst')), '.'),
    el('div', { class: 'tpl-layout' },
      el('aside', { class: 'tpl-side' }, listEl, el('div', { class: 'tpl-side-buttons' }, newBtn, fontsBtn)),
      el('section', { class: 'tpl-main' },
        el('div', { class: 'tpl-fields' },
          el('label', {}, tr('name'), nameIn),
          el('label', {}, tr('w-descrizione'), descIn),
          badge,
        ),
        code,
        messages,
        el('div', { class: 'dialog-buttons tpl-buttons' },
          deleteBtn, restoreBtn, dupBtn,
          el('span', { class: 'spacer' }),
          el('label', { class: 'tpl-doc' }, (tr('w-anteprima-2') + ' '), docSel),
          previewBtn, saveBtn,
        ),
        status,
      ),
      el('section', { class: 'tpl-preview', 'aria-label': tr('w-anteprima') }, pagesNote, pages),
    ),
  );
  d.classList.add('dialog-wide', 'templates-dialog');
  // Chiudendo con modifiche non salvate si chiede prima.
  d.addEventListener('cancel', async (e) => {
    if (!dirty) return;
    e.preventDefault();
    if (await confirmLeave()) { dirty = false; d.close(); }
  });
  d.addEventListener('close', () => {
    clearPages();
    if (opts.onClose) opts.onClose(current && current.key);
  });

  try {
    await reloadList();
    const first = list.find((t) => t.key === opts.selected) || list[0];
    if (first) fill(await api.get(first.key));
  } catch (e) {
    setMessages([e.message], []);
  }
  return d;
}

/** Il resoconto di un'esportazione, se ha degli avvisi. */
export function showExportReport(report, fileLabel) {
  const avvisi = (report && report.avvisi) || [];
  if (!avvisi.length) return null;
  const icon = { immagine_mancante: '▢', risoluzione_insufficiente: '⚠', risoluzione_bassa: '△', modello: 'ℹ' };
  const item = (a) => {
    const where = [];
    if (a.sezione) where.push(tr('w-testo-3', { sezione: a.sezione }));
    if (a.pagine && a.pagine.length) where.push(a.pagine.length === 1 ? tr('w-pagina-2', { v0: a.pagine[0] }) : tr('w-alle-pagine', { v0: a.pagine.join(', ') }));
    return el('li', { class: `report-${a.genere}` },
      el('span', { class: 'report-icon', 'aria-hidden': 'true' }, icon[a.genere] || '•'),
      el('span', {}, a.testo, where.length ? el('small', { class: 'meta' }, ` (${where.join(', ')})`) : ''),
    );
  };
  const grave = avvisi.some((a) => a.genere === 'risoluzione_insufficiente' || a.genere === 'immagine_mancante');
  const d = dialog('export-report-dialog', grave ? tr('w-esportato-ma-controlla') : tr('w-esportato-qualche-avviso'),
    el('p', {}, fileLabel),
    el('ul', { class: 'export-report' }, ...avvisi.map(item)),
    el('p', { class: 'hint' }, tr('w-stampa-conviene-ogni-immagine-arrivi')),
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', class: 'btn-primary', onclick: () => d.close() }, tr('w-ho-capito'))),
  );
  return d;
}

/** Il resoconto dall'intestazione della risposta (`x-resoconto`). */
export function reportFromResponse(resp) {
  const raw = resp.headers.get('x-resoconto');
  if (!raw) return null;
  try {
    return JSON.parse(decodeURIComponent(raw));
  } catch (_) {
    return null;
  }
}
