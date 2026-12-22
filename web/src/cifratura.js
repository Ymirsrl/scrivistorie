// Spazi cifrati (fase 10.5): portachiavi, chiave di recupero, apertura e blocco, cifrare e
// decifrare uno spazio. Il server fa il lavoro (vedi crates/cs-web/src/cifratura.rs); qui ci
// sono i dialoghi.

import { printHtml } from './nativa.js';
import { request } from './api.js';
import { dialog, el } from './people.js';
import { escapeHtml, t, uiLang } from './i18n.js';

const status = () => request('GET', '/api/portachiavi');

function errorBox() {
  const box = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  box.show = (msg) => {
    box.textContent = msg || '';
    box.hidden = !msg;
  };
  return box;
}

/** Un dialogo con un modulo: `onSubmit` restituisce un valore (chiude) o lancia (errore). */
function formDialog(id, title, fields, submitLabel, onSubmit, { intro, danger } = {}) {
  return new Promise((resolve) => {
    const err = errorBox();
    let done = false;
    const btn = el('button', { class: danger ? 'btn-primary btn-danger' : 'btn-primary', type: 'submit' }, submitLabel);
    const form = el('form', { class: 'people-form crypto-form' },
      ...(intro ? [].concat(intro) : []),
      ...fields,
      err,
      el('div', { class: 'dialog-buttons' },
        el('button', { type: 'button', onclick: () => d.close() }, t('menu-undo')),
        btn),
    );
    const d = dialog(id, title, form);
    d.addEventListener('close', () => { if (!done) resolve(null); });
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      btn.disabled = true;
      try {
        const v = await onSubmit(form);
        done = true;
        d.close();
        resolve(v == null ? true : v);
      } catch (x) {
        err.show(x.message);
      } finally {
        btn.disabled = false;
      }
    });
    setTimeout(() => form.querySelector('input')?.focus(), 0);
  });
}

const pw = (name, label, extra = {}) =>
  el('label', {}, label, el('input', { type: 'password', name, required: true, autocomplete: extra.autocomplete || 'current-password', ...extra }));

/**
 * La chiave di recupero, mostrata una volta: si copia o si stampa, e si chiude solo dopo aver
 * confermato di averla messa al sicuro.
 */
export function showRecoveryKey(key) {
  return new Promise((resolve) => {
    const ok = el('input', { type: 'checkbox', name: 'salvata' });
    const close = el('button', { class: 'btn-primary', type: 'button', disabled: true, onclick: () => d.close() }, t('w-fatto'));
    ok.addEventListener('change', () => { close.disabled = !ok.checked; });
    // I testi tradotti (anche di un pacchetto di lingua) vanno con l'escape: la pagina è HTML grezzo.
    const print = () => printHtml(`<!doctype html><meta charset="utf-8"><title>${escapeHtml(t('crypt-print-title'))} — Scrivistorie</title>
        <body style="font-family: system-ui, sans-serif; padding: 2rem">
        <h1 style="font-size: 1.3rem">Scrivistorie — ${escapeHtml(t('crypt-print-heading'))}</h1>
        <p>${escapeHtml(t('crypt-print-note'))}</p>
        <p style="font: 1.4rem/1.8 ui-monospace, monospace; letter-spacing: .05em; word-spacing: .3em">${escapeHtml(key.split('-').join(' '))}</p>
        <p style="color: #666">${escapeHtml(t('crypt-printed-on', { date: new Date().toLocaleString(uiLang()) }))}</p></body>`);
    const d = dialog('recovery-dialog', t('w-tua-chiave-recupero'),
      el('div', { class: 'crypto-form' },
        el('p', {}, t('w-se-dimentichi-password-portachiavi-solo')),
        el('p', { class: 'recovery-key', 'data-recovery': key }, key.split('-').join(' ')),
        el('div', { class: 'row' },
          el('button', { type: 'button', class: 'btn-small', onclick: async (e) => {
            try { await navigator.clipboard.writeText(key); e.target.textContent = t('w-copiata'); } catch (_) { /* niente appunti */ }
          } }, t('w-copia')),
          el('button', { type: 'button', class: 'btn-small', onclick: print }, t('w-stampa'))),
        el('p', { class: 'meta' }, t('w-stampala-scrivila-carta-tienila-lontano')),
        el('label', { class: 'check' }, ok, t('w-ho-messa-sicuro')),
        el('div', { class: 'dialog-buttons' }, close)),
    );
    // Si chiude solo con «Fatto» (dopo la conferma): niente ✕, niente Esc.
    d.querySelector('.dialog-title-row .icon-btn')?.remove();
    d.addEventListener('cancel', (e) => { if (!ok.checked) e.preventDefault(); });
    d.addEventListener('close', () => resolve(true));
  });
}

