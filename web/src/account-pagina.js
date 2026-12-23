// Il pacchetto delle pagine di `scrivistorie-server` dopo l'accesso: la pagina iniziale e il
// profilo. Senza l'editor né il resto dell'app, che sul server non c'è (docs/utenti.md, «Nel
// browser solo l'account»).
import './locales.js';
import { openUsersDialog, renderProfile } from './account.js';
import { setupUiLang } from './i18n.js';
import { languagesDialog } from './lingue.js';
import { el } from './people.js';
import { shutdownServer } from './spegni.js';
import { setupTheme } from './theme.js';

/** Un avviso in basso a destra. */
function toast(message, kind = 'info', ms = 5000) {
  const box = document.getElementById('toasts');
  if (!box) return;
  const avviso = el('div', { class: `toast toast-${kind}`, role: kind === 'error' ? 'alert' : 'status' }, message);
  box.append(avviso);
  setTimeout(() => avviso.remove(), ms);
}

const AZIONI = {
  users: () => openUsersDialog(),
  languages: () => languagesDialog({ toast }),
  shutdown: () => shutdownServer(),
};

document.addEventListener('DOMContentLoaded', () => {
  setupTheme();
  setupUiLang();
  document.addEventListener('click', (e) => {
    const a = e.target.closest('[data-action]');
    const azione = a && AZIONI[a.dataset.action];
    if (!azione) return;
    e.preventDefault();
    azione().catch((err) => toast(err.message, 'error'));
  });
  const profilo = document.getElementById('profilo');
  if (profilo) renderProfile(profilo);
});
