// Sincronizzazione (fase 10.7): collegare l'app a un server. L'app chiede un codice, la
// persona lo conferma nel browser sul server, l'app riceve la chiave da sola (vedi
// crates/cs-web/src/collegamento.rs). Qui c'è il dialogo.

import { request, say } from './api.js';
import { dialog, el, fmtBytes, PER_INDIRIZZI, PER_NOMI_UTENTE } from './people.js';
import { confirmDialog } from './conferma.js';
import { ensureKeyring, unlockSpace } from './cifratura.js';
import { t, uiLang } from './i18n.js';
import { buttonBusy, spinner } from './busy.js';

const fmtDate = (secs) => new Date(secs * 1000).toLocaleString(uiLang(), { dateStyle: 'medium', timeStyle: 'short' });

function errorBox() {
  const box = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  box.show = (msg) => {
    box.textContent = msg || '';
    box.hidden = !msg;
  };
  return box;
}

/** Il dialogo «Sincronizzazione»: si ridisegna secondo lo stato del collegamento. */
export async function syncDialog() {
  const body = el('div', { class: 'sync-body' });
  const d = dialog('sync-dialog', t('w-sincronizzazione'), body);
  let timer = null;
  // Tornando qui (dal browser, dopo la conferma) si rilegge: intanto il telefono può aver tolto
  // la rete all'app, e il dialogo direbbe ancora che il server non risponde. Non se si sta
  // scrivendo in un campo.
  const back = () => {
    const typing = [...body.querySelectorAll('input:not([type=checkbox])')].some((i) => i.value);
    if (document.visibilityState === 'visible' && !typing) draw();
  };
  document.addEventListener('visibilitychange', back);
  d.addEventListener('close', () => {
    clearTimeout(timer);
    document.removeEventListener('visibilitychange', back);
  });

  const draw = async () => {
    clearTimeout(timer);
    let st;
    try {
      st = await request('GET', '/api/collegamento');
    } catch (e) {
      body.replaceChildren(el('p', { class: 'dialog-error' }, e.message));
      return;
    }
    if (!d.open) return;
    if (st.in_corso && st.in_corso.stato === 'attesa') {
      body.replaceChildren(waiting(st.in_corso, draw));
      timer = setTimeout(draw, 2000);
    } else if (st.collegato) {
      body.replaceChildren(linked(st, draw));
    } else {
      body.replaceChildren(linkForm(st, draw));
    }
  };
  await draw();
  return d;
}

/** Non collegata: l'indirizzo del server e il nome di questo computer. */
function linkForm(st, redraw) {
  const err = errorBox();
  const last = st.in_corso;
  if (last && last.stato !== 'attesa') {
    err.show(
      last.stato === 'rifiutato' ? t('w-collegamento-stato-rifiutato-dal-server')
        : last.stato === 'scaduto' ? t('w-codice-scaduto-vale-dieci-minuti')
          : last.errore || t('w-collegamento-non-riuscito'),
    );
  }
  const btn = el('button', { class: 'btn-primary', type: 'submit' }, t('det-link'));
  const form = el('form', { class: 'people-form sync-form' },
    el('p', {}, t('w-server-sincronizzazione-tuoi-spazi-passano')),
    el('label', {}, t('w-indirizzo-server'),
      el('input', { name: 'server', value: (last && last.server) || '', placeholder: t('w-storie-esempio-it'), required: true, autocomplete: 'url', autofocus: true, ...PER_INDIRIZZI })),
    el('label', {}, t('w-nome-questo-computer'),
      el('input', { name: 'dispositivo', value: (last && last.dispositivo) || st.dispositivo_proposto, maxlength: 80 })),
    el('p', { class: 'meta' }, t('w-vedrai-sul-server-confermare-profilo')),
    err,
    el('div', { class: 'dialog-buttons' }, btn),
  );
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.show('');
    btn.disabled = true;
    try {
      const p = await request('POST', '/api/collegamento', { server: form.elements.server.value, dispositivo: form.elements.dispositivo.value });
      // La pagina di conferma, in un'altra scheda del browser.
      window.open(p.url, '_blank', 'noopener');
      redraw();
    } catch (ex) {
      err.show(ex.message);
      btn.disabled = false;
    }
  });
  return form;
}

/** Il codice sullo schermo: si aspetta che la persona confermi sul server. */
function waiting(p, redraw) {
  const minutes = Math.max(0, Math.round((p.scade * 1000 - Date.now()) / 60000));
  return el('div', { class: 'sync-waiting' },
    el('p', {}, t('w-conferma-collegamento-pagina-server-aperta')),
    el('p', { class: 'link-code', 'data-link-code': p.codice }, p.codice),
    el('p', { class: 'meta' }, t('sync-code-valid', { server: p.server, n: minutes }) + ' ',
      el('a', { href: p.url, target: '_blank', rel: 'noopener' }, t('w-aprila-qui')), '.'),
    el('p', { class: 'sync-spinner' }, t('w-attesa-conferma')),
    el('div', { class: 'dialog-buttons' },
      el('button', { type: 'button', onclick: async () => { await request('DELETE', '/api/collegamento/in-corso'); redraw(); } }, t('menu-undo'))),
  );
}

/** Collegata: chi, dove, da quando; prova e scollega. */
function linked(st, redraw) {
  const c = st.collegamento;
  const err = errorBox();
  const info = el('p', { class: 'meta sync-check' });
  const check = async () => {
    info.textContent = t('w-controllo-server');
    try {
      const r = await request('POST', '/api/collegamento/prova');
      info.textContent = (r.quota ? t('sync-server-ok-quota', { spazi: r.spazi, used: fmtBytes(r.usato), quota: fmtBytes(r.quota) }) : t('sync-server-ok', { spazi: r.spazi, used: fmtBytes(r.usato) }));
    } catch (e) {
      info.textContent = '';
      err.show(e.message);
    }
  };
  const box = el('div', { class: 'sync-linked' },
    el('p', {}, (t('w-collegata') + ' '), el('strong', {}, c.server), (' ' + t('w-come') + ' '), el('strong', {}, c.utente.name || c.utente.username), '.'),
    el('p', { class: 'meta' }, t(c.chiave_in === 'portachiavi' ? 'sync-device-keyring' : 'sync-device-file', { device: c.dispositivo, date: fmtDate(c.collegato) })),
    st.portachiavi ? el('p', { class: 'meta', 'data-keyring-note': '' }, st.portachiavi) : null,
    st.portachiavi_diverso ? adoptKeyring(err, redraw) : null,
    info,
    err,
    spacesList(err, redraw),
    el('div', { class: 'dialog-buttons' },
      el('button', { type: 'button', onclick: async () => {
        err.show('');
        try {
          await request('POST', '/api/collegamento/portachiavi');
          redraw();
        } catch (e) {
          err.show(e.message);
        }
      } }, t('w-allinea-portachiavi')),
      el('button', { type: 'button', onclick: check }, t('w-prova')),
      el('button', { type: 'button', class: 'btn-danger', onclick: async () => {
        if (!(await confirmDialog(t('w-scollegare-app-file-sul-computer', { server: c.server }), t('w-scollega')))) return;
        try {
          await request('DELETE', '/api/collegamento');
          redraw();
        } catch (e) {
          err.show(e.message);
        }
      } }, t('w-scollega')),
    ),
  );
  check();
  return box;
}

