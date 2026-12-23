// «Spegni Scrivistorie»: nell'app e, per l'amministratore, nella pagina dell'account del server.

import { request } from './api.js';
import { confirmDialog } from './conferma.js';
import { t } from './i18n.js';
import { APP } from './nativa.js';
import { el } from './people.js';

/**
 * Spegne il server, dopo una conferma: prima salva ciò che è in sospeso (`before`), poi la
 * pagina dice che Scrivistorie è spento e come riaprirlo.
 */
export async function shutdownServer({ before } = {}) {
  // Nella finestra dell'app è «Esci»: come chiudere la finestra, senza domande.
  const ok = (APP && APP.server) || await confirmDialog(
    t('w-spegnere-scrivistorie-testo-sospeso-viene'),
    t('w-spegni'),
    false,
  );
  if (!ok) return;
  if (before) await before();
  try {
    await request('POST', '/api/shutdown');
  } catch (e) {
    // Se il server non risponde più è già spento: va bene lo stesso.
    if (e.status) throw e;
  }
  window.dispatchEvent(new Event('cs:shutdown'));
  document.title = t('w-scrivistorie-spento');
  document.body.replaceChildren(
    el('main', { class: 'home shutdown-page' },
      el('h1', { class: 'brand-big' }, 'Scrivistorie'),
      el('p', { class: 'lead' }, t('w-scrivistorie-spento-puoi-chiudere-questa')),
      el('p', { class: 'meta' }, t('w-riaprirlo-lancia-nuovo-programma-riapre')),
    ),
  );
}
