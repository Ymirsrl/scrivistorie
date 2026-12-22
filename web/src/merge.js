// Confronto e unione a tre vie dei blocchi, per parole.
//
// Serve all'unione guidata dei conflitti (due persone cambiano lo stesso blocco) e ai
// suggerimenti accettati su un blocco cambiato nel frattempo. Si parte da tre versioni dello
// stesso blocco: la base (da cui entrambi sono partiti), la mia e la loro. Le parti cambiate
// da uno solo si uniscono da sole; quelle cambiate da entrambi in modo diverso sono conflitti
// da scegliere. Nessuna dipendenza dal DOM: si collauda con Node.

import { canonical, normalizeBlock, normalizeInline, segmentKind } from './model.js';

// --- parole -------------------------------------------------------------------

/** Parole, spazi e segni di punteggiatura (ognuno a sé: "spento." sono due pezzi). */
const WORDS = /\s+|[\p{L}\p{N}_'’]+|[^\s\p{L}\p{N}_'’]/gu;

/**
 * Il contenuto inline diviso in parole e spazi, ognuno con i suoi segni (grassetto, …): un
 * riferimento `[[…]]` è una parola sola. `k` identifica i segni, `seg` serve a ricostruire.
 */
export function tokenize(content) {
  const out = [];
  for (const seg of content || []) {
    if (segmentKind(seg) === 'text') {
      const k = canonical(seg.marks || []);
      for (const t of seg.text.match(WORDS) || []) out.push({ t, k, seg: { text: t, ...(seg.marks?.length ? { marks: seg.marks } : {}) } });
    } else {
      out.push({ t: seg.anchor ?? '', k: `ref:${canonical(seg)}`, seg });
    }
  }
  return out;
}

/** Da parole a segmenti (quelle vicine con gli stessi segni si riuniscono). */
export function untokenize(tokens) {
  return normalizeInline(tokens.map((x) => x.seg));
}

const same = (x, y) => x.t === y.t && x.k === y.k;

/** Sottosequenza comune più lunga: coppie di indici allineati, o `null` se troppo grande. */
export function lcs(a, b, eq = same) {
  const n = a.length;
  const m = b.length;
  if (n * m > 4_000_000) return null;
  const t = new Uint32Array((n + 1) * (m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      t[i * (m + 1) + j] = eq(a[i], b[j]) ? t[(i + 1) * (m + 1) + j + 1] + 1 : Math.max(t[(i + 1) * (m + 1) + j], t[i * (m + 1) + j + 1]);
    }
  }
  const out = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (eq(a[i], b[j])) {
      out.push([i, j]);
      i++;
      j++;
    } else if (t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1]) i++;
    else j++;
  }
  return out;
}

/** Confronto per parole tra due testi: segmenti `{op: 'eq'|'ins'|'del', text}`. */
export function wordDiff(oldText, newText) {
  const a = (oldText || '').match(WORDS) || [];
  const b = (newText || '').match(WORDS) || [];
  const out = [];
  const push = (op, text) => {
    if (!text) return;
    const last = out[out.length - 1];
    if (last && last.op === op) last.text += text;
    else out.push({ op, text });
  };
  const pairs = lcs(a, b, (x, y) => x === y);
  if (!pairs) {
    push('del', oldText);
    push('ins', newText);
    return out;
  }
  let i = 0;
  let j = 0;
  for (const [pi, pj] of pairs) {
    a.slice(i, pi).forEach((t) => push('del', t));
    b.slice(j, pj).forEach((t) => push('ins', t));
    push('eq', a[pi]);
    i = pi + 1;
    j = pj + 1;
  }
  a.slice(i).forEach((t) => push('del', t));
  b.slice(j).forEach((t) => push('ins', t));
  return out;
}

// --- unione a tre vie -----------------------------------------------------------

const eqTokens = (x, y) => x.length === y.length && x.every((t, i) => same(t, y[i]));

/**
 * Unione a tre vie di sequenze di parole. Restituisce i pezzi: `{ok: parole}` (uniti da soli)
 * o `{conflict: {base, mine, theirs}}` (cambiati da entrambi in modo diverso).
 */
