// L'AI nell'app (fase 11.1, vedi docs/ai-piano.md): la scheda «Dialogo», le impostazioni dei
// fornitori e l'elenco dei dialoghi di uno spazio.
//
// - Un dialogo è una scheda dei pannelli, come il grafo: `{kind: 'dialogo', space, id: 'dialogo:<id>', dialogo}`.
// - La risposta arriva a pezzi sul WebSocket (`{event: 'ai', seq, genere: 'pezzo'|'riga', …}`).
//   Gli eventi hanno un numero per dialogo: se ne manca uno, il dialogo si rilegge dal server.
// - Il testo del modello si mostra con un Markdown ridotto, costruito con nodi DOM: niente HTML
//   del modello entra nella pagina.

import { request } from './api.js';
import { el, dialog, PER_INDIRIZZI } from './people.js';
import { t as tr } from './i18n.js';

const base = (space) => `/api/spaces/${space}/ai`;

export const aiApi = {
  stato: () => request('GET', '/api/ai/stato'),
  config: () => request('GET', '/api/ai/config'),
  salvaConfig: (c) => request('PUT', '/api/ai/config', c),
  agenti: () => request('GET', '/api/ai/agenti'),
  salvaChiave: (id, chiave) => request('PUT', `/api/ai/fornitori/${encodeURIComponent(id)}/chiave`, { chiave }),
  togliChiave: (id) => request('DELETE', `/api/ai/fornitori/${encodeURIComponent(id)}/chiave`),
  modelli: (id, aggiorna) => request('GET', `/api/ai/fornitori/${encodeURIComponent(id)}/modelli${aggiorna ? '?aggiorna=true' : ''}`),
  provider: (id, modello) => request('GET', `/api/ai/fornitori/${encodeURIComponent(id)}/provider?modello=${encodeURIComponent(modello)}`),
  elenca: (space) => conConsenso(space, () => request('GET', `${base(space)}/dialoghi`)),
  crea: (space, body) => conConsenso(space, () => request('POST', `${base(space)}/dialoghi`, body || {})),
  leggi: (space, id) => conConsenso(space, () => request('GET', `${base(space)}/dialoghi/${id}`)),
  cambia: (space, id, body) => conConsenso(space, () => request('PATCH', `${base(space)}/dialoghi/${id}`, body)),
  elimina: (space, id) => conConsenso(space, () => request('DELETE', `${base(space)}/dialoghi/${id}`)),
  invia: (space, id, body) => conConsenso(space, () => request('POST', `${base(space)}/dialoghi/${id}/messaggi`, body)),
  ferma: (space, id) => request('POST', `${base(space)}/dialoghi/${id}/ferma`),
  stima: (space, body) => conConsenso(space, () => request('POST', `${base(space)}/stima`, body)),
  comandi: () => request('GET', '/api/ai/comandi'),
  azione: (space, body) => conConsenso(space, () => request('POST', `${base(space)}/azioni`, body)),
  consenso: (space) => request('GET', `${base(space)}/consenso`),
  consenti: (space, consenso) => request('PUT', `${base(space)}/consenso`, { consenso }),
  consumi: () => request('GET', '/api/ai/consumi'),
  istruzioni: (space) => request('GET', base(space)),
  salvaIstruzioni: (space, istruzioni) => request('PUT', base(space), { istruzioni }),
};

// --- spazi cifrati ------------------------------------------------------------------------
//
// L'AI lavora in uno spazio cifrato solo con il consenso di chi la usa (resta su questo
// computer): la prima volta il server risponde `ai_cifrato`, si chiede, e si riprova.

const consensiInCorso = new Map();

async function conConsenso(space, call) {
  try {
    return await call();
  } catch (e) {
    if (e.body?.error !== 'ai_cifrato') throw e;
    if (!consensiInCorso.has(space)) {
      consensiInCorso.set(space, chiediConsenso(false).finally(() => consensiInCorso.delete(space)));
    }
    if (!(await consensiInCorso.get(space))) throw e;
    await request('PUT', `${base(space)}/consenso`, { consenso: true });
    return call();
  }
}

/** Spiega che cosa vuol dire usare l'AI in uno spazio cifrato; `true` se si acconsente. */
function chiediConsenso(attivo) {
  return new Promise((resolve) => {
    const ok = el('button', { type: 'button', value: 'si', class: 'btn-primary' }, attivo ? tr('w-non-usare-piu-ai-qui') : tr('w-usa-ai-questo-spazio'));
    const d = el('dialog', { class: 'dialog confirm-dialog ai-consenso', 'aria-label': tr('w-ai-spazio-cifrato') },
      el('h2', {}, tr('w-ai-spazio-cifrato')),
      el('p', {}, attivo
        ? tr('w-questo-spazio-cifrato-usi-ai')
        : tr('w-questo-spazio-cifrato-se-usi')),
      attivo ? null : el('ul', {},
        el('li', {}, tr('w-servizio-online-openrouter-simili-riceve')),
        el('li', {}, tr('w-agente-come-claude-code-codex')),
        el('li', {}, tr('w-modello-sul-tuo-computer-ollama'))),
      attivo ? null : el('p', {}, tr('w-dialoghi-dell-ai-questo-spazio')),
      el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', value: 'no' }, attivo ? tr('close') : tr('menu-undo')), ok));
    const done = (v) => {
      d.close();
      d.remove();
      resolve(v);
    };
    d.addEventListener('click', (e) => {
      const b = e.target.closest('button');
      if (b) done(b.value === 'si');
    });
    d.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(false);
    });
    document.body.append(d);
    d.showModal();
    ok.focus();
  });
}

/** Dal menu ⋮ di uno spazio cifrato: dare o togliere il consenso all'AI. */
export async function aiConsentDialog(space) {
  const { consenso } = await aiApi.consenso(space);
  if (!(await chiediConsenso(consenso))) return null;
  await aiApi.consenti(space, !consenso);
  return !consenso;
}

/** I comandi (azioni rapide e `/nome`), letti una volta e riletti dopo le impostazioni. */
let comandiCache = null;
export function comandi() {
  if (!comandiCache) comandiCache = aiApi.comandi().catch((e) => { comandiCache = null; throw e; });
  return comandiCache;
}
export function dimenticaComandi() {
  comandiCache = null;
}

/** `/nome resto`: il comando (se esiste) e il resto del messaggio. */
export function parseComando(testo, elenco) {
  const m = /^\/([a-z0-9-]+)(?:\s+([\s\S]*))?$/i.exec(testo.trim());
  if (!m) return null;
  const c = elenco.find((x) => x.id === m[1].toLowerCase());
  return c ? { comando: c, resto: (m[2] || '').trim() } : null;
}

const uuid = () => (crypto.randomUUID ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`);

// --- Markdown ridotto ------------------------------------------------------------

const INLINE = /(`[^`\n]+`)|(\*\*[^*\n]+\*\*)|(\*[^*\s\n][^*\n]*\*)|(_[^_\s\n][^_\n]*_)|(\[[^\]\n]+\]\((https?:\/\/[^)\s]+)\))|((?<![\w/])b\d{1,5}(?![\w]))/g;

/** Un id di blocco citato dal modello (b2): un pulsante che porta al blocco nel testo. */
/** Gli ambiti di lettura dell'AI (vedi cs_ai::AmbitoLettura). */
const LETTURE = [
  ['nessuno', tr('w-solo-contesto')],
  ['collegati', tr('w-anche-collegati')],
  ['genitore', tr('w-anche-stesso-genitore')],
  ['spazio', tr('w-tutto-spazio-4')],
  ['tutti', tr('w-tutti-spazi')],
];
const READING_KEY = 'cs-ai-lettura';

/** L'ultimo ambito scelto: il predefinito per i dialoghi nuovi. */
function savedReading() {
  try {
    const v = localStorage.getItem(READING_KEY);
    return LETTURE.some(([k]) => k === v) ? v : 'nessuno';
  } catch {
    return 'nessuno';
  }
}

function saveReading(v) {
  try {
    localStorage.setItem(READING_KEY, v);
  } catch {
    // Senza localStorage la scelta vale solo per questo dialogo.
  }
}

/** Gli strumenti che scrivono nel testo: si vedono nelle schede, non come righe. */
const SCRIVONO = ['commenta', 'proponi_modifica', 'proponi_campo', 'proponi_oggetto', 'etichetta'];

function refNode(breve, onRef) {
  if (!onRef || !onRef.has(breve)) return breve;
  return el('button', { type: 'button', class: 'ai-ref', title: tr('w-vai-blocco-testo', { breve }), 'data-ref': breve, onclick: () => onRef.go(breve) }, breve);
}

