// Cartelle di lavoro: scelta alla prima apertura, elenco delle cartelle note, passaggio
// dall'una all'altra, cartelle nuove.
//
// Il browser non può dare il percorso di una cartella del computer, quindi le cartelle si
// sfogliano chiedendole al server (`/api/fs/dirs`, solo con il server sul computer
// dell'utente). Aprire una cartella (`/api/workspace/open`) la crea se serve, la rende quella
// di lavoro e la ricorda nel file di configurazione; poi la pagina riparte da lì.

import { APP } from './nativa.js';
import { confirmDialog } from './rowmenu.js';
import { t } from './i18n.js';

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === false || v == null) continue;
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children.flat()) if (c != null) e.append(c);
  return e;
}

async function request(method, url, body) {
  const resp = await fetch(url, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = resp.status === 204 ? {} : await resp.json().catch(() => ({}));
  if (!resp.ok) {
    const err = new Error(data.message || t('w-errore', { status: resp.status }));
    err.code = data.error;
    err.status = resp.status;
    throw err;
  }
  return data;
}

const KIND_LABEL = {
  missing: t('w-non-esiste-ancora-verra-creata'),
  empty: 'vuota',
  scrivistorie: t('w-cartella-scrivistorie'),
  other: t('w-contiene-altri-file'),
  not_a_directory: t('w-non-cartella'),
};

/**
 * Apre una cartella come cartella di lavoro. Se contiene altri file chiede conferma. A
 * cartella aperta la pagina va alla pagina iniziale (la nuova cartella). `before` può
 * salvare ciò che è in sospeso prima del cambio.
 */
export async function openFolder(path, { create = true, before } = {}) {
  if (before) await before();
  try {
    await request('POST', '/api/workspace/open', { path, create });
  } catch (e) {
    if (e.code !== 'not_empty') throw e;
    const ok = await confirmDialog(`${e.message}?`, t('w-usa-comunque'), false);
    if (!ok) return false;
    await request('POST', '/api/workspace/open', { path, create, force: true });
  }
  window.location.href = '/';
  return true;
}

/**
 * Sfoglia le cartelle: percorso modificabile, cartella superiore, sottocartelle, cartella
 * nuova. `onOpen(path)` è chiamato con "Apri questa cartella".
 */
export class FolderPicker {
  constructor(container, { start, onOpen, openLabel = t('w-usa-questa-cartella') }) {
    this.onOpen = onOpen;
    this.openLabel = openLabel;
    this.path = el('input', { class: 'fp-path', 'aria-label': t('w-percorso-cartella'), spellcheck: 'false', autocomplete: 'off' });
    this.up = el('button', { type: 'button', class: 'btn-small', title: t('w-cartella-superiore') }, '↑ Su');
    this.list = el('ul', { class: 'fp-list', role: 'listbox', 'aria-label': t('w-sottocartelle') });
    this.info = el('p', { class: 'fp-info meta' });
    this.newName = el('input', { class: 'fp-new', placeholder: t('w-nome-cartella-nuova'), autocomplete: 'off', 'aria-label': t('w-nome-cartella-nuova-2') });
    this.openBtn = el('button', { type: 'button', class: 'btn-primary' }, openLabel);
    // Nella finestra dell'app: la finestra di dialogo del sistema per scegliere la cartella.
    this.system = APP ? el('button', { type: 'button', class: 'btn-small fp-system' }, t('w-sfoglia-sistema')) : null;
    this.error = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
    container.append(
      el('div', { class: 'fp-bar' }, this.up, this.path, this.system),
      this.list,
      this.info,
      el('div', { class: 'fp-new-row' }, el('span', { class: 'meta' }, t('w-oppure-crea-dentro')), this.newName),
      this.error,
      el('div', { class: 'dialog-buttons' }, this.openBtn),
    );
    this.path.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        this.load(this.path.value);
      }
    });
    this.path.addEventListener('change', () => this.load(this.path.value));
    this.up.addEventListener('click', () => this.parent && this.load(this.parent));
    this.newName.addEventListener('input', () => this.updateButton());
    this.newName.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        this.submit();
      }
    });
    this.openBtn.addEventListener('click', () => this.submit());
    if (this.system) this.system.addEventListener('click', () => this.pickWithSystem());
    this.load(start || '');
  }

  /** La cartella scelta: quella mostrata, o una nuova dentro di lei. */
  target() {
    const name = this.newName.value.trim();
    if (!name) return this.current || this.path.value.trim();
    const base = (this.current || this.path.value.trim()).replace(/[\\/]+$/, '');
    const sep = base.includes('\\') && !base.includes('/') ? '\\' : '/';
    return `${base}${sep}${name}`;
  }

  /** La cartella scelta con la finestra di dialogo del sistema si apre subito. */
  async pickWithSystem() {
    this.error.hidden = true;
    try {
      const r = await request('POST', '/api/app/scegli-cartella', { inizio: this.current || '' });
      if (r.annullato) return;
      await this.onOpen(r.percorso);
    } catch (e) {
      this.error.textContent = e.message;
      this.error.hidden = false;
    }
  }

  updateButton() {
    const name = this.newName.value.trim();
    this.openBtn.textContent = name ? t('w-crea-usala', { name }) : this.openLabel;
  }

  async load(path) {
    this.error.hidden = true;
    try {
      const d = await request('GET', `/api/fs/dirs?path=${encodeURIComponent(path || '')}`);
      this.current = d.path;
      this.parent = d.parent;
      this.path.value = d.path;
      this.up.disabled = !d.parent;
      this.info.textContent = t('w-questa-cartella', { v0: KIND_LABEL[d.kind] || d.kind });
      this.list.replaceChildren(
        ...(d.dirs.length
          ? d.dirs.map((name) =>
              el('li', {}, el('button', { type: 'button', class: 'fp-dir', onclick: () => this.load(`${d.path.replace(/[\\/]+$/, '')}/${name}`) }, `📁 ${name}`)),
            )
          : [el('li', { class: 'empty' }, t('w-nessuna-sottocartella'))]),
      );
    } catch (e) {
      // Il percorso scritto non esiste: si può comunque crearlo.
      if (e.code === 'missing') {
        this.current = path.trim();
        this.parent = null;
        this.list.replaceChildren(el('li', { class: 'empty' }, t('w-cartella-non-esiste-ancora-verra')));
        this.info.textContent = '';
        return;
      }
      this.showError(e.message);
    }
  }

  showError(msg) {
    this.error.textContent = msg;
    this.error.hidden = false;
  }

  async submit() {
    const target = this.target();
    if (!target) return;
    this.openBtn.disabled = true;
    try {
      await this.onOpen(target);
    } catch (e) {
      this.showError(e.message);
    } finally {
      this.openBtn.disabled = false;
    }
  }
}

