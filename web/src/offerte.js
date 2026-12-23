// Le offerte per chi usa l'app (1 dicembre 2026): spazi e documenti che qualcuno ha condiviso
// con lei e non sono ancora su questo computer, spazi e documenti che qualcuno le cede. Un
// riquadro in alto a destra li propone («Scarica», «Accetta», «Rifiuta», «Più tardi»), senza
// dover aprire il dialogo della sincronizzazione. L'app manda l'evento `sync_offers` quando
// cambiano (`note_offers` in crates/cs-web/src/sincro.rs); qui si rilegge `/api/sincro`.

import { request, say } from './api.js';
import { el } from './people.js';
import { confirmDialog } from './conferma.js';
import { syncDialog, withKeys } from './sincronizzazione.js';
import { t } from './i18n.js';

// Dopo un'operazione fatta dal dialogo della sincronizzazione (`finished` lì).
window.addEventListener('cs:offers-check', () => checkOffers());

const RUOLI = { editor: 'w-puo-modificare', commentatore: 'w-puo-commentare', lettore: 'w-puo-leggere' };

// «Più tardi»: non si ripropone fino alla prossima apertura della finestra.
const later = new Set();
let running = false;
let again = false;

/** Rilegge le offerte e ridisegna il riquadro. Più richieste di seguito ne fanno una sola. */
export async function checkOffers() {
  if (running) {
    again = true;
    return;
  }
  running = true;
  try {
    const v = await request('GET', '/api/sincro');
    render(offersOf(v), v);
  } catch (_) {
    // L'app non è collegata o il server non risponde: niente riquadro, si riprova al prossimo giro.
  } finally {
    running = false;
    if (again) {
      again = false;
      checkOffers();
    }
  }
}

/** Le offerte in sospeso, una per riga del riquadro. */
function offersOf(v) {
  const out = [];
  if (!v || !v.collegato) return out;
  for (const sp of v.spazi || []) {
    const handover = sp.cessione && sp.cessione.a === v.io;
    if (handover) out.push({ key: `cessione:${sp.id}`, kind: 'handover', sp });
    else if (!sp.qui && sp.ruolo && sp.ruolo !== 'proprietario') out.push({ key: `spazio:${sp.id}`, kind: sp.documenti ? 'docs' : 'share', sp });
    for (const c of sp.cessioni_documenti || []) {
      if (c.a === v.io && !c.spazio_nuovo) out.push({ key: `documento:${sp.id}:${c.oggetto}`, kind: 'doc', sp, c });
    }
  }
  return out.filter((o) => !later.has(o.key));
}

function box() {
  let b = document.getElementById('sync-offers');
  if (!b) {
    b = el('section', { id: 'sync-offers', class: 'sync-offers', 'aria-label': t('offer-section') });
    document.body.append(b);
  }
  return b;
}

function render(offers, v) {
  const b = box();
  b.replaceChildren(...offers.map((o) => card(o, v)));
  b.hidden = !offers.length;
}

function card(o, v) {
  const { sp, c } = o;
  const who = (c ? c.da_nome : sp.cessione && o.kind === 'handover' ? sp.cessione.da_nome : sp.proprietario_nome) || t('sync-other-person');
  const name = sp.nome || t('offer-unnamed');
  const role = t(RUOLI[sp.ruolo] || 'w-puo-leggere');
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  // Un pulsante: fa, poi dice com'è andata e rilegge le offerte.
  const act = (label, fn, cls = '') => el('button', { type: 'button', class: cls, onclick: async (ev) => {
    err.hidden = true;
    const buttons = ev.target.closest('.sync-offer').querySelectorAll('button');
    buttons.forEach((x) => { x.disabled = true; });
    try {
      const message = await withKeys(fn);
      if (message === false) {
        buttons.forEach((x) => { x.disabled = false; });
        return;
      }
      htmx.trigger(document.body, 'cs:reload-nav');
      if (message) say(message, 'info', 6000);
      checkOffers();
    } catch (e) {
      err.textContent = e.message;
      err.hidden = false;
      buttons.forEach((x) => { x.disabled = false; });
    }
  } }, label);
  const laterBtn = el('button', { type: 'button', onclick: () => { later.add(o.key); checkOffers(); } }, t('offer-later'));
  const download = () => request('POST', `/api/sincro/scarica/${sp.id}`);
  let title;
  let text;
  let buttons;
  if (o.kind === 'share' || o.kind === 'docs') {
    title = t(o.kind === 'share' ? 'offer-title-share' : 'offer-title-docs');
    text = t(o.kind === 'share' ? 'offer-share' : 'offer-docs', { who, name, role });
    buttons = [
      act(t('w-scarica'), async () => { await download(); return t('offer-downloaded', { name }); }, 'btn-primary'),
      act(t('w-cessione-rifiuta'), async () => {
        if (!(await confirmDialog(t('offer-refuse-confirm', { who, name }), t('w-cessione-rifiuta')))) return false;
        await request('DELETE', sp.documenti ? `/api/sincro/spazi/${sp.id}/condivisioni/${v.io}` : `/api/sincro/spazi/${sp.id}/persone/${v.io}`);
        return t('offer-refused', { name });
      }),
      laterBtn,
    ];
  } else if (o.kind === 'handover') {
    title = t('offer-title-handover');
    text = t('w-cessione-per-te', { who, name });
    buttons = [
      // Uno spazio non ancora qui si scarica prima: si accetta solo con la chiave in mano.
      act(t(sp.qui ? 'w-cessione-accetta' : 'offer-download-accept'), async () => {
        if (!sp.qui) await download();
        await request('POST', `/api/sincro/spazi/${sp.id}/cessione/accetta`);
        return t('offer-handover-done', { name });
      }, 'btn-primary'),
      act(t('w-cessione-rifiuta'), async () => {
        await request('DELETE', `/api/sincro/spazi/${sp.id}/cessione`);
        return t('offer-handover-refused', { name });
      }),
      laterBtn,
    ];
  } else {
    // Un documento: si sceglie in quale spazio nostro metterlo, nel dialogo della sincronizzazione.
    const docTitle = c.titolo || t('docshare-offer-a-doc');
    title = t('offer-title-doc');
    text = t('docshare-offer-for-you', { who, title: docTitle, role: t(RUOLI[c.resta] || 'w-puo-leggere') });
    buttons = [
      el('button', { type: 'button', class: 'btn-primary', onclick: () => { later.add(o.key); checkOffers(); syncDialog(); } }, t('offer-open-sync')),
      act(t('w-cessione-rifiuta'), async () => {
        await request('DELETE', `/api/sincro/spazi/${sp.id}/oggetti/${c.oggetto}/cessione`);
        return t('offer-doc-refused', { title: docTitle });
      }),
      laterBtn,
    ];
  }
  return el('div', { class: 'sync-offer', role: 'alert', 'data-offer': o.key },
    el('strong', {}, title),
    el('p', {}, text),
    err,
    el('div', { class: 'dialog-buttons' }, ...buttons));
}
