// Conversione tra il modello di Scrivistorie e il documento di ProseMirror,
// normalizzazione canonica (le stesse regole di `cs-model`) e calcolo delle
// operazioni da inviare al server. Nessuna dipendenza dal DOM: si collauda con Node.

import { uuidv7 } from './uuid.js';

// --- JSON canonico -----------------------------------------------------------

/** JSON con le chiavi ordinate, per confrontare due valori senza badare all'ordine. */
export function canonical(v) {
  if (Array.isArray(v)) return `[${v.map(canonical).join(',')}]`;
  if (v && typeof v === 'object') {
    return `{${Object.keys(v)
      .filter((k) => v[k] !== undefined)
      .sort()
      .map((k) => `${JSON.stringify(k)}:${canonical(v[k])}`)
      .join(',')}}`;
  }
  return JSON.stringify(v);
}

// --- segmenti inline ---------------------------------------------------------

const onlyKeys = (o, allowed) => Object.keys(o).every((k) => allowed.includes(k));

export function segmentKind(s) {
  if (s && typeof s === 'object') {
    if (typeof s.ref === 'string' && typeof s.anchor === 'string' && onlyKeys(s, ['ref', 'anchor', 'display'])) return 'ref';
    if (typeof s.text === 'string' && onlyKeys(s, ['text', 'marks'])) return 'text';
  }
  return 'other';
}

function markName(m) {
  if (typeof m === 'string') return m;
  if (m && typeof m === 'object' && typeof m.type === 'string') return m.type;
  return '';
}

function compareMarks(a, b) {
  const na = markName(a);
  const nb = markName(b);
  if (na !== nb) return na < nb ? -1 : 1;
  const ja = canonical(a);
  const jb = canonical(b);
  return ja < jb ? -1 : ja > jb ? 1 : 0;
}

function normMarks(marks) {
  const sorted = [...(marks || [])].sort(compareMarks);
  return sorted.filter((m, i) => i === 0 || canonical(m) !== canonical(sorted[i - 1]));
}

/** Regole di normalizzazione canonica del contenuto inline. */
export function normalizeInline(content) {
  const out = [];
  for (const seg of content || []) {
    const kind = segmentKind(seg);
    if (kind === 'text') {
      const text = seg.text.normalize('NFC');
      if (!text) continue;
      const marks = normMarks(seg.marks);
      const prev = out[out.length - 1];
      if (prev && segmentKind(prev) === 'text' && canonical(prev.marks || []) === canonical(marks)) {
        prev.text += text;
        continue;
      }
      out.push(marks.length ? { text, marks } : { text });
    } else if (kind === 'ref') {
      out.push({ ref: seg.ref, anchor: seg.anchor.normalize('NFC'), display: seg.display || 'static' });
    } else {
      out.push(seg);
    }
  }
  return out;
}

/** Normalizza un blocco e i suoi discendenti, nella forma in cui lo serializza il server. */
export function normalizeBlock(b) {
  switch (b.type) {
    case 'paragraph':
      return { id: b.id, type: 'paragraph', content: normalizeInline(b.content) };
    case 'heading':
      return { id: b.id, type: 'heading', level: b.level, content: normalizeInline(b.content) };
    case 'quote':
      return { id: b.id, type: 'quote', children: (b.children || []).map(normalizeBlock) };
    case 'list':
      return {
        id: b.id,
        type: 'list',
        ordered: !!b.ordered,
        items: (b.items || []).map((it) => {
          const item = { id: it.id, content: normalizeInline(it.content) };
          const children = (it.children || []).map(normalizeBlock);
          if (children.length) item.children = children;
          return item;
        }),
      };
    case 'scene_break':
      return { id: b.id, type: 'scene_break' };
    case 'image':
      return normalizeImage(b);
    case 'table': {
      const out = { id: b.id, type: 'table' };
      if (b.header) out.header = true;
      out.rows = (b.rows || []).map((r) => r.map((c) => ({ id: c.id, content: normalizeInline(c.content) })));
      return out;
    }
    default:
      return b;
  }
}

