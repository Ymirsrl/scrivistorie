// L'unione guidata: mostra i blocchi cambiati sia da me sia altrove, con le scelte da fare.
// I blocchi cambiati da una parte sola sono già uniti e non compaiono.

import { el, dialog } from './people.js';
import { applyRebase, blockText, conflictCount, rebaseConflicts, tokensText } from './merge.js';
import { t } from './i18n.js';

const quote = (s) => (s && s.trim() ? `«${s.trim()}»` : t('w-niente'));

/**
 * Apre il dialogo per il ribasamento `r` (vedi `rebase` in merge.js). `onApply(blocks)` riceve
 * il testo unito. `labels` dice come chiamare le due parti (di default: le tue modifiche e
 * la versione salvata).
 */
export function openMergeDialog(r, { title, onApply, labels = {} }) {
  const mineLabel = labels.mine || t('w-tua');
  const theirsLabel = labels.theirs || t('w-salvata');
  const choices = {};
  const sections = [];
  let auto = 0;
  for (const id of r.order) {
    const plan = r.plans.get(id);
    const n = conflictCount(plan);
    if (!n) {
      auto += 1;
      continue;
    }
    choices[id] = Array(n).fill(plan.kind === 'whole' ? 'mine' : 'mine');
    sections.push(renderPlan(id, plan, choices, mineLabel, theirsLabel));
  }
  const total = rebaseConflicts(r);
  const apply = el('button', { type: 'button', class: 'btn-primary', 'data-merge-apply': '' }, t('w-applica-unione'));
  const d = dialog('merge-dialog', t('w-unisci-modifiche', { v0: title ? ` — «${title}»` : '' }),
    el('p', { class: 'meta' },
      t('merge-intro', { n: total }) + ' ' +
      (auto ? t('w-resto-modifiche-tue-altrui-gia') : '')),
    el('div', { class: 'merge-list' }, sections),
    el('div', { class: 'merge-actions' },
      apply,
      el('button', { type: 'button', class: 'btn-small', onclick: () => d.close() }, t('menu-undo')),
    ),
  );
  d.classList.add('merge-dialog');
  apply.addEventListener('click', () => {
    const blocks = applyRebase(r, choices);
    d.close();
    onApply(blocks);
  });
  return d;
}

function choiceButtons(current, options, onPick) {
  const group = el('span', { class: 'merge-choice', role: 'radiogroup' });
  const render = () => {
    group.replaceChildren(
      ...options.map(([value, label]) =>
        el('button', {
          type: 'button',
          role: 'radio',
          'aria-checked': String(current() === value),
          class: current() === value ? 'active' : '',
          'data-choice': value,
          onclick: () => {
            onPick(value);
            render();
          },
        }, label),
      ),
    );
  };
  render();
  return group;
}

function renderPlan(id, plan, choices, mineLabel, theirsLabel) {
  const box = el('section', { class: 'merge-block', 'data-block': id });
  if (plan.kind === 'whole') {
    const msg = plan.reason === 'deleted'
      ? plan.theirs
        ? t('w-hai-eliminato-questo-blocco-ma')
        : t('w-hai-modificato-questo-blocco-ma')
      : t('w-blocco-cambiato-modo-diverso-entrambe');
    const mineText = plan.mine ? blockText(plan.mine) : '(eliminato)';
    const theirsText = plan.theirs ? blockText(plan.theirs) : '(eliminato)';
    box.append(
      el('p', { class: 'meta' }, msg),
      el('div', { class: 'merge-whole' },
        el('div', {}, el('strong', {}, mineLabel), el('p', {}, mineText)),
        el('div', {}, el('strong', {}, theirsLabel), el('p', {}, theirsText)),
      ),
      choiceButtons(() => choices[id][0], [['mine', t('w-tieni', { v0: mineLabel.toLowerCase() })], ['theirs', t('w-tieni', { v0: theirsLabel.toLowerCase() })]], (v) => { choices[id][0] = v; }),
    );
    return box;
  }
  // Conflitti per parole: il testo con i punti da scegliere in mezzo.
  const para = el('p', { class: 'merge-text' });
  let ci = 0;
  for (const ch of plan.chunks) {
    if (ch.ok) {
      para.append(tokensText(ch.ok));
      continue;
    }
    const k = ci++;
    const { mine, theirs } = ch.conflict;
    para.append(choiceButtons(() => choices[id][k], [
      ['mine', `${mineLabel}: ${quote(tokensText(mine))}`],
      ['theirs', `${theirsLabel}: ${quote(tokensText(theirs))}`],
      ['both', t('w-tutte-due')],
    ], (v) => { choices[id][k] = v; }));
  }
  box.append(para);
  return box;
}
