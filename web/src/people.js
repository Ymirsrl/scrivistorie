// Modalità server: il proprio account (nome, password, chiavi API), gli utenti (per gli
// amministratori) e la condivisione di uno spazio (membri e ruoli).
//
// In modalità locale nessuno di questi dialoghi compare: c'è un solo utente.

import { t, uiLang } from './i18n.js';

export function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === false || v == null) continue;
    if (k === 'class') e.className = v;
    else if (k === 'value') e.value = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children.flat()) if (c != null) e.append(c);
  return e;
}

/**
 * Per i campi con un indirizzo di rete, e per quelli con un nome utente o una mail: senza, la
 * tastiera del telefono li crede frasi, e dopo un punto mette uno spazio e una maiuscola.
 * `inputmode` e non `type`: un indirizzo si scrive anche senza `https://`, e dove va una mail va
 * bene anche il nome utente.
 */
const SENZA_CORREZIONI = { autocapitalize: 'none', autocorrect: 'off', spellcheck: 'false' };
export const PER_INDIRIZZI = { inputmode: 'url', ...SENZA_CORREZIONI };
export const PER_NOMI_UTENTE = { inputmode: 'email', ...SENZA_CORREZIONI };

async function request(method, url, body) {
  const resp = await fetch(url, {
    method,
    headers: body !== undefined ? { 'Content-Type': 'application/json' } : {},
    body: body !== undefined ? JSON.stringify(body) : undefined,
    credentials: 'same-origin',
  });
  const data = resp.status === 204 ? {} : await resp.json().catch(() => ({}));
  if (!resp.ok) {
    const err = new Error(data.message || t('w-errore', { status: resp.status }));
    err.status = resp.status;
    throw err;
  }
  return data;
}

/** Il server gira in modalità server (con account)? */
export function serverMode() {
  return document.querySelector('meta[name="cs-mode"]')?.content === 'server';
}

/** Il ruolo permette di modificare? (In locale il ruolo è sempre «proprietario».) */
export function roleCanEdit(role) {
  return role === 'proprietario' || role === 'editor';
}

/** Il ruolo permette di commentare? */
export function roleCanComment(role) {
  return roleCanEdit(role) || role === 'commentatore';
}