/** Campi facoltativi di un'immagine, nell'ordine di `cs-model`. */
const IMAGE_OPTIONAL = ['width', 'height', 'name', 'source'];

/** Immagine nella forma canonica: i campi vuoti o predefiniti non si scrivono. */
function normalizeImage(b) {
  const out = { id: b.id, type: 'image', src: b.src || '' };
  if (b.alt) out.alt = b.alt;
  const caption = normalizeInline(b.caption);
  if (caption.length) out.caption = caption;
  if (b.size && b.size !== 'medium') out.size = b.size;
  for (const k of IMAGE_OPTIONAL) {
    if (b[k] !== undefined && b[k] !== null && b[k] !== '') out[k] = b[k];
  }
  return out;
}

// --- modello → ProseMirror ---------------------------------------------------

const MARK_TO_PM = {
  strong: 'bold',
  em: 'italic',
  underline: 'underline',
  strike: 'strike',
  code: 'code',
  sup: 'superscript',
  sub: 'subscript',
  highlight: 'highlight',
};
const PM_TO_MARK = Object.fromEntries(Object.entries(MARK_TO_PM).map(([k, v]) => [v, k]));

// Segnalibri (segnalibri.js): `{type: 'segnalibro', id, colore, titolo?}`, come mark su un
// testo o come segmento a sé (un punto). Con altre chiavi restano «sconosciuti», intatti.
const BOOKMARK_KEYS = ['type', 'id', 'colore', 'titolo'];
function isBookmark(v) {
  return (
    !!v && typeof v === 'object' && v.type === 'segnalibro' && typeof v.id === 'string' && v.id !== '' &&
    typeof v.colore === 'string' && (v.titolo === undefined || typeof v.titolo === 'string') && onlyKeys(v, BOOKMARK_KEYS)
  );
}
const bookmarkAttrs = (v) => ({ id: v.id, color: v.colore, title: v.titolo || '' });
function bookmarkFromAttrs(a) {
  const out = { type: 'segnalibro', id: a.id, colore: a.color };
  if (a.title) out.titolo = a.title;
  return out;
}

function markToPM(m) {
  if (typeof m === 'string' && MARK_TO_PM[m]) return { type: MARK_TO_PM[m] };
  if (m && typeof m === 'object' && m.type === 'link' && typeof m.href === 'string' && Object.keys(m).length === 2) {
    return { type: 'link', attrs: { href: m.href } };
  }
  if (isBookmark(m)) return { type: 'bookmark', attrs: bookmarkAttrs(m) };
  return { type: 'unknownMark', attrs: { raw: JSON.stringify(m) } };
}

function inlineToPM(content) {
  const out = [];
  for (const seg of content || []) {
    const kind = segmentKind(seg);
    if (kind === 'text') {
      if (!seg.text) continue;
      const node = { type: 'text', text: seg.text };
      if (seg.marks && seg.marks.length) node.marks = seg.marks.map(markToPM);
      out.push(node);
    } else if (kind === 'ref') {
      out.push({ type: 'ref', attrs: { target: seg.ref, anchor: seg.anchor, display: seg.display || 'static' } });
    } else if (isBookmark(seg)) {
      out.push({ type: 'bookmarkPoint', attrs: bookmarkAttrs(seg) });
    } else {
      out.push({ type: 'unknownInline', attrs: { raw: JSON.stringify(seg) } });
    }
  }
  return out;
}

function withContent(node, content) {
  if (content.length) node.content = content;
  return node;
}

