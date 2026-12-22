// Cronologia e versioni di un documento (vedi docs/revisione.md).
//
// Il dialogo elenca le versioni salvate a mano e le revisioni automatiche (nate da modifiche
// sostanziali, o una al giorno). Per ognuna si confronta con il testo attuale o si legge
// com'era; il ripristino sostituisce solo il testo, dopo averlo confrontato, e il testo di
// prima resta nella cronologia. "Salva una versione…" fissa il testo attuale con un nome.

import { el, dialog } from './people.js';
import { t, uiLang } from './i18n.js';

const KIND_LABEL = {
  start: t('w-testo-iniziale'),
  auto: t('w-modifiche'),
  daily: t('w-modifiche-giorno'),
  version: t('w-versione'),
  restore: t('w-prima-ripristino'),
  external: t('w-modifica-esterna'),
};

function day(at) {
  return new Date(at).toLocaleDateString(uiLang(), { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
}

function time(at) {
  return new Date(at).toLocaleTimeString(uiLang(), { hour: '2-digit', minute: '2-digit' });
}

function people(rev) {
  return (rev.people || []).map((p) => p.name).join(', ');
}

/** Il nome di una revisione nell'elenco. */
export function revisionLabel(rev) {
  return rev.kind === 'version' ? `★ ${rev.name}` : KIND_LABEL[rev.kind] || rev.kind;
}

/** Disegna un confronto: i blocchi uguali si riassumono, se `onlyChanges`. */
export function renderDiff(diff, { onlyChanges = true } = {}) {
  const out = el('div', { class: 'history-diff' });
  let equal = 0;
  const flushEqual = () => {
    if (equal) out.append(el('p', { class: 'history-equal' }, equal === 1 ? t('w-1-blocco-uguale') : t('w-blocchi-uguali', { equal })));
    equal = 0;
  };
  for (const b of diff.blocks) {
    if (onlyChanges && b.status === 'equal') {
      equal += 1;
      continue;
    }
    flushEqual();
    const tag = b.kind === 'heading' ? `h${Math.min(6, (b.level || 1) + 2)}` : 'p';
    const node = el(tag, { class: `history-block history-${b.status}`, 'data-status': b.status });
    for (const s of b.segments) {
      if (s.op === 'eq') node.append(s.text);
      else node.append(el(s.op === 'ins' ? 'ins' : 'del', {}, s.text));
    }
    if (b.status === 'moved') node.append(el('span', { class: 'history-tag' }, 'spostato'));
    out.append(node);
  }
  flushEqual();
  if (!diff.blocks.some((b) => b.status !== 'equal')) {
    out.replaceChildren(el('p', { class: 'meta' }, t('w-nessuna-differenza-testo-attuale')));
  }
  return out;
}

/** Il testo di una revisione, in sola lettura. */
function renderText(object) {
  const out = el('div', { class: 'history-text' });
  const walk = (blocks) => {
    for (const b of blocks || []) {
      const text = (b.content || []).map((s) => s.text ?? s.anchor ?? '').join('');
      if (b.type === 'heading') out.append(el(`h${Math.min(6, (b.level || 1) + 2)}`, {}, text));
      else if (b.type === 'list') for (const it of b.items || []) out.append(el('p', { class: 'history-item' }, '• ', (it.content || []).map((s) => s.text ?? s.anchor ?? '').join('')));
      else if (b.type === 'quote') walk(b.children);
      else if (b.type === 'scene_break') out.append(el('p', { class: 'history-break' }, '* * *'));
      else if (b.type === 'image') out.append(el('p', { class: 'meta' }, `[immagine${b.caption?.length ? `: ${b.caption.map((s) => s.text).join('')}` : ''}]`));
      else if (b.type === 'table') {
        const cellText = (c) => (c.content || []).map((s) => s.text ?? s.anchor ?? '').join('');
        out.append(el('table', { class: 'history-table' },
          ...(b.rows || []).map((r, i) => el('tr', {}, ...r.map((c) => el(b.header && i === 0 ? 'th' : 'td', {}, cellText(c)))))));
      } else out.append(el('p', {}, text));
    }
  };
  walk(object.body);
  return out;
}

/** Il modulo "Salva una versione": nome e nota. `onSaved(rev)` dopo il salvataggio. */
function versionForm(api, id, onSaved) {
  const name = el('input', { name: 'name', placeholder: t('w-esempio-prima-stesura'), required: true, autocomplete: 'off' });
  const note = el('input', { name: 'note', placeholder: t('w-nota-facoltativa'), autocomplete: 'off' });
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const form = el('form', { class: 'history-version-form' },
    el('label', {}, t('w-nome-versione'), name),
    el('label', {}, t('w-nota'), note),
    err,
    el('div', { class: 'row' }, el('button', { class: 'btn-primary', type: 'submit' }, t('w-salva-versione-2'))),
  );
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    try {
      const rev = await api.saveVersion(id, name.value, note.value);
      onSaved(rev);
    } catch (x) {
      err.textContent = x.message;
      err.hidden = false;
    }
  });
  return { form, focus: () => name.focus() };
}

