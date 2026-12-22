// Menu ⋮ delle righe dell'albero e azioni del cestino.
//
// Righe normali: Rinomina (sul posto, nella riga), Duplica, Copia e Incolla (`copia.js`), Sposta
// nel cestino. Sulle righe degli spazi anche «Incolla qui» (al primo livello).
// Righe degli spazi: Rinomina ed Elimina spazio (il contenuto va nel cestino).
// Righe del cestino (solo gli oggetti spostati lì, non i loro figli): Ripristina ed Elimina
// definitivamente. In cima al cestino, "Svuota cestino".

import { busy } from './busy.js';
import { TELEFONO } from './telefono.js';
import { fmtBytes, roleCanEdit } from './people.js';
import { decryptSpaceDialog, encryptSpaceDialog, lockSpace, spacePasswordDialog } from './cifratura.js';
import { exportSpacePackage, importPackage } from './pacchetto.js';
import { savedMessage } from './nativa.js';
import { openDocShare, openSpaceShare } from './sincronizzazione.js';
import { moveToSpace, pickSpaceDialog } from './spostamento.js';
import { aiConsentDialog } from './ai.js';
import { clearHistoryDialog } from './cronologia-elimina.js';
import { copyItem, currentClip, duplicateItem, pasteItem, shortTitle } from './copia.js';
import { splitDialog } from './dividi.js';
import { t as tr } from './i18n.js';

/**
 * Copia subito, dentro il clic che l'ha chiesto: `true` se è riuscita. Le WebKit più vecchie
 * (quella dentro l'AppImage) rifiutano gli appunti se tra il clic e la copia c'è un'attesa.
 */
export function copyTextNow(text) {
  const t = document.createElement('textarea');
  t.value = text;
  t.setAttribute('readonly', '');
  t.style.position = 'fixed';
  t.style.opacity = '0';
  document.body.append(t);
  t.select();
  let ok = false;
  try {
    ok = document.execCommand('copy');
  } catch (_) {
    ok = false;
  }
  t.remove();
  return ok;
}

/** Copia negli appunti; senza l'API degli appunti (pagina non sicura), con una textarea. */
export async function copyText(text) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch (_) {
      /* permesso negato: si prova l'altro modo */
    }
  }
  const t = document.createElement('textarea');
  t.value = text;
  t.setAttribute('readonly', '');
  t.style.position = 'fixed';
  t.style.opacity = '0';
  document.body.append(t);
  t.select();
  const ok = document.execCommand('copy');
  t.remove();
  if (!ok) throw new Error(tr('w-appunti-non-sono-disponibili'));
}

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children) if (c !== null && c !== undefined) e.append(c);
  return e;
}

/** Conferma con un piccolo dialogo dell'app (non quello del browser). */
export function confirmDialog(message, okLabel, danger = true) {
  return new Promise((resolve) => {
    const d = el(
      'dialog',
      { class: 'dialog confirm-dialog' },
      el('p', {}, message),
      el(
        'div',
        { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'no' }, tr('menu-undo')),
        el('button', { type: 'button', value: 'yes', class: danger ? 'btn-primary btn-danger-solid' : 'btn-primary' }, okLabel),
      ),
    );
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value === 'yes');
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(false);
    });
    document.body.append(d);
    d.showModal();
    d.querySelector('button[value="yes"]').focus();
  });
}