/** Pagina della prima apertura: la cartella proposta con un clic, oppure un'altra. */
export function mountSetup(root) {
  const suggested = root.dataset.suggested;
  const name = suggested.split(/[\\/]/).filter(Boolean).pop() || suggested;
  const quick = el('button', { type: 'button', class: 'btn-primary setup-quick', title: suggested }, t('w-usa-cartella', { name }));
  const error = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  quick.addEventListener('click', async () => {
    quick.disabled = true;
    try {
      await openFolder(suggested);
    } catch (e) {
      error.textContent = e.message;
      error.hidden = false;
    } finally {
      quick.disabled = false;
    }
  });
  const other = el('div', { class: 'setup-other' });
  // Nella finestra dell'app: subito anche la finestra di dialogo del sistema.
  const system = APP ? el('button', { type: 'button', class: 'setup-system' }, t('import-pick-folder')) : null;
  if (system) {
    system.addEventListener('click', async () => {
      error.hidden = true;
      try {
        const r = await request('POST', '/api/app/scegli-cartella', {});
        if (!r.annullato) await openFolder(r.percorso);
      } catch (e) {
        error.textContent = e.message;
        error.hidden = false;
      }
    });
  }
  root.append(
    el('p', {}, quick, system ? ' ' : null, system),
    el('p', { class: 'meta setup-path' }, t('w-se-non-esiste-viene-creata', { suggested })),
    error,
    el('details', { class: 'setup-choose' }, el('summary', {}, t('w-scegli-altra-cartella')), other),
  );
  new FolderPicker(other, { start: '', onOpen: (path) => openFolder(path) });
}