/** Solo "Salva una versione…", senza il resto della cronologia (menu File, menu ⋮). */
export async function openSaveVersionDialog(app, space, id, title) {
  await app.sessions.get(id)?.settle();
  const { form, focus } = versionForm(app.apiFor(space), id, (rev) => {
    d.close();
    app.toast(t('w-versione-salvata-trovi-cronologia-versioni', { name: rev.name }));
  });
  const d = dialog('version-dialog', t('w-salva-versione-3', { title }),
    el('p', { class: 'meta' }, t('w-testo-adesso-resta-conservato-questo')),
    form,
  );
  focus();
}

/** Il dialogo della cronologia di un documento. */
export async function openHistoryDialog(app, space, id, title) {
  const api = app.apiFor(space);
  const session = app.sessions.get(id);
  await session?.settle(); // il testo attuale sul server è quello dell'editor
  const list = el('ul', { class: 'history-list', role: 'listbox' });
  const pane = el('div', { class: 'history-pane' },
    el('p', { class: 'meta' }, t('w-scegli-versione-sinistra-confrontarla-testo')),
  );
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const showErr = (m) => {
    err.textContent = m || '';
    err.hidden = !m;
  };
  let revisions = [];
  let threshold = 0;
  let device = null;
  let selected = null;

  const load = async () => {
    const data = await api.history(id);
    revisions = data.revisions;
    threshold = data.threshold;
    device = data.dispositivo || null;
    renderList();
  };

  const renderList = () => {
    list.replaceChildren();
    list.append(el('li', { class: 'history-now' }, el('strong', {}, t('w-testo-attuale-2')),
      el('span', { class: 'meta' }, t('w-nasce-revisione-quando-cambiano-almeno', { threshold }))));
    // Le versioni con nome in alto, poi tutte per giorno.
    const named = revisions.filter((r) => r.kind === 'version');
    if (named.length) {
      list.append(el('li', { class: 'history-day' }, t('w-versioni-salvate')));
      for (const r of named) list.append(item(r, true));
    }
    let lastDay = '';
    for (const r of revisions) {
      const d = day(r.at);
      if (d !== lastDay) {
        list.append(el('li', { class: 'history-day' }, d));
        lastDay = d;
      }
      list.append(item(r, false));
    }
    if (!revisions.length) {
      list.append(el('li', { class: 'meta history-empty' }, t('w-ancora-nessuna-versione-revisioni-nascono')));
    }
  };

  const item = (r, inNamed) => {
    // Una revisione nata su un altro computer (cronologia sincronizzata) dice da quale.
    const who = r.da && r.da !== device ? t('w-testo-4', { da: r.da }) : people(r);
    // Arrivata da un altro computer: firmata davvero da chi l'ha scritta? (`firme.rs`)
    const signed = r.firma ? (r.firma.verificata ? t('w-firmata', { nome: r.firma.nome }) : t('w-firma-non-verificata')) : '';
    const meta = [inNamed ? `${day(r.at)}, ${time(r.at)}` : time(r.at), who, signed, r.changed ? t('w-parole-cambiate', { changed: r.changed }) : '', t('w-parole', { words: r.words })]
      .filter(Boolean)
      .join(' · ');
    const li = el('li', {
      class: `history-item-row${r.kind === 'version' ? ' history-named' : ''}${selected === r.rev ? ' selected' : ''}`,
      role: 'option',
      tabindex: 0,
      'data-rev': r.rev,
      onclick: () => select(r),
      onkeydown: (e) => {
        if (e.key === 'Enter') select(r);
      },
    },
      el('span', { class: 'history-label' }, revisionLabel(r)),
      r.note ? el('span', { class: 'history-note' }, r.note) : null,
      el('span', { class: 'meta' }, meta),
    );
    return li;
  };

  const select = async (r, mode = 'diff') => {
    selected = r.rev;
    for (const li of list.querySelectorAll('[data-rev]')) li.classList.toggle('selected', li.dataset.rev === r.rev);
    showErr('');
    pane.replaceChildren(el('p', { class: 'meta' }, t('w-carico')));
    try {
      const onlyChanges = pane.dataset.all !== '1';
      const content = mode === 'diff' ? renderDiff(await api.diff(id, r.rev), { onlyChanges }) : renderText((await api.revision(id, r.rev)).object);
      const tabs = el('div', { class: 'history-tabs', role: 'tablist' },
        el('button', { type: 'button', class: mode === 'diff' ? 'active' : '', 'aria-selected': String(mode === 'diff'), onclick: () => select(r, 'diff') }, t('w-confronta-testo-attuale')),
        el('button', { type: 'button', class: mode === 'text' ? 'active' : '', 'aria-selected': String(mode === 'text'), onclick: () => select(r, 'text') }, t('w-leggi-questa-versione')),
      );
      const toggle = mode === 'diff'
        ? el('label', { class: 'check history-all' },
            el('input', { type: 'checkbox', checked: !onlyChanges, onchange: (e) => { pane.dataset.all = e.target.checked ? '1' : ''; select(r, 'diff'); } }),
            (' ' + t('w-mostra-anche-blocchi-uguali')))
        : null;
      // Ripristinare cambia il testo: lo fa l'autore, non l'editor che propone.
      const s = app.sessions.get(id);
      const owner = s ? s.canEditText : app.roleOf(space) === 'proprietario';
      const restore = owner ? el('button', { type: 'button', class: 'btn-small', 'data-restore': r.rev }, t('w-ripristina-questo-testo')) : null;
      restore?.addEventListener('click', () => confirmRestore(r, restore));
      const exportBtn = el('button', {
        type: 'button',
        class: 'btn-small',
        'data-export-rev': r.rev,
        onclick: () => app.openExportDialog({ dataset: { space, id, title, rev: r.rev, revLabel: revisionLabel(r) } }),
      }, t('det-export'));
      const named = r.kind === 'version'
        ? [
            el('button', { type: 'button', class: 'btn-small', 'data-rename-version': r.rev, onclick: (e) => renameForm(r, e.target) }, t('w-rinomina-2')),
            // Eliminare una versione è del proprietario dello spazio.
            app.roleOf(space) === 'proprietario'
              ? el('button', { type: 'button', class: 'btn-small danger', 'data-delete-version': r.rev, onclick: (e) => confirmDelete(r, e.target) }, t('w-elimina-versione'))
              : null,
          ]
        : [];
      pane.replaceChildren(
        el('div', { class: 'history-head' }, el('strong', {}, revisionLabel(r)), el('span', { class: 'meta' }, `${day(r.at)}, ${time(r.at)}${people(r) ? ` · ${people(r)}` : ''}`)),
        tabs,
        toggle,
        content,
        el('div', { class: 'history-actions' }, restore, exportBtn, ...named),
      );
    } catch (x) {
      pane.replaceChildren();
      showErr(x.message);
    }
  };

  const confirmRestore = (r, button) => {
    const box = el('div', { class: 'history-confirm', role: 'alertdialog' },
      el('p', {}, t('w-testo-attuale-sara-sostituito-questo')),
      el('div', { class: 'row' },
        el('button', {
          type: 'button',
          class: 'btn-primary',
          onclick: async () => {
            try {
              await api.restore(id, r.rev);
              await app.sessions.get(id)?.remoteChange();
              app.toast(t('w-testo-ripristinato-testo-prima-cronologia'));
              await load();
              pane.replaceChildren(el('p', { class: 'meta' }, t('w-testo-ripristinato')));
            } catch (x) {
              showErr(x.message);
            }
          },
        }, t('schema-restore')),
        el('button', { type: 'button', class: 'btn-small', onclick: () => box.remove() }, t('menu-undo')),
      ),
    );
    button.closest('.history-actions').append(box);
  };

  // Rinomina una versione con nome (nome e nota), nel riquadro delle azioni.
  const renameForm = (r, button) => {
    const box = button.closest('.history-actions');
    box.querySelector('.history-confirm')?.remove();
    const name = el('input', { name: 'name', value: r.name || '', required: true, autocomplete: 'off' });
    const note = el('input', { name: 'note', value: r.note || '', placeholder: t('w-nota-facoltativa'), autocomplete: 'off' });
    const form = el('form', { class: 'history-confirm history-rename' },
      el('label', {}, t('name'), name), el('label', {}, t('w-nota'), note),
      el('div', { class: 'row' }, el('button', { class: 'btn-primary', type: 'submit' }, t('w-salva')), el('button', { type: 'button', class: 'btn-small', onclick: () => form.remove() }, t('menu-undo'))));
    form.addEventListener('submit', async (e) => {
      e.preventDefault();
      try {
        const updated = await api.renameVersion(id, r.rev, name.value, note.value);
        await load();
        const again = revisions.find((x) => x.rev === updated.rev);
        if (again) select(again);
      } catch (x) {
        showErr(x.message);
      }
    });
    box.append(form);
    name.focus();
  };

  // Elimina una versione con nome (il proprietario dello spazio).
  const confirmDelete = (r, button) => {
    const box = button.closest('.history-actions');
    box.querySelector('.history-confirm')?.remove();
    const c = el('div', { class: 'history-confirm', role: 'alertdialog' },
      el('p', {}, t('w-versione-sparisce-dalla-cronologia-testo', { name: r.name })),
      el('div', { class: 'row' },
        el('button', {
          type: 'button',
          class: 'btn-primary',
          onclick: async () => {
            try {
              await api.deleteVersion(id, r.rev);
              app.toast(t('w-versione-eliminata-2', { name: r.name }));
              await load();
              pane.replaceChildren(el('p', { class: 'meta' }, t('w-versione-eliminata')));
            } catch (x) {
              showErr(x.message);
            }
          },
        }, t('det-delete')),
        el('button', { type: 'button', class: 'btn-small', onclick: () => c.remove() }, t('menu-undo'))));
    box.append(c);
  };

  const saveBox = el('div', { class: 'history-save', hidden: true });
  const saveButton = el('button', { type: 'button', class: 'btn-small', onclick: () => {
    saveBox.hidden = !saveBox.hidden;
    if (!saveBox.hidden) {
      const { form, focus } = versionForm(api, id, async (rev) => {
        saveBox.hidden = true;
        app.toast(t('w-versione-salvata', { name: rev.name }));
        await load();
      });
      saveBox.replaceChildren(form);
      focus();
    }
  } }, t('w-salva-versione'));

  try {
    await load();
  } catch (x) {
    app.toast(x.message, 'error');
    return;
  }
  const d = dialog('history-dialog', t('w-cronologia', { title }),
    el('div', { class: 'history-top' }, saveButton),
    saveBox,
    err,
    el('div', { class: 'history-body' }, list, pane),
  );
  d.classList.add('history-dialog');
}