function inline(text, onRef) {
  const out = [];
  let last = 0;
  for (const m of text.matchAll(INLINE)) {
    if (m.index > last) out.push(text.slice(last, m.index));
    const t = m[0];
    if (m[7]) out.push(refNode(t, onRef));
    else if (m[1]) out.push(el('code', {}, t.slice(1, -1)));
    else if (m[2]) out.push(el('strong', {}, t.slice(2, -2)));
    else if (m[3] || m[4]) out.push(el('em', {}, t.slice(1, -1)));
    else if (m[5]) out.push(el('a', { href: m[6], target: '_blank', rel: 'noopener noreferrer' }, t.slice(1, t.indexOf(']'))));
    last = m.index + t.length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

/**
 * Il testo del modello come nodi: paragrafi, titoli, elenchi, citazioni, codice. Con `onRef`
 * (`{has(breve), go(breve)}`) gli id dei blocchi citati (b2) portano al blocco nel testo.
 */
export function renderMarkdown(text, onRef) {
  const frag = document.createDocumentFragment();
  const lines = (text || '').replace(/\r/g, '').split('\n');
  let i = 0;
  const para = [];
  const flush = () => {
    if (!para.length) return;
    const p = el('p');
    para.forEach((l, k) => {
      if (k) p.append(el('br'));
      p.append(...inline(l, onRef));
    });
    frag.append(p);
    para.length = 0;
  };
  while (i < lines.length) {
    const l = lines[i];
    if (/^\s*```/.test(l)) {
      flush();
      const code = [];
      i += 1;
      while (i < lines.length && !/^\s*```/.test(lines[i])) code.push(lines[i++]);
      i += 1;
      frag.append(el('pre', {}, el('code', {}, code.join('\n'))));
      continue;
    }
    const h = l.match(/^(#{1,6})\s+(.*)$/);
    if (h) {
      flush();
      frag.append(el(`h${Math.min(6, h[1].length + 2)}`, {}, ...inline(h[2], onRef)));
      i += 1;
      continue;
    }
    const li = (s) => s.match(/^\s*(?:[-*+]|(\d+)[.)])\s+(.*)$/);
    if (li(l)) {
      flush();
      const ordered = !!li(l)[1];
      const list = el(ordered ? 'ol' : 'ul');
      while (i < lines.length && li(lines[i])) list.append(el('li', {}, ...inline(li(lines[i++])[2], onRef)));
      frag.append(list);
      continue;
    }
    if (/^\s*>/.test(l)) {
      flush();
      const q = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) q.push(lines[i++].replace(/^\s*>\s?/, ''));
      const bq = el('blockquote');
      bq.append(renderMarkdown(q.join('\n'), onRef));
      frag.append(bq);
      continue;
    }
    if (!l.trim()) flush();
    else para.push(l);
    i += 1;
  }
  flush();
  return frag;
}

// --- costi ---------------------------------------------------------------------

function costoText(runs) {
  let valore = 0;
  let valuta = null;
  let parziale = false;
  let tin = 0;
  let tout = 0;
  for (const r of runs || []) {
    const u = r.uso;
    if (!u) continue;
    tin += u.token_in || 0;
    tout += u.token_out || 0;
    if (u.costo) {
      valore += u.costo.valore;
      valuta = u.costo.valuta;
      parziale = parziale || !!u.costo.parziale;
    }
  }
  if (!tin && !tout) return '';
  const tok = `${tin + tout} token`;
  if (!valuta) return tok;
  const v = valore < 0.01 ? valore.toFixed(4) : valore.toFixed(2);
  return `${tok} · ${parziale ? '≥ ' : ''}${valuta === 'USD' ? '$' : ''}${v}${valuta === 'USD' ? '' : ` ${valuta}`}`;
}

const STATO_NOTA = {
  errore: tr('w-risposta-non-riuscita'),
  fermato: tr('w-risposta-fermata'),
  interrotto: tr('w-risposta-interrotta-programma-fermato-mentre'),
};

const MOTIVO_NOTA = {
  troncata: tr('w-risposta-stata-troncata-ha-raggiunto'),
  rifiutata: tr('w-modello-ha-rifiutato-rispondere'),
};

// --- scelta di motore, modello e provider ----------------------------------------

const prezzo = (x) => (x == null ? '?' : x < 1 ? x.toFixed(2).replace(/0$/, '') : x.toFixed(1).replace(/\.0$/, ''));
const kTok = (n) => (n >= 1000 ? `${Math.round(n / 1000)}k` : `${n}`);

/** Una riga dell'elenco dei modelli: nome, contesto, prezzi in dollari per milione di token. */
function modelLabel(m) {
  const parts = [];
  if (m.nome) parts.push(m.nome);
  if (m.contesto) parts.push(`${kTok(m.contesto)} token`);
  if (m.prezzo_in != null || m.prezzo_out != null) parts.push(tr('w-m', { v0: prezzo(m.prezzo_in), v1: prezzo(m.prezzo_out) }));
  return parts.join(' · ');
}

function providerLabel(p) {
  const parts = [p.nome];
  if (p.quantizzazione) parts.push(p.quantizzazione);
  if (p.contesto) parts.push(`${kTok(p.contesto)} token`);
  if (p.prezzo_in != null || p.prezzo_out != null) parts.push(tr('w-m', { v0: prezzo(p.prezzo_in), v1: prezzo(p.prezzo_out) }));
  if (p.disponibilita != null && p.disponibilita < 95) parts.push(tr('w-disponibile', { v0: Math.round(p.disponibilita) }));
  return parts.join(' · ');
}

const modelCache = new Map();

/**
 * Motore, modello e provider: il modello si sceglie da un elenco con ricerca (scrivendo si
 * filtra), il provider da un menu quando il servizio ne elenca più d'uno (OpenRouter).
 * `onChange({motore, modello, provider})` a ogni scelta.
 */
export class ModelPicker {
  constructor({ motori, onChange, idPrefix, withEmpty = false }) {
    this.motori = motori;
    this.onChange = onChange;
    this.value = { motore: '', modello: '', provider: '' };
    const listId = `${idPrefix}-modelli`;
    this.motoreSel = el('select', { class: 'ai-motore', 'aria-label': tr('w-servizio'), onchange: () => {
      this.value = { motore: this.motoreSel.value, modello: '', provider: '' };
      this.modelloInput.value = '';
      this.modelloInput.hidden = this.isAgent();
      this.loadModels();
      this.loadProviders();
      this.onChange({ ...this.value });
    } });
    this.withEmpty = withEmpty;
    this.modelloInput = el('input', {
      class: 'ai-modello', placeholder: tr('w-cerca-modello'), list: listId, 'aria-label': tr('w-modello'), autocomplete: 'off',
      onfocus: () => this.loadModels(),
      onchange: () => {
        const modello = this.modelloInput.value.trim();
        if (modello === this.value.modello) return;
        this.value = { ...this.value, modello, provider: '' };
        this.loadProviders();
        this.onChange({ ...this.value });
      },
    });
    this.modelliList = el('datalist', { id: listId });
    this.providerSel = el('select', { class: 'ai-provider-sel', 'aria-label': tr('w-provider'), hidden: true, onchange: () => {
      this.value = { ...this.value, provider: this.providerSel.value };
      this.onChange({ ...this.value });
    } });
    this.info = el('span', { class: 'ai-model-info meta' });
    this.el = el('span', { class: 'ai-picker' }, this.motoreSel, this.modelloInput, this.modelliList, this.providerSel, this.info);
  }

  setMotori(motori) {
    this.motori = motori;
    this.renderMotori();
  }

  /** Il motore scelto è un agente CLI: il modello lo sceglie l'agente. */
  isAgent() {
    return this.motori.find((m) => m.id === this.value.motore)?.tipo === 'agente';
  }

  renderMotori() {
    const cur = this.value.motore;
    const label = (m) => (m.pronto === false ? tr(m.tipo === 'agente' ? 'ai-engine-not-found' : 'ai-engine-no-key', { name: m.nome }) : m.nome);
    const opts = this.motori.map((m) => el('option', { value: m.id, selected: m.id === cur }, m.tipo === 'agente' ? tr('w-agente-2', { v0: label(m) }) : label(m)));
    if (this.withEmpty) opts.unshift(el('option', { value: '', selected: !cur }, '—'));
    else if (cur && !this.motori.some((m) => m.id === cur)) opts.push(el('option', { value: cur, selected: true }, tr('w-non-configurato', { cur })));
    this.motoreSel.replaceChildren(...opts);
    this.modelloInput.hidden = this.isAgent();
  }

  set({ motore = '', modello = '', provider = '' }) {
    const changed = motore !== this.value.motore || modello !== this.value.modello;
    // Niente di nuovo (succede a ogni pezzo di risposta): non si tocca nulla, così un menu
    // aperto resta aperto.
    const motoriKey = this.motori.map((m) => `${m.id}:${m.nome}:${m.pronto}`).join('|');
    if (!changed && (provider || '') === this.value.provider && motoriKey === this.motoriKey && this.providerFor) return;
    this.motoriKey = motoriKey;
    this.value = { motore, modello: modello || '', provider: provider || '' };
    this.renderMotori();
    if (document.activeElement !== this.modelloInput) this.modelloInput.value = this.value.modello;
    if (changed || this.providerFor !== `${motore}|${modello}`) this.loadProviders();
    else this.renderProviders();
    this.renderInfo();
  }

  async loadModels(force) {
    const id = this.value.motore;
    if (!id || this.isAgent()) return;
    let list = !force && modelCache.get(id);
    if (!list) {
      try {
        list = (await aiApi.modelli(id, force)).modelli;
        modelCache.set(id, list);
      } catch {
        return;
      }
    }
    if (id !== this.value.motore) return;
    this.models = list;
    this.modelliList.replaceChildren(...list.map((m) => el('option', { value: m.id, label: modelLabel(m) || m.id })));
    this.renderInfo();
  }

  renderInfo() {
    const m = (this.models || []).find((x) => x.id === this.value.modello);
    const label = m && modelLabel(m);
    this.info.textContent = label && !this.providers?.length ? label : '';
    this.modelloInput.title = label || '';
  }

  async loadProviders() {
    const { motore, modello } = this.value;
    const key = `${motore}|${modello}`;
    this.providerFor = key;
    this.providers = [];
    this.renderProviders();
    if (!motore || !modello || this.isAgent()) return;
    try {
      const { provider } = await aiApi.provider(motore, modello);
      if (this.providerFor !== key) return;
      this.providers = provider;
    } catch {
      this.providers = [];
    }
    this.renderProviders();
    if (!this.models) this.loadModels();
  }

  renderProviders() {
    const list = this.providers || [];
    const cur = this.value.provider;
    const opts = [el('option', { value: '' }, tr('w-qualsiasi-provider', { length: list.length })),
      ...list.map((p) => el('option', { value: p.slug, selected: p.slug === cur }, providerLabel(p)))];
    if (cur && !list.some((p) => p.slug === cur)) opts.push(el('option', { value: cur, selected: true }, cur));
    this.providerSel.replaceChildren(...opts);
    this.providerSel.hidden = !list.length && !cur;
    this.renderInfo();
  }
}

// --- la scheda Dialogo -----------------------------------------------------------

export class DialogView {
  constructor(host, tab, app) {
    this.host = host;
    this.tab = tab;
    this.app = app;
    this.space = tab.space;
    this.id = tab.dialogo;
    this.d = null;
    this.seq = 0;
    this.parziale = null;
    this.pensiero = '';
    this.strumentoInCorso = null;
    this.contesto = tab.contesto ? [...tab.contesto] : [];
    this.destroyed = false;
    this.build();
    this.load();
  }

  build() {
    this.titleInput = el('input', { class: 'ai-title', 'aria-label': tr('w-titolo-dialogo'), onchange: () => this.rename() });
    this.picker = new ModelPicker({ motori: this.app.ai?.motori || [], idPrefix: `ai-${this.id}`, onChange: (v) => this.changeEngine(v) });
    this.costEl = el('span', { class: 'ai-costo', title: tr('w-token-costo-dialogo') });
    this.thread = el('div', { class: 'ai-thread', 'aria-live': 'polite' });
    this.chips = el('div', { class: 'ai-chips' });
    this.textarea = el('textarea', {
      class: 'ai-input',
      rows: 3,
      placeholder: tr('w-scrivi-all-ai-invio-mandare'),
      oninput: () => {
        this.estimateSoon();
        this.hintComandi();
      },
      onkeydown: (e) => {
        if (e.key === 'Escape' && !this.hintEl.hidden) {
          this.hintEl.hidden = true;
          return;
        }
        if (e.key === 'Tab' && !this.hintEl.hidden && this.hintEl.firstChild) {
          e.preventDefault();
          this.hintEl.firstChild.click();
          return;
        }
        if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
          e.preventDefault();
          this.send();
        }
      },
    });
    this.estimateEl = el('span', { class: 'ai-stima meta' });
    // `/` all'inizio: i comandi che cominciano così.
    this.hintEl = el('div', { class: 'ai-cmd-hint', role: 'listbox', hidden: true });
    // Che cosa può fare l'AI con il prossimo messaggio: si sceglie di volta in volta.
    this.azioni = { commenti: true, modifiche: false, lettura: savedReading(), ...(this.tab.azioni || {}) };
    const toggle = (key, label, title) => el('label', { class: 'ai-toggle', title },
      el('input', { type: 'checkbox', name: key, checked: this.azioni[key], onchange: (e) => {
        this.azioni = { ...this.azioni, [key]: e.target.checked };
        this.tab.azioni = this.azioni;
        this.app.persist?.();
      } }), ` ${label}`);
    // Fin dove l'AI può leggere da sé, oltre ai testi del contesto.
    const reading = el('select', { name: 'lettura', class: 'ai-lettura', onchange: (e) => {
      this.azioni = { ...this.azioni, lettura: e.target.value };
      this.tab.azioni = this.azioni;
      saveReading(e.target.value);
      this.app.persist?.();
    } }, ...LETTURE.map(([v, label]) => el('option', { value: v, selected: v === this.azioni.lettura }, label)));
    this.azioniEl = el('span', { class: 'ai-azioni' }, el('span', { class: 'meta' }, tr('w-ai-puo')),
      toggle('commenti', tr('ai-can-comment'), tr('w-osservazioni-punti-precisi-diventano-commenti')),
      toggle('modifiche', tr('ai-can-propose'), tr('w-riscritture-diventano-proposte-accettare-rifiutare')),
      toggle('etichette', tr('ai-can-label'), tr('w-subito-annulla-dialogo')),
      el('label', { class: 'ai-toggle', title: tr('w-quali-altri-documenti-ai-puo') }, (tr('w-leggere') + ' '), reading));
    this.sendBtn = el('button', { type: 'button', class: 'btn-primary ai-send', onclick: () => this.send() }, tr('w-invia'));
    this.stopBtn = el('button', { type: 'button', class: 'ai-stop', hidden: true, onclick: () => this.stop() }, '■ Ferma');
    this.errorEl = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
    this.host.append(
      el('div', { class: 'ai-dialog' },
        el('header', { class: 'ai-head' }, this.titleInput, this.costEl, this.picker.el),
        this.thread,
        el('div', { class: 'ai-composer' },
          el('div', { class: 'ai-chip-row' },
            this.chips,
            el('button', { type: 'button', class: 'btn-small', title: tr('w-aggiungi-contesto-testo-aperto-nell'), onclick: () => this.addOpenText() }, tr('w-testo-aperto')),
            el('button', { type: 'button', class: 'btn-small', title: tr('w-aggiungi-contesto-selezione-testo'), onclick: () => this.addSelection() }, tr('w-selezione')),
            el('button', { type: 'button', class: 'btn-small', title: tr('w-aggiungi-contesto-documenti-dentro-testo'), onclick: () => this.addGroup('figli') }, tr('w-figli')),
            el('button', { type: 'button', class: 'btn-small', title: tr('w-aggiungi-contesto-documenti-collegati-testo'), onclick: () => this.addGroup('collegati') }, tr('w-collegati')),
          ),
          this.hintEl,
          this.textarea,
          this.errorEl,
          this.azioniEl, el('div', { class: 'ai-actions' }, this.estimateEl, this.stopBtn, this.sendBtn),
        ),
      ),
    );
    this.renderChips();
  }

  destroy() {
    this.destroyed = true;
    clearTimeout(this.estimateTimer);
  }

  showError(msg) {
    this.errorEl.textContent = msg || '';
    this.errorEl.hidden = !msg;
  }

  async load() {
    this.loading = true;
    try {
      const d = await aiApi.leggi(this.space, this.id);
      this.loading = false;
      if (this.destroyed) return;
      this.d = d;
      this.seq = d.seq;
      this.parziale = d.parziale ?? null;
      this.pensiero = '';
      // Gli id dei blocchi letti (b1…) accanto ai testi aperti.
      this.app.refreshAiLabels?.();
      if (this.tab.title !== d.titolo) {
        this.tab.title = d.titolo;
        this.app.dialogTitleChanged?.();
      }
      this.render();
      const attesa = this.inAttesa || [];
      this.inAttesa = null;
      for (const ev of attesa) this.onEvent(ev);
    } catch (e) {
      this.loading = false;
      if (this.destroyed) return;
      this.thread.replaceChildren(el('p', { class: 'no-body' }, e.status === 404 ? tr('w-questo-dialogo-non-c-piu') : tr('w-dialogo-non-apre', { message: e.message })));
    }
  }

  /**
   * Le schede dei commenti e delle proposte creati da una risposta, una per testo e genere:
   * i blocchi toccati (portano al testo) e, per le proposte, Accetta tutte e Rifiuta tutte.
   */
  contributionCards(run) {
    const groups = new Map();
    for (const c of (this.d.contributi || []).filter((x) => x.run === run)) {
      const k = `${c.genere}|${c.oggetto}`;
      if (!groups.has(k)) groups.set(k, { ...c, ids: [], blocchi: [], etichette: [] });
      const g = groups.get(k);
      g.ids.push(...c.ids);
      g.etichette.push(...(c.etichette || []));
      for (const b of c.blocchi || []) if (!g.blocchi.includes(b)) g.blocchi.push(b);
    }
    const refs = this.refs();
    return [...groups.values()].map((g) => {
      if (g.genere === 'etichette') return this.labelCard(g);
      const n = g.ids.length;
      if (g.genere === 'creati') {
        return el('div', { class: 'ai-card ai-card-creati' },
          el('span', {}, tr('ai-card-created', { n, title: g.titolo || tr('ai-text') })),
          ...g.ids.map((id) => el('button', { type: 'button', class: 'btn-small', 'data-ai-open': id, onclick: () => this.app.openObject(this.space, id, { newPane: true }) }, tr('w-apri'))));
      }
      if (g.genere === 'applicate') {
        return el('div', { class: 'ai-card ai-card-applicate' },
          el('span', {}, tr('ai-card-applied', { n, title: g.titolo || tr('ai-text') })),
          g.blocchi.length ? el('span', { class: 'ai-card-blocks' }, ...g.blocchi.flatMap((b) => [' ', refNode(b, refs)])) : null,
          el('span', { class: 'meta' }, (' ' + tr('w-annulla-dalla-cronologia-documento'))));
      }
      const proposte = g.genere === 'proposte';
      const what = tr(proposte ? 'ai-n-proposals' : 'ai-n-comments', { n });
      const result = el('span', { class: 'meta ai-card-result' });
      const decide = (accept) => async () => {
        let ok = 0;
        let conflitti = 0;
        let altri = 0;
        for (const sid of g.ids) {
          try {
            await request('POST', `/api/spaces/${this.space}/suggestions/${sid}/${accept ? 'accept' : 'reject'}`);
            ok += 1;
          } catch (e) {
            if (e.status === 409) conflitti += 1;
            else altri += 1;
          }
        }
        const parts = [tr(accept ? 'ai-n-accepted' : 'ai-n-rejected', { n: ok })];
        if (conflitti) parts.push(tr('w-decidere-testo-campo-cambiato', { conflitti }));
        if (altri) parts.push(tr('w-gia-decise-non-permesse', { altri }));
        result.textContent = parts.join(' · ');
      };
      const s = this.app.sessions?.get(g.oggetto);
      const canDecide = !s || s.canEditText !== false;
      return el('div', { class: `ai-card ai-card-${g.genere}` },
        el('span', {}, tr('ai-card-on', { icon: proposte ? '✎' : '💬', what, title: g.titolo || tr('ai-text') })),
        g.blocchi.length ? el('span', { class: 'ai-card-blocks' }, ...g.blocchi.flatMap((b) => [' ', refNode(b, refs)])) : null,
        proposte && canDecide ? el('span', { class: 'ai-card-actions' },
          el('button', { type: 'button', class: 'btn-small btn-accept', 'data-ai-accept': '', onclick: decide(true) }, tr('w-accetta-tutte')),
          el('button', { type: 'button', class: 'btn-small', 'data-ai-reject': '', onclick: decide(false) }, tr('w-rifiuta-tutte'))) : null,
        result);
    });
  }

  /** Tag e categorie cambiati dall'AI su un oggetto, con «Annulla». */
  labelCard(g) {
    const result = el('span', { class: 'meta ai-card-result' });
    const parts = g.etichette.map((e) => el('span', { class: `ai-label ${e.aggiunta ? 'ai-label-add' : 'ai-label-del'}` },
      `${e.aggiunta ? '+' : '−'}${e.tag ? '#' : ''}${e.nome}`));
    const undo = el('button', { type: 'button', class: 'btn-small', 'data-ai-undo': '', onclick: async () => {
      // Al contrario: ciò che è stato aggiunto si toglie, e viceversa. I tag sono personali.
      const tags = g.etichette.filter((e) => e.tag);
      const ops = g.etichette.filter((e) => e.categoria)
        .map((e) => ({ op: e.aggiunta ? 'remove_category' : 'add_category', category: e.categoria }));
      try {
        if (ops.length) await request('POST', `/api/spaces/${this.space}/ops`, { object: g.oggetto, ops });
        if (tags.length) {
          await request('POST', `/api/spaces/${this.space}/objects/${g.oggetto}/tag`, {
            aggiungi: tags.filter((e) => !e.aggiunta).map((e) => e.tag),
            togli: tags.filter((e) => e.aggiunta).map((e) => e.tag),
          });
        }
        this.app.refreshDetails?.(true);
        result.textContent = 'annullato';
        undo.disabled = true;
      } catch (err) {
        result.textContent = err.message;
      }
    } }, tr('menu-undo'));
    return el('div', { class: 'ai-card ai-card-etichette' },
      el('span', {}, `🏷 «${g.titolo || 'testo'}»:`), ...parts, undo, result);
  }

  /**
   * Prepara un messaggio (da «Chiedi di rifarla»): il testo nel campo, il documento come
   * contesto, le modifiche permesse. Si manda con Invio.
   */
  prefill(testo, gettone) {
    if (gettone && !this.contesto.some((g) => g.tipo === gettone.tipo && g.id === gettone.id)) {
      this.contesto.push(gettone);
      this.contextChanged();
    }
    this.azioni = { ...this.azioni, modifiche: true };
    this.tab.azioni = this.azioni;
    const box = this.azioniEl.querySelector('input[name=modifiche]');
    if (box) box.checked = true;
    this.textarea.value = testo;
    this.textarea.focus();
    this.textarea.setSelectionRange(testo.length, testo.length);
    this.estimateSoon();
  }

  /** Gli id dei blocchi letti dal modello, per i pulsanti nel testo delle risposte. */
  refs() {
    const map = (this.d && this.d.blocchi) || {};
    return {
      has: (b) => Object.prototype.hasOwnProperty.call(map, b),
      go: (b) => this.app.revealBlock(this.space, map[b].oggetto, map[b].blocco),
    };
  }

  get active() {
    return (this.d?.runs || []).find((r) => ['in_coda', 'in_corso', 'in_arresto'].includes(r.stato)) || null;
  }

  /** Un evento del WebSocket per questo dialogo. */
  onEvent(ev) {
    // Arrivati mentre il dialogo si legge: si ripassano dopo (un'azione rapida parte prima
    // che la scheda si apra, e la risposta può finire mentre la si legge).
    if (!this.d || this.loading) {
      (this.inAttesa ||= []).push(ev);
      return;
    }
    if (ev.seq <= this.seq) return;
    if (ev.seq !== this.seq + 1) return this.load(); // ne manca uno
    this.seq = ev.seq;
    if (ev.genere === 'pezzo') {
      const e = ev.evento;
      if (e.tipo === 'testo') this.parziale = (this.parziale || '') + e.testo;
      else if (e.tipo === 'pensiero') this.pensiero += e.testo;
      else if (e.tipo === 'strumento') this.strumentoInCorso = e.stato.esito === 'avviato' ? e.nome : null;
      return this.renderSoon();
    }
    const r = ev.riga;
    switch (r.tipo) {
      case 'messaggio':
        if (!this.d.messaggi.some((m) => m.id === r.messaggio.id)) this.d.messaggi.push(r.messaggio);
        if (r.messaggio.ruolo === 'assistente') {
          this.parziale = null;
          this.pensiero = '';
        }
        break;
      case 'run': {
        const run = this.d.runs.find((x) => x.id === r.run);
        if (run) Object.assign(run, { stato: r.stato, motivo: r.motivo ?? run.motivo, errore: r.errore ?? run.errore });
        else this.d.runs.push({ id: r.run, stato: r.stato, iniziato: r.il });
        if (!['in_coda', 'in_corso', 'in_arresto'].includes(r.stato)) {
          // A risposta finita si rilegge tutto (uso sommato, testo definitivo).
          this.parziale = null;
          this.strumentoInCorso = null;
          return this.load();
        }
        if (r.stato === 'in_corso' && this.parziale == null) this.parziale = '';
        break;
      }
      case 'strumento':
        this.d.strumenti.push(r.uso);
        break;
      case 'contributo':
        (this.d.contributi ||= []).push(r.contributo);
        break;
      case 'titolo':
        this.d.titolo = r.titolo;
        this.tab.title = r.titolo;
        this.app.dialogTitleChanged?.();
        break;
      case 'motore':
        this.d.motore = r.motore;
        break;
      default:
        break;
    }
    this.render();
  }

  renderSoon() {
    if (this.frame) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = null;
      this.render();
    });
  }

  render() {
    if (!this.d || this.destroyed) return;
    const d = this.d;
    if (document.activeElement !== this.titleInput) this.titleInput.value = d.titolo;
    this.renderEngine();
    this.costEl.textContent = costoText(d.runs);
    const atBottom = this.thread.scrollHeight - this.thread.scrollTop - this.thread.clientHeight < 40;
    const items = [];
    const byRun = new Map(d.messaggi.filter((m) => m.run).map((m) => [m.run, m]));
    // Gli strumenti usati; quelli che scrivono nel testo si vedono nelle schede dopo la
    // risposta (contributionCards), tranne gli errori.
    const tools = (run) => [
      ...d.strumenti.filter((s) => s.run === run && (s.errore || !SCRIVONO.includes(s.nome))).map((s) =>
        el('p', { class: `ai-tool${s.errore ? ' ai-tool-error' : ''}` }, `${s.errore ? '⚠' : '↳'} ${s.riassunto}`)),
    ];
    const note = (run) => {
      const n = STATO_NOTA[run.stato] || (run.motivo && MOTIVO_NOTA[run.motivo.motivo]) ||
        (run.motivo && run.motivo.motivo === 'limite' ? tr('w-risposta-fermata-raggiunto-limite', { quale: run.motivo.quale }) : null);
      if (!n) return null;
      return el('p', { class: `ai-note${run.stato === 'errore' ? ' ai-note-error' : ''}` }, run.stato === 'errore' && run.errore ? `${n}: ${run.errore}` : n);
    };
    const users = d.messaggi.filter((m) => m.ruolo === 'utente');
    for (const m of d.messaggi) {
      if (m.ruolo === 'utente') {
        items.push(el('div', { class: 'ai-msg ai-user' },
          (m.contesto || []).length ? el('div', { class: 'ai-msg-context' }, ...m.contesto.map((g) => el('span', { class: 'ai-chip' }, el('span', { class: 'ai-chip-label', title: this.chipLabel(g) }, this.chipLabel(g))))) : null,
          el('p', {}, m.testo)));
        // Le risposte senza testo (errore, fermata subito) dopo la domanda a cui rispondevano.
        const next = users[users.indexOf(m) + 1];
        for (const run of d.runs.filter((r) => !byRun.has(r.id) && r.iniziato >= m.il && (!next || r.iniziato < next.il) && r !== this.active)) {
          items.push(...tools(run.id), ...this.contributionCards(run.id));
          const n = note(run);
          if (n) items.push(n);
        }
      } else {
        const run = d.runs.find((r) => r.id === m.run);
        items.push(...tools(m.run));
        items.push(el('div', { class: 'ai-msg ai-assistant' }, renderMarkdown(m.testo, this.refs())));
        items.push(...this.contributionCards(m.run));
        if (run) {
          const n = note(run);
          if (n) items.push(n);
        }
      }
    }
    const act = this.active;
    if (act) {
      items.push(...tools(act.id), ...this.contributionCards(act.id));
      if (this.pensiero) items.push(el('details', { class: 'ai-pensiero' }, el('summary', {}, tr('w-ragionamento')), el('p', {}, this.pensiero)));
      const box = el('div', { class: 'ai-msg ai-assistant ai-streaming' });
      if (this.parziale) box.append(renderMarkdown(this.parziale, this.refs()));
      box.append(el('span', { class: 'ai-cursor' }, this.strumentoInCorso ? ` sta usando ${this.strumentoInCorso}…` : act.stato === 'in_arresto' ? (' ' + tr('w-sta-fermando')) : ' …'));
      items.push(box);
    }
    if (!items.length) items.push(el('p', { class: 'ai-empty meta' }, tr('w-scrivi-domanda-qui-sotto-testo')));
    this.thread.replaceChildren(...items);
    if (atBottom || act) this.thread.scrollTop = this.thread.scrollHeight;
    this.sendBtn.hidden = !!act;
    this.stopBtn.hidden = !act;
    this.stopBtn.disabled = act?.stato === 'in_arresto';
  }

  renderEngine() {
    const cur = this.d.motore;
    this.picker.motori = this.app.ai?.motori || [];
    this.picker.set({ motore: cur.motore, modello: cur.modello || '', provider: cur.provider || '' });
  }

  async rename() {
    const t = this.titleInput.value.trim();
    if (!t || !this.d || t === this.d.titolo) return;
    try {
      this.d = { ...(await aiApi.cambia(this.space, this.id, { titolo: t })), parziale: undefined };
      this.seq = this.d.seq;
      this.tab.title = t;
      this.app.dialogTitleChanged?.();
    } catch (e) {
      this.showError(e.message);
    }
  }

  async changeEngine({ motore, modello, provider }) {
    if (!this.d) return;
    try {
      const d = await aiApi.cambia(this.space, this.id, { motore, modello, provider });
      this.d.motore = d.motore;
      this.seq = Math.max(this.seq, d.seq);
      this.render();
    } catch (e) {
      this.showError(e.message);
    }
  }

  // --- contesto ---

  chipLabel(g) {
    const t = g.titolo || this.app.objectTitle?.(this.space, g.id || g.oggetto) || 'testo';
    if (g.tipo === 'selezione') return tr('w-selezione-2', { t });
    if (g.tipo === 'figli') return tr('w-dentro-2', { t });
    if (g.tipo === 'collegati') return tr('w-collegati-2', { t });
    return `📄 ${t}`;
  }

  renderChips() {
    this.chips.replaceChildren(...this.contesto.map((g, i) =>
      el('span', { class: 'ai-chip' }, el('span', { class: 'ai-chip-label', title: this.chipLabel(g) }, this.chipLabel(g)),
        el('button', { type: 'button', class: 'ai-chip-x', 'aria-label': tr('w-togli-dal-contesto'), onclick: () => { this.contesto.splice(i, 1); this.contextChanged(); } }, '×'))));
  }

  contextChanged() {
    this.tab.contesto = this.contesto;
    this.app.persist?.();
    this.renderChips();
    this.estimateSoon();
  }

  addOpenText() {
    const o = this.app.recentObject?.(this.space);
    if (!o) return this.showError(tr('w-apri-prima-testo-questo-spazio'));
    this.showError('');
    if (this.contesto.some((g) => g.tipo === 'oggetto' && g.id === o.id)) return;
    this.contesto.push({ tipo: 'oggetto', id: o.id, titolo: o.title });
    this.contextChanged();
  }

  /** I figli o i collegati del testo aperto, letti tutti insieme. */
  addGroup(tipo) {
    const o = this.app.recentObject?.(this.space);
    if (!o) return this.showError(tr('w-apri-prima-testo-questo-spazio'));
    this.showError('');
    if (this.contesto.some((g) => g.tipo === tipo && g.id === o.id)) return;
    this.contesto.push({ tipo, id: o.id, titolo: o.title });
    this.contextChanged();
  }

  addSelection() {
    const s = this.app.recentSelection?.(this.space);
    if (!s) return this.showError(tr('w-seleziona-prima-pezzo-testo-pannello'));
    this.showError('');
    this.contesto.push({ tipo: 'selezione', oggetto: s.id, blocchi: s.blocchi, testo: s.testo, titolo: s.title });
    this.contextChanged();
  }

  /** Con `/` all'inizio del messaggio: l'elenco dei comandi che corrispondono. */
  async hintComandi() {
    const m = /^\/([a-z0-9-]*)$/i.exec(this.textarea.value);
    if (!m) {
      this.hintEl.hidden = true;
      return;
    }
    let elenco;
    try {
      elenco = await comandi();
    } catch {
      return;
    }
    const pref = m[1].toLowerCase();
    const trovati = elenco.filter((c) => c.id.startsWith(pref));
    this.hintEl.replaceChildren(...trovati.map((c) => el('button', { type: 'button', class: 'ai-cmd-item', role: 'option', onclick: () => {
      this.textarea.value = `/${c.id} `;
      this.hintEl.hidden = true;
      this.textarea.focus();
    } }, el('strong', {}, `/${c.id}`), ` ${c.nome}`, c.chiede ? el('span', { class: 'meta' }, ` — ${c.chiede}`) : null)));
    this.hintEl.hidden = !trovati.length;
  }

  /** Il contesto come lo vuole il server (senza i titoli, che servono solo qui). */
  gettoni() {
    return this.contesto.map(({ titolo, ...g }) => g);
  }

  estimateSoon() {
    clearTimeout(this.estimateTimer);
    this.estimateTimer = setTimeout(async () => {
      const testo = this.textarea.value;
      if (!testo.trim() && !this.contesto.length) return (this.estimateEl.textContent = '');
      try {
        const s = await aiApi.stima(this.space, { testo, contesto: this.gettoni(), dialogo: this.id });
        if (!this.destroyed) this.estimateEl.textContent = tr('w-token-inviare', { totale: s.totale });
      } catch {
        this.estimateEl.textContent = '';
      }
    }, 400);
  }

  async send() {
    let testo = this.textarea.value.trim();
    if (!testo || !this.d || this.active || this.sending) return;
    this.sending = true;
    this.sendBtn.disabled = true;
    this.hintEl.hidden = true;
    this.showError('');
    try {
      // `/nome …`: un comando, con il resto come richiesta.
      let comando;
      if (testo.startsWith('/')) {
        const c = parseComando(testo, await comandi().catch(() => []));
        if (c) {
          comando = c.comando.id;
          testo = c.resto;
        }
      }
      const r = await aiApi.invia(this.space, this.id, { testo, contesto: this.gettoni(), richiesta: uuid(), azioni: this.azioni, ...(comando ? { comando } : {}) });
      this.textarea.value = '';
      this.estimateEl.textContent = '';
      if (r.messaggio && !this.d.messaggi.some((m) => m.id === r.messaggio.id)) this.d.messaggi.push(r.messaggio);
      if (r.run && !this.d.runs.some((x) => x.id === r.run)) this.d.runs.push({ id: r.run, stato: 'in_coda', iniziato: r.messaggio.il });
      this.render();
    } catch (e) {
      this.showError(e.message);
    } finally {
      this.sending = false;
      this.sendBtn.disabled = false;
    }
  }

  async stop() {
    this.stopBtn.disabled = true;
    try {
      await aiApi.ferma(this.space, this.id);
    } catch (e) {
      this.showError(e.message);
    }
  }
}