/** Crea il portachiavi (primo spazio cifrato): password due volte, poi la chiave di recupero. */
async function createKeyring(st) {
  const key = await formDialog('keyring-new-dialog', t('w-portachiavi-spazi-cifrati'),
    [pw('password', t('w-password-portachiavi-almeno-caratteri-frase', { min_password: st.min_password }), { autocomplete: 'new-password' }),
     pw('password2', t('password-repeat'), { autocomplete: 'new-password' })],
    t('w-crea-portachiavi'),
    async (f) => (await request('POST', '/api/portachiavi', { password: f.elements.password.value, password2: f.elements.password2.value })).chiave_recupero,
    { intro: [
      el('p', {}, t('w-spazi-cifrati-aprono-portachiavi-protetto')),
      el('p', { class: 'meta' }, t('w-password-non-puo-recuperare-dopo')),
    ] },
  );
  if (!key) return false;
  await showRecoveryKey(key);
  return true;
}

/** Il portachiavi aperto: lo crea o chiede la password se serve. `false` se l'utente rinuncia. */
export async function ensureKeyring() {
  const st = await status();
  if (st.aperto) return true;
  if (!st.esiste) return createKeyring(st);
  return openKeyringDialog(st);
}

/** Di chi è il portachiavi: l'account collegato (o questo computer) e il file. */
function keyringOwner(st) {
  return el('p', { class: 'meta keyring-owner' },
    st.account
      ? [(t('w-portachiavi-dell-account') + ' '), el('strong', {}, st.account), (' ' + t('w-password-quella-scelta-quando-creato', { server: st.server }))]
      : t('w-portachiavi-questa-app-non-collegata'),
    el('br'),
    el('span', { class: 'keyring-file' }, `File: ${st.file}`));
}

async function openKeyringDialog(st) {
  const s = st || await status().catch(() => null);
  return formDialog('keyring-open-dialog', t('w-apri-portachiavi'),
    [pw('password', t('w-password-portachiavi'))],
    t('w-apri'),
    (f) => request('POST', '/api/portachiavi/apri', { password: f.elements.password.value }),
    { intro: el('div', {},
      s ? keyringOwner(s) : null,
      el('p', { class: 'meta' }, el('a', { href: '#', onclick: (e) => { e.preventDefault(); document.getElementById('keyring-open-dialog')?.close(); recoverDialog(); } }, t('w-password-dimenticata-usa-chiave-recupero')))) },
  );
}

function recoverDialog() {
  return formDialog('keyring-recover-dialog', t('w-chiave-recupero'),
    [el('label', {}, t('w-chiave-recupero-13-gruppi-4'), el('input', { name: 'chiave', required: true, autocomplete: 'off', spellcheck: 'false', class: 'recovery-input' })),
     pw('password', t('w-password-nuova-portachiavi'), { autocomplete: 'new-password' }),
     pw('password2', t('w-ripeti-password-nuova'), { autocomplete: 'new-password' })],
    t('w-apri-cambia-password'),
    (f) => request('POST', '/api/portachiavi/recupera', { chiave_recupero: f.elements.chiave.value, password: f.elements.password.value, password2: f.elements.password2.value }),
  );
}

/** Apre uno spazio cifrato (chiede la password del portachiavi se serve). */
export async function unlockSpace(space) {
  if (!(await ensureKeyring())) return false;
  try {
    await request('POST', `/api/spaces/${space}/apri`);
    return true;
  } catch (e) {
    if (e.body && e.body.error === 'keyring_locked' && (await openKeyringDialog())) return unlockSpace(space);
    // Uno spazio che non è nel portachiavi (copiato da un altro computer): la sua password.
    if (e.body && e.body.error === 'space_password') {
      return formDialog('space-unlock-dialog', t('w-apri-spazio-sua-password'),
        [pw('password', t('w-password-dello-spazio-2'))],
        t('w-apri'),
        (f) => request('POST', `/api/spaces/${space}/apri`, { password: f.elements.password.value }),
        { intro: [
          el('p', {}, t('w-questo-spazio-non-tuo-portachiavi')),
          el('p', { class: 'meta' }, t('w-aperto-sua-password-entra-tuo')),
        ] },
      );
    }
    throw e;
  }
}

/** Crea uno spazio cifrato; restituisce i suoi metadati, o `null` se l'utente rinuncia. */
export async function createEncryptedSpace(name) {
  if (!(await ensureKeyring())) return null;
  return request('POST', '/api/spaces', { name, cifrato: true });
}

