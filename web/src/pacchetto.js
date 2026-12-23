// Pacchetti Scrivistorie: elementi o spazi interi esportati in chiaro nel formato JSON della
// piattaforma, da importare in un altro spazio (per esempio da uno cifrato a uno in chiaro).
// Il lavoro lo fa il server (crates/cs-core/src/pacchetto.rs).

import { request } from './api.js';
import { confirmDialog } from './conferma.js';
import { saveFile } from './nativa.js';
import { t } from './i18n.js';

/**
 * Salva una risposta come file, con il nome di `Content-Disposition`: `{name, path}`, o `null`
 * se nella finestra dell'app si annulla.
 */
async function download(resp, fallback) {
  const header = resp.headers.get('Content-Disposition') || '';
  const star = /filename\*=UTF-8''([^;]+)/i.exec(header);
  let name = fallback;
  try {
    if (star) name = decodeURIComponent(star[1]);
  } catch (_) {
    /* nome non valido: quello di riserva */
  }
  return saveFile(await resp.blob(), name);
}

/** Esporta tutto lo spazio; per uno spazio cifrato chiede prima conferma. */
export async function exportSpacePackage(space, sealed) {
  if (sealed && !(await confirmDialog(
    t('w-pacchetto-contiene-tutto-spazio-non'),
    t('w-esporta-chiaro'),
  ))) return null;
  const resp = await fetch(`/api/spaces/${space}/pacchetto`, { credentials: 'same-origin' });
  if (!resp.ok) {
    const data = await resp.json().catch(() => ({}));
    throw new Error(data.message || t('w-errore', { status: resp.status }));
  }
  return download(resp, 'spazio.scst');
}

/** Sceglie un pacchetto (`.scst`, o `.scrivistorie.json` di prima) e lo importa nello spazio (dentro `parent`, se c'è). */
export function importPackage(space, parent = '') {
  return new Promise((resolve, reject) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.scst,.json,application/json';
    input.addEventListener('change', async () => {
      const file = input.files && input.files[0];
      if (!file) return resolve(null);
      try {
        let pkg;
        try {
          pkg = JSON.parse(await file.text());
        } catch (_) {
          throw new Error(t('w-non-file-json', { name: file.name }));
        }
        if (!pkg || pkg.formato !== 'scrivistorie-pacchetto') throw new Error(t('w-non-pacchetto-scrivistorie', { name: file.name }));
        const q = parent ? `?parent=${encodeURIComponent(parent)}` : '';
        const r = await request('POST', `/api/spaces/${space}/pacchetto${q}`, pkg);
        resolve(r.creati);
      } catch (e) {
        reject(e);
      }
    });
    input.click();
  });
}

/**
 * Nella finestra dell'app: i pacchetti aperti con un doppio clic (`/api/app/aperti`). Per ognuno
 * un dialogo chiede in quale spazio importarlo (proposto: `current`). `onImported(space, n)`
 * dopo ogni importazione.
 */
let checking = false;
export async function importOpenedPackages(current, onImported) {
  if (checking) return;
  checking = true;
  try {
    for (;;) {
      const { file } = await request('GET', '/api/app/aperti');
      if (!file.length) return;
      const done = await askOpenedPackage(file[0], current, onImported);
      if (!done) return;
    }
  } finally {
    checking = false;
  }
}

/** Il dialogo per un pacchetto aperto; `false` se si chiude senza scegliere (resta in coda). */
async function askOpenedPackage(f, current, onImported) {
  const spaces = (await request('GET', '/api/spaces')).filter((s) => s.kind !== 'trash' && (!s.cifrato || s.aperto));
  const { dialog, el } = await import('./people.js');
  return new Promise((resolve) => {
    let result = false;
    const select = el('select', { name: 'spazio' }, ...spaces.map((s) => el('option', { value: s.id, selected: s.id === current }, s.name)));
    const error = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
    const go = el('button', { type: 'submit', class: 'btn-primary' }, t('import-title'));
    const skip = el('button', { type: 'button' }, t('w-non-importare'));
    const form = el('form', { class: 'people-form opened-package' },
      el('p', {}, (t('w-hai-aperto-scrivistorie-pacchetto') + ' '), el('strong', {}, f.nome), t('w-suoi-elementi-vanno-fondo-allo')),
      el('p', { class: 'meta', title: f.percorso }, f.percorso),
      spaces.length ? el('label', {}, t('w-importa-nello-spazio'), select) : el('p', {}, t('w-non-c-spazio-aperto-cui')),
      error,
      el('div', { class: 'dialog-buttons' }, skip, spaces.length ? go : null),
    );
    const d = dialog('opened-package-dialog', t('w-importa-pacchetto'), form);
    d.addEventListener('close', () => resolve(result));
    skip.addEventListener('click', async () => {
      await request('POST', '/api/app/aperti/scarta', { percorso: f.percorso }).catch(() => {});
      result = true;
      d.close();
    });
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      error.hidden = true;
      go.disabled = true;
      try {
        const pkg = await request('POST', '/api/app/aperti/leggi', { percorso: f.percorso });
        if (!pkg || pkg.formato !== 'scrivistorie-pacchetto') throw new Error(t('w-non-pacchetto-scrivistorie-2', { nome: f.nome }));
        const r = await request('POST', `/api/spaces/${select.value}/pacchetto`, pkg);
        onImported(select.value, r.creati);
        result = true;
        d.close();
      } catch (err) {
        error.textContent = err.message;
        error.hidden = false;
        // Se il file non si legge più, non resta in coda: si va avanti.
        go.disabled = false;
      }
    });
  });
}
