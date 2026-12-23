// L'archivio git (menu File → Archivio git…): tutti gli spazi in un repository git, con la
// cronologia nei commit, da inviare a un remoto; e il contrario, gli spazi di un archivio
// rimessi su questo computer. Vedi docs/esportazione.md, «Archivio git».

import { request } from './api.js';
import { el, dialog, PER_INDIRIZZI, PER_NOMI_UTENTE } from './people.js';
import { confirmDialog } from './conferma.js';
import { APP } from './nativa.js';
import { t, uiLang } from './i18n.js';

/** Un campo per un percorso, con «Scegli…» nella finestra dell'app. */
function pathField(label, input) {
  const row = el('div', { class: 'git-path' }, input);
  if (APP) {
    row.append(el('button', {
      type: 'button',
      class: 'btn-small',
      onclick: async () => {
        try {
          const r = await request('POST', '/api/app/scegli-cartella', { inizio: input.value || '' });
          if (!r.annullato) input.value = r.percorso;
        } catch (_) { /* il campo resta */ }
      },
    }, t('det-image-choose')));
  }
  return el('label', {}, label, row);
}

export async function openGitDialog(app) {
  const status = el('p', { class: 'hint' }, t('w-controllo-git'));
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const showErr = (m) => { err.textContent = m || ''; err.hidden = !m; if (m) err.scrollIntoView?.({ block: 'nearest' }); };

  // Esportazione.
  const dirIn = el('input', { name: 'cartella', placeholder: t('w-home-anna-documenti-archivio-storie'), autocomplete: 'off', spellcheck: 'false' });
  const remoteIn = el('input', { name: 'remoto', placeholder: t('w-https-github-com-anna-storie'), autocomplete: 'off', ...PER_INDIRIZZI });
  const push = el('input', { type: 'checkbox', name: 'invia' });
  const exportBtn = el('button', { type: 'button', class: 'btn-primary' }, t('export-title'));
  const exportOut = el('div', { class: 'git-result', 'aria-live': 'polite' });
  remoteIn.addEventListener('input', () => { if (!remoteIn.value.trim()) push.checked = false; });

  // Credenziali per un remoto https:// (GitHub, GitLab, Gitea…): git le chiede all'app, mai
  // sul terminale. Per ssh vale la chiave del computer.
  const userIn = el('input', { name: 'utente', autocomplete: 'username', ...PER_NOMI_UTENTE, placeholder: t('w-tuo-nome-utente-sul-servizio') });
  const tokenIn = el('input', { name: 'token', type: 'password', autocomplete: 'off', spellcheck: 'false', placeholder: t('w-token-accesso-personale') });
  const remember = el('input', { type: 'checkbox', name: 'ricorda' });
  const creds = () => ({ utente: userIn.value.trim() || null, token: tokenIn.value.trim() || null, ricorda: remember.checked });
  const credBox = el('details', { class: 'git-creds' },
    el('summary', {}, t('w-accesso-remoto-utente-token')),
    el('p', { class: 'hint' }, t('w-indirizzo-https-chiede-accesso-posto')),
    el('div', { class: 'git-creds-row' },
      el('label', {}, t('user-title'), userIn),
      el('label', {}, t('w-token'), tokenIn),
    ),
    el('label', { class: 'check' }, remember, (' ' + t('w-ricorda-token-questo-computer-cartella'))),
  );

  // Importazione.
  const srcIn = el('input', { name: 'origine', placeholder: t('w-cartella-https-git'), autocomplete: 'off', ...PER_INDIRIZZI });
  const readBtn = el('button', { type: 'button' }, t('w-leggi-archivio'));
  const importBox = el('div', { class: 'git-import', hidden: true });
  const importList = el('ul', { class: 'git-spaces' });
  const importBtn = el('button', { type: 'button', class: 'btn-primary' }, t('import-title'));
  importBox.append(importList, el('p', { class: 'hint' }, t('w-spazi-ci-sono-gia-questo')), el('div', { class: 'dialog-buttons' }, importBtn));
  let letto = null;

  const busy = async (button, label, fn) => {
    const old = button.textContent;
    button.disabled = true;
    button.textContent = label;
    showErr('');
    try { await fn(); } catch (e) { showErr(e.message); } finally { button.disabled = false; button.textContent = old; }
  };

  exportBtn.addEventListener('click', () => busy(exportBtn, t('w-esportazione'), async () => {
    const r = await request('POST', '/api/git/esporta', { cartella: dirIn.value.trim(), remoto: remoteIn.value.trim() || null, invia: push.checked, ...creds() });
    tokenIn.value = '';
    if (remember.checked) tokenIn.placeholder = t('w-salvato-lascialo-vuoto-usarlo');
    const lines = [
      r.commit ? t(r.revisioni ? 'git-commits-history' : 'git-commits', { n: r.commit, rev: r.revisioni }) : t('w-niente-nuovo-registrare-archivio-era'),
      t(r.spazi.some((s) => s.cifrato) ? 'git-spaces-encrypted' : 'git-spaces', { n: r.spazi.length }),
    ];
    if (r.unito) lines.push(t('w-uniti-commit-remoto-aveva-piu'));
    if (r.inviato) lines.push(t('w-inviato-remoto'));
    exportOut.replaceChildren(el('p', {}, lines.join(' ')), ...(r.avvisi || []).map((a) => el('p', { class: 'hint' }, a)));
  }));

  readBtn.addEventListener('click', () => busy(readBtn, t('w-lettura'), async () => {
    letto = await request('POST', '/api/git/leggi', { origine: srcIn.value.trim(), ...creds() });
    importList.replaceChildren(...letto.spazi.map((s) => {
      const cb = el('input', { type: 'checkbox', value: s.id, checked: true });
      const name = s.nome || (s.cifrato ? t('w-spazio-cifrato') : t('import-space'));
      const note = [s.cifrato ? 'cifrato' : '', `${s.oggetti} elementi`, s.esiste ? t('w-c-gia-sostituisce', { v0: s.nome_qui ? ` («${s.nome_qui}»)` : '' }) : 'nuovo'].filter(Boolean).join(' · ');
      return el('li', {}, el('label', { class: 'check' }, cb, ` ${name} `, el('small', { class: s.esiste ? 'git-replace' : 'meta' }, note)));
    }));
    importBox.hidden = false;
  }));

  importBtn.addEventListener('click', async () => {
    if (!letto) return;
    const ids = [...importList.querySelectorAll('input:checked')].map((i) => i.value);
    if (!ids.length) return showErr(t('w-scegli-almeno-spazio'));
    const replaced = letto.spazi.filter((s) => s.esiste && ids.includes(s.id));
    if (replaced.length && !(await confirmDialog(t('git-replace-confirm', { n: replaced.length }), t('w-sostituisci-importa')))) return;
    await busy(importBtn, t('w-importazione'), async () => {
      const r = await request('POST', '/api/git/importa', { cartella: letto.cartella, spazi: ids });
      const parts = [t(r.sostituiti ? 'git-imported-replaced' : 'git-imported', { n: r.spazi.length, replaced: r.sostituiti })];
      if (r.tipi) parts.push(t('w-file-tipi-campi', { tipi: r.tipi }));
      if (r.portachiavi) parts.push(t('w-portachiavi-apre-sua-password'));
      importBox.replaceChildren(el('p', {}, `${parts.join(', ')}.`), ...(r.avvisi || []).map((a) => el('p', { class: 'hint' }, a)));
      letto = null;
      htmx.trigger(document.body, 'cs:reload-nav');
      app?.toast?.(t('w-archivio-importato'));
    });
  });

  const d = dialog('git-dialog', t('w-archivio-git'),
    el('p', { class: 'hint' }, t('w-tutti-spazi-repository-git-testi')),
    status,
    el('section', {},
      el('h3', {}, t('export-title')),
      pathField(t('w-cartella-repository'), dirIn),
      el('label', {}, t('w-repository-remoto'), remoteIn),
      el('label', { class: 'check' }, push, (' ' + t('w-invia-remoto-dopo-esportazione'))),
      credBox,
      el('div', { class: 'dialog-buttons' }, exportBtn),
      exportOut,
    ),
    el('section', {},
      el('h3', {}, t('import-title')),
      pathField(t('w-cartella-indirizzo-dell-archivio'), srcIn),
      el('div', { class: 'dialog-buttons' }, readBtn),
      importBox,
    ),
    err,
  );
  d.classList.add('git-dialog');
  try {
    const s = await request('GET', '/api/git');
    status.textContent = s.git
      ? `git ${s.git}${s.ultima ? ` · ultima esportazione: ${new Date(s.ultima).toLocaleString(uiLang())}` : ''}`
      : t('w-git-non-installato-scaricalo-git');
    status.classList.toggle('dialog-error', !s.git);
    if (s.cartella) dirIn.value = s.cartella;
    if (s.remoto) remoteIn.value = s.remoto;
    if (s.utente) userIn.value = s.utente;
    if (s.token_salvato) {
      remember.checked = true;
      tokenIn.placeholder = t('w-salvato-lascialo-vuoto-usarlo');
    }
    // Un indirizzo https:// senza accesso ricordato: le credenziali in vista.
    if (/^https?:\/\//.test(s.remoto || '') && !s.token_salvato) credBox.open = true;
    exportBtn.disabled = !s.git;
  } catch (e) {
    status.textContent = e.message;
  }
  return d;
}