export function merge3(base, mine, theirs) {
  const pa = lcs(base, mine);
  const pb = lcs(base, theirs);
  if (!pa || !pb) {
    if (eqTokens(mine, base)) return [{ ok: theirs }];
    if (eqTokens(theirs, base)) return [{ ok: mine }];
    return [{ conflict: { base, mine, theirs } }];
  }
  const ma = new Map(pa);
  const mb = new Map(pb);
  const chunks = [];
  const pushOk = (tokens) => {
    if (!tokens.length) return;
    const last = chunks[chunks.length - 1];
    if (last && last.ok) last.ok = last.ok.concat(tokens);
    else chunks.push({ ok: tokens.slice() });
  };
  let i = 0;
  let a = 0;
  let b = 0;
  const gap = (k, ak, bk) => {
    const o = base.slice(i, k);
    const x = mine.slice(a, ak);
    const y = theirs.slice(b, bk);
    if (eqTokens(x, o)) pushOk(y);
    else if (eqTokens(y, o)) pushOk(x);
    else if (eqTokens(x, y)) pushOk(x);
    else chunks.push({ conflict: { base: o, mine: x, theirs: y } });
  };
  for (let k = 0; k < base.length; k++) {
    // Una parola della base rimasta al suo posto in entrambe le versioni: un punto fermo.
    if (!ma.has(k) || !mb.has(k) || ma.get(k) < a || mb.get(k) < b) continue;
    gap(k, ma.get(k), mb.get(k));
    pushOk([base[k]]);
    i = k + 1;
    a = ma.get(k) + 1;
    b = mb.get(k) + 1;
  }
  gap(base.length, mine.length, theirs.length);
  return chunks;
}

/** Il blocco senza il contenuto inline: tipo e attributi (livello del titolo, …). */
function shell(b) {
  if (!b) return null;
  const { content, ...rest } = b;
  return canonical(rest);
}

/** I blocchi con un contenuto inline si uniscono per parole; gli altri per intero. */
const hasInline = (b) => b && Array.isArray(b.content) && (b.type === 'paragraph' || b.type === 'heading');

/**
 * Prepara l'unione di un blocco. `theirs = null`: l'altro lo ha eliminato. Risultato:
 * - `{ kind: 'clean', block }`: unito da solo (`block` null = eliminato da entrambi o accettata l'eliminazione);
 * - `{ kind: 'words', chunks, mine, theirs }`: conflitti per parole, da scegliere pezzo per pezzo;
 * - `{ kind: 'whole', mine, theirs, reason }`: da scegliere per intero (`deleted`, `structure`).
 */
export function planBlock(base, mine, theirs) {
  const n = (b) => (b ? normalizeBlock(b) : null);
  [base, mine, theirs] = [n(base), n(mine), n(theirs)];
  const c = (b) => (b ? canonical(b) : 'null');
  if (c(mine) === c(theirs)) return { kind: 'clean', block: mine };
  if (base && c(mine) === c(base)) return { kind: 'clean', block: theirs };
  if (base && c(theirs) === c(base)) return { kind: 'clean', block: mine };
  if (!theirs || !mine) return { kind: 'whole', mine, theirs, reason: 'deleted' };
  if (!base || !hasInline(base) || !hasInline(mine) || !hasInline(theirs)) return { kind: 'whole', mine, theirs, reason: 'structure' };
  // Tipo o attributi cambiati da una parte sola: si prendono quelli.
  let frame;
  if (shell(mine) === shell(theirs) || shell(theirs) === shell(base)) frame = mine;
  else if (shell(mine) === shell(base)) frame = theirs;
  else return { kind: 'whole', mine, theirs, reason: 'structure' };
  const chunks = merge3(tokenize(base.content), tokenize(mine.content), tokenize(theirs.content));
  const build = (tokens) => normalizeBlock({ ...frame, id: mine.id, content: untokenize(tokens) });
  if (chunks.every((x) => x.ok)) return { kind: 'clean', block: build(chunks.flatMap((x) => x.ok)) };
  return { kind: 'words', chunks, mine, theirs, build };
}

/**
 * Il blocco unito secondo le scelte: per `words`, una scelta per conflitto (`mine`, `theirs`
 * o `both`, nell'ordine); per `whole`, `mine` o `theirs`. Restituisce il blocco o `null`.
 */