const STATI = {
  ok: t('w-stato-sincronizzato'),
  in_corso: t('w-corso'),
  errore: t('w-stato-errore'),
  offline: t('w-server-non-raggiungibile-riprova-solo'),
  bloccato: t('w-cifrato-chiuso-sincronizza-quando-apri'),
  chiave: t('w-serve-portachiavi'),
  tolto: t('w-non-piu-sul-server-te'),
};

const RUOLI = { editor: t('w-puo-modificare'), commentatore: t('w-puo-commentare'), lettore: t('w-puo-leggere'), proprietario: 'proprietario' };

/** «condiviso da anna · può leggere», per uno spazio di un'altra persona. */
const sharedBy = (sp) => (sp.ruolo && sp.ruolo !== 'proprietario'
  ? t(sp.documenti ? 'docshare-shared-by' : 'sync-shared-by', { who: sp.proprietario_nome || t('sync-other-person'), role: RUOLI[sp.ruolo] || sp.ruolo })
  : '');

const fmtAgo = (secs) => {
  if (!secs) return '';
  const d = Math.max(0, Math.round(Date.now() / 1000 - secs));
  if (d < 60) return 'adesso';
  if (d < 3600) return `${Math.round(d / 60)} min fa`;
  return fmtDate(secs);
};

/** Chiama l'app; se serve il portachiavi (o uno spazio cifrato chiuso) lo chiede e riprova. */
export async function withKeys(fn) {
  try {
    return await fn();
  } catch (e) {
    const code = e.body && e.body.error;
    if (code === 'keyring_locked' && (await ensureKeyring())) return fn();
    if (code === 'locked' && e.body.details && (await unlockSpace(e.body.details[0]))) return fn();
    throw e;
  }
}

/**
 * Fatto (1 dicembre 2026): i dialoghi della sincronizzazione e della condivisione si chiudono e
 * un avviso dice com'è andata.
 */
function finished(message, ms = 5000) {
  for (const id of ['share-dialog', 'sync-dialog']) document.getElementById(id)?.close();
  htmx.trigger(document.body, 'cs:reload-nav');
  // Il riquadro delle offerte (offerte.js) si rilegge: quella appena accettata non c'è più.
  window.dispatchEvent(new CustomEvent('cs:offers-check'));
  say(message, 'info', ms);
}

