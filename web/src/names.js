// Confronto tra la ricerca del menu `[[` e i nomi degli oggetti (titolo e alias).

import { t } from './i18n.js';

/** Minuscole e senza accenti, per confrontare la ricerca con titoli e alias. */
export function fold(s) {
  return (s || '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase().trim();
}

/** `true` se ogni parola della ricerca è l'inizio di una parola di `name`. */
export function matchesName(name, query) {
  const words = fold(name).split(/[\s'’.-]+/).filter(Boolean);
  const q = fold(query).split(/\s+/).filter(Boolean);
  return q.length > 0 && q.every((p) => words.some((w) => w.startsWith(p)));
}

/**
 * Voci del menu per i risultati di una ricerca. Ogni oggetto dà la voce con il suo titolo
 * (se il titolo corrisponde alla ricerca, o se nessun alias corrisponde), più una voce per
 * ogni alias che corrisponde: scegliendola, il testo del riferimento è l'alias.
 */
export function menuItems(found, query) {
  const items = [];
  for (const o of found) {
    const aliases = (o.aliases || []).filter((a) => matchesName(a, query));
    const title = o.title || t('untitled');
    if (matchesName(title, query) || !aliases.length) {
      items.push({ kind: 'existing', id: o.id, label: title, anchor: o.title || '', typeLabel: o.type || '' });
    }
    for (const a of aliases) {
      items.push({ kind: 'existing', id: o.id, label: a, anchor: a, typeLabel: `→ ${title}` });
    }
  }
  return items;
}