/** Dialogo "Cartelle di lavoro": le cartelle note, e una nuova da scegliere. */
export async function openFoldersDialog({ before } = {}) {
  let info;
  try {
    info = await request('GET', '/api/workspace');
  } catch (e) {
    document.getElementById('toasts')?.append(el('div', { class: 'toast toast-error' }, t('w-cartelle-non-disponibili', { message: e.message })));
    return;
  }
  document.getElementById('folders-dialog')?.remove();
  const close = () => d.close();
  const list = el('ul', { class: 'folder-list' });
  for (const f of info.folders) {
    const actions = f.current
      ? [el('span', { class: 'folder-current' }, 'aperta')]
      : [
          el('button', {
            type: 'button',
            class: 'btn-small',
            disabled: info.fixed || f.kind === 'not_a_directory',
            onclick: async (e) => {
              e.target.disabled = true;
              try {
                await openFolder(f.path, { create: false, before });
              } catch (err) {
                showError(err.message);
                e.target.disabled = false;
              }
            },
          }, t('w-apri')),
          el('button', {
            type: 'button',
            class: 'btn-small',
            title: t('w-toglie-cartella-questo-elenco-file'),
            disabled: info.fixed,
            onclick: async () => {
              try {
                await request('POST', '/api/workspace/forget', { path: f.path });
                li.remove();
              } catch (err) {
                showError(err.message);
              }
            },
          }, t('w-togli-dall-elenco')),
        ];
    const li = el(
      'li',
      { class: f.current ? 'current' : '' },
      el('div', { class: 'folder-text' },
        el('strong', {}, `📁 ${f.name}`),
        el('span', { class: 'meta', title: f.path }, f.path),
        f.kind === 'missing' ? el('span', { class: 'folder-warn' }, t('w-non-trovata')) : null,
      ),
      el('div', { class: 'folder-actions' }, actions),
    );
    list.append(li);
  }
  const error = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const showError = (msg) => {
    error.textContent = msg;
    error.hidden = false;
  };
  const picker = el('div', { class: 'folder-picker' });
  const d = el(
    'dialog',
    { id: 'folders-dialog', class: 'dialog folders-dialog' },
    el('h2', {}, t('w-cartelle-lavoro')),
    el('p', { class: 'meta' }, t('w-ogni-cartella-ha-suoi-spazi')),
    list,
    error,
    info.fixed
      ? el('p', { class: 'meta' }, t('w-server-stato-avviato-data-cambiare'))
      : el('details', { class: 'folder-add' }, el('summary', {}, t('w-aggiungi-altra-cartella')), picker),
    info.config ? el('p', { class: 'meta folder-config' }, t('w-configurazione', { config: info.config })) : null,
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', onclick: close }, t('close'))),
  );
  document.body.append(d);
  if (!info.fixed) {
    const start = info.current ? info.current.replace(/[\\/][^\\/]*$/, '') : '';
    new FolderPicker(picker, { start, openLabel: t('w-apri-questa-cartella'), onOpen: (path) => openFolder(path, { before }) });
  }
  d.addEventListener('close', () => d.remove());
  d.showModal();
}

/**
 * Spegne il server, dopo una conferma: prima salva ciò che è in sospeso (`before`), poi la
 * pagina dice che Scrivistorie è spento e come riaprirlo.
 */
export async function shutdownServer({ before } = {}) {
  // Nella finestra dell'app è «Esci»: come chiudere la finestra, senza domande.
  const ok = (APP && APP.server) || await confirmDialog(
    t('w-spegnere-scrivistorie-testo-sospeso-viene'),
    t('w-spegni'),
    false,
  );
  if (!ok) return;
  if (before) await before();
  try {
    await request('POST', '/api/shutdown');
  } catch (e) {
    // Se il server non risponde più è già spento: va bene lo stesso.
    if (e.status) throw e;
  }
  window.dispatchEvent(new Event('cs:shutdown'));
  document.title = t('w-scrivistorie-spento');
  document.body.replaceChildren(
    el('main', { class: 'home shutdown-page' },
      el('h1', { class: 'brand-big' }, 'Scrivistorie'),
      el('p', { class: 'lead' }, t('w-scrivistorie-spento-puoi-chiudere-questa')),
      el('p', { class: 'meta' }, t('w-riaprirlo-lancia-nuovo-programma-riapre')),
    ),
  );
}