export function resolveBlock(plan, choices) {
  if (plan.kind === 'clean') return plan.block;
  if (plan.kind === 'whole') return (choices[0] || 'mine') === 'theirs' ? plan.theirs : plan.mine;
  let ci = 0;
  const tokens = [];
  for (const ch of plan.chunks) {
    if (ch.ok) {
      tokens.push(...ch.ok);
      continue;
    }
    const pick = choices[ci++] || 'mine';
    if (pick === 'theirs') tokens.push(...ch.conflict.theirs);
    else if (pick === 'both') {
      // Le due versioni una dopo l'altra, separate da uno spazio se servirebbe.
      const { mine, theirs } = ch.conflict;
      const glue = mine.length && theirs.length && !/\s$/.test(mine[mine.length - 1].t) && !/^\s/.test(theirs[0].t);
      const space = glue ? [{ t: ' ', k: mine[mine.length - 1].k, seg: { ...mine[mine.length - 1].seg, text: ' ' } }] : [];
      tokens.push(...mine, ...space, ...theirs);
    }
    else tokens.push(...ch.conflict.mine);
  }
  return plan.build(tokens);
}

/** Quanti conflitti da scegliere ha un piano. */
export function conflictCount(plan) {
  if (plan.kind === 'clean') return 0;
  if (plan.kind === 'whole') return 1;
  return plan.chunks.filter((c) => c.conflict).length;
}

/** Il testo in chiaro di un blocco (le voci di lista, una per riga). */
export function blockText(b) {
  if (!b) return '';
  const inline = (c) => (c || []).map((s) => s.text ?? s.anchor ?? '').join('');
  if (Array.isArray(b.content)) return inline(b.content);
  if (b.type === 'list') return (b.items || []).map((it) => inline(it.content) + (it.children?.length ? `\n${it.children.map(blockText).join('\n')}` : '')).join('\n');
  if (b.type === 'quote') return (b.children || []).map(blockText).join('\n');
  if (b.type === 'image') return inline(b.caption);
  return '';
}

/** Testo delle parole di un pezzo. */
export const tokensText = (tokens) => tokens.map((x) => x.t).join('');

// --- ribasamento di un testo intero ------------------------------------------------

/**
 * Porta le mie modifiche (`mine`, partite da `base`) sopra la versione salvata (`theirs`),
 * blocco per blocco. Restituisce i piani per id e l'ordine: quello salvato, con i miei blocchi
 * nuovi dopo il blocco che li precede nel mio testo. I miei spostamenti di blocchi non si
 * portano (vale l'ordine salvato).
 */
export function rebase(base, mine, theirs) {
  const byId = (list) => new Map((list || []).map((b) => [b.id, b]));
  const B = byId(base);
  const M = byId(mine);
  const T = byId(theirs);
  const plans = new Map();
  const ids = new Set([...B.keys(), ...M.keys(), ...T.keys()]);
  for (const id of ids) {
    const [b, m, t] = [B.get(id) || null, M.get(id) || null, T.get(id) || null];
    if (!b && !t) plans.set(id, { kind: 'clean', block: m }); // nuovo mio
    else if (!b && !m) plans.set(id, { kind: 'clean', block: t }); // nuovo loro
    else if (!b) plans.set(id, planBlock(t, m, t)); // nuovo da entrambi (raro): vale il mio
    else plans.set(id, planBlock(b, m, t));
  }
  const order = (theirs || []).map((b) => b.id);
  const mineOrder = (mine || []).map((b) => b.id);
  mineOrder.forEach((id, i) => {
    if (order.includes(id)) return;
    let at = 0;
    for (let j = i - 1; j >= 0; j--) {
      const k = order.indexOf(mineOrder[j]);
      if (k >= 0) {
        at = k + 1;
        break;
      }
    }
    order.splice(at, 0, id);
  });
  return { plans, order };
}

/** Quanti conflitti da scegliere ha un ribasamento. */
export function rebaseConflicts(r) {
  return [...r.plans.values()].reduce((n, p) => n + conflictCount(p), 0);
}

/** Il testo unito: `choices` per id di blocco (vedi `resolveBlock`). */
export function applyRebase(r, choices = {}) {
  return r.order.map((id) => resolveBlock(r.plans.get(id), choices[id] || [])).filter(Boolean);
}