/** Gli spazi: quelli di qui (con «Sincronizza») e quelli sul server non ancora qui («Scarica»). */
function spacesList(err, redrawAll) {
  const box = el('div', { class: 'sync-spaces' }, el('p', { class: 'meta' }, t('w-carico-spazi')));
  // Un accesso tolto mentre il dialogo è aperto: l'elenco si rilegge.
  const onRevoked = () => {
    if (!box.isConnected) document.body.removeEventListener('cs:access-revoked', onRevoked);
    else setTimeout(() => draw(), 300);
  };
  document.body.addEventListener('cs:access-revoked', onRevoked);
  const draw = async (data) => {
    let v = data;
    if (!v) {
      try {
        v = await request('GET', '/api/sincro');
      } catch (e) {
        box.replaceChildren(el('p', { class: 'dialog-error' }, e.message));
        return;
      }
    }
    // `done`: il messaggio quando è fatto (il dialogo si chiude); senza, il dialogo si ridisegna.
    // `fn` che restituisce `false`: la persona ci ha ripensato.
    // `busy`: il testo del pulsante mentre aspetta, con l'icona di attesa (21 dicembre 2026:
    // scaricare uno spazio dura, e un pulsante solo spento non diceva niente).
    const act = (label, fn, cls = '', done = null, busy = null) => el('button', { type: 'button', class: cls, onclick: async (ev) => {
      err.show('');
      const restore = buttonBusy(ev.currentTarget, busy || label);
      try {
        if ((await withKeys(fn)) === false) {
          restore();
          return;
        }
        if (done) {
          finished(done);
          return;
        }
        htmx.trigger(document.body, 'cs:reload-nav');
        // Tutto il dialogo: anche il portachiavi e lo spazio usato sul server sono cambiati.
        redrawAll();
      } catch (e) {
        err.show(e.message);
        restore();
      }
    } }, label);
    // La chiave di firma del proprietario di uno spazio ricevuto (30 novembre 2026, B8): la
    // prima volta viene dal server, quindi va confrontata con lui fuori dall'app.
    const ownerName = (sp) => sp.proprietario_nome || t('sync-other-person');
    const signedNote = (sp) => (sp.firma_proprietario
      ? t(sp.firma_proprietario.confermata ? 'w-firma-proprietario-verificata' : 'w-firma-proprietario-non-verificata', { who: ownerName(sp) })
      : '');
    const ownerSigning = (sp) => {
      const f = sp.firma_proprietario;
      if (!f || f.confermata) return null;
      return el('div', { class: 'sync-signing-owner', role: 'status', 'data-owner-signing': sp.proprietario },
        el('p', {}, t('w-firma-proprietario-da-confermare', { who: ownerName(sp) })),
        el('p', {}, el('code', {}, f.impronta)),
        act(t('w-ho-confrontato-impronta-firma'), () => request('POST', `/api/sincro/firme/${sp.proprietario}/conferma`, { impronta: f.impronta })));
    };
    // Il server dice che lo spazio ricevuto ha un altro proprietario: si accetta solo
    // confrontandone l'impronta della firma (30 novembre 2026).
    const newOwner = (sp) => {
      const n = sp.proprietario_nuovo;
      if (!n) return null;
      const who = n.nome || t('sync-other-person');
      return el('div', { class: 'sync-signing-owner', role: 'alert', 'data-new-owner': n.id },
        el('p', {}, t('w-proprietario-nuovo', { who, before: ownerName(sp) })),
        n.impronta ? el('p', {}, el('code', {}, n.impronta)) : null,
        n.impronta ? act(t('w-accetta-proprietario'), () => request('POST', `/api/sincro/spazi/${sp.id}/proprietario/accetta`, { impronta: n.impronta })) : null);
    };
    // Documenti che qualcuno ci cede (29 novembre 2026): si sceglie uno spazio nostro.
    const ownSpaces = v.spazi.filter((x) => x.qui && x.sincronizzato && !x.documenti && (!x.ruolo || x.ruolo === 'proprietario'));
    const docOffers = (sp) => (sp.cessioni_documenti || []).filter((c) => c.a === v.io && !c.spazio_nuovo).map((c) => {
      const where = el('select', { name: 'spazio' }, ...ownSpaces.map((x) => el('option', { value: x.id }, x.nome || '')));
      return el('div', { class: 'sync-handover', role: 'status', 'data-doc-offer': c.oggetto },
        el('p', {}, t('docshare-offer-for-you', { who: c.da_nome || '?', title: c.titolo || t('docshare-offer-a-doc'), role: RUOLI[c.resta] || c.resta })),
        ownSpaces.length ? el('label', {}, `${t('docshare-offer-where')} `, where) : el('p', { class: 'meta' }, t('docshare-offer-no-space')),
        ownSpaces.length ? act(t('w-cessione-accetta-doc'), () => request('POST', `/api/sincro/spazi/${sp.id}/oggetti/${c.oggetto}/cessione/accetta`, { spazio: where.value }), 'btn-primary', t('offer-doc-taken', { title: c.titolo || t('docshare-offer-a-doc') })) : null,
        act(t('w-cessione-rifiuta'), () => request('DELETE', `/api/sincro/spazi/${sp.id}/oggetti/${c.oggetto}/cessione`), '', t('offer-doc-refused', { title: c.titolo || t('docshare-offer-a-doc') })));
    });
    const rows = v.spazi.map((sp) => {
      const name = sp.nome || (sp.qui ? t('import-space') : t('w-spazio-nome-cifrato-vedi-portachiavi'));
      const badge = sp.modo === 'cifrato' ? '🔒 ' : '';
      if (!sp.qui) {
        return el('li', { class: 'sync-space', 'data-sync-space': sp.id, 'data-remote': '' },
          el('span', { class: 'people-name' }, `☁ ${name}`),
          el('span', { class: 'meta' }, [t('w-sul-server-non-questo-computer'), sharedBy(sp), signedNote(sp)].filter(Boolean).join(' · ')),
          ownerSigning(sp),
          sp.cessione && sp.cessione.a === v.io ? el('p', { class: 'meta sync-handover' }, t('w-cessione-scarica', { who: sp.cessione.da_nome || '?' })) : null,
          ...docOffers(sp),
          act(t('w-scarica'), () => request('POST', `/api/sincro/scarica/${sp.id}`), '', t('offer-downloaded', { name }), t('w-scaricamento-in-corso')));
      }
      const state = sp.stato || {};
      const status = sp.sincronizzato
        ? [sharedBy(sp), signedNote(sp), state.stato === 'in_corso' ? '' : (STATI[state.stato] || t('w-attesa')), fmtAgo(sp.ultimo), state.conflitti ? t('w-conflitti-cerca-conflitto-testo', { conflitti: state.conflitti }) : '', state.messaggio || '']
          .filter(Boolean).join(' · ')
        : (state.stato === 'tolto' ? STATI.tolto
          : sp.scollegato ? t('sync-unlinked-copy', { who: sp.proprietario_nome || t('sync-other-person') })
            : t('w-solo-questo-computer'));
      const mine = !sp.ruolo || sp.ruolo === 'proprietario';
      const share = sp.sincronizzato && mine
        ? el('button', { type: 'button', onclick: () => shareDialog(sp, name) }, t('w-condividi'))
        : null;
      const leave = sp.sincronizzato && !mine
        ? act(t('logout'), async () => {
          const ok = await confirmDialog(t('w-uscire-non-riceverai-piu-modifiche', { name }), t('w-esci-dallo-spazio'));
          if (!ok) return false;
          await request('DELETE', sp.documenti ? `/api/sincro/spazi/${sp.id}/condivisioni/${v.io}` : `/api/sincro/spazi/${sp.id}/persone/${v.io}`);
        }, '', t('offer-left', { name }))
        : null;
      const alarms = (sp.allarmi || []).length
        ? el('div', { class: 'sync-alarms', role: 'alert' },
          el('p', {}, el('strong', {}, t('w-controllo-sicurezza')), t('w-server-ha-mandato-qualcosa-non')),
          el('ul', {}, ...sp.allarmi.map((a) => el('li', {}, `${new Date(a.il * 1000).toLocaleString()}: ${a.messaggio}`))),
          act(t('w-ho-visto'), () => request('DELETE', `/api/sincro/spazi/${sp.id}/allarmi`)))
        : null;
      const waiting = sp.in_attesa ? t('w-modifiche-attesa-conferma-dal-registro', { in_attesa: sp.in_attesa }) : '';
      // Qualcuno ci cede lo spazio (29 novembre 2026): si accetta da qui.
      const handover = sp.cessione && sp.cessione.a === v.io
        ? el('div', { class: 'sync-handover', role: 'status' },
          el('p', {}, t('w-cessione-per-te', { who: sp.cessione.da_nome || '?', name })),
          act(t('w-cessione-accetta'), () => request('POST', `/api/sincro/spazi/${sp.id}/cessione/accetta`), 'btn-primary', t('offer-handover-done', { name })),
          act(t('w-cessione-rifiuta'), () => request('DELETE', `/api/sincro/spazi/${sp.id}/cessione`), '', t('offer-handover-refused', { name })))
        : null;
      return el('li', { class: 'sync-space', 'data-sync-space': sp.id, 'data-synced': sp.sincronizzato ? '1' : '' },
        el('span', { class: 'people-name' }, `${badge}${name}`),
        el('span', { class: 'meta', 'data-sync-status': state.stato || '' }, [status, waiting].filter(Boolean).join(' · ')),
        state.stato === 'in_corso' ? el('span', { class: 'space-syncing', role: 'status' }, spinner(), t('space-syncing')) : null,
        alarms,
        sp.sincronizzato ? newOwner(sp) : null,
        sp.sincronizzato ? ownerSigning(sp) : null,
        handover,
        ...docOffers(sp),
        el('span', { class: 'sync-actions' }, share, leave, sp.sincronizzato && mine
          ? act(t('w-non-sincronizzare'), async () => {
            const also = await choiceDialog(
              t('w-smettere-sincronizzare-spazio-resta-questo', { name }),
              [['no', t('menu-undo')], ['qui', t('w-solo-qui')], ['server', t('w-togli-anche-dal-server'), 'btn-primary btn-danger-solid']],
            );
            if (also === 'no') return;
            await request('DELETE', `/api/sincro/spazi/${sp.id}`, { anche_dal_server: also === 'server' });
          })
          : (sp.sincronizzato || sp.scollegato ? null : act(t('w-sincronizza'), () => request('POST', `/api/sincro/spazi/${sp.id}`), 'btn-primary'))));
    });
    box.replaceChildren(...[
      el('h3', {}, t('menu-spaces')),
      rows.length ? el('ul', { class: 'people-list sync-space-list' }, ...rows) : el('p', { class: 'meta' }, t('types-no-spaces')),
      v.errore ? el('p', { class: 'meta' }, `Server: ${v.errore}`) : null,
      (v.firme_nuove || []).length
        ? el('div', { class: 'sync-alarms sync-signing', role: 'alert' },
          el('p', {}, el('strong', {}, t('w-chiave-firma-cambiata')), t('w-cio-queste-persone-mandano-chiave')),
          el('ul', {}, ...v.firme_nuove.map((f) => el('li', { 'data-signing-user': f.utente },
            el('span', {}, `${f.nome}: `, el('code', {}, f.nuova), (' ' + t('w-prima') + ' '), el('code', {}, f.vecchia), ') '),
            act(t('w-accetta-chiave-nuova'), () => request('POST', `/api/sincro/firme/${f.utente}/accetta`))))))
        : null,
      el('p', { class: 'meta' }, t('w-sul-server-tutto-viaggia-cifrato')),
      el('div', { class: 'dialog-buttons' }, act(t('w-sincronizza-ora'), () => request('POST', '/api/sincro/ora'), '', null, t('space-syncing'))),
    ].filter(Boolean));
    // Un giro in corso: si guarda di nuovo tra poco (finché il dialogo è aperto).
    if (v.spazi.some((sp) => sp.stato && sp.stato.stato === 'in_corso')) {
      setTimeout(() => { if (box.isConnected) draw(); }, 1200);
    }
  };
  draw();
  return box;
}