function blockToPM(b) {
  switch (b.type) {
    case 'paragraph':
      return withContent({ type: 'paragraph', attrs: { id: b.id } }, inlineToPM(b.content));
    case 'heading':
      return withContent({ type: 'heading', attrs: { id: b.id, level: b.level } }, inlineToPM(b.content));
    case 'quote': {
      const children = (b.children || []).map(blockToPM);
      return { type: 'blockquote', attrs: { id: b.id }, content: children.length ? children : [{ type: 'paragraph' }] };
    }
    case 'list':
      return {
        type: b.ordered ? 'orderedList' : 'bulletList',
        attrs: { id: b.id },
        content: (b.items || []).map((it) => ({
          type: 'listItem',
          attrs: { id: it.id },
          // Il primo paragrafo di una voce è il suo testo: non ha un id proprio.
          content: [withContent({ type: 'paragraph' }, inlineToPM(it.content)), ...(it.children || []).map(blockToPM)],
        })),
      };
    case 'scene_break':
      return { type: 'horizontalRule', attrs: { id: b.id } };
    case 'image': {
      const attrs = { id: b.id, src: b.src || '', alt: b.alt || '', size: b.size || 'medium' };
      for (const k of IMAGE_OPTIONAL) attrs[k] = b[k] ?? null;
      return withContent({ type: 'image', attrs }, inlineToPM(b.caption));
    }
    case 'table': {
      const rows = (b.rows || []).filter((r) => r.length);
      if (!rows.length) return { type: 'unknownBlock', attrs: { id: b.id, raw: JSON.stringify(b) } };
      return {
        type: 'table',
        attrs: { id: b.id },
        content: rows.map((r, i) => ({
          type: 'tableRow',
          content: r.map((c) => withContent({ type: b.header && i === 0 ? 'tableHeader' : 'tableCell', attrs: { id: c.id } }, inlineToPM(c.content))),
        })),
      };
    }
    default:
      return { type: 'unknownBlock', attrs: { id: b.id, raw: JSON.stringify(b) } };
  }
}

/** Documento ProseMirror (JSON) a partire dal corpo di un oggetto. */
export function toPM(blocks) {
  const content = (blocks || []).map(blockToPM);
  return { type: 'doc', content: content.length ? content : [{ type: 'paragraph' }] };
}

// --- ProseMirror → modello ---------------------------------------------------

function pmMarkToMark(m) {
  if (PM_TO_MARK[m.type]) return PM_TO_MARK[m.type];
  if (m.type === 'link') return { type: 'link', href: (m.attrs && m.attrs.href) || '' };
  if (m.type === 'unknownMark') return JSON.parse(m.attrs.raw);
  if (m.type === 'bookmark') return bookmarkFromAttrs(m.attrs);
  return null;
}

function inlineFromPM(content) {
  const out = [];
  for (const n of content || []) {
    if (n.type === 'text') {
      const marks = (n.marks || []).map(pmMarkToMark).filter((m) => m !== null);
      out.push(marks.length ? { text: n.text, marks } : { text: n.text });
    } else if (n.type === 'ref') {
      out.push({ ref: n.attrs.target, anchor: n.attrs.anchor, display: n.attrs.display || 'static' });
    } else if (n.type === 'unknownInline') {
      out.push(JSON.parse(n.attrs.raw));
    } else if (n.type === 'bookmarkPoint') {
      out.push(bookmarkFromAttrs(n.attrs));
    } else if (n.type === 'hardBreak') {
      out.push({ text: '\n' });
    }
  }
  return normalizeInline(out);
}

const idOf = (n) => (n.attrs && n.attrs.id) || uuidv7();