export const fmtBytes = (n) => {
  if (!n) return '0 MB';
  const mb = n / (1024 * 1024);
  if (mb < 1) return `${Math.max(1, Math.round(n / 1024))} KB`;
  return mb >= 1024 ? `${(mb / 1024).toFixed(1)} GB` : `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
};

const MB = 1024 * 1024;

// La quota di una persona sul server di sincronizzazione: l'occupato e un campo in MB (vuoto:
// quella del server; 0: senza limite).
function quotaControl(u, server, err) {
  const usage = el('span', { class: 'meta people-quota-usage' });
  const show = (q) => {
    usage.textContent = q.quota
      ? t('w-quota-usato-su', { usato: fmtBytes(q.usato), quota: fmtBytes(q.quota) })
      : t('w-quota-usato-senza-limite', { usato: fmtBytes(q.usato) });
  };
  show(u.quota);
  const input = el('input', {
    type: 'number',
    min: '0',
    step: '1',
    class: 'people-quota-input',
    'data-quota': u.username,
    value: u.quota.personale == null ? '' : String(Math.round(u.quota.personale / MB)),
    placeholder: server ? String(Math.round(server / MB)) : '∞',
    title: t('w-quota-titolo'),
  });
  input.addEventListener('change', async () => {
    const v = input.value.trim();
    if (v !== '' && !/^\d+$/.test(v)) {
      err.show(t('w-quota-non-valida'));
      return;
    }
    try {
      const q = await request('POST', `/api/users/${u.id}/quota`, { mb: v === '' ? null : Number(v) });
      show(q);
      err.show('');
    } catch (x) {
      err.show(x.message);
    }
  });
  return el('label', { class: 'people-quota' }, usage, input, el('span', { class: 'meta' }, 'MB'));
}

function date(secs) {
  return secs ? new Date(secs * 1000).toLocaleDateString(uiLang(), { day: 'numeric', month: 'short', year: 'numeric' }) : '—';
}

/** Un dialogo modale che si toglie dalla pagina alla chiusura. */
export function dialog(id, title, ...content) {
  document.getElementById(id)?.remove();
  const d = el('dialog', { id, class: 'dialog people-dialog' },
    el('div', { class: 'dialog-title-row' },
      el('h2', {}, title),
      el('button', { type: 'button', class: 'icon-btn', 'aria-label': t('close'), onclick: () => d.close() }, '✕'),
    ),
    ...content,
  );
  d.addEventListener('close', () => d.remove());
  document.body.append(d);
  d.showModal();
  return d;
}

function errorBox() {
  const box = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  box.show = (msg) => {
    box.textContent = msg;
    box.hidden = !msg;
    // In un dialogo lungo l'errore può stare fuori dalla vista.
    if (msg) box.scrollIntoView?.({ block: 'nearest' });
  };
  return box;
}

/** Un link da copiare (invito, nuova password), mostrato una volta. */
function linkBox(label, text) {
  const input = el('input', { class: 'people-secret', readonly: true, value: text, onfocus: (e) => e.target.select() });
  return el('div', { class: 'people-link' },
    el('p', { class: 'meta' }, label),
    el('div', { class: 'row' },
      input,
      el('button', {
        type: 'button',
        class: 'btn-small',
        onclick: async (e) => {
          try {
            await navigator.clipboard.writeText(text);
            e.target.textContent = t('w-copiato');
          } catch (_) {
            input.select();
          }
        },
      }, t('w-copia')),
    ),
  );
}

// --- il proprio account -------------------------------------------------------------

/** «Il mio account…» dai menu: la pagina del profilo. */
export function openAccountDialog() {
  window.location.href = '/profilo';
}

function when(secs) {
  return secs ? new Date(secs * 1000).toLocaleString(uiLang(), { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' }) : '—';
}

/** Un nome leggibile per il programma di una sessione (dal User-Agent). */
function agentName(ua) {
  if (!ua) return t('ppl-unknown-program');
  const browser = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : /Safari\//.test(ua) ? 'Safari' : ua.split(/[ /]/)[0];
  const os = /Windows/.test(ua) ? 'Windows' : /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iOS' : /Mac OS X/.test(ua) ? 'macOS' : /Linux/.test(ua) ? 'Linux' : '';
  return os ? t('w-testo-5', { browser, os }) : browser;
}

/** La pagina del profilo (`/profilo`): tutto il proprio account. */
export async function renderProfile(root) {
  let acc;
  try {
    acc = await request('GET', '/api/account');
  } catch (e) {
    root.replaceChildren(el('p', { class: 'dialog-error', role: 'alert' }, e.message));
    return;
  }
  const err = errorBox();
  const name = el('input', { name: 'name', value: acc.name, autocomplete: 'name' });
  const nameForm = el('form', { class: 'people-form' },
    el('label', {}, t('w-nome-come-ti-vedono-altri'), name),
    el('button', { class: 'btn-small', type: 'submit' }, t('w-salva-nome')),
  );
  nameForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      await request('POST', '/api/account/name', { name: name.value });
      err.show('');
      e.submitter && (e.submitter.textContent = t('w-salvato-2'));
    } catch (x) {
      err.show(x.message);
    }
  });

  const email = el('input', { name: 'email', type: 'email', value: acc.email || '', autocomplete: 'email' });
  const emailNote = el('p', { class: 'meta' });
  const showEmailNote = (a) => {
    emailNote.textContent = !a.email
      ? t('w-senza-mail-entri-solo-nome')
      : a.email_confirmed ? t('w-mail-confermata') : t('w-mail-non-ancora-confermata-conferma');
  };
  showEmailNote(acc);
  // La password dell'account: la mail serve a recuperarla, quindi si cambia solo sapendola.
  const emailPw = el('input', { name: 'password', type: 'password', autocomplete: 'current-password', required: true });
  const emailForm = el('form', { class: 'people-form' },
    el('label', {}, t('w-mail-anche-entrare'), email),
    el('label', {}, t('w-password-attuale'), emailPw),
    el('button', { class: 'btn-small', type: 'submit' }, t('w-salva-mail')),
    emailNote,
  );
  emailForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const a = await request('POST', '/api/account/email', { email: email.value, password: emailPw.value });
      emailPw.value = '';
      email.value = a.email || '';
      showEmailNote(a);
      err.show('');
    } catch (x) {
      err.show(x.message);
    }
  });

  // Consensi: le comunicazioni commerciali si danno e si revocano da qui; gli altri si
  // vedono soltanto (servono per usare il servizio).
  const commerciali = el('input', { type: 'checkbox', name: 'mail_commerciali' });
  commerciali.checked = !!acc.mail_commerciali;
  commerciali.addEventListener('change', async () => {
    try {
      const a = await request('POST', '/api/account/consensi', { mail_commerciali: commerciali.checked });
      commerciali.checked = !!a.mail_commerciali;
      showConsents(a.consensi);
      err.show('');
    } catch (x) {
      commerciali.checked = !commerciali.checked;
      err.show(x.message);
    }
  });
  const consentNames = {
    termini: t('register-terms'),
    privacy: 'Privacy Policy',
    clausole: t('w-clausole-approvate-parte-artt-1341'),
    mail_servizio: t('w-comunicazioni-tecniche'),
    mail_commerciali: t('w-comunicazioni-commerciali'),
  };
  const consentList = el('ul', { class: 'consent-list meta' });
  const showConsents = (list) => {
    consentList.replaceChildren(...(list || []).map((c) => {
      const what = t(c.tipo === 'mail_commerciali' ? (c.versione === 'no' ? 'ppl-consent-denied' : 'ppl-consent-given') : 'ppl-consent-accepted');
      const ver = c.versione && /^(https?:|\/)/.test(c.versione) ? el('a', { href: c.versione, target: '_blank', rel: 'noopener' }, t('ppl-consent-text')) : null;
      return el('li', {}, t('ppl-consent-line', { name: consentNames[c.tipo] || c.tipo, what, date: date(c.quando) }), ...(ver ? [' · ', ver] : []));
    }));
  };
  showConsents(acc.consensi);
  const consentSection = el('section', {},
    el('h3', {}, t('register-consents')),
    el('label', { class: 'check' }, commerciali, t('w-ricevo-comunicazioni-commerciali')),
    (acc.consensi || []).length ? consentList : el('p', { class: 'meta' }, t('w-nessun-consenso-registrato-account-creato')),
  );

  const min = acc.min_password || 12;
  const oldPw = el('input', { type: 'password', autocomplete: 'current-password', required: true });
  const newPw = el('input', { type: 'password', autocomplete: 'new-password', minlength: min, required: true });
  const newPw2 = el('input', { type: 'password', autocomplete: 'new-password', minlength: min, required: true });
  const pwForm = el('form', { class: 'people-form' },
    el('label', {}, t('w-password-attuale'), oldPw),
    el('label', {}, t('w-password-nuova-almeno-caratteri-frase', { min }), newPw),
    el('label', {}, t('w-ripeti-password-nuova'), newPw2),
    el('button', { class: 'btn-small', type: 'submit' }, t('w-cambia-password-2')),
  );
  pwForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    if (newPw.value !== newPw2.value) return err.show(t('w-due-password-nuove-non-coincidono'));
    try {
      await request('POST', '/api/account/password', { old: oldPw.value, new: newPw.value });
      pwForm.reset();
      err.show('');
      pwForm.append(el('p', { class: 'meta' }, t('w-password-cambiata-altre-sessioni-sono')));
    } catch (x) {
      err.show(x.message);
    }
  });

  const keys = el('ul', { class: 'people-list' });
  const renderKey = (k) => {
    const li = el('li', {},
      el('span', { class: 'people-name' }, k.device ? `💻 ${k.name}` : k.name),
      el('span', { class: 'meta' }, t(k.device ? 'ppl-key-connected' : 'ppl-key-created', { date: date(k.created) }) + ' · ' + (k.last_used ? t('ppl-key-used', { date: date(k.last_used) }) : t('ppl-key-never'))),
      el('button', {
        type: 'button',
        class: 'btn-small danger',
        onclick: async () => {
          try {
            if (k.device && !window.confirm(t('w-scollegare-app-quel-computer-smettera', { name: k.name }))) return;
            await request('DELETE', `/api/account/keys/${k.id}`);
            li.remove();
          } catch (x) {
            err.show(x.message);
          }
        },
      }, k.device ? t('w-scollega') : t('w-revoca')),
    );
    keys.append(li);
  };
  acc.keys.forEach(renderKey);

  // Sessioni aperte.
  const sessionList = el('ul', { class: 'people-list session-list' });
  const loadSessions = async () => {
    try {
      const list = await request('GET', '/api/account/sessioni');
      sessionList.replaceChildren(...list.map((s) => el('li', { 'data-session': s.id },
        el('span', { class: 'people-name' }, agentName(s.agent), s.current ? el('span', { class: 'session-current' }, (' ' + t('w-questa'))) : ''),
        el('span', { class: 'meta' }, [s.address, t('w-entrato', { v0: when(s.created) }), s.last_seen ? t('w-ultimo-uso', { v0: when(s.last_seen) }) : ''].filter(Boolean).join(' · ')),
        s.current ? null : el('button', {
          type: 'button',
          class: 'btn-small',
          onclick: async () => {
            try {
              await request('DELETE', `/api/account/sessioni/${s.id}`);
              await loadSessions();
            } catch (x) {
              err.show(x.message);
            }
          },
        }, t('logout')),
      )));
      othersBtn.disabled = list.filter((s) => !s.current).length === 0;
    } catch (x) {
      err.show(x.message);
    }
  };
  const othersBtn = el('button', {
    type: 'button',
    class: 'btn-small',
    onclick: async () => {
      try {
        await request('POST', '/api/account/sessioni/altre');
        await loadSessions();
      } catch (x) {
        err.show(x.message);
      }
    },
  }, t('w-esci-tutti-altri-dispositivi'));
  loadSessions();

  // Elimina l'account: prima il riepilogo, poi password e nome utente.
  const dangerBody = el('div');
  const startDelete = async () => {
    let sum;
    try {
      sum = await request('GET', '/api/account/eliminazione');
    } catch (x) {
      return err.show(x.message);
    }
    if (sum.ultimo_admin) {
      dangerBody.replaceChildren(el('p', {}, t('w-sei-ultimo-amministratore-server-prima')));
      return;
    }
    const pw = el('input', { type: 'password', name: 'elimina-password', autocomplete: 'current-password', required: true });
    const user = el('input', { name: 'elimina-utente', autocomplete: 'off', ...PER_NOMI_UTENTE, required: true });
    const form = el('form', { class: 'people-form danger-form' },
      el('ul', { class: 'danger-list' },
        el('li', {}, sum.spazi ? t('ppl-spaces-deleted', { n: sum.spazi }) : t('w-non-hai-spazi-tuoi')),
        sum.persone ? el('li', {}, t('ppl-lose-access', { n: sum.persone })) : null,
        el('li', {}, t('w-tuoi-commenti-tue-proposte-negli')),
        el('li', {}, t('w-hai-giorni-ripensarci-entrando-password', { giorni: sum.giorni })),
      ),
      el('p', {}, el('a', { href: '/api/account/dati', download: '' }, t('w-scarica-prima-tuoi-dati')), '.'),
      el('label', {}, t('w-tua-password'), pw),
      el('label', {}, t('w-confermare-scrivi-tuo-nome-utente', { username: sum.username }), user),
      el('div', { class: 'danger-actions' },
        el('button', { class: 'btn-small btn-danger', type: 'submit' }, t('w-elimina-mio-account')),
        el('button', { class: 'btn-small', type: 'button', onclick: () => dangerBody.replaceChildren(startBtn) }, t('w-lascia-stare'))),
    );
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      try {
        const r = await request('POST', '/api/account/elimina', { password: pw.value, username: user.value });
        root.replaceChildren(
          el('h2', {}, t('w-account-eliminazione')),
          el('p', { class: 'lead' }, t('w-tuo-account-sara-eliminato-tuoi', { data: r.data })),
          el('p', {}, el('a', { href: '/login' }, t('invite-go-login'))),
        );
      } catch (x) {
        err.show(x.message);
      }
    });
    dangerBody.replaceChildren(form);
    pw.focus();
  };
  const startBtn = el('button', { type: 'button', class: 'btn-small btn-danger', onclick: startDelete }, t('w-elimina-account'));
  dangerBody.append(startBtn);

  root.replaceChildren(
    el('p', { class: 'meta' }, (acc.admin ? t('ppl-username-admin', { username: acc.username }) : t('ppl-username', { username: acc.username }))),
    err,
    el('div', { class: 'account-grid' },
      el('div', {},
        el('section', {}, el('h3', {}, t('name')), nameForm),
        el('section', {}, el('h3', {}, t('email')), emailForm)),
      el('div', {},
        el('section', {}, el('h3', {}, t('password')), pwForm),
        consentSection)),
    el('section', {},
      el('h3', {}, t('w-sessioni-aperte')),
      el('p', { class: 'meta' }, t('w-browser-dispositivi-cui-sei-entrato')),
      sessionList, othersBtn,
    ),
    el('section', {},
      el('h3', {}, t('w-chiavi-api-dispositivi')),
      el('p', { class: 'meta' }, t('w-computer-app-collegata-collegano-sincronizzazione')),
      keys,
    ),
    el('section', {},
      el('h3', {}, 'I tuoi dati'),
      el('p', { class: 'meta' }, t('w-archivio-zip-tuoi-spazi-formato')),
      el('a', { class: 'btn-small', href: '/api/account/dati', download: '' }, t('w-scarica-miei-dati')),
    ),
    el('section', { class: 'danger-zone' },
      el('h3', {}, t('w-elimina-account-2')),
      el('p', { class: 'meta' }, t('w-elimina-account-tuoi-spazi-hai')),
      dangerBody,
    ),
  );
}

// --- utenti (amministratori) ------------------------------------------------------------

export async function openUsersDialog() {
  const err = errorBox();
  const list = el('ul', { class: 'people-list' });
  const shown = el('div');
  const origin = window.location.origin;
  const load = async () => {
    const data = await request('GET', '/api/users');
    list.replaceChildren();
    waiting.replaceChildren();
    deleting.replaceChildren();
    for (const u of data.users) {
      const admin = el('input', { type: 'checkbox', checked: u.admin });
      admin.addEventListener('change', async () => {
        try {
          await request('POST', `/api/users/${u.id}`, { admin: admin.checked });
          err.show('');
        } catch (x) {
          admin.checked = !admin.checked;
          err.show(x.message);
        }
      });
      const toggle = el('button', { type: 'button', class: 'btn-small' }, u.disabled ? t('w-riattiva') : t('w-disattiva'));
      toggle.addEventListener('click', async () => {
        try {
          await request('POST', `/api/users/${u.id}`, { disabled: !u.disabled });
          await load();
        } catch (x) {
          err.show(x.message);
        }
      });
      const reset = el('button', { type: 'button', class: 'btn-small', title: t('w-link-scegliere-password-nuova-mandare') }, t('w-nuova-password'));
      reset.addEventListener('click', async () => {
        try {
          const link = await request('POST', `/api/users/${u.id}/reset`);
          shown.replaceChildren(linkBox(t('w-link-password-nuova-valido-giorni', { username: u.username, expires_days: link.expires_days }), origin + link.path));
        } catch (x) {
          err.show(x.message);
        }
      });
      const info = el('span', { class: 'meta' }, [
        u.username,
        u.email ? u.email_confirmed ? u.email : t('ppl-email-unconfirmed', { email: u.email }) : t('w-senza-mail'),
        u.status === 'attivo' ? (u.last_login ? t('w-ultimo-accesso', { v0: new Date(u.last_login * 1000).toLocaleDateString() }) : t('w-mai-entrato')) : '',
        u.disabled ? 'disattivato' : '',
      ].filter(Boolean).join(' · '));
      // Un account in eliminazione: la data, ed eventualmente subito.
      if (u.status === 'in_eliminazione') {
        const now = el('button', {
          type: 'button',
          class: 'btn-small btn-danger',
          'data-elimina': u.username,
          title: t('w-elimina-ora-account-spazi-senza'),
          onclick: async () => {
            if (!window.confirm(t('w-eliminare-subito-account-suoi-spazi', { username: u.username }))) return;
            try {
              await request('POST', `/api/users/${u.id}/elimina-subito`);
              await load();
            } catch (x) {
              err.show(x.message);
            }
          },
        }, t('w-elimina-subito'));
        deleting.append(el('li', { class: 'people-waiting' },
          el('span', { class: 'people-name' }, u.name),
          el('span', { class: 'meta' }, t('w-sara-eliminato', { username: u.username, v1: date(u.delete_at) })),
          now,
        ));
        continue;
      }
      // Un'iscrizione che aspetta: approva o rifiuta.
      if (u.status !== 'attivo') {
        const decide = (what) => async () => {
          try {
            await request('POST', `/api/users/${u.id}/${what}`);
            await load();
          } catch (x) {
            err.show(x.message);
          }
        };
        const actions = u.status === 'da_approvare'
          ? [el('button', { type: 'button', class: 'btn-small btn-primary', 'data-approva': u.username, onclick: decide('approva') }, t('w-approva')),
            el('button', { type: 'button', class: 'btn-small', 'data-rifiuta': u.username, onclick: decide('rifiuta') }, t('det-reject'))]
          : [el('button', { type: 'button', class: 'btn-small', 'data-rifiuta': u.username, onclick: decide('rifiuta'), title: t('w-toglie-iscrizione-mail-nome-utente') }, t('det-image-remove'))];
        waiting.append(el('li', { class: 'people-waiting' },
          el('span', { class: 'people-name' }, u.name),
          info,
          el('span', { class: 'people-status' }, u.status === 'da_approvare' ? t('w-approvare') : t('w-mail-confermare')),
          ...actions,
        ));
        continue;
      }
      // Eliminare del tutto: spazi, sessioni, mail; la persona può ricominciare da capo.
      const remove = el('button', {
        type: 'button',
        class: 'btn-small btn-danger',
        'data-elimina-account': u.username,
        title: t('w-utente-elimina-titolo'),
        onclick: async () => {
          if (!window.confirm(t('w-eliminare-account-tutti-dati', { username: u.username }))) return;
          try {
            const r = await request('POST', `/api/users/${u.id}/elimina`);
            await load();
            shown.replaceChildren(el('p', { class: 'meta', role: 'status' }, t('w-account-eliminato-spazi', { username: u.username, spazi: r.spazi })));
          } catch (x) {
            err.show(x.message);
          }
        },
      }, t('w-utente-elimina'));
      list.append(el('li', { class: u.disabled ? 'people-disabled' : '' },
        el('span', { class: 'people-name' }, u.name),
        info,
        el('label', { class: 'check', title: t('w-gestisce-utenti-pacchetto-standard-non') }, admin, (' ' + t('w-amministratore-2'))),
        ...(u.quota ? [quotaControl(u, data.quota_server, err)] : []),
        reset, toggle, ...(u.id === data.me ? [] : [remove]),
      ));
    }
    pending.textContent = data.pending_invites ? t('w-inviti-non-ancora-usati', { pending_invites: data.pending_invites }) : '';
    waitingBox.hidden = !waiting.children.length;
    deletingBox.hidden = !deleting.children.length;
    await loadSettings();
  };
  const waiting = el('ul', { class: 'people-list' });
  const waitingBox = el('section', { hidden: true }, el('h3', {}, t('w-iscrizioni-attesa')), waiting);
  const deleting = el('ul', { class: 'people-list' });
  const deletingBox = el('section', { hidden: true }, el('h3', {}, t('w-account-eliminazione-2')),
    el('p', { class: 'meta' }, t('w-hanno-chiesto-essere-eliminati-loro')), deleting);

  // La modalità d'iscrizione.
  const MODES = [
    ['invito', t('w-solo-invito'), t('w-entra-solo-invito-amministratore')],
    ['libera', t('w-iscrizione-libera'), t('w-chiunque-iscrive-dalla-pagina-d')],
    ['approvazione', t('w-iscrizione-approvazione'), t('w-chiunque-iscrive-conferma-mail-poi')],
  ];
  const modeNote = el('p', { class: 'meta' });
  const modeBox = el('fieldset', { class: 'iscrizioni-modes' }, el('legend', {}, t('w-come-entra-questo-server')),
    ...MODES.map(([v, label, help]) => el('label', { class: 'iscrizioni-mode' },
      el('input', { type: 'radio', name: 'iscrizioni', value: v, onchange: async (e) => {
        try {
          settings = await request('PUT', '/api/server/iscrizioni', { modalita: e.target.value });
          err.show('');
          showSettings();
        } catch (x) {
          err.show(x.message);
          showSettings();
        }
      } }),
      el('span', {}, el('strong', {}, label), el('span', { class: 'meta' }, ` — ${help}`)))),
    modeNote);
  let settings = null;
  const showSettings = () => {
    if (!settings) return;
    for (const r of modeBox.querySelectorAll('input[name=iscrizioni]')) {
      r.checked = r.value === settings.modalita;
      r.disabled = settings.bloccata || (r.value !== 'invito' && !settings.mail);
    }
    const notes = [];
    if (settings.bloccata) notes.push(t('w-modalita-fissata-file-configurazione-server'));
    if (!settings.mail) notes.push(t('w-server-non-spedisce-mail-manca'));
    if (settings.termini || settings.privacy) notes.push(t('w-iscrizione-chiede-accettare-termini-informativa'));
    if (settings.domini?.length) notes.push(t('w-solo-mail', { v0: settings.domini.join(', ') }));
    modeNote.textContent = notes.join(' ');
  };
  const loadSettings = async () => {
    try {
      settings = await request('GET', '/api/server/iscrizioni');
      showSettings();
    } catch (x) {
      err.show(x.message);
    }
  };
  const pending = el('p', { class: 'meta' });
  const asAdmin = el('input', { type: 'checkbox' });
  const inviteEmail = el('input', { type: 'email', name: 'invito-mail', placeholder: t('w-mail-facoltativa-invito-parte-se') });
  const invite = el('button', { type: 'button', class: 'btn-primary' }, t('w-crea-invito'));
  invite.addEventListener('click', async () => {
    try {
      const link = await request('POST', '/api/users/invites', { admin: asAdmin.checked, email: inviteEmail.value });
      const who = asAdmin.checked ? (' ' + t('w-amministratore')) : '';
      shown.replaceChildren(link.sent_to
        ? linkBox(t('w-invito-mandato-valido-giorni-link', { who, sent_to: link.sent_to, expires_days: link.expires_days }), origin + link.path)
        : linkBox(t('w-invito-valido-giorni-mandalo-chi', { who, expires_days: link.expires_days }), origin + link.path));
      inviteEmail.value = '';
      await load();
    } catch (x) {
      err.show(x.message);
    }
  });
  try {
    await load();
  } catch (x) {
    err.show(x.message);
  }
  dialog('users-dialog', t('w-utenti'),
    err,
    el('section', {}, el('h3', {}, t('w-iscrizioni')), modeBox),
    waitingBox,
    deletingBox,
    el('section', {}, el('h3', {}, t('home-account')),
      el('p', { class: 'meta' }, t('w-chi-disattivato-non-entra-piu')),
      list),
    el('section', {}, el('h3', {}, t('w-inviti')),
      pending,
      el('div', { class: 'people-form people-inline' }, inviteEmail, invite, el('label', { class: 'check' }, asAdmin, (' ' + t('w-come-amministratore')))),
      shown),
  );
}