/** Una domanda con più risposte: il valore del pulsante scelto (`no` con Esc). */
function choiceDialog(message, buttons) {
  return new Promise((resolve) => {
    const d = el('dialog', { class: 'dialog confirm-dialog choice-dialog' },
      el('p', {}, message),
      el('div', { class: 'dialog-buttons' }, ...buttons.map(([v, label, cls]) => el('button', { type: 'button', value: v, class: cls || '' }, label))));
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value);
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done('no');
    });
    document.body.append(d);
    d.showModal();
  });
}

/**
 * Due portachiavi diversi: si passa a quello del server, con la sua password oppure, se non la
 * si ricorda, con la sua chiave di recupero e una password nuova (che vale poi su tutti i
 * computer).
 */
function adoptKeyring(err, redraw) {
  const pwField = el('label', { class: 'adopt-password' }, t('w-password-portachiavi-server'),
    el('input', { type: 'password', name: 'password', autocomplete: 'current-password' }));
  const recovery = el('div', { class: 'adopt-recovery', hidden: true },
    el('label', {}, t('w-chiave-recupero-portachiavi-server'),
      el('input', { type: 'text', name: 'chiave_recupero', autocomplete: 'off', spellcheck: 'false', placeholder: 'XXXX-XXXX-…' })),
    el('label', {}, t('w-password-nuova'),
      el('input', { type: 'password', name: 'nuova_password', autocomplete: 'new-password' })),
    el('label', {}, t('w-ripeti-password-nuova'),
      el('input', { type: 'password', name: 'nuova_password2', autocomplete: 'new-password' })),
    el('p', { class: 'hint' }, t('w-password-nuova-vale-portachiavi-tutti')));
  const toggle = el('a', { href: '#', class: 'adopt-toggle' }, t('w-non-ricordo-password-uso-chiave'));
  let useRecovery = false;
  const sync = () => {
    recovery.hidden = !useRecovery;
    pwField.hidden = useRecovery;
    pwField.querySelector('input').required = !useRecovery;
    for (const i of recovery.querySelectorAll('input')) i.required = useRecovery;
    toggle.textContent = useRecovery ? t('w-ricordo-password') : t('w-non-ricordo-password-uso-chiave');
  };
  toggle.addEventListener('click', (e) => { e.preventDefault(); useRecovery = !useRecovery; err.show(''); sync(); });
  const form = el('form', { class: 'people-form sync-form sync-adopt' },
    el('p', {}, t('w-questo-computer-c-portachiavi-diverso')),
    pwField,
    recovery,
    el('p', { class: 'meta' }, toggle),
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'submit', class: 'btn-primary' }, t('w-usa-portachiavi-server'))),
  );
  sync();
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.show('');
    const f = form.elements;
    const body = useRecovery
      ? { chiave_recupero: f.chiave_recupero.value, nuova_password: f.nuova_password.value, nuova_password2: f.nuova_password2.value }
      : { password: f.password.value };
    try {
      const r = await withKeys(() => request('POST', '/api/collegamento/portachiavi/adotta', body));
      if (r.non_riusciti && r.non_riusciti.length) err.show(t('w-spazi-cifrati-non-hanno-ricevuto', { length: r.non_riusciti.length }));
      redraw();
    } catch (ex) {
      err.show(ex.message);
    }
  });
  return form;
}

// --- condivisione (fase 10.8) ------------------------------------------------------------

/** L'impronta di una chiave, per confrontarla a voce. */
const fingerprint = (f) => el('code', { class: 'share-fingerprint' }, f);