// --- elenco dei dialoghi ------------------------------------------------------------

export async function openDialogList(app, space) {
  const list = el('ul', { class: 'ai-list' });
  const d = dialog('ai-list-dialog', tr('w-dialoghi-ai'), el('p', { class: 'meta' }, tr('w-dialoghi-sono-tuoi-altri-non')), list,
    el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', class: 'btn-primary', onclick: () => { d.close(); app.newDialog(space); } }, tr('menu-ai-new'))));
  const load = async () => {
    const items = await aiApi.elenca(space);
    if (!items.length) return list.replaceChildren(el('li', { class: 'meta' }, tr('w-nessun-dialogo-questo-spazio')));
    list.replaceChildren(...items.map((x) => {
      const when = new Date(x.aggiornato).toLocaleString();
      const del = el('button', { type: 'button', class: 'btn-small danger', title: tr('w-elimina-dialogo'), onclick: async (e) => {
        e.stopPropagation();
        if (del.dataset.confirm !== '1') {
          del.dataset.confirm = '1';
          del.textContent = tr('w-elimina-davvero');
          return;
        }
        await aiApi.elimina(space, x.id);
        app.dialogDeleted?.(x.id);
        load();
      } }, tr('det-delete'));
      return el('li', { class: 'ai-list-item' },
        el('button', { type: 'button', class: 'link', onclick: () => { d.close(); app.openDialog(space, x.id, x.titolo); } }, x.titolo),
        el('span', { class: 'meta' }, (' ' + tr('w-messaggi', { messaggi: x.messaggi, when }))),
        del);
    }));
  };
  load().catch((e) => list.replaceChildren(el('li', { class: 'dialog-error' }, e.message)));
}

// --- impostazioni ---------------------------------------------------------------------

/** Un id per un servizio nuovo, dal nome (lettere, cifre, -), diverso da quelli già usati. */
function serviceId(nome, used) {
  const base = (nome || 'servizio').normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase()
    .replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'servizio';
  let id = base;
  for (let n = 2; used.has(id); n += 1) id = `${base}-${n}`;
  return id;
}

export async function openAiSettings(app) {
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const show = (m) => { err.textContent = m || ''; err.hidden = !m; };
  const cards = el('div', { class: 'ai-providers' });
  let data;
  let stato;
  let agenti;
  let attuali;
  try {
    [data, stato, agenti, attuali] = await Promise.all([aiApi.config(), aiApi.stato(), aiApi.agenti(), aiApi.comandi()]);
  } catch (e) {
    return dialog('ai-settings', tr('w-impostazioni-dell-ai'), el('p', { class: 'dialog-error' }, e.message));
  }
  const cfg = data.config;
  cfg.fornitori = cfg.fornitori || [];
  cfg.agenti = cfg.agenti || [];
  cfg.limiti = cfg.limiti || { giri: 8, secondi: 300 };
  // Le azioni rapide: si salvano solo se le cambi (altrimenti restano quelle predefinite,
  // che possono migliorare con le versioni).
  let comandiLista = attuali.map((c) => ({ ...c }));
  let comandiToccati = !!cfg.comandi;
  const commandsBox = el('div', { class: 'ai-providers ai-commands' });
  const agentsBox = el('div', { class: 'ai-providers ai-agents solo-computer' });
  const keyState = new Map((stato.motori || []).map((m) => [m.id, m.chiave]));
  // I servizi nuovi non hanno ancora un id: lo prendono dal nome al salvataggio.
  const fresh = new WeakSet();
  // L'esito dell'ultima prova di connessione, per servizio (resta se la scheda si ridisegna).
  const results = new WeakMap();

  const motoriPerPicker = () => [
    ...cfg.fornitori.filter((f) => f.id).map((f) => ({ id: f.id, nome: f.nome || f.id })),
    ...cfg.agenti.map((a) => ({ id: a.id, nome: a.nome, tipo: 'agente' })),
  ];
  const picker = new ModelPicker({ motori: [], idPrefix: 'ai-settings', withEmpty: true, onChange: (v) => { def = v; } });
  let def = { motore: cfg.predefinito?.motore || '', modello: cfg.predefinito?.modello || '', provider: cfg.predefinito?.provider || '' };

  const save = async () => {
    show('');
    const used = new Set(cfg.fornitori.filter((f) => !fresh.has(f)).map((f) => f.id));
    for (const f of cfg.fornitori) {
      if (!f.indirizzo) throw new Error(tr('w-manca-indirizzo', { v0: f.nome || tr('w-servizio-senza-nome') }));
      if (!f.nome) f.nome = f.indirizzo.replace(/^https?:\/\//, '').split('/')[0];
      if (fresh.has(f)) {
        f.id = serviceId(f.nome, used);
        used.add(f.id);
        fresh.delete(f);
      }
    }
    cfg.predefinito = def.motore ? { motore: def.motore, ...(def.modello ? { modello: def.modello } : {}), ...(def.provider ? { provider: def.provider } : {}) } : undefined;
    for (const a of cfg.agenti) {
      if (!a.comando) throw new Error(tr('w-manca-comando', { nome: a.nome }));
    }
    if (comandiToccati) {
      const ids = new Set();
      for (const c of comandiLista) {
        if (!c.nome) throw new Error(tr('w-azione-rapida-non-ha-nome'));
        if (!c.istruzione) throw new Error(tr('w-manca-istruzione', { nome: c.nome }));
        if (!c.id) c.id = serviceId(c.nome, ids);
        if (ids.has(c.id)) throw new Error(tr('w-due-azioni-chiamano', { id: c.id }));
        ids.add(c.id);
        if (!c.chiede) delete c.chiede;
        if (!c.motore) delete c.motore;
      }
      cfg.comandi = comandiLista;
    } else delete cfg.comandi;
    await aiApi.salvaConfig(cfg);
    dimenticaComandi();
    agenti = await aiApi.agenti();
    app.ai = await aiApi.stato();
    for (const m of app.ai.motori || []) keyState.set(m.id, m.chiave);
    picker.setMotori(motoriPerPicker());
  };

  const render = () => {
    cards.replaceChildren(...cfg.fornitori.map((f, i) => {
      const field = (label, key, attrs = {}) => el('label', {}, label,
        el('input', { value: f[key] || '', ...attrs, oninput: (e) => { f[key] = e.target.value.trim(); } }));
      const k = keyState.get(f.id);
      const keyInput = el('input', { type: 'password', autocomplete: 'off', placeholder: k === 'presente' ? tr('w-chiave-salvata-scrivine-nuova-sostituirla') : tr('w-incolla-chiave-se-servizio-chiede') });
      const result = el('p', { class: 'meta ai-test' }, results.get(f) || '');
      const say = (t) => { results.set(f, t); result.textContent = t; };
      const keyStatus = k === 'presente' ? tr('w-salvata-portachiavi') : k === 'mancante' ? 'manca' : 'nessuna';
      return el('fieldset', { class: 'ai-provider' },
        el('legend', {}, f.nome || tr('w-servizio-compatibile-openai')),
        field(tr('name'), 'nome', { placeholder: tr('w-esempio-openrouter-ollama-llama-cpp') }),
        field(tr('w-indirizzo-base'), 'indirizzo', { ...PER_INDIRIZZI, placeholder: 'https://openrouter.ai/api/v1 · http://localhost:11434/v1 · http://localhost:8080/v1' }),
        el('label', {}, tr('w-chiave', { keyStatus }),
          el('span', { class: 'ai-row' }, keyInput,
            el('button', { type: 'button', class: 'btn-small', onclick: async () => {
              if (!keyInput.value.trim()) return;
              try {
                await save();
                await aiApi.salvaChiave(f.id, keyInput.value);
                keyInput.value = '';
                keyState.set(f.id, 'presente');
                app.ai = await aiApi.stato();
                render();
              } catch (e) { show(e.message); }
            } }, tr('w-salva-chiave')),
            k === 'presente' ? el('button', { type: 'button', class: 'btn-small', onclick: async () => {
              try {
                await aiApi.togliChiave(f.id);
                keyState.set(f.id, 'mancante');
                render();
              } catch (e) { show(e.message); }
            } }, tr('det-image-remove')) : null)),
        el('div', { class: 'ai-row' },
          el('button', { type: 'button', class: 'btn-small', onclick: async () => {
            say(tr('w-provo'));
            try {
              await save();
              const { modelli } = await aiApi.modelli(f.id, true);
              modelCache.set(f.id, modelli);
              say((modelli.length ? tr('ai-connected-examples', { n: modelli.length, examples: modelli.slice(0, 3).map((m) => m.id).join(', ') }) : tr('ai-connected', { n: modelli.length })));
              render();
            } catch (e) { say(tr('w-non-riesco-collegarmi', { message: e.message })); }
          } }, tr('w-prova-connessione')),
          el('button', { type: 'button', class: 'btn-small danger', onclick: () => {
            cfg.fornitori.splice(i, 1);
            if (def.motore === f.id) def = { motore: '', modello: '', provider: '' };
            render();
          } }, tr('w-rimuovi'))),
        result);
    }));
    if (!cfg.fornitori.length) cards.append(el('p', { class: 'meta' }, tr('w-nessun-servizio-aggiungine-serve-suo')));
    renderAgents();
    picker.setMotori(motoriPerPicker());
    picker.set(def);
  };

  // Gli agenti CLI: quelli conosciuti (trovati o no nel PATH) e quelli aggiunti a mano.
  const renderAgents = () => {
    const ids = new Set(cfg.agenti.map((a) => a.id));
    const extra = agenti.filter((a) => !ids.has(a.id) && a.noto);
    const rows = [...cfg.agenti.map((a) => ({ a, on: true, info: agenti.find((x) => x.id === a.id) })), ...extra.map((a) => ({ a, on: false, info: a }))];
    agentsBox.replaceChildren(...rows.map(({ a, on, info }) => {
      const found = info?.trovato;
      const status = el('p', { class: 'meta ai-test' }, found ? tr('w-trovato', { found }) : tr('w-non-trova-path-installalo-indica', { comando: a.comando }));
      const toggle = el('label', { class: 'ai-toggle' }, el('input', { type: 'checkbox', name: `agente-${a.id}`, checked: on, onchange: (e) => {
        if (e.target.checked) cfg.agenti.push({ id: a.id, nome: a.nome, comando: a.comando, argomenti: a.argomenti || [] });
        else {
          cfg.agenti = cfg.agenti.filter((x) => x.id !== a.id);
          if (def.motore === a.id) def = { motore: '', modello: '', provider: '' };
        }
        render();
      } }), (' ' + tr('w-usa-scrivistorie')));
      const fields = on ? [
        info?.noto ? null : el('label', {}, tr('name'), el('input', { value: a.nome, oninput: (e) => {
          a.nome = e.target.value.trim() || tr('w-agente');
          e.target.closest('fieldset').querySelector('legend').textContent = a.nome;
        } })),
        el('label', {}, tr('w-comando'), el('input', { value: a.comando, oninput: (e) => {
          a.comando = e.target.value.trim();
          status.textContent = tr('w-controlla-quando-salvi');
        } })),
        el('label', {}, tr('w-argomenti'), el('input', { value: (a.argomenti || []).join(' '), placeholder: tr('w-esempio-acp'), oninput: (e) => { a.argomenti = e.target.value.split(/\s+/).filter(Boolean); } })),
      ] : [];
      return el('fieldset', { class: `ai-provider${on ? '' : ' ai-agent-off'}`, 'data-agente': a.id },
        el('legend', {}, a.nome), toggle, ...fields, status,
        on && !info?.noto ? el('div', { class: 'ai-row' }, el('button', { type: 'button', class: 'btn-small danger', onclick: () => {
          cfg.agenti = cfg.agenti.filter((x) => x !== a);
          render();
        } }, tr('w-rimuovi'))) : null);
    }));
  };
  const DESTINAZIONI = [
    ['proposta', tr('w-proposta-accettare')],
    ['applica', tr('w-applica-subito-se-puoi-modificare')],
    ['figlio', tr('w-nuovo-documento-figlio')],
    ['commento', tr('w-commenti-testo')],
    ['pannello', tr('w-solo-risposta-dialogo')],
  ];
  const renderCommands = () => {
    const motori = motoriPerPicker();
    commandsBox.replaceChildren(...comandiLista.map((c, i) => {
      const touch = () => { comandiToccati = true; };
      const input = (label, key, attrs = {}) => el('label', {}, label, el('input', { value: c[key] || '', ...attrs, oninput: (e) => { c[key] = e.target.value.trim(); touch(); } }));
      const istr = el('textarea', { rows: 3, name: 'istruzione', oninput: (e) => { c.istruzione = e.target.value; touch(); } });
      istr.value = c.istruzione || '';
      return el('fieldset', { class: 'ai-provider ai-command', 'data-comando': c.id || '' },
        el('legend', {}, c.id ? `${c.nome} · /${c.id}` : (c.nome || tr('w-azione-nuova'))),
        input(tr('name'), 'nome', { name: 'nome' }),
        el('label', {}, tr('w-istruzione'), istr),
        el('p', { class: 'meta' }, tr('w-segnaposto-testo-selezionato-documento-risposta')),
        el('label', {}, tr('w-risultato'), el('select', { name: 'destinazione', onchange: (e) => { c.destinazione = e.target.value; touch(); } },
          ...DESTINAZIONI.map(([v, l]) => el('option', { value: v, selected: (c.destinazione || 'proposta') === v }, l)))),
        input(tr('w-domanda-prima-partire'), 'chiede', { name: 'chiede', placeholder: tr('w-facoltativa-esempio-lingua') }),
        el('label', {}, tr('w-motore'), el('select', { name: 'motore', onchange: (e) => { c.motore = e.target.value; touch(); } },
          el('option', { value: '' }, tr('w-quello-predefinito')),
          ...motori.map((m) => el('option', { value: m.id, selected: c.motore === m.id }, m.nome)))),
        el('div', { class: 'ai-row' },
          el('label', { class: 'ai-toggle' }, el('input', { type: 'checkbox', name: 'menu', checked: c.menu !== false, onchange: (e) => { c.menu = e.target.checked; touch(); } }), (' ' + tr('w-menu'))),
          el('button', { type: 'button', class: 'btn-small danger', onclick: () => { comandiLista.splice(i, 1); touch(); renderCommands(); } }, tr('w-rimuovi'))));
    }));
  };
  const num = (label, key, attrs = {}) => el('label', {}, label, el('input', {
    type: 'number', min: '0', step: attrs.step || '1', name: `limite-${key}`, value: cfg.limiti[key] ?? '', placeholder: attrs.placeholder || 'nessuno',
    oninput: (e) => {
      const v = e.target.value === '' ? null : Number(e.target.value);
      if (v == null || Number.isNaN(v)) delete cfg.limiti[key];
      else cfg.limiti[key] = v;
    },
  }));
  render();
  renderCommands();
  const d = dialog('ai-settings', tr('w-impostazioni-dell-ai'),
    el('h3', { class: 'ai-settings-h' }, tr('w-servizi-via-api')),
    el('p', { class: 'meta' }, tr('w-servizi-compatibili-openai-chat-completions')),
    cards,
    el('div', { class: 'ai-add-row' }, el('button', { type: 'button', class: 'btn-small', onclick: () => {
      const f = { id: '', nome: '', indirizzo: '' };
      fresh.add(f);
      cfg.fornitori.push(f);
      render();
      cards.lastElementChild?.querySelector('input')?.focus();
    } }, tr('w-aggiungi-servizio'))),
    // Gli agenti sono programmi del computer: sul telefono non ci sono.
    el('h3', { class: 'ai-settings-h solo-computer' }, tr('w-agenti-cli')),
    el('p', { class: 'meta solo-computer' }, tr('w-agenti-parlano-acp-tuo-accesso')),
    agentsBox,
    el('div', { class: 'ai-add-row solo-computer' }, el('button', { type: 'button', class: 'btn-small', onclick: () => {
      const nome = tr('w-agente');
      const used = new Set([...cfg.fornitori.map((f) => f.id), ...cfg.agenti.map((a) => a.id)]);
      cfg.agenti.push({ id: serviceId(nome, used), nome, comando: '', argomenti: [] });
      render();
      agentsBox.querySelector('fieldset:last-of-type input:not([type=checkbox])')?.focus();
    } }, tr('w-aggiungi-altro-agente'))),
    el('fieldset', { class: 'ai-provider' }, el('legend', {}, tr('w-motore-modello-predefiniti')),
      el('p', { class: 'meta' }, tr('w-usano-quando-crei-dialogo-ogni')),
      picker.el),
    el('h3', { class: 'ai-settings-h' }, tr('w-azioni-rapide')),
    el('p', { class: 'meta' }, tr('w-menu-selezione-come-nome-dialogo')),
    commandsBox,
    el('div', { class: 'ai-add-row' },
      el('button', { type: 'button', class: 'btn-small', onclick: () => {
        comandiLista.push({ id: '', nome: '', istruzione: '', destinazione: 'proposta', menu: true });
        comandiToccati = true;
        renderCommands();
        commandsBox.lastElementChild?.querySelector('input')?.focus();
      } }, tr('w-aggiungi-azione')),
      el('button', { type: 'button', class: 'btn-small', onclick: async () => {
        delete cfg.comandi;
        comandiToccati = false;
        try {
          await aiApi.salvaConfig(cfg);
          dimenticaComandi();
          comandiLista = (await comandi()).map((c) => ({ ...c }));
          renderCommands();
        } catch (e) { show(e.message); }
      } }, tr('w-ripristina-quelle-predefinite'))),
    el('fieldset', { class: 'ai-provider ai-limits' }, el('legend', {}, tr('w-limiti')),
      el('p', { class: 'meta' }, tr('w-spesa-conta-solo-costi-servizi')),
      num(tr('w-giri-strumenti-risposta'), 'giri', { placeholder: '8' }),
      num(tr('w-durata-massima-risposta-secondi'), 'secondi', { placeholder: '300' }),
      num(tr('w-spesa-massima-risposta'), 'spesa', { step: '0.01' }),
      num(tr('w-spesa-massima-dialogo'), 'spesa_dialogo', { step: '0.01' }),
      num(tr('w-spesa-massima-giorno'), 'spesa_giorno', { step: '0.01' })),
    err,
    el('div', { class: 'dialog-buttons' },
      el('button', { type: 'button', onclick: () => d.close() }, tr('close')),
      el('button', { type: 'button', class: 'btn-primary', onclick: async () => {
        try {
          await save();
          d.close();
          app.toast?.(tr('w-impostazioni-dell-ai-salvate'));
        } catch (e) { show(e.message); }
      } }, tr('w-salva'))));
  d.classList.add('ai-settings');
}

// --- azioni rapide ---------------------------------------------------------------

const RESULT_KEY = 'cs-ai-risultato';

function savedResult() {
  try {
    return localStorage.getItem(RESULT_KEY) || 'proposta';
  } catch {
    return 'proposta';
  }
}

function saveResult(v) {
  try {
    localStorage.setItem(RESULT_KEY, v);
  } catch {
    // niente: la scelta vale per questa volta
  }
}

/**
 * Il menu ✨ sulla selezione: un'azione rapida apre un dialogo nuovo con il comando, accanto
 * al testo. Se il comando ha una domanda («In che lingua?»), la si chiede nel menu stesso.
 */
export async function openQuickActions(app, space, anchor) {
  document.querySelector('.ai-quick')?.remove();
  const sel = app.recentSelection?.(space);
  if (!sel) return app.toast?.(tr('w-seleziona-prima-pezzo-testo'));
  let elenco;
  try {
    elenco = (await comandi()).filter((c) => c.menu);
  } catch (e) {
    return app.toast?.(e.message, 'error');
  }
  const contesto = [{ tipo: 'selezione', oggetto: sel.id, blocchi: sel.blocchi, testo: sel.testo }];
  // Dove va il risultato: si sceglie qui, per tutte le azioni (si ricorda l'ultima scelta).
  const session = app.sessions?.get(sel.id);
  const canText = !session || session.canEditText !== false;
  const canCreate = app.canEdit ? app.canEdit(space) : true;
  const RISULTATI = [
    ['proposta', tr('w-proposte-accettare'), true],
    ['applica', tr('w-testo-nuovo-posto-selezione'), canText],
    ['figlio', tr('w-nuovo-documento-figlio'), canCreate && canText],
    ['pannello', tr('w-risposta-dialogo'), true],
  ];
  let scelta = savedResult();
  if (!RISULTATI.some(([v, , ok]) => v === scelta && ok)) scelta = 'proposta';
  const results = el('fieldset', { class: 'ai-quick-dest' }, el('legend', { class: 'meta' }, tr('w-risultato-2')),
    ...RISULTATI.map(([v, label, ok]) => el('label', { class: `ai-quick-radio${ok ? '' : ' disabled'}`, title: ok ? '' : tr('w-non-hai-permesso') },
      el('input', { type: 'radio', name: 'ai-risultato', value: v, checked: v === scelta, disabled: !ok, onchange: () => {
        scelta = v;
        saveResult(v);
      } }), ` ${label}`)));
  const close = () => {
    box.remove();
    document.removeEventListener('mousedown', outside, true);
    document.removeEventListener('keydown', esc, true);
  };
  const outside = (e) => { if (!box.contains(e.target)) close(); };
  const esc = (e) => { if (e.key === 'Escape') { e.preventDefault(); close(); } };
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const run = async (c, richiesta = '') => {
    err.hidden = true;
    try {
      const r = await aiApi.azione(space, { comando: c.id, contesto, richiesta, destinazione: scelta });
      close();
      app.openDialog(space, r.dialogo, c.nome);
    } catch (e) {
      err.textContent = e.message;
      err.hidden = false;
    }
  };
  const ask = (c) => {
    const input = el('input', { class: 'ai-quick-ask', placeholder: c.chiede, 'aria-label': c.chiede, onkeydown: (e) => {
      if (e.key === 'Enter' && input.value.trim()) { e.preventDefault(); run(c, input.value.trim()); }
    } });
    list.replaceChildren(el('p', { class: 'meta' }, `${c.nome}: ${c.chiede}`), input,
      el('div', { class: 'ai-row' }, el('button', { type: 'button', class: 'btn-small btn-primary', onclick: () => input.value.trim() && run(c, input.value.trim()) }, tr('w-vai'))));
    input.focus();
  };
  const list = el('div', { class: 'ai-quick-list', role: 'menu' }, ...elenco.map((c) => el('button', {
    type: 'button', role: 'menuitem', class: 'ai-quick-item', 'data-comando': c.id, title: c.istruzione,
    onclick: () => (c.chiede ? ask(c) : run(c)),
  }, c.nome)));
  if (!elenco.length) list.append(el('p', { class: 'meta' }, tr('w-nessuna-azione-rapida-aggiungile-nelle')));
  const box = el('div', { class: 'ai-quick', role: 'dialog', 'aria-label': tr('w-azioni-rapide-dell-ai') },
    el('div', { class: 'ai-quick-head meta' }, tr('w-sulla-selezione')), results, list, err);
  document.body.append(box);
  const r = anchor?.getBoundingClientRect?.();
  if (r) {
    box.style.left = `${Math.max(8, Math.min(r.left, window.innerWidth - box.offsetWidth - 8))}px`;
    box.style.top = `${r.bottom + 4}px`;
  }
  box.querySelector('button')?.focus();
  setTimeout(() => {
    document.addEventListener('mousedown', outside, true);
    document.addEventListener('keydown', esc, true);
  });
}

// --- consumi e istruzioni dello spazio ---------------------------------------------

const soldi = (v, valute) => {
  const val = valute.length === 1 ? ` ${valute[0]}` : '';
  return `${v < 0.01 && v > 0 ? v.toFixed(4) : v.toFixed(2)}${val}`;
};

/** Le chiamate all'AI: per giorno, per spazio e le ultime, con i costi dichiarati dai servizi. */
export async function openConsumi(app) {
  let c;
  try {
    c = await aiApi.consumi();
  } catch (e) {
    return dialog('ai-consumi', tr('w-consumi-dell-ai'), el('p', { class: 'dialog-error' }, e.message));
  }
  const tot = (t) => [
    `${t.chiamate}`,
    `${kTok(t.token_in)} / ${kTok(t.token_out)}`,
    t.chiamate === t.senza_costo ? '—' : `${soldi(t.costo, c.valute)}${t.senza_costo ? ` (+${t.senza_costo} senza costo)` : ''}`,
  ];
  const table = (head, rows) => el('table', { class: 'ai-consumi-table' },
    el('thead', {}, el('tr', {}, ...head.map((h) => el('th', {}, h)))),
    el('tbody', {}, ...rows.map((r) => el('tr', {}, ...r.map((x) => el('td', {}, x))))));
  const lim = c.limiti || {};
  const limiti = [
    lim.spesa != null ? tr('w-risposta', { spesa: lim.spesa }) : null,
    lim.spesa_dialogo != null ? tr('w-dialogo-2', { spesa_dialogo: lim.spesa_dialogo }) : null,
    lim.spesa_giorno != null ? tr('w-giorno', { spesa_giorno: lim.spesa_giorno }) : null,
  ].filter(Boolean);
  const vuoto = !c.ultime.length;
  dialog('ai-consumi', tr('w-consumi-dell-ai'),
    el('p', { class: 'meta' }, (tr('w-tue-chiamate-token-costi-come') + ' '),
      limiti.length ? tr('w-limiti-spesa', { v0: limiti.join(', ') }) : tr('w-nessun-limite-spesa-impostano-nelle')),
    vuoto ? el('p', { class: 'meta' }, tr('w-ancora-nessuna-chiamata')) : null,
    vuoto ? null : el('h3', { class: 'ai-settings-h' }, tr('w-spazio')),
    vuoto ? null : table([tr('import-space'), tr('w-chiamate'), tr('w-token-out'), tr('w-costo')], c.spazi.map((s) => [s.nome, ...tot(s.totale)])),
    vuoto ? null : el('h3', { class: 'ai-settings-h' }, tr('w-giorno-2')),
    vuoto ? null : table([tr('w-giorno-3'), tr('w-chiamate'), tr('w-token-out'), tr('w-costo')], c.giorni.map((g) => [g.giorno, ...tot(g.totale)])),
    vuoto ? null : el('h3', { class: 'ai-settings-h' }, tr('w-ultime-chiamate')),
    vuoto ? null : table([tr('field-when'), tr('w-motore'), tr('w-esito'), tr('w-token'), tr('w-costo')], c.ultime.map((x) => [
      new Date(x.il).toLocaleString(),
      `${x.motore}${x.modello ? ` · ${x.modello}` : ''}`,
      x.stato,
      `${kTok(x.token_in || 0)} / ${kTok(x.token_out || 0)}`,
      x.costo != null ? `${x.costo < 0.01 ? x.costo.toFixed(4) : x.costo.toFixed(2)}${x.valuta ? ` ${x.valuta}` : ''}` : '—',
    ])));
}

/** Le istruzioni per l'AI di uno spazio: le legge chi usa l'AI, le scrive il proprietario. */
export async function openSpaceInstructions(app, space, canEdit) {
  let cur;
  try {
    cur = (await aiApi.istruzioni(space)).istruzioni || '';
  } catch (e) {
    return dialog('ai-istruzioni', tr('w-istruzioni-ai'), el('p', { class: 'dialog-error' }, e.message));
  }
  const area = el('textarea', { class: 'ai-istruzioni-text', rows: 10, readonly: !canEdit, placeholder: tr('w-esempio-romanzo-terza-persona-passato') });
  area.value = cur;
  const err = el('p', { class: 'dialog-error', role: 'alert', hidden: true });
  const d = dialog('ai-istruzioni', tr('w-istruzioni-ai-2', { v0: app.spaceName?.(space) || 'spazio' }),
    el('p', { class: 'meta' }, canEdit
      ? tr('w-valgono-tutti-dialoghi-azioni-rapide')
      : tr('w-scrive-proprietario-dello-spazio-valgono')),
    area, err,
    el('div', { class: 'dialog-buttons' },
      el('button', { type: 'button', onclick: () => d.close() }, tr('close')),
      canEdit ? el('button', { type: 'button', class: 'btn-primary', onclick: async () => {
        try {
          await aiApi.salvaIstruzioni(space, area.value);
          d.close();
          app.toast?.(tr('w-istruzioni-salvate'));
        } catch (e) {
          err.textContent = e.message;
          err.hidden = false;
        }
      } }, tr('w-salva')) : null));
  area.focus();
}