async function api(method, url, body) {
  const resp = await fetch(url, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
  return data;
}

export class RowMenu {
  constructor(app) {
    this.app = app;
    this.menu = null;
    document.addEventListener(
      'click',
      (e) => {
        const btn = e.target.closest && e.target.closest('[data-row-menu]');
        if (btn) {
          e.preventDefault();
          e.stopPropagation();
          this.open(btn.closest('.row, .space-row'), btn);
          return;
        }
        const part = e.target.closest && e.target.closest('[data-trash-empty-space]');
        if (part) {
          e.preventDefault();
          e.stopPropagation();
          this.emptyTrash(part.dataset.trashEmptySpace, part.dataset.spaceLabel);
          return;
        }
        const empty = e.target.closest && e.target.closest('[data-trash-empty]');
        if (empty) {
          e.preventDefault();
          e.stopPropagation();
          this.emptyTrash();
          return;
        }
        if (this.menu && !this.menu.contains(e.target)) this.close();
      },
      true,
    );
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && this.menu) this.close();
    });
  }

  close() {
    if (this.menu) this.menu.remove();
    this.menu = null;
  }

  open(row, anchor) {
    this.close();
    const inTrash = row.hasAttribute('data-in-trash');
    const isSpace = row.classList.contains('space-row');
    const base = isSpace ? `/api/spaces/${row.dataset.toggleSpace}` : `/api/spaces/${row.dataset.space}/objects/${row.dataset.open}`;
    const space = isSpace ? row.dataset.toggleSpace : row.dataset.space;
    const role = this.app.roleOf ? this.app.roleOf(space) : 'proprietario';
    const owner = role === 'proprietario';
    // Su un documento conta il ruolo della riga: quello nello spazio o uno dato al documento.
    const canEdit = inTrash || roleCanEdit(isSpace ? role : row.dataset.role || role);
    // Ricevuto senza il permesso di esportare, copiare e duplicare (fase 10.8).
    const exportable = !row.closest('li.space')?.hasAttribute('data-no-export');
    // Il percorso si chiede aprendo il menu: al clic si copia subito (`copyTextNow`).
    let knownPath = null;
    api('GET', `${base}/path`).then((r) => { knownPath = r.path; }).catch(() => {});
    // Sul telefono i file stanno nella cartella privata dell'app: né gestore dei file né percorsi.
    const files = TELEFONO ? [] : [
      [tr('w-mostra-cartella'), () => this.reveal(base)],
      [isSpace ? tr('w-copia-percorso-cartella') : tr('w-copia-percorso-file'), () => this.copyPath(base, knownPath)],
      null,
    ];
    const name = () => row.querySelector('.space-name')?.textContent.trim() || '';
    // Il documento della riga, come lo vogliono le azioni dei menu (`data-space`, `data-id`).
    const docTarget = () => ({
      dataset: { space: row.dataset.space, id: row.dataset.open, title: row.querySelector('.title')?.textContent.trim() || '' },
    });
    // Duplica, Copia, Incolla (`copia.js`).
    const clip = currentClip();
    const item = () => ({
      space: row.dataset.space,
      id: row.dataset.open,
      title: row.querySelector('.title')?.textContent.trim() || '',
      hasChildren: !!row.querySelector('.twisty[data-toggle]'),
    });
    const clipTitle = clip ? shortTitle(clip.title) : '';
    const raw = isSpace
      ? [
          owner ? [tr('w-rinomina'), () => this.renameSpace(row)] : false,
          clip && roleCanEdit(role) && row.dataset.sealed !== 'locked'
            ? [tr('copy-paste-here', { title: clipTitle }), () => pasteItem(this.app, { to: space })]
            : false,
          [tr('menu-graph-space'), () => this.app.openGraph(row.dataset.toggleSpace, null)],
          [tr('menu-timeline'), () => this.app.openView({ kind: 'tempo', space: row.dataset.toggleSpace, id: `tempo:${row.dataset.toggleSpace}` })],
          // Si condivide attraverso il server di sincronizzazione (fase 10.8).
          row.dataset.sealed !== 'locked' ? [owner ? tr('w-condividi') : tr('w-persone'), () => openSpaceShare(space, name())] : false,
          ...files,
          null,
          row.dataset.sealed !== 'locked' && exportable ? [tr('w-esporta-spazio-non-cifrato'), () => this.exportPackage(row)] : false,
          row.dataset.sealed !== 'locked' && roleCanEdit(role) ? [tr('menu-import-package'), () => this.importPackage(row)] : false,
          row.dataset.sealed === 'open' && exportable && this.app.ai?.disponibile ? [tr('w-ai-questo-spazio'), () => this.aiConsent(row)] : false,
          ...this.sealedItems(row, owner, name),
          owner ? [tr('w-elimina-spazio'), () => this.deleteSpace(row), 'danger'] : false,
        ]
      : inTrash
      ? [[tr('schema-restore'), () => this.restore(row)], ...files, [tr('w-elimina-definitivamente'), () => this.purge(row), 'danger']]
      : [
          canEdit ? [tr('w-rinomina'), () => this.rename(row)] : false,
          canEdit && exportable ? [tr('copy-duplicate'), () => duplicateItem(this.app, item())] : false,
          // Un documento in figli, a ogni titolo o cambio di scena (6 dicembre 2026).
          // «Dividi…» solo per i tipi con un testo (`data-has-text` dall'albero).
          canEdit && row.hasAttribute('data-has-text') ? [tr('split-menu'), () => splitDialog(this.app, item())] : false,
          exportable ? [tr('copy-copy'), () => copyItem(this.app, item())] : false,
          clip && canEdit
            ? [tr('copy-paste-inside', { title: clipTitle }), () => pasteItem(this.app, { to: row.dataset.space, parent: row.dataset.open })]
            : false,
          clip && canEdit
            ? [tr('copy-paste-after', { title: clipTitle }), () => pasteItem(this.app, { to: row.dataset.space, after: row.dataset.open })]
            : false,
          null,
          [tr('det-graph'), () => this.app.openGraph(row.dataset.space, row.dataset.open)],
          // La linea del tempo del calendario che vale qui (quello del romanzo o del progetto).
          [tr('menu-timeline'), () => this.app.openView({ kind: 'tempo', space: row.dataset.space, id: `tempo:${row.dataset.space}`, near: row.dataset.open, family: null, calendar: null })],
          canEdit ? null : false,
          canEdit ? [tr('det-history'), () => this.app.action('history', docTarget())] : false,
          canEdit ? [tr('w-salva-versione'), () => this.app.action('save-version', docTarget())] : false,
          // Per liberare spazio, soprattutto sul server (5 dicembre 2026): di chi gestisce lo spazio.
          owner && row.closest('[data-sealed="locked"]') === null ? [tr('ch-voce'), () => this.clearHistory(item())] : false,
          null,
          // Il documento con ciò che contiene, attraverso il server (fase 10.8b).
          ((row.dataset.role || role) === 'proprietario' || row.closest('li.space')?.hasAttribute('data-can-share')) && row.closest('[data-sealed="locked"]') === null
            ? [tr('w-condividi'), () => openDocShare(space, row.dataset.open, row.querySelector('.title')?.textContent.trim() || '')]
            : false,
          ...files,
          // In un altro spazio: lo toglie da qui, quindi come eliminarlo (del proprietario).
          (row.dataset.role || role) === 'proprietario' && exportable ? [tr('w-sposta-altro-spazio-3'), () => this.moveElsewhere(row)] : false,
          // Eliminare documenti interi è del proprietario, non dell'editor.
          (row.dataset.role || role) === 'proprietario' ? [tr('w-sposta-cestino'), () => this.trash(row), 'danger'] : false,
        ];
    // `null` sono i separatori: mai due di fila, mai in fondo; `false` le voci che non ci sono.
    const items = [];
    for (const item of raw) {
      if (item === false) continue;
      if (item === null && (!items.length || items[items.length - 1] === null)) continue;
      items.push(item);
    }
    while (items.length && items[items.length - 1] === null) items.pop();
    const menu = el('div', { class: 'row-popup', role: 'menu' });
    for (const item of items) {
      if (!item) {
        menu.append(el('hr', { role: 'separator' }));
        continue;
      }
      const [label, fn, cls] = item;
      const b = el('button', { type: 'button', role: 'menuitem', class: cls || '' }, label);
      b.addEventListener('click', (e) => {
        e.stopPropagation();
        this.close();
        fn();
      });
      menu.append(b);
    }
    document.body.append(menu);
    const r = anchor.getBoundingClientRect();
    menu.style.top = `${Math.round(Math.min(r.bottom + 2, window.innerHeight - menu.offsetHeight - 8))}px`;
    menu.style.left = `${Math.round(Math.max(8, r.right - menu.offsetWidth))}px`;
    this.menu = menu;
    menu.querySelector('button').focus();
  }

  title(row) {
    return row.querySelector('.title').textContent.trim();
  }

  /** Apre il gestore dei file del computer con il file selezionato (o la cartella dello spazio). */
  async reveal(base) {
    try {
      const { revealed } = await api('POST', `${base}/reveal`);
      if (revealed === 'folder') this.app.toast(tr('w-cartella-aperta-gestore-file-non'));
    } catch (e) {
      this.app.toast(tr('w-cartella-non-aperta', { message: e.message }), 'error');
    }
  }

  /** Copia negli appunti il percorso completo del file (o della cartella dello spazio). */
  async copyPath(base, known = null) {
    if (known && copyTextNow(known)) {
      this.app.toast(tr('w-percorso-copiato', { path: known }));
      return;
    }
    try {
      const { path } = await api('GET', `${base}/path`);
      await copyText(path);
      this.app.toast(tr('w-percorso-copiato', { path }));
    } catch (e) {
      this.app.toast(tr('w-percorso-non-copiato', { message: e.message }), 'error');
    }
  }

  /** Rinomina nella riga: il titolo diventa un campo; Invio salva, Esc annulla. */
  rename(row) {
    this.editInRow(row.querySelector('.title'), tr('w-nuovo-titolo'), (title) =>
      api('POST', `/api/spaces/${row.dataset.space}/objects/${row.dataset.open}/rename`, { title }),
    );
  }

  async exportPackage(row) {
    try {
      const res = await exportSpacePackage(row.dataset.toggleSpace, row.dataset.sealed === 'open');
      if (res) this.app.toast(savedMessage(tr('w-esportato'), res));
    } catch (e) {
      this.app.toast(e.message, 'error');
    }
  }

  async importPackage(row) {
    const space = row.dataset.toggleSpace;
    try {
      const n = await importPackage(space);
      if (n == null) return;
      this.app.toast(tr('rm-imported', { n }));
      this.app.openSpaces.add(space);
      htmx.trigger(document.body, 'cs:reload-nav');
    } catch (e) {
      this.app.toast(e.message, 'error');
    }
  }

  /** Il consenso a usare l'AI in uno spazio cifrato (su questo computer). */
  async aiConsent(row) {
    try {
      const si = await aiConsentDialog(row.dataset.toggleSpace);
      if (si !== null) this.app.toast(si ? tr('w-ai-puo-lavorare-questo-spazio') : tr('w-ai-non-lavora-piu-questo'));
    } catch (e) {
      this.app.toast(e.message, 'error');
    }
  }

  /** Le voci della cifratura per uno spazio (solo nell'app, solo il proprietario). */
  sealedItems(row, can, name) {
    if (!can) return [];
    const space = row.dataset.toggleSpace;
    const done = () => htmx.trigger(document.body, 'cs:reload-nav');
    const run = (f) => async () => {
      try {
        if (await f()) done();
      } catch (e) {
        this.app.toast(e.message, 'error');
      }
    };
    switch (row.dataset.sealed) {
      case 'open':
        return [
          null,
          [tr('w-blocca-spazio'), run(async () => { await lockSpace(space); return true; })],
          [tr('w-password-dello-spazio'), run(() => spacePasswordDialog(space, name()))],
          [tr('w-togli-cifratura'), run(() => decryptSpaceDialog(space, name()))],
          null,
        ];
      case 'locked':
        return [null, [tr('w-apri-spazio'), () => this.app.askUnlock(space)], null];
      default:
        return [null, [tr('w-cifra-spazio'), run(() => encryptSpaceDialog(space, name()))], null];
    }
  }

  renameSpace(row) {
    this.editInRow(row.querySelector('.space-name'), tr('w-nuovo-nome-dello-spazio'), (name) =>
      api('POST', `/api/spaces/${row.dataset.toggleSpace}/rename`, { name }),
    );
  }

  async deleteSpace(row) {
    const space = row.dataset.toggleSpace;
    const name = row.querySelector('.space-name').textContent.trim();
    const ok = await confirmDialog(
      tr('w-eliminare-spazio-tutto-suo-contenuto', { name }),
      tr('w-elimina-spazio-2'),
    );
    if (!ok) return;
    await Promise.all([...this.app.sessions.values()].map((s) => s.flush && s.flush()));
    try {
      const { trashed } = await busy(tr('w-eliminazione-dello-spazio-contenuto-va', { name }), () => api('DELETE', `/api/spaces/${space}`));
      this.app.toast(
        trashed
          ? tr('rm-space-deleted', { name, n: trashed })
          : tr('w-spazio-eliminato', { name }),
      );
      this.app.reloadTrash();
    } catch (e) {
      this.app.toast(tr('w-spazio-non-eliminato', { message: e.message }), 'error');
    }
  }

  /** Il testo di `span` diventa un campo; Invio o uscita dal campo salvano, Esc annulla. */
  editInRow(span, label, save) {
    const old = span.textContent.trim();
    const input = el('input', { class: 'row-rename', value: old, 'aria-label': label });
    span.hidden = true;
    span.after(input);
    input.focus();
    input.select();
    let finished = false;
    const finish = async (keep) => {
      if (finished) return;
      finished = true;
      const title = input.value.trim();
      input.remove();
      span.hidden = false;
      if (!keep || !title || title === old) return;
      span.textContent = title; // subito; l'albero si ricarica con l'evento del server
      try {
        await save(title);
      } catch (e) {
        span.textContent = old;
        this.app.toast(tr('w-non-rinominato', { message: e.message }), 'error');
      }
    };
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key === 'Enter') finish(true);
      if (e.key === 'Escape') finish(false);
    });
    input.addEventListener('click', (e) => e.stopPropagation());
    input.addEventListener('mousedown', (e) => e.stopPropagation());
    input.addEventListener('blur', () => finish(true));
  }

  /** «Elimina la cronologia…»: il dialogo, poi il risultato in un avviso. */
  async clearHistory(item) {
    await Promise.all([...this.app.sessions.values()].map((s) => s.flush && s.flush()));
    try {
      const r = await clearHistoryDialog(item);
      if (!r) return;
      this.app.toast(tr('ch-fatto', { n: r.revisioni, size: fmtBytes(r.byte), server: r.revisioni_server }));
    } catch (e) {
      this.app.toast(e.message, 'error');
    }
  }

  async moveElsewhere(row) {
    const title = this.title(row);
    const to = await pickSpaceDialog(title, row.dataset.space);
    if (!to) return;
    await moveToSpace(this.app, { from: row.dataset.space, id: row.dataset.open, to, title });
  }

  async trash(row) {
    const title = this.title(row);
    // Prima si salva quello che si stava scrivendo.
    await Promise.all([...this.app.sessions.values()].map((s) => s.flush && s.flush()));
    try {
      const entry = await busy(tr('w-spostamento-cestino', { title }), () => api('POST', `/api/spaces/${row.dataset.space}/objects/${row.dataset.open}/trash`));
      const more = entry.count > 1 ? tr('rm-with-children', { n: entry.count - 1 }) : '';
      this.app.toast(tr('w-spostato-cestino-puo-ripristinare-30', { title, more }));
      this.app.reloadTrash();
    } catch (e) {
      this.app.toast(tr('w-non-spostato-cestino', { message: e.message }), 'error');
    }
  }

  async restore(row) {
    const title = this.title(row);
    try {
      const { space } = await busy(tr('w-ripristino', { title }), () => api('POST', `/api/trash/${row.dataset.open}/restore`));
      const where = this.app.spaceName(space);
      this.app.toast(where ? tr('w-ripristinato', { title, where }) : tr('w-ripristinato-spazio-cui-veniva-tornato', { title }));
      this.app.showSpace(space);
    } catch (e) {
      this.app.toast(tr('w-non-ripristinato', { message: e.message }), 'error');
    }
  }

  async purge(row) {
    const title = this.title(row);
    const ok = await confirmDialog(tr('w-eliminare-sempre-tutto-quello-contiene', { title }), tr('w-elimina-sempre'));
    if (!ok) return;
    try {
      const { deleted } = await busy(tr('w-eliminazione', { title }), () => api('DELETE', `/api/trash/${row.dataset.open}`));
      this.app.toast(tr('rm-deleted', { n: deleted }));
    } catch (e) {
      this.app.toast(tr('w-non-eliminato', { message: e.message }), 'error');
    }
  }

  /** Svuota il cestino; con `space`, solo ciò che viene da quello spazio. */
  async emptyTrash(space = null, label = '') {
    const ok = await confirmDialog(space
      ? tr('w-eliminare-sempre-elementi-cestino-vengono', { label })
      : tr('w-svuotare-cestino-tutti-elementi-suo'), space ? tr('tree-trash-empty-short') : tr('tree-trash-empty-all'));
    if (!ok) return;
    try {
      const { deleted } = await busy(tr('w-svuotamento-cestino'), () => api('POST', '/api/trash/empty', space ? { spazio: space } : undefined));
      this.app.toast(tr('rm-trash-emptied', { n: deleted }));
    } catch (e) {
      this.app.toast(tr('w-cestino-non-svuotato', { message: e.message }), 'error');
    }
  }
}