/**
 * Conferma per togliere una persona. Se lo spazio ha una password sua, la si può ridare per
 * tenerla con la chiave nuova. Restituisce `null` (annullato) o `{password}`.
 */
function removeDialog(username, name, hasPassword) {
  return new Promise((resolve) => {
    const pw = el('input', { type: 'password', name: 'password', autocomplete: 'off' });
    const d = el('dialog', { class: 'dialog confirm-dialog remove-person' },
      el('p', {}, t('w-togliere-non-ricevera-piu-niente', { username, name })),
      hasPassword ? el('label', { class: 'remove-password' },
        t('w-spazio-ha-password-sua-scrivila'), pw) : null,
      el('div', { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'no' }, t('menu-undo')),
        el('button', { type: 'button', value: 'yes', class: 'btn-primary btn-danger-solid' }, t('w-togli-accesso'))));
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value === 'yes' ? { password: pw.value } : null);
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(null);
    });
    document.body.append(d);
    d.showModal();
  });
}

/**
 * Una casella per un permesso in più (29 novembre 2026): «può esportare, copiare e duplicare»,
 * «può condividere». `onChange(checked)` lo manda; se fallisce la casella torna com'era.
 */
function permBox(name, label, checked, onChange) {
  const box = el('input', { type: 'checkbox', name, checked: !!checked });
  if (onChange) {
    box.addEventListener('change', async () => {
      box.disabled = true;
      try { await onChange(box.checked); } catch (e) { box.checked = !box.checked; throw e; } finally { box.disabled = false; }
    });
  }
  return el('label', { class: 'check share-perm', 'data-perm': name }, box, ` ${label}`);
}

/** «Condividi»: le persone dello spazio (ruolo, impronta della chiave) e chi aggiungere. */
function shareDialog(sp, name, mine = true) {
  const err = errorBox();
  const list = el('div', { class: 'share-people' }, el('p', { class: 'meta' }, t('w-carico-persone')));
  const roleSelect = (value) => el('select', { name: 'ruolo' },
    ...['editor', 'commentatore', 'lettore'].map((r) => el('option', { value: r, selected: r === value }, RUOLI[r])));
  const form = el('form', { class: 'people-form sync-form share-form' },
    el('label', {}, t('w-nome-utente-mail-sul-server'), el('input', { name: 'nome', required: true, autocomplete: 'off', ...PER_NOMI_UTENTE, placeholder: 'es. bruno' })),
    el('label', {}, t('w-puo'), roleSelect('editor')),
    permBox('esporta', t('w-perm-esporta'), false),
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'submit', class: 'btn-primary' }, t('w-condividi-2'))),
  );
  const note = el('p', { class: 'meta' },
    (t('w-perm-esporta-nota') + ' '),
    (t('w-spazio-resta-cifrato-sua-chiave') + ' '),
    (t('w-prima-volta-app-ricorda-quella') + ' '),
    t('w-essere-sicuri-nessuno-sia-messo'));
  if (mine) dialog('share-dialog', t('w-condividi-4', { name }), list, el('h3', {}, t('w-aggiungi-persona')), form, err, note);
  else dialog('share-dialog', t('w-persone-2', { name }), list, err);

  const changedBox = (p) => el('div', { class: 'share-changed' },
    el('p', {}, t('w-chiave-cambiata-se-non-ha', { username: p.username })),
    el('p', {}, (t('w-prima-2') + ' '), fingerprint(p.impronta)),
    el('p', {}, (t('w-adesso') + ' '), fingerprint(p.impronta_nuova)),
    el('button', { type: 'button', onclick: async () => {
      err.show('');
      try {
        await request('POST', `/api/sincro/persone/${p.utente}/accetta`, { impronta: p.impronta_nuova });
        draw();
      } catch (e) { err.show(e.message); }
    } }, t('w-ho-confrontato-impronta-accetta-chiave')));

  const draw = async () => {
    refreshSharedWith();
    let v;
    try {
      v = await request('GET', `/api/sincro/spazi/${sp.id}/persone`);
    } catch (e) {
      list.replaceChildren(el('p', { class: 'dialog-error' }, e.message));
      return;
    }
    const rows = v.persone.map((p) => {
      if (p.io) return el('li', { 'data-person': p.username }, el('span', { class: 'people-name' }, `${p.username} (tu)`), el('span', { class: 'people-role' }, RUOLI[p.ruolo] || p.ruolo));
      if (!mine) {
        return el('li', { 'data-person': p.username }, el('span', { class: 'people-name' }, p.username),
          el('span', { class: 'people-role' }, RUOLI[p.ruolo] || p.ruolo),
          p.impronta ? el('span', { class: 'meta share-check' }, fingerprint(p.impronta)) : null);
      }
      const role = roleSelect(p.ruolo);
      role.addEventListener('change', async () => {
        err.show('');
        try { await request('PUT', `/api/sincro/spazi/${sp.id}/persone/${p.utente}`, { ruolo: role.value }); } catch (e) { err.show(e.message); draw(); }
      });
      const remove = el('button', { type: 'button', class: 'btn-danger', onclick: async (ev) => {
        const ok = await removeDialog(p.username, name, v.password_spazio);
        if (!ok) return;
        err.show('');
        ev.target.disabled = true;
        try {
          const r = await withKeys(() => request('DELETE', `/api/sincro/spazi/${sp.id}/persone/${p.utente}`, ok.password ? { password_spazio: ok.password } : undefined));
          if (r.password_tolta) err.show(t('w-fatto-spazio-non-ha-piu'));
          draw();
        } catch (e) { err.show(e.message); ev.target.disabled = false; }
      } }, t('det-image-remove'));
      const check = {
        ok: [t('w-chiave-verificata-primo-uso'), fingerprint(p.impronta)],
        nuova: [t('w-chiave-mai-vista-questo-computer'), fingerprint(p.impronta)],
        senza_chiave: [t('w-nessuna-chiave-pubblica-sul-server')],
      }[p.verifica];
      const perm = permBox('esporta', t('w-perm-esporta'), p.esporta, async (on) => {
        err.show('');
        try { await request('PUT', `/api/sincro/spazi/${sp.id}/persone/${p.utente}`, { ruolo: role.value, esporta: on }); } catch (e) { err.show(e.message); throw e; }
      });
      // Cedere lo spazio (29 novembre 2026): diventa suo quando accetta dalla sua app.
      const give = el('button', { type: 'button', 'data-give': p.username, onclick: async () => {
        const resta = await choiceDialog(t('w-cedi-spazio-domanda', { name, username: p.username }), [
          ['no', t('menu-undo')], ['editor', t('w-cedi-resto-editor')], ['lettore', t('w-cedi-resto-lettore')],
          ['esce', t('w-cedi-esco'), 'btn-primary'],
        ]);
        if (!resta || resta === 'no') return;
        err.show('');
        try {
          await request('PUT', `/api/sincro/spazi/${sp.id}/cessione`, { utente: p.utente, resta });
          finished(t('offer-sent', { name, username: p.username }), 8000);
        } catch (e) { err.show(e.message); }
      } }, t('w-cedi-spazio'));
      return el('li', { 'data-person': p.username, 'data-check': p.verifica },
        el('span', { class: 'people-name' }, p.username), role, remove, perm, give,
        p.verifica === 'cambiata' ? changedBox(p) : el('span', { class: 'meta share-check' }, ...(check || [])));
    });
    const c = v.cessione;
    const pending = c && c.a
      ? el('div', { class: 'share-handover', role: 'status' },
        el('p', {}, t('w-cedi-in-attesa', { username: c.a_nome || '?', resta: t(`w-cedi-resta-${c.resta}`) })),
        el('button', { type: 'button', onclick: async () => {
          err.show('');
          try { await request('DELETE', `/api/sincro/spazi/${sp.id}/cessione`); draw(); } catch (e) { err.show(e.message); }
        } }, t('w-cedi-ritira')))
      : null;
    list.replaceChildren(...[el('h3', {}, t('w-persone-3')), el('ul', { class: 'people-list share-list' }, ...rows), pending].filter(Boolean));
  };

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.show('');
    const btn = form.querySelector('button[type=submit]');
    btn.disabled = true;
    try {
      const r = await withKeys(() => request('POST', `/api/sincro/spazi/${sp.id}/persone`, {
        nome: form.elements.nome.value, ruolo: form.elements.ruolo.value, esporta: form.elements.esporta.checked,
      }));
      // L'impronta della chiave, la prima volta, resta più a lungo: è da confrontare.
      finished(r.prima_volta
        ? t('w-condiviso-impronta-sua-chiave-ricordata', { username: r.username, impronta: r.impronta })
        : t('w-condiviso', { username: r.username }), r.prima_volta ? 20000 : 6000);
    } catch (ex) {
      const body = ex.body || {};
      err.show(body.error === 'key_changed' && body.details
        ? t('w-prima-adesso', { message: ex.message, v1: body.details[0], v2: body.details[1] })
        : ex.message);
    } finally {
      btn.disabled = false;
    }
  });
  draw();
}

