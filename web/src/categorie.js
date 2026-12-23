// Gestione delle categorie (menu Categorie → Gestisci le categorie…): l'albero di tutta la
// cartella: di sistema e pubbliche (le gestisce un amministratore), personali (le vedono
// l'autore e chi accede ai suoi spazi; le gestisce l'autore). Vedi cs_core::categories.

import { request } from './api.js';
import { el, dialog } from './people.js';
import { confirmDialog } from './conferma.js';
import { t as tr } from './i18n.js';

const api = {
  elenco: () => request('GET', '/api/categorie'),
  crea: (c) => request('POST', '/api/categorie', c),
  cambia: (id, p) => request('PATCH', `/api/categorie/${id}`, p),
  elimina: (id) => request('DELETE', `/api/categorie/${id}`),
};

const GENERI = {
  sistema: tr('w-sistema'),
  pubblica: 'pubblica',
  personale: 'personale',
};

function genere(c) {
  return c.tipo;
}

/** In ordine d'albero, con la profondità. */
function inOrdine(cats) {
  const out = [];
  const walk = (parent, depth) => {
    for (const c of cats.filter((x) => (x.genitore || null) === parent)) {
      out.push({ c, depth });
      walk(c.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}

/** Il dialogo di gestione. `onChange` dopo ogni modifica (per ridisegnare i pannelli). */
export async function openCategoriesDialog(onChange = () => {}) {
  const tree = el('ul', { class: 'cat-manage', role: 'tree' });
  const errorEl = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const showError = (m) => {
    errorEl.textContent = m || '';
    errorEl.hidden = !m;
  };
  let data = { categorie: [], amministratore: false };

  const nomeInput = el('input', { name: 'nome', placeholder: tr('w-nome-categoria-nuova'), autocomplete: 'off', 'aria-label': tr('w-nome-categoria-nuova') });
  const genitoreSel = el('select', { name: 'genitore', 'aria-label': tr('w-dentro') });
  const tipoSel = el('select', { name: 'tipo', 'aria-label': tr('schema-kind') });

  const run = async (fn) => {
    showError('');
    try {
      await fn();
      await load();
      onChange();
    } catch (e) {
      showError(e.message);
    }
  };

  const load = async () => {
    data = await api.elenco();
    const righe = inOrdine(data.categorie);
    genitoreSel.replaceChildren(el('option', { value: '' }, tr('w-primo-livello')),
      ...righe.map(({ c, depth }) => el('option', { value: c.id }, `${'  '.repeat(depth)}${c.nome}`)));
    tipoSel.replaceChildren(
      el('option', { value: 'personale' }, 'personale'),
      ...(data.amministratore ? [el('option', { value: 'pubblica' }, tr('w-pubblica-tutti'))] : []),
    );
    tree.replaceChildren(...righe.map(({ c, depth }) => riga(c, depth, righe)));
  };

  const riga = (c, depth, righe) => {
    const g = genere(c);
    const nome = el('span', { class: 'cat-name' }, c.nome);
    const azioni = el('span', { class: 'cat-actions' });
    if (c.modificabile) {
      const rinomina = () => {
        const input = el('input', { value: c.nome, class: 'cat-rename', 'aria-label': tr('w-nuovo-nome') });
        const fine = (salva) => {
          if (salva && input.value.trim() && input.value.trim() !== c.nome) run(() => api.cambia(c.id, { nome: input.value }));
          else load();
        };
        input.addEventListener('keydown', (e) => {
          if (e.key === 'Enter') fine(true);
          if (e.key === 'Escape') fine(false);
        });
        input.addEventListener('blur', () => fine(true));
        nome.replaceWith(input);
        input.focus();
        input.select();
      };
      // Dove si può spostare: non dentro sé stessa né le sue discendenti.
      const dentro = new Set([c.id]);
      for (const { c: x } of righe) if (x.genitore && dentro.has(x.genitore)) dentro.add(x.id);
      const sposta = el('select', { class: 'cat-move', 'aria-label': tr('w-sposta-dentro', { nome: c.nome }), title: tr('w-sposta-dentro-altra-categoria'), onchange: (e) => {
        const v = e.target.value;
        if (v === '-') return;
        run(() => api.cambia(c.id, { genitore: v || null }));
      } },
      el('option', { value: '-' }, tr('w-sposta-3')),
      el('option', { value: '' }, tr('w-primo-livello')),
      ...righe.filter(({ c: x }) => !dentro.has(x.id) && x.id !== c.genitore).map(({ c: x, depth: d }) => el('option', { value: x.id }, `${'  '.repeat(d)}${x.nome}`)));
      azioni.append(
        el('button', { type: 'button', class: 'icon-btn', title: 'Su', 'aria-label': tr('w-sposta-2', { nome: c.nome }), onclick: () => run(() => api.cambia(c.id, { sposta: 'su' })) }, '↑'),
        el('button', { type: 'button', class: 'icon-btn', title: tr('w-giu'), 'aria-label': tr('w-sposta-giu', { nome: c.nome }), onclick: () => run(() => api.cambia(c.id, { sposta: 'giu' })) }, '↓'),
        el('button', { type: 'button', class: 'btn-small', onclick: rinomina }, tr('w-rinomina')),
        sposta,
      );
      azioni.append(el('button', { type: 'button', class: 'btn-small danger', onclick: async () => {
        const figlie = righe.filter(({ c: x }) => dentro.has(x.id)).length - 1;
        const msg = tr('cat-delete-confirm', { nome: c.nome, n: figlie });
        if (await confirmDialog(msg, tr('det-delete'))) run(() => api.elimina(c.id));
      } }, tr('det-delete')));
    }
    return el('li', { class: `cat-manage-row cat-${g}`, role: 'treeitem', style: `--depth: ${depth}`, 'data-cat': c.id },
      nome,
      el('span', { class: 'cat-kind meta' }, GENERI[g]),
      c.oggetti ? el('span', { class: 'count', title: tr('w-elementi-questa-categoria') }, String(c.oggetti)) : null,
      azioni);
  };

  const add = (e) => {
    e.preventDefault();
    const nome = nomeInput.value.trim();
    if (!nome) return nomeInput.focus();
    const t = tipoSel.value;
    run(async () => {
      await api.crea({ nome, genitore: genitoreSel.value || null, tipo: t });
      nomeInput.value = '';
    });
  };

  dialog('categories-dialog', tr('menu-categories'),
    el('p', { class: 'meta' }, tr('w-valgono-tutti-spazi-quelle-sistema')),
    el('form', { class: 'cat-new row', onsubmit: add }, nomeInput, el('span', { class: 'meta' }, 'dentro'), genitoreSel, tipoSel,
      el('button', { type: 'submit', class: 'btn-primary' }, tr('det-add'))),
    errorEl,
    tree);
  try {
    await load();
  } catch (e) {
    showError(e.message);
  }
  nomeInput.focus();
}