export async function lockSpace(space) {
  await request('POST', `/api/spaces/${space}/blocca`);
}

export async function lockAll() {
  await request('POST', '/api/portachiavi/blocca');
}

/** Cifra uno spazio esistente, dopo aver spiegato cosa succede alle copie che ci sono già. */
export async function encryptSpaceDialog(space, name) {
  const ok = await formDialog('encrypt-dialog', t('w-cifra', { name }), [], t('w-cifra-spazio-2'), async () => {
    if (!(await ensureKeyring())) throw new Error(t('w-serve-portachiavi-aperto'));
    return request('POST', `/api/spaces/${space}/cifra`);
  }, { intro: [
    el('p', {}, t('w-documenti-cronologia-immagini-nome-dello')),
    el('p', { class: 'meta' }, t('w-copie-chiaro-esistono-gia-altrove')),
    el('p', { class: 'meta' }, t('w-negli-spazi-cifrati-ai-ora')),
  ] });
  return ok;
}

export async function decryptSpaceDialog(space, name) {
  return formDialog('decrypt-dialog', t('w-togli-cifratura-2', { name }), [], t('w-riscrivi-chiaro'), () => request('POST', `/api/spaces/${space}/decifra`), {
    danger: true,
    intro: el('p', {}, t('w-tutto-spazio-viene-riscritto-chiaro')),
  });
}

export async function spacePasswordDialog(space, name) {
  return formDialog('space-password-dialog', t('w-password', { name }),
    [pw('password', t('w-password-dello-spazio-lasciala-vuota'), { required: false, autocomplete: 'new-password' })],
    t('w-salva'),
    (f) => request('POST', `/api/spaces/${space}/password`, { password: f.elements.password.value || null }),
    { intro: el('p', { class: 'meta' }, t('w-piu-portachiavi-aprire-questo-spazio')) },
  );
}

/** Il portachiavi: impronta, password, chiave di recupero nuova, blocco. */
export async function keyringDialog(onLocked) {
  const st = await status();
  if (!st.esiste) {
    return dialog('keyring-dialog', t('w-portachiavi'),
      el('p', {}, t('w-non-hai-ancora-portachiavi-nasce')));
  }
  const err = errorBox();
  const d = dialog('keyring-dialog', t('w-portachiavi'),
    el('div', { class: 'crypto-form' },
      el('p', {}, st.aperto ? t('w-aperto-spazi-cifrati-bloccano-dopo', { blocco_minuti: st.blocco_minuti }) : t('w-chiuso')),
      el('p', { class: 'meta' }, (t('w-impronta-tua-chiave-condivisione') + ' '), el('code', {}, st.impronta || '—')),
      err,
      el('div', { class: 'row crypto-actions' },
        el('button', { type: 'button', class: 'btn-small', onclick: async () => {
          d.close();
          await formDialog('keyring-password-dialog', t('w-cambia-password-portachiavi'),
            [pw('vecchia', t('w-password-attuale')), pw('password', t('w-password-nuova'), { autocomplete: 'new-password' }), pw('password2', t('w-ripeti-password-nuova'), { autocomplete: 'new-password' })],
            t('det-change'), (f) => request('POST', '/api/portachiavi/password', { vecchia: f.elements.vecchia.value, password: f.elements.password.value, password2: f.elements.password2.value }));
        } }, t('w-cambia-password')),
        el('button', { type: 'button', class: 'btn-small', onclick: async () => {
          d.close();
          const key = await formDialog('keyring-recovery-dialog', t('w-chiave-recupero-nuova'), [pw('password', t('w-password-portachiavi'))], t('create'),
            async (f) => (await request('POST', '/api/portachiavi/nuovo-recupero', { password: f.elements.password.value })).chiave_recupero,
            { intro: el('p', { class: 'meta' }, t('w-chiave-recupero-prima-smettera-valere')) });
          if (key) await showRecoveryKey(key);
        } }, t('w-chiave-recupero-nuova-2')),
        st.aperto ? el('button', { type: 'button', class: 'btn-small', onclick: async () => {
          try { await lockAll(); d.close(); onLocked && onLocked(); } catch (x) { err.show(x.message); }
        } }, t('w-blocca-tutto')) : null,
      ),
    ));
  return d;
}

/** Gli spazi cifrati della colonna sinistra (per non ricordare i loro titoli nel browser). */
export function sealedSpaces() {
  return new Set([...document.querySelectorAll('[data-sealed-space]')].map((e) => e.dataset.sealedSpace));
}