/**
 * «Condividi…» dal menu ⋮ di uno spazio: serve il collegamento a un server e lo spazio
 * sincronizzato (se non lo è, lo si propone). Per uno spazio di un'altra persona: chi c'è.
 */
export async function openSpaceShare(space, name) {
  let v;
  try {
    v = await request('GET', '/api/sincro');
  } catch (e) {
    await choiceDialog(e.message, [['no', t('close')]]);
    return;
  }
  if (!v.collegato) {
    const r = await choiceDialog(
      t('w-condividere-spazio-app-dev-essere'),
      [['no', t('menu-undo')], ['si', t('w-collega-server'), 'btn-primary']]);
    if (r === 'si') syncDialog();
    return;
  }
  const sp = v.spazi.find((x) => x.id === space);
  if (!sp) return;
  const mine = !sp.ruolo || sp.ruolo === 'proprietario';
  if (!sp.sincronizzato) {
    if (!mine) return shareDialog(sp, name, false);
    const r = await choiceDialog(
      t('w-non-sincronizza-ancora-condividerlo-va', { name }),
      [['no', t('menu-undo')], ['si', t('w-sincronizza-condividi'), 'btn-primary']]);
    if (r !== 'si') return;
    try {
      await withKeys(() => request('POST', `/api/sincro/spazi/${space}`));
      htmx.trigger(document.body, 'cs:reload-nav');
    } catch (e) {
      await choiceDialog(e.message, [['no', t('close')]]);
      return;
    }
  }
  shareDialog(sp, name, mine);
}

/**
 * «Condividi…» dal menu ⋮ di un documento (fase 10.8b): il documento con quello che contiene,
 * non tutto lo spazio. Come per gli spazi serve il collegamento a un server e lo spazio
 * sincronizzato; la persona riceve solo le chiavi di quei documenti.
 */