function blockFromPM(n) {
  switch (n.type) {
    case 'paragraph':
      return { id: idOf(n), type: 'paragraph', content: inlineFromPM(n.content) };
    case 'heading':
      return { id: idOf(n), type: 'heading', level: n.attrs.level, content: inlineFromPM(n.content) };
    case 'blockquote':
      return { id: idOf(n), type: 'quote', children: (n.content || []).map(blockFromPM).filter(Boolean) };
    case 'bulletList':
    case 'orderedList':
      return {
        id: idOf(n),
        type: 'list',
        ordered: n.type === 'orderedList',
        items: (n.content || []).map((li) => {
          const parts = li.content || [];
          const first = parts[0] && parts[0].type === 'paragraph' ? parts[0] : null;
          const rest = (first ? parts.slice(1) : parts).map(blockFromPM).filter(Boolean);
          const item = { id: idOf(li), content: first ? inlineFromPM(first.content) : [] };
          if (rest.length) item.children = rest;
          return item;
        }),
      };
    case 'horizontalRule':
      return { id: idOf(n), type: 'scene_break' };
    case 'image': {
      const a = n.attrs || {};
      const b = { id: idOf(n), type: 'image', src: a.src || '', alt: a.alt || '', caption: inlineFromPM(n.content), size: a.size };
      for (const k of IMAGE_OPTIONAL) b[k] = a[k];
      return normalizeImage(b);
    }
    case 'table': {
      const rows = (n.content || []).filter((r) => r.type === 'tableRow').map((r) => r.content || []);
      const header = rows.length > 0 && rows[0].length > 0 && rows[0].every((c) => c.type === 'tableHeader');
      return {
        id: idOf(n),
        type: 'table',
        header,
        rows: rows.map((r) => r.map((c) => ({ id: idOf(c), content: inlineFromPM(c.content) }))),
      };
    }
    case 'unknownBlock':
      return JSON.parse(n.attrs.raw);
    default:
      return null;
  }
}

/** Corpo di un oggetto a partire dal documento ProseMirror (JSON). */
export function fromPM(doc) {
  const blocks = (doc.content || []).map(blockFromPM).filter(Boolean).map(normalizeBlock);
  // L'editor tiene sempre un paragrafo in fondo dopo un'immagine, un titolo, un elenco o un
  // cambio di scena, per poter scrivere dopo: finché è vuoto non fa parte del testo. Così
  // aprire un documento non lo modifica.
  const last = blocks[blocks.length - 1];
  if (blocks.length > 1 && last.type === 'paragraph' && last.content.length === 0 && blocks[blocks.length - 2].type !== 'paragraph') {
    blocks.pop();
  }
  return blocks;
}

/**
 * Un documento con un solo paragrafo vuoto equivale a un corpo vuoto: l'editor
 * ha sempre almeno un paragrafo, il file no.
 */
export function isEmptyBody(blocks) {
  return blocks.length === 0 || (blocks.length === 1 && blocks[0].type === 'paragraph' && blocks[0].content.length === 0);
}

// --- operazioni ----------------------------------------------------------------

/**
 * Operazioni che portano il corpo da `before` (l'ultima versione confermata dal
 * server, con i suoi `hashes`) a `after` (il contenuto dell'editor).
 * L'ordine è quello in cui il server le applica: eliminazioni, modifiche, poi
 * inserimenti e spostamenti simulando la lista.
 */
export function diffOps(before, after, hashes) {
  const old = new Map(before.map((b) => [b.id, b]));
  const next = after.map(normalizeBlock);
  const nextIds = new Set(next.map((b) => b.id));
  const ops = [];

  for (const b of before) {
    if (!nextIds.has(b.id)) ops.push({ op: 'delete_block', id: b.id, base: hashes[b.id] });
  }
  for (const b of next) {
    const prev = old.get(b.id);
    if (prev && canonical(normalizeBlock(prev)) !== canonical(b)) {
      ops.push({ op: 'update_block', id: b.id, base: hashes[b.id], block: b });
    }
  }
  const order = before.map((b) => b.id).filter((id) => nextIds.has(id));
  let prevId = null;
  for (const b of next) {
    const at = prevId === null ? 0 : order.indexOf(prevId) + 1;
    if (!old.has(b.id)) {
      ops.push({ op: 'insert_block', after: prevId, block: b });
      order.splice(at, 0, b.id);
    } else if (order[at] !== b.id) {
      ops.push({ op: 'move_block', id: b.id, after: prevId });
      order.splice(order.indexOf(b.id), 1);
      order.splice(prevId === null ? 0 : order.indexOf(prevId) + 1, 0, b.id);
    }
    prevId = b.id;
  }
  return ops;
}

