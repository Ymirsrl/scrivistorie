// Duplicare, copiare e incollare elementi dell'albero (menu ⋮ delle righe).
//
// «Duplica» rifà l'elemento subito dopo l'originale, con «(copia)» nel titolo. «Copia» lo
// ricorda negli appunti dell'app; «Incolla qui dentro», «Incolla dopo questo» (sulle righe
// degli elementi) e «Incolla qui» (sulla riga di uno spazio) ne fanno una copia in quel
// punto, anche in un altro spazio. Se l'elemento contiene altri elementi si chiede se copiare
// tutto o solo l'elemento. La copia si fa quando si incolla, con il testo di quel momento.

import { request as api } from './api.js';
import { busy } from './busy.js';
import { el } from './people.js';
import { t } from './i18n.js';

const KEY = 'cs-appunti';

/** L'elemento copiato (`{space, id, title, figli}`), o `null`. */
export function clipboard() {
  try {
    const v = JSON.parse(sessionStorage.getItem(KEY) || 'null');
    return v && v.space && v.id ? v : null;
  } catch (_) {
    return null;
  }
}

function remember(v) {
  try {
    sessionStorage.setItem(KEY, JSON.stringify(v));
  } catch (_) {
    /* senza sessionStorage gli appunti durano fino alla prossima copia */
  }
  memory = v;
}
let memory = null;

/** Gli appunti, anche dove sessionStorage non c'è. */
export function currentClip() {
  return clipboard() || memory;
}

/** Il titolo, accorciato per le voci del menu. */
export function shortTitle(title) {
  const s = (title || '').trim() || t('untitled');
  return s.length > 32 ? `${s.slice(0, 31)}…` : s;
}

/**
 * Se l'elemento contiene altri elementi, chiede se copiare anche quelli: `true` (tutto),
 * `false` (solo l'elemento), `null` (annullato). Senza figli, `false` senza chiedere.
 */
export function askDescendants(title, hasChildren, verb) {
  if (!hasChildren) return Promise.resolve(false);
  return new Promise((resolve) => {
    const d = el(
      'dialog',
      { class: 'dialog confirm-dialog copy-dialog', 'aria-label': verb === 'duplicate' ? t('copy-duplicate') : t('copy-copy') },
      el('p', {}, verb === 'duplicate' ? t('copy-ask-duplicate', { title: shortTitle(title) }) : t('copy-ask-copy', { title: shortTitle(title) })),
      el(
        'div',
        { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'no' }, t('menu-undo')),
        el('button', { type: 'button', value: 'one' }, t('copy-only-item')),
        el('button', { type: 'button', value: 'all', class: 'btn-primary' }, t('copy-whole-tree')),
      ),
    );
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value === 'all' ? true : b.value === 'one' ? false : null);
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(null);
    });
    document.body.append(d);
    d.showModal();
    d.querySelector('button[value="all"]').focus();
  });
}

/** «Copia»: ricorda l'elemento (e se copiare anche i figli). */
export async function copyItem(app, { space, id, title, hasChildren }) {
  const figli = await askDescendants(title, hasChildren, 'copy');
  if (figli === null) return;
  remember({ space, id, title, figli });
  app.toast(figli ? t('copy-copied-tree', { title: shortTitle(title) }) : t('copy-copied', { title: shortTitle(title) }));
}

/**
 * Fa la copia: dell'elemento `id` dello spazio `from` nello spazio `to`, dentro `parent` (in
 * fondo) o dopo `after`; senza nessuno dei due, al primo livello.
 */
export async function makeCopy(app, { from, id, title, figli, to, parent = null, after = null }) {
  // Prima si salva quello che si sta scrivendo: la copia ha il testo di adesso.
  await Promise.all([...app.sessions.values()].map((s) => s.flush && s.flush()));
  let res;
  try {
    res = await busy(t('copy-busy', { title: shortTitle(title) }), () =>
      api('POST', `/api/spaces/${from}/objects/${id}/copy`, { spazio: to, parent, after, figli }),
    );
  } catch (e) {
    app.toast(t('copy-failed', { message: e.message }), 'error');
    return null;
  }
  app.toast(
    to === from
      ? t('copy-done', { title: shortTitle(title), n: res.count })
      : t('copy-done-space', { title: shortTitle(title), n: res.count, space: app.spaceName(to) }),
  );
  if (res.parent) {
    app.expanded.add(res.parent);
    app.saveTreeState();
  }
  if (to !== from) app.showSpace(to);
  return res;
}

/** «Duplica»: la copia subito dopo l'originale. */
export async function duplicateItem(app, { space, id, title, hasChildren }) {
  const figli = await askDescendants(title, hasChildren, 'duplicate');
  if (figli === null) return null;
  return makeCopy(app, { from: space, id, title, figli, to: space, after: id });
}

/** «Incolla»: la copia di ciò che è negli appunti, nel punto dato (`parent` o `after`). */
export async function pasteItem(app, { to, parent = null, after = null }) {
  const clip = currentClip();
  if (!clip) return null;
  return makeCopy(app, { from: clip.space, id: clip.id, title: clip.title, figli: clip.figli, to, parent, after });
}
