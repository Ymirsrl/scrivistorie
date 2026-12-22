// «Elimina la cronologia…» dal menu ⋮ di un elemento (5 dicembre 2026): le revisioni
// dell'elemento, o anche di ciò che contiene, su questo computer, sul server di
// sincronizzazione (dove c'è la quota) o in tutti e due. Il testo resta. Vedi
// docs/revisione.md, «Eliminare la cronologia».

import { request as api } from './api.js';
import { busy } from './busy.js';
import { el, fmtBytes } from './people.js';
import { t } from './i18n.js';

/**
 * Il dialogo. `item`: `{ space, id, title, hasChildren }`. Restituisce il risultato
 * dell'eliminazione (`{ revisioni, byte, revisioni_server }`), o `null` se annullato.
 */
export async function clearHistoryDialog(item) {
  const base = `/api/spaces/${item.space}/objects/${item.id}/history`;
  const usage = (figli) => api('GET', `${base}/uso?figli=${figli}`);
  let u = await usage(item.hasChildren);
  const synced = u.sincronizzato;
  return new Promise((resolve) => {
    // Quanto: solo l'elemento o anche ciò che contiene.
    const scope = item.hasChildren && u.contenuti > 0
      ? el('div', { class: 'move-spaces', role: 'radiogroup', 'aria-label': t('ch-quali') },
          el('label', { class: 'move-space' },
            el('input', { type: 'radio', name: 'figli', value: '0', 'data-figli': 'no' }),
            el('span', {}, t('ch-solo-elemento', { title: item.title }))),
          el('label', { class: 'move-space' },
            el('input', { type: 'radio', name: 'figli', value: '1', checked: true, 'data-figli': 'si' }),
            el('span', {}, t('ch-anche-contenuti', { n: u.contenuti }))))
      : null;
    // Dove.
    const where = (value, label, help, disabled) => el('label', { class: `move-space${disabled ? ' disabled' : ''}` },
      el('input', { type: 'radio', name: 'dove', value, disabled, checked: value === (synced ? 'server' : 'qui'), 'data-dove': value }),
      el('span', {}, label, el('span', { class: 'meta' }, ` ${help}`)));
    const dove = el('div', { class: 'move-spaces', role: 'radiogroup', 'aria-label': t('ch-dove') },
      where('server', t('ch-dal-server'), t('ch-dal-server-aiuto'), !synced),
      where('qui', t('ch-da-qui'), t('ch-da-qui-aiuto'), false),
      where('ovunque', t('ch-ovunque'), t('ch-ovunque-aiuto'), !synced));
    const summary = el('p', { class: 'meta ch-summary', role: 'status' });
    const show = () => {
      summary.textContent = [
        t('ch-qui-uso', { n: u.revisioni, size: fmtBytes(u.byte) }),
        synced ? t('ch-server-uso', { n: u.revisioni_server }) : t('ch-non-sincronizzato'),
      ].join(' ');
    };
    show();
    const ok = el('button', { type: 'submit', class: 'btn-primary btn-danger-solid' }, t('ch-elimina'));
    const form = el('form', { method: 'dialog', class: 'move-form' },
      scope,
      dove,
      summary,
      el('p', { class: 'meta' }, t('ch-nota')),
      el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', value: 'no' }, t('menu-undo')), ok));
    const d = el('dialog', { id: 'clear-history-dialog', class: 'dialog move-dialog', 'aria-label': t('ch-titolo-breve') },
      el('h2', {}, t('ch-titolo', { title: item.title })), form);
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    const figli = () => (scope ? form.elements.figli.value === '1' : false);
    scope?.addEventListener('change', async () => {
      try {
        u = await usage(figli());
        show();
      } catch (e) {
        summary.textContent = e.message;
      }
    });
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      const body = { dove: form.elements.dove.value, figli: figli() };
      ok.disabled = true;
      try {
        const r = await busy(t('ch-in-corso'), () => api('POST', `${base}/elimina`, body));
        done(r);
      } catch (x) {
        ok.disabled = false;
        summary.textContent = x.message;
      }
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