/** Titolo da mostrare, con le stesse regole del server. */
export function titleOf(object) {
  for (const k of ['titolo', 'nome', 'title']) {
    const v = object && object.fields && object.fields[k];
    if (typeof v === 'string' && v.trim()) return v.trim();
  }
  for (const b of (object && object.body) || []) {
    const text = ((b.content || []).map((s) => s.text ?? s.anchor ?? '').join('')).trim();
    if (text) return text.slice(0, 80);
  }
  return '';
}

// --- ancoraggi dei commenti ----------------------------------------------------

/**
 * Offset di un punto dentro il contenuto inline di un blocco, in punti di codice
 * Unicode: il testo conta i suoi caratteri, un riferimento (o un altro atomo) vale 1.
 * `relPos` è la posizione relativa all'inizio del blocco, in unità ProseMirror (UTF-16).
 */
export function inlineOffset(blockNode, relPos) {
  let cps = 0;
  let pos = 0;
  blockNode.content.forEach((child) => {
    if (pos >= relPos) return;
    if (child.isText) cps += [...child.text.slice(0, relPos - pos)].length;
    else cps += 1; // un riferimento o un atomo vale 1
    pos += child.nodeSize;
  });
  return cps;
}

/** Lunghezza del contenuto inline di un blocco, nella stessa unità di `inlineOffset`. */
function inlineLen(blockNode) {
  let n = 0;
  blockNode.content.forEach((child) => {
    n += child.isText ? [...child.text].length : 1;
  });
  return n;
}

/**
 * Ancoraggio di un commento alla selezione attuale: `{ block, da, a, citazione }`.
 * `da`/`a` sono gli offset in punti di codice (il primo carattere è 0) dentro il
 * blocco di testo (paragrafo, titolo o didascalia di un'immagine) che contiene la selezione; se la selezione
 * non è dentro un blocco di testo (per esempio in una voce di elenco) il commento
 * va sull'intero blocco e `da`/`a` sono `null`. Restituisce `null` senza selezione.
 */
export function selectionAnchor(state) {
  const sel = state.selection;
  if (!sel || sel.empty) return null;
  const $from = state.doc.resolve(sel.from);
  const citazione = state.doc.textBetween(sel.from, sel.to, '\n', (leaf) => (leaf.attrs && leaf.attrs.anchor) || '');
  // Il blocco di testo (paragrafo o titolo) con id che contiene l'inizio della selezione.
  let block = null;
  let blockPos = 0;
  for (let d = $from.depth; d >= 0; d--) {
    const n = $from.node(d);
    if (['paragraph', 'heading', 'image', 'tableCell', 'tableHeader'].includes(n.type.name) && n.attrs && n.attrs.id) {
      block = n;
      blockPos = $from.before(d);
      break;
    }
  }
  if (!block) {
    // Per esempio dentro una voce di elenco: si ancora al blocco più vicino, senza intervallo.
    for (let d = $from.depth; d >= 0; d--) {
      const n = $from.node(d);
      if (n.attrs && n.attrs.id) {
        block = n;
        blockPos = $from.before(d);
        break;
      }
    }
    if (!block) return null;
    return { block: block.attrs.id, da: null, a: null, citazione };
  }
  const start = blockPos + 1; // inizio del contenuto del blocco
  const len = inlineLen(block);
  const da = Math.min(inlineOffset(block, sel.from - start), len);
  const a = Math.min(inlineOffset(block, sel.to - start), len);
  return { block: block.attrs.id, da, a, citazione };
}
