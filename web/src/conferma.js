// La domanda di conferma, comune all'app e alle pagine dell'account sul server.

import { t } from './i18n.js';
import { el } from './people.js';

/** Conferma con un piccolo dialogo dell'app (non quello del browser). */
export function confirmDialog(message, okLabel, danger = true) {
  return new Promise((resolve) => {
    const d = el(
      'dialog',
      { class: 'dialog confirm-dialog' },
      el('p', {}, message),
      el(
        'div',
        { class: 'dialog-buttons' },
        el('button', { type: 'button', value: 'no' }, t('menu-undo')),
        el('button', { type: 'button', value: 'yes', class: danger ? 'btn-primary btn-danger-solid' : 'btn-primary' }, okLabel),
      ),
    );
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value === 'yes');
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(false);
    });
    document.body.append(d);
    d.showModal();
    d.querySelector('button[value="yes"]').focus();
  });
}
