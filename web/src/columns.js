// Colonne laterali ridimensionabili: una maniglia sul bordo interno di ciascuna colonna.
// Trascinandola cambia la larghezza (ricordata nel browser); un doppio clic la riporta a
// quella iniziale. La colonna centrale non scende sotto CENTER_MIN pixel.

import { t } from './i18n.js';

const KEY = 'cs-columns';
const DEFAULTS = { left: 260, right: 300 };
const MIN = { left: 160, right: 220 };
const MAX = 700;
const CENTER_MIN = 320;

function load() {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || 'null');
    return { ...DEFAULTS, ...(v && typeof v === 'object' ? v : {}) };
  } catch (_) {
    return { ...DEFAULTS };
  }
}

function save(widths) {
  try {
    localStorage.setItem(KEY, JSON.stringify(widths));
  } catch (_) {
    /* archiviazione non disponibile: le larghezze valgono solo per questa sessione */
  }
}

/** Sotto questa larghezza le colonne laterali sono cassetti (come in app.css). */
const NARROW = '(max-width: 900px)';

/** Mostra o nasconde una colonna; sugli schermi stretti apre o chiude il suo cassetto. */
export function toggleColumn(side, columns = document.querySelector('.columns')) {
  if (!window.matchMedia(NARROW).matches) return columns.classList.toggle(`hide-${side}`);
  columns.classList.remove(side === 'left' ? 'show-right' : 'show-left');
  return columns.classList.toggle(`show-${side}`);
}

/** Sugli schermi stretti apre un cassetto; altrimenti non fa nulla. */
export function openDrawer(side) {
  const columns = document.querySelector('.columns');
  if (columns && window.matchMedia(NARROW).matches) {
    closeDrawers(columns);
    columns.classList.add(`show-${side}`);
  }
}

/** Chiude i cassetti (aprendo un elemento, o toccando il testo). */
export function closeDrawers(columns = document.querySelector('.columns')) {
  columns?.classList.remove('show-left', 'show-right');
}

export function setupColumns(columns = document.querySelector('.columns')) {
  if (!columns) return null;
  columns.querySelector('.col-center')?.addEventListener('pointerdown', () => closeDrawers(columns));
  const widths = load();
  const other = (side) => (side === 'left' ? 'right' : 'left');
  const hidden = (side) => columns.classList.contains(`hide-${side}`);
  const clamp = (side, w) => {
    const room = columns.clientWidth - CENTER_MIN - (hidden(other(side)) ? 0 : widths[other(side)]);
    return Math.round(Math.max(MIN[side], Math.min(w, MAX, Math.max(room, MIN[side]))));
  };
  const apply = () => {
    columns.style.setProperty('--left-w', `${widths.left}px`);
    columns.style.setProperty('--right-w', `${widths.right}px`);
  };

  for (const side of ['left', 'right']) {
    const handle = document.createElement('div');
    handle.className = `col-resizer col-resizer-${side}`;
    handle.dataset.side = side;
    handle.title = t('w-trascina-ridimensionare-doppio-clic-larghezza');
    handle.addEventListener('mousedown', (e) => {
      if (e.button !== 0) return;
      e.preventDefault();
      const start = e.clientX;
      const startW = widths[side];
      document.body.classList.add('resizing-columns');
      const move = (ev) => {
        const delta = ev.clientX - start;
        widths[side] = clamp(side, startW + (side === 'left' ? delta : -delta));
        apply();
      };
      const up = () => {
        document.removeEventListener('mousemove', move);
        document.removeEventListener('mouseup', up);
        document.body.classList.remove('resizing-columns');
        save(widths);
      };
      document.addEventListener('mousemove', move);
      document.addEventListener('mouseup', up);
    });
    handle.addEventListener('dblclick', () => {
      widths[side] = DEFAULTS[side];
      apply();
      save(widths);
    });
    columns.append(handle);
  }
  apply();
  return widths;
}