export async function openDocShare(space, object, title) {
  let v;
  try {
    v = await request('GET', '/api/sincro');
  } catch (e) {
    await choiceDialog(e.message, [['no', t('close')]]);
    return;
  }
  if (!v.collegato) {
    const r = await choiceDialog(t('docshare-needs-link'), [['no', t('menu-undo')], ['si', t('w-collega-server'), 'btn-primary']]);
    if (r === 'si') syncDialog();
    return;
  }
  const sp = v.spazi.find((x) => x.id === space);
  if (!sp) return;
  if (sp.documenti) {
    await askShare(space, object, title);
    return;
  }
  if (!sp.sincronizzato) {
    const r = await choiceDialog(
      t('w-non-sincronizza-ancora-condividerlo-va', { name: sp.nome || '' }),
      [['no', t('menu-undo')], ['si', t('w-sincronizza-condividi'), 'btn-primary']]);
    if (r !== 'si') return;
    try {
      await withKeys(() => request('POST', `/api/sincro/spazi/${space}`));
      htmx.trigger(document.body, 'cs:reload-nav');
    } catch (e) {
      await choiceDialog(e.message, [['no', t('close')]]);
      return;
    }
  }
  const base = `/api/sincro/spazi/${space}/oggetti/${object}/persone`;
  const err = errorBox();
  const list = el('div', { class: 'share-people' }, el('p', { class: 'meta' }, t('w-carico-persone')));
  const roleSelect = (value) => el('select', { name: 'ruolo' },
    ...['editor', 'commentatore', 'lettore'].map((r) => el('option', { value: r, selected: r === value }, RUOLI[r])));
  const form = el('form', { class: 'people-form sync-form share-form' },
    el('label', {}, t('w-nome-utente-mail-sul-server'), el('input', { name: 'nome', required: true, autocomplete: 'off', ...PER_NOMI_UTENTE, placeholder: 'es. bruno' })),
    el('label', {}, t('w-puo'), roleSelect('editor')),
    permBox('esporta', t('w-perm-esporta'), false),
    permBox('condivide', t('w-perm-condivide'), false),
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'submit', class: 'btn-primary' }, t('w-condividi-2'))),
  );
  const note = el('p', { class: 'meta' }, `${t('w-perm-esporta-nota')} ${t('w-perm-condivide-nota')} ${t('docshare-perm-note')} ${t('docshare-note')} ${t('w-prima-volta-app-ricorda-quella')} ${t('w-essere-sicuri-nessuno-sia-messo')}`);
  dialog('share-dialog', t('w-condividi-3', { title }), el('p', { class: 'meta' }, t('docshare-intro')), list, el('h3', {}, t('w-aggiungi-persona')), form, err, note);

  const draw = async () => {
    refreshSharedWith();
    let r;
    try {
      r = await request('GET', base);
    } catch (e) {
      list.replaceChildren(el('p', { class: 'dialog-error' }, e.message));
      return;
    }
    if (!r.persone.length) {
      list.replaceChildren(el('p', { class: 'meta' }, t('docshare-nobody')));
      return;
    }
    const rows = r.persone.map((p) => {
      // Il ruolo vale per questo documento: dato qui, si cambia qui; ereditato da un documento
      // più in alto, sceglierne un altro lo dà proprio a questo (il più alto vince).
      const role = roleSelect(p.ruolo_qui || p.ruolo);
      role.addEventListener('change', async () => {
        err.show('');
        try {
          await withKeys(() => (p.da_qui
            ? request('PUT', `${base}/${p.utente}`, { ruolo: role.value })
            : request('POST', base, { nome: p.username, ruolo: role.value })));
          draw();
        } catch (e) { err.show(e.message); draw(); }
      });
      const remove = p.da_qui
        ? el('button', { type: 'button', class: 'btn-danger', onclick: async (ev) => {
          const yes = await confirmDialog(t('docshare-remove-confirm', { username: p.username, title }), t('det-image-remove'));
          if (!yes) return;
          err.show('');
          ev.target.disabled = true;
          try {
            await withKeys(() => request('DELETE', `${base}/${p.utente}`));
            draw();
          } catch (e) { err.show(e.message); ev.target.disabled = false; }
        } }, t('det-image-remove'))
        : el('span', { class: 'meta' }, t('docshare-from', { title: p.da || '' }));
      const check = p.verifica === 'cambiata'
        ? el('span', { class: 'meta share-check' }, t('w-chiave-cambiata-se-non-ha', { username: p.username }))
        : el('span', { class: 'meta share-check' }, p.impronta ? fingerprint(p.impronta) : t('w-nessuna-chiave-pubblica-sul-server'));
      // I permessi valgono per tutti i documenti di questo spazio condivisi con la persona.
      const perm = permBox('esporta', t('w-perm-esporta'), p.esporta, async (on) => {
        err.show('');
        try { await withKeys(() => request('PUT', `${base}/${p.utente}`, { esporta: on })); } catch (e) { err.show(e.message); throw e; }
      });
      const reshare = permBox('condivide', t('w-perm-condivide'), p.condivide, async (on) => {
        err.show('');
        try { await withKeys(() => request('PUT', `${base}/${p.utente}`, { condivide: on })); } catch (e) { err.show(e.message); throw e; }
      });
      // Cedere il documento (29 novembre 2026): va in uno spazio della persona, e torna qui
      // condiviso con il ruolo scelto.
      const give = el('button', { type: 'button', 'data-give': p.username, onclick: async () => {
        const resta = await choiceDialog(t('docshare-give-question', { title, username: p.username }), [
          ['no', t('menu-undo')], ['lettore', t('w-cedi-resto-lettore')], ['editor', t('w-cedi-resto-editor'), 'btn-primary'],
        ]);
        if (!resta || resta === 'no') return;
        err.show('');
        try {
          await withKeys(() => request('PUT', `/api/sincro/spazi/${space}/oggetti/${object}/cessione`, { utente: p.utente, resta }));
          finished(t('offer-doc-sent', { title, username: p.username }), 8000);
        } catch (e) { err.show(e.message); }
      } }, t('docshare-give'));
      return el('li', { 'data-person': p.username, 'data-check': p.verifica },
        el('span', { class: 'people-name' }, p.nome && p.nome !== p.username ? `${p.nome} (${p.username})` : p.username), role, remove, perm, reshare, give, check);
    });
    const c = r.cessione;
    const pending = c && c.a
      ? el('div', { class: 'share-handover', role: 'status' },
        el('p', {}, c.spazio_nuovo ? t('docshare-give-done', { username: c.a_nome || '?' }) : t('docshare-give-pending', { username: c.a_nome || '?', resta: RUOLI[c.resta] || c.resta })),
        c.spazio_nuovo ? null : el('button', { type: 'button', onclick: async () => {
          err.show('');
          try { await request('DELETE', `/api/sincro/spazi/${space}/oggetti/${object}/cessione`); draw(); } catch (e) { err.show(e.message); }
        } }, t('w-cedi-ritira')))
      : null;
    list.replaceChildren(...[el('h3', {}, t('w-persone-3')), el('ul', { class: 'people-list share-list' }, ...rows), pending].filter(Boolean));
  };

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.show('');
    const btn = form.querySelector('button[type=submit]');
    btn.disabled = true;
    try {
      const r = await withKeys(() => request('POST', base, {
        nome: form.elements.nome.value, ruolo: form.elements.ruolo.value, esporta: form.elements.esporta.checked,
        condivide: form.elements.condivide.checked,
      }));
      refreshSharedWith();
      finished(r.prima_volta
        ? t('w-condiviso-impronta-sua-chiave-ricordata', { username: r.username, impronta: r.impronta })
        : t('w-condiviso', { username: r.username }), r.prima_volta ? 20000 : 6000);
    } catch (ex) {
      const body = ex.body || {};
      err.show(body.error === 'key_changed' && body.details
        ? t('w-prima-adesso', { message: ex.message, v1: body.details[0], v2: body.details[1] })
        : ex.message);
    } finally {
      btn.disabled = false;
    }
  });
  draw();
}

const RANK = { lettore: 0, commentatore: 1, editor: 2 };

