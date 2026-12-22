// L'app in una finestra nativa (`scrivistorie-app`, docs/app.md). La finestra mette
// `window.__SCRIVISTORIE_APP__ = {server}` prima che la pagina parta; nel browser non c'è.
//
// Nella finestra non ci sono i download del browser: i file si salvano con la finestra di
// dialogo del sistema, tramite il server (`POST /api/app/salva`). I link esterni li apre la
// finestra nel browser del sistema; la stampa passa da un riquadro nascosto.

import { el } from './people.js';
import { t } from './i18n.js';

/** `{server}` nella finestra dell'app (`server`: il server è suo e si spegne con lei), altrimenti `null`. */
export const APP = (typeof window !== 'undefined' && window.__SCRIVISTORIE_APP__) || null;

/**
 * Salva un file: nel browser lo scarica, nella finestra chiede dove con la finestra di dialogo
 * del sistema. Restituisce `{name, path}` (salvato), `{name}` (scaricato dal browser) o `null`
 * (annullato).
 */
export async function saveFile(blob, name) {
  if (!APP) {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 10000);
    return { name };
  }
  const resp = await fetch(`/api/app/salva?${new URLSearchParams({ nome: name })}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/octet-stream' },
    body: blob,
    credentials: 'same-origin',
  });
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) throw new Error(data.message || t('w-errore', { status: resp.status }));
  if (data.annullato) return null;
  return { name: data.nome || name, path: data.percorso };
}

/** Il messaggio dopo un salvataggio: con «Mostra nella cartella» se il file è sul disco. */
export function savedMessage(prefix, res) {
  if (!res.path) return `${prefix}: ${res.name}`;
  const show = el('button', { type: 'button', class: 'toast-action' }, t('w-mostra-cartella'));
  show.addEventListener('click', () => {
    fetch('/api/app/mostra', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ percorso: res.path }),
      credentials: 'same-origin',
    }).catch(() => {});
  });
  return el('span', {}, `${prefix}: `, el('span', { class: 'toast-path', title: res.path }, res.name), ' ', show);
}

/** Stampa una pagina HTML: nel browser in una finestra nuova, nell'app in un riquadro nascosto. */
export function printHtml(html) {
  if (!APP) {
    const w = window.open('', '_blank', 'width=640,height=480');
    if (!w) return;
    w.document.write(html);
    w.document.close();
    w.focus();
    w.print();
    return;
  }
  const frame = el('iframe', { style: 'position: fixed; width: 0; height: 0; border: 0; visibility: hidden', 'aria-hidden': 'true' });
  document.body.append(frame);
  const doc = frame.contentDocument;
  doc.open();
  doc.write(html);
  doc.close();
  setTimeout(() => {
    frame.contentWindow.focus();
    frame.contentWindow.print();
    setTimeout(() => frame.remove(), 60000);
  }, 50);
}

/**
 * Nella finestra: «Spegni Scrivistorie» diventa «Esci», e chiudere la finestra chiama
 * `window.__scrivistorieEsci` (salva ciò che è in sospeso, poi spegne il server se è suo).
 * `flush`: salva il testo in sospeso (dall'app; sulla pagina iniziale non c'è).
 */
export function setupAppWindow(flush = async () => {}) {
  if (!APP) return;
  document.documentElement.classList.add('in-app');
  if (APP.server) {
    for (const b of document.querySelectorAll('[data-action="shutdown"]')) {
      b.textContent = b.closest('.menu') ? t('w-esci-scrivistorie') : t('w-esci-scrivistorie-2');
      b.title = t('w-salva-testo-sospeso-chiude-scrivistorie');
    }
  }
  window.__scrivistorieEsci = async () => {
    try {
      await flush();
    } catch (e) {
      window.console.error(e);
    }
    if (APP.server) await fetch('/api/shutdown', { method: 'POST', credentials: 'same-origin' }).catch(() => {});
  };
}
