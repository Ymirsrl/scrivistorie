// Spostare un elemento (con i suoi figli) in un altro spazio: dal menu ⋮ della riga, o
// trascinandolo sulla riga di un altro spazio (o su un elemento di un altro spazio).

import { request as api } from './api.js';
import { busy } from './busy.js';
import { el } from './people.js';
import { t } from './i18n.js';

/** Gli spazi in cui si può spostare: non il cestino, non quelli cifrati bloccati, non questo. */
export function targetSpaces(except) {
  return [...document.querySelectorAll('#left li.space[data-space-node]:not(.space-trash)')]
    .filter((li) => li.dataset.spaceNode !== except)
    .map((li) => ({
      id: li.dataset.spaceNode,
      name: li.querySelector('.space-name')?.textContent.trim() || '',
      locked: li.querySelector('.space-row')?.dataset.sealed === 'locked',
      readonly: ['lettore', 'commentatore'].includes(li.dataset.role),
    }));
}

/** Il dialogo «Sposta in un altro spazio»: restituisce lo spazio scelto, o `null`. */
export function pickSpaceDialog(title, from) {
  const spaces = targetSpaces(from);
  return new Promise((resolve) => {
    const list = el('div', { class: 'move-spaces', role: 'radiogroup' },
      ...(spaces.length ? spaces.map((s) => el('label', { class: `move-space${s.locked || s.readonly ? ' disabled' : ''}` },
        el('input', { type: 'radio', name: 'spazio', value: s.id, disabled: s.locked || s.readonly }),
        el('span', {}, s.name),
        s.locked ? el('span', { class: 'meta' }, (' ' + t('w-cifrato-bloccato-aprilo-prima'))) : null,
        s.readonly ? el('span', { class: 'meta' }, (' ' + t('w-non-puoi-scriverci'))) : null))
        : [el('p', { class: 'meta' }, t('w-non-ci-sono-altri-spazi'))]));
    const ok = el('button', { type: 'submit', class: 'btn-primary', disabled: true }, t('w-sposta'));
    const form = el('form', { method: 'dialog', class: 'move-form' },
      list,
      el('p', { class: 'meta' },
        (t('w-va-fondo-primo-livello-dello') + ' '),
        (t('w-immagini-usa-copiano-riferimenti-altri') + ' '),
        t('w-trovano-piu-restano-segnati-come')),
      el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', value: 'no' }, t('menu-undo')), ok));
    const d = el('dialog', { class: 'dialog move-dialog', 'aria-label': t('w-sposta-altro-spazio') },
      el('h2', {}, t('w-sposta-altro-spazio-2', { title })), form);
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    list.addEventListener('change', () => { ok.disabled = !form.elements.spazio.value; });
    form.addEventListener('submit', (e) => {
      e.preventDefault();
      done(form.elements.spazio.value || null);
    });
    form.querySelector('button[value="no"]').addEventListener('click', () => done(null));
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(null);
    });
    document.body.append(d);
    d.showModal();
  });
}

/**
 * Sposta `id` dallo spazio `from` allo spazio `to` (sotto `parent`, in `position`, o in fondo
 * al primo livello). Prima si salva quello che si sta scrivendo; le schede aperte
 * dell'elemento si riaprono nello spazio nuovo.
 */
export async function moveToSpace(app, { from, id, to, parent = null, position = null, title = '' }) {
  await Promise.all([...app.sessions.values()].map((s) => s.flush && s.flush()));
  const wasOpen = [...app.sessions.values()].some((s) => s.id === id && s.space === from);
  try {
    await busy(t('w-spostamento', { title }), () => api('POST', `/api/spaces/${from}/objects/${id}/move`, { parent, position, spazio: to }));
  } catch (e) {
    app.toast(t('w-non-spostato', { message: e.message }), 'error');
    return false;
  }
  app.toast(t('w-spostato', { title, v1: app.spaceName(to) }));
  if (parent) {
    app.expanded.add(parent);
    app.saveTreeState();
  }
  app.showSpace(to);
  if (wasOpen) setTimeout(() => app.openObject(to, id), 100);
  return true;
}