/**
 * «Condividi…» su dei documenti ricevuti con «può condividere» (29 novembre 2026): non si
 * condivide da qui (le chiavi le ha solo il proprietario), si chiede. La richiesta va sul
 * server e la applica l'app del proprietario al suo giro; qui si vedono quelle in attesa e com'è
 * andata.
 */
async function askShare(space, object, title) {
  const base = `/api/sincro/spazi/${space}/oggetti/${object}/persone`;
  let r;
  try {
    r = await request('GET', base);
  } catch (e) {
    await choiceDialog(e.message, [['no', t('close')]]);
    return;
  }
  if (!r.condivide) {
    await choiceDialog(t('docshare-not-yours'), [['no', t('close')]]);
    return;
  }
  const owner = r.proprietario || '?';
  const err = errorBox();
  const mine = r.ruolo || 'lettore';
  const roles = ['editor', 'commentatore', 'lettore'].filter((x) => RANK[x] <= RANK[mine]);
  const form = el('form', { class: 'people-form sync-form share-form' },
    el('label', {}, t('w-nome-utente-mail-sul-server'), el('input', { name: 'nome', required: true, autocomplete: 'off', ...PER_NOMI_UTENTE, placeholder: 'es. carla' })),
    el('label', {}, t('w-puo'), el('select', { name: 'ruolo' }, ...roles.map((x) => el('option', { value: x }, RUOLI[x])))),
    r.esporta ? permBox('esporta', t('w-perm-esporta'), false) : '',
    permBox('condivide', t('w-perm-condivide'), false),
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'submit', class: 'btn-primary' }, t('docshare-ask-button'))),
  );
  const list = el('div', { class: 'share-requests' });
  dialog('share-dialog', t('w-condividi-3', { title }),
    el('p', { class: 'meta' }, t('docshare-ask-intro', { owner, role: RUOLI[mine] })), list,
    el('h3', {}, t('w-aggiungi-persona')), form, err);

  const draw = (v) => {
    const pending = (v.richieste || []).map((q) => el('li', { 'data-request': q.nome },
      el('span', { class: 'people-name' }, q.nome), el('span', { class: 'meta' }, RUOLI[q.ruolo] || q.ruolo),
      el('button', { type: 'button', onclick: async (ev) => {
        err.show('');
        ev.target.disabled = true;
        try {
          await request('DELETE', `/api/sincro/spazi/${space}/richieste/${q.id}`);
          draw(await request('GET', base));
        } catch (e) { err.show(e.message); ev.target.disabled = false; }
      } }, t('docshare-ask-withdraw'))));
    const done = (v.esiti || []).slice().reverse().map((q) => el('li', { 'data-result': q.nome, 'data-esito': q.esito },
      el('span', { class: 'people-name' }, q.nome), el('span', { class: 'meta' }, RUOLI[q.ruolo] || q.ruolo),
      el('span', { class: q.esito.startsWith('ok') ? 'meta' : 'meta dialog-error' }, t(`docshare-esito-${q.esito}`))));
    list.replaceChildren(
      el('h3', {}, t('docshare-ask-pending')),
      pending.length ? el('ul', { class: 'people-list share-list' }, ...pending) : el('p', { class: 'meta' }, t('docshare-ask-none')),
      ...(done.length ? [el('h3', {}, t('docshare-ask-done')), el('ul', { class: 'people-list share-list' }, ...done)] : []));
  };
  draw(r);

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    err.show('');
    const btn = form.querySelector('button[type=submit]');
    btn.disabled = true;
    try {
      const res = await withKeys(() => request('POST', base, {
        nome: form.elements.nome.value, ruolo: form.elements.ruolo.value,
        esporta: form.elements.esporta ? form.elements.esporta.checked : false,
        condivide: form.elements.condivide.checked,
      }));
      finished(t('docshare-ask-sent', { username: res.username, owner }), 8000);
    } catch (ex) {
      const body = ex.body || {};
      err.show(body.error === 'key_changed' && body.details
        ? t('w-prima-adesso', { message: ex.message, v1: body.details[0], v2: body.details[1] })
        : ex.message);
    } finally {
      btn.disabled = false;
    }
  });
}

/**
 * «Condiviso con» nella colonna dei dettagli: chi ha il documento (tutto lo spazio, questo
 * documento, o un documento più in alto) e con che ruolo. La sezione c'è solo per gli spazi
 * sincronizzati e resta nascosta se non c'è nessun altro.
 */
const sharedCache = new Map();

/** Dopo una condivisione cambiata: «Condiviso con» si richiede di nuovo. */
function refreshSharedWith() {
  sharedCache.clear();
  for (const box of document.querySelectorAll('[data-shared-with][data-loaded]')) delete box.dataset.loaded;
  fillSharedWith();
}

export async function fillSharedWith(root = document) {
  for (const box of root.querySelectorAll('[data-shared-with]:not([data-loaded])')) {
    box.dataset.loaded = '1';
    // I dettagli si ridisegnano spesso (a ogni salvataggio): la risposta vale mezzo minuto.
    const url = `/api/sincro/spazi/${box.dataset.space}/oggetti/${box.dataset.sharedWith}/condiviso`;
    let v = sharedCache.get(url);
    if (!v || Date.now() - v.at > 30000) {
      try {
        v = { at: Date.now(), data: await request('GET', url) };
      } catch {
        continue;
      }
      sharedCache.set(url, v);
    }
    v = v.data;
    const role = (r) => (r === 'proprietario' ? t('w-proprietario') : (RUOLI[r] || r));
    const where = (p) => (p.ambito === 'spazio' ? t('det-shared-space') : p.da ? t('det-shared-from', { title: p.da }) : t('det-shared-doc'));
    // Chi usa l'app non si elenca (tranne per dei documenti ricevuti: il suo ruolo).
    const rows = v.persone.filter((p) => !p.io || v.ricevuto).map((p) => el('li', { 'data-shared-user': p.utente },
      el('span', { class: 'shared-name' }, p.io ? t('det-shared-you') : (p.nome || '?')),
      el('span', { class: 'meta' }, `${role(p.ruolo)} · ${where(p)}`)));
    const list = box.querySelector('.shared-list');
    list.replaceChildren(...rows);
    if (v.offline && rows.length) list.append(el('li', { class: 'meta' }, t('det-shared-offline')));
    box.hidden = !rows.length;
  }
}
