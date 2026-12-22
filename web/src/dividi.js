// «Dividi…» (6 dicembre 2026): un documento si divide in figli a ogni titolo di un livello o a
// ogni cambio di scena. Il dialogo chiede lo stacco e il tipo dei figli e mostra l'anteprima
// (dal server: `POST …/dividi` con `anteprima`); il testo copiato resta nel documento come
// proposta da eliminare, capitolo per capitolo (vedi `suggestions.js`).

import { busy } from './busy.js';
import { el } from './people.js';
import { shortTitle } from './copia.js';
import { t } from './i18n.js';

/** Il nome di uno stacco: «Titolo 2», «Cambio scena». */
const markerLabel = (m) => (m === 'scena' ? t('split-scene') : t('split-heading', { n: Number(m.split(':')[1]) }));

/** Apre il dialogo per dividere il documento `id` dello spazio `space`. */
export async function splitDialog(app, { space, id, title }) {
  const api = app.apiFor(space);
  let pre;
  try {
    pre = await api.split(id, { anteprima: true });
  } catch (e) {
    app.toast(e.message, 'error');
    return;
  }
  if (!pre.marcatori.length) {
    app.toast(t('split-none'), 'error');
    return;
  }
  const preview = el('ol', { class: 'split-preview' });
  const stays = el('p', { class: 'meta' });
  const err = el('p', { class: 'dialog-error', hidden: true });
  const markers = el('div', { class: 'split-markers', role: 'radiogroup', 'aria-label': t('split-break') },
    ...pre.marcatori.map(([m, n]) => el('label', {},
      el('input', { type: 'radio', name: 'marcatore', value: m, checked: m === pre.marcatore }),
      ` ${markerLabel(m)} (${n})`)));
  const type = el('select', { name: 'tipo' }, ...pre.tipi.map(([k, label]) => el('option', { value: k }, label)));
  const chosen = () => markers.querySelector('input:checked')?.value;
  const draw = (p) => {
    stays.textContent = p.prima ? t('split-stays', { n: p.prima }) : '';
    preview.replaceChildren(...p.pezzi.map(([titolo, parole]) => el('li', {}, titolo, el('span', { class: 'meta' }, ` · ${t('split-words', { n: parole })}`))));
  };
  draw(pre);
  markers.addEventListener('change', async () => {
    try {
      draw(await api.split(id, { anteprima: true, marcatore: chosen() }));
    } catch (e) {
      err.hidden = false;
      err.textContent = e.message;
    }
  });
  const d = el('dialog', { class: 'dialog split-dialog', 'aria-label': t('split-title', { title: shortTitle(title) }) },
    el('h2', {}, t('split-title', { title: shortTitle(title) })),
    el('p', {}, el('strong', {}, t('split-break')), markers),
    el('p', {}, el('label', {}, el('strong', {}, t('split-type')), ' ', type)),
    stays,
    preview,
    el('p', { class: 'meta' }, t('split-note')),
    err,
    el('div', { class: 'dialog-buttons' },
      el('button', { type: 'button', value: 'no' }, t('cancel')),
      el('button', { type: 'button', value: 'si', class: 'btn-primary' }, t('split-do'))));
  const close = () => {
    d.close();
    d.remove();
  };
  d.addEventListener('cancel', (e) => {
    e.preventDefault();
    close();
  });
  d.addEventListener('click', async (e) => {
    const b = e.target.closest('.dialog-buttons button');
    if (!b) return;
    if (b.value !== 'si') return close();
    b.disabled = true;
    // Prima si salva quello che si sta scrivendo, aspettando anche un salvataggio già in corso
    // (`settle`, non `flush`): si divide il testo di adesso.
    await app.sessions.get(id)?.settle();
    try {
      const out = await busy(t('split-busy', { title: shortTitle(title) }), () => api.split(id, { marcatore: chosen(), tipo: type.value }));
      close();
      app.expanded?.add(id);
      app.saveTreeState?.();
      htmx.trigger(document.body, 'cs:reload-nav');
      app.toast(t('split-done', { n: out.figli.length }));
    } catch (e2) {
      b.disabled = false;
      err.hidden = false;
      err.textContent = e2.message;
    }
  });
  document.body.append(d);
  d.showModal();
  d.querySelector('button.btn-primary').focus();
}
