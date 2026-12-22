// Vista "Linea del tempo": una barra verticale con gli elementi (e i paragrafi) che hanno una
// data della storia, nell'ordine del calendario fondamentale (vedi docs/calendari.md).
//
// A sinistra la linea principale, con le date nel fondamentale; accanto, una linea parallela
// per ogni calendario aggiuntivo, disegnata solo nel periodo che copre e con le sue date. Una
// data scritta in un aggiuntivo ha il punto pieno sulla sua linea e la data calcolata sulla
// principale. Un separatore a ogni anno nuovo (del fondamentale, e degli aggiuntivi sulle
// loro linee); inizio e fine degli aggiuntivi sono segnati. Tra due voci lontane la barra si
// allunga un poco. Clic: i dettagli; doppio clic (o Invio): apre il testo, al paragrafo se è
// una data di paragrafo.

import { t as tr } from './i18n.js';

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === 'class') e.className = v;
    else if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (v !== undefined && v !== null && v !== false) e.setAttribute(k, v === true ? '' : v);
  }
  for (const c of children) if (c !== null && c !== undefined) e.append(c);
  return e;
}

/** Lo spazio in più (in pixel) tra due voci distanti `days` giorni: cresce piano. */
export function gapFor(days) {
  if (!(days > 0)) return 0;
  return Math.min(80, Math.round(Math.log10(1 + days) * 14));
}

export class TimelineView {
  /**
   * `tab`: la scheda ({kind: 'tempo', space, family, hiddenTracks}). `fetchTimeline(q)`,
   * `onSelect(id)`, `onOpen(id, block)`, `onChange()`.
   */
  constructor(host, tab, { fetchTimeline, onSelect, onOpen, onChange }) {
    this.tab = tab;
    this.fetchTimeline = fetchTimeline;
    this.onSelect = onSelect;
    this.onOpen = onOpen;
    this.onChange = onChange;
    // Quale linea del tempo: ogni calendario fondamentale (dello spazio, di un romanzo, di un
    // progetto…) ha la sua.
    this.familySel = el('select', {
      class: 'timeline-family',
      'aria-label': tr('w-linea-tempo-quale-calendario-fondamentale'),
      onchange: (e) => { tab.family = e.target.value || null; tab.calendar = null; tab.near = null; this.onChange(); this.load(); },
    });
    this.familyLabel = el('label', {}, (tr('w-linea-tempo') + ' '), this.familySel);
    // Quali linee parallele (calendari aggiuntivi) mostrare.
    this.tracksBox = el('span', { class: 'timeline-tracks' });
    this.find = el('input', {
      type: 'search',
      class: 'timeline-find',
      placeholder: tr('w-filtra-2'),
      'aria-label': tr('w-filtra-voci'),
      value: tab.filter || '',
      oninput: (e) => { tab.filter = e.target.value; this.render(); this.onChange(); },
    });
    this.paragraphs = el('input', { type: 'checkbox', onchange: (e) => { tab.noParagraphs = !e.target.checked; this.render(); this.onChange(); } });
    this.paragraphs.checked = !tab.noParagraphs;
    this.count = el('span', { class: 'timeline-count' });
    this.bar = el(
      'div',
      { class: 'timeline-bar' },
      this.familyLabel,
      this.tracksBox,
      el('label', { class: 'check', title: tr('w-mostra-anche-paragrafi-data') }, this.paragraphs, (' ' + tr('w-paragrafi'))),
      this.find,
      this.count,
    );
    this.body = el('div', { class: 'timeline-stage' });
    this.el = el('div', { class: 'timeline-view' }, this.bar, this.body);
    host.append(this.el);
  }

  async load() {
    try {
      this.data = await this.fetchTimeline({ family: this.tab.family || null, calendar: this.tab.calendar || null, near: this.tab.near || null });
      this.tab.calendar = null;
    } catch (e) {
      this.body.innerHTML = '';
      this.body.append(el('p', { class: 'empty' }, tr('w-linea-tempo-non-carica', { message: e.message })));
      return;
    }
    // Si ricorda la famiglia mostrata, così ricaricando resta quella.
    if (this.data.family && this.tab.family !== this.data.family) {
      this.tab.family = this.data.family;
      this.tab.near = null;
      this.onChange();
    }
    this.familySel.innerHTML = '';
    for (const f of this.data.families) {
      this.familySel.append(el('option', { value: f.id }, f.scope_title ? `${f.name} — ${f.scope_title}` : tr('w-tutto-spazio', { name: f.name })));
    }
    this.familySel.value = this.data.family || '';
    this.familyLabel.hidden = this.data.families.length < 2;
    this.tracksBox.innerHTML = '';
    const hidden = new Set(this.tab.hiddenTracks || []);
    for (const c of this.data.calendars.filter((x) => !x.fundamental)) {
      const box = el('input', {
        type: 'checkbox',
        onchange: (e) => {
          const h = new Set(this.tab.hiddenTracks || []);
          if (e.target.checked) h.delete(c.id); else h.add(c.id);
          this.tab.hiddenTracks = [...h];
          this.render();
          this.onChange();
        },
      });
      box.checked = !hidden.has(c.id);
      this.tracksBox.append(el('label', { class: 'check', title: tr('w-linea-parallela', { name: c.name, span: c.span }) }, box, ` ${c.name}`));
    }
    this.render();
  }

  refresh() {
    return this.load();
  }

  render() {
    const d = this.data;
    if (!d) return;
    this.body.innerHTML = '';
    if (!d.families.length) {
      this.body.append(
        el('div', { class: 'empty timeline-empty' },
          el('p', {}, tr('w-nello-spazio-non-c-ancora')),
          el('p', {}, tr('w-crea-elemento-tipo-calendario-mesi')),
          el('button', { type: 'button', class: 'btn-small', 'data-action': 'new-object', 'data-space': this.tab.space, 'data-type': 'calendario' }, tr('w-nuovo-calendario'))));
      return;
    }
    const words = (this.tab.filter || '').toLowerCase().split(/\s+/).filter(Boolean);
    const items = d.items.filter((i) => {
      if (this.tab.noParagraphs && i.block) return false;
      if (!words.length) return true;
      const t = `${i.title} ${i.excerpt} ${i.date} ${i.main} ${(i.parallel || []).map((p) => p.date).join(' ')}`.toLowerCase();
      return words.every((w) => t.includes(w));
    });
    this.count.textContent = items.length === d.items.length ? tr('w-voci', { length: d.items.length }) : tr('w-testo-2', { length: items.length, length1: d.items.length });
    if (!items.length) {
      this.body.append(el('p', { class: 'empty' }, d.items.length ? tr('w-nessuna-voce-questi-filtri') : tr('w-ancora-nessuna-data-questa-linea')));
    }
    const hidden = new Set(this.tab.hiddenTracks || []);
    const fund = d.calendars.find((c) => c.fundamental);
    const tracks = d.calendars.filter((c) => !c.fundamental && !hidden.has(c.id));
    // Il periodo di ogni linea parallela, dai segni di inizio e fine.
    const span = new Map(tracks.map((t) => [t.id, { from: -Infinity, to: Infinity }]));
    for (const m of d.marks) {
      const sp = span.get(m.calendar);
      if (sp && m.kind === 'start') sp.from = m.pos;
      if (sp && m.kind === 'end') sp.to = m.pos;
    }
    const covers = (t, pos) => { const sp = span.get(t.id); return pos >= sp.from && pos <= sp.to; };
    const columns = `var(--date-w) 24px ${tracks.map(() => 'var(--track-w)').join(' ')} minmax(0, 1fr)`;
    const line = el('ol', { class: `timeline-line${tracks.length ? ' has-tracks' : ''}`, 'aria-label': tr('menu-timeline'), style: `--cols: ${columns}` });
    // Una cella di linea parallela: la linea (se il calendario copre quel punto), il punto,
    // il testo.
    const trackCell = (t, pos, text, { dot = null, cls = '' } = {}) => {
      const on = covers(t, pos);
      return el('span', { class: `timeline-track${on ? ' on' : ''}${cls ? ` ${cls}` : ''}`, 'data-calendar': t.id },
        dot ? el('span', { class: `timeline-dot ${dot}`, 'aria-hidden': 'true' }) : null,
        on && text ? el('span', { class: 'timeline-track-text' }, text) : null);
    };
    if (tracks.length) {
      line.append(el('li', { class: 'timeline-heads', 'aria-hidden': 'true' },
        el('span', { class: 'timeline-head-main' }, fund ? fund.name : ''),
        el('span'),
        ...tracks.map((t) => el('span', { class: 'timeline-head-track', title: t.span }, t.name)),
        el('span')));
    }
    // Voci e segni in ordine sull'asse (a pari punto: prima gli inizi, poi le voci, poi le fini).
    const rank = (r) => (r.mark ? (r.mark.kind === 'start' ? 0 : 2) : 1);
    const rows = [
      ...items.map((i) => ({ pos: i.pos, item: i })),
      ...d.marks.filter((m) => span.has(m.calendar)).map((m) => ({ pos: m.pos, mark: m })),
    ].sort((a, b) => a.pos - b.pos || rank(a) - rank(b));
    let lastYear = null;
    const lastTrackYear = new Map();
    let lastPos = null;
    for (const r of rows) {
      const gap = lastPos === null ? 0 : gapFor(r.pos - lastPos);
      lastPos = r.pos;
      if (r.mark) {
        const m = r.mark;
        const t = tracks.find((x) => x.id === m.calendar);
        const text = m.kind === 'start' ? `inizia «${m.name}»` : tr('w-finisce', { name: m.name });
        line.append(el('li', { class: `timeline-mark is-${m.kind}`, style: gap ? `--pt: ${gap}px` : null },
          el('span', { class: 'timeline-date' }, m.main),
          el('span'),
          ...tracks.map((x) => (x === t
            ? trackCell(x, m.pos, m.date, { dot: 'mark', cls: `mark-${m.kind}` })
            : trackCell(x, m.pos, ''))),
          el('span', { class: 'timeline-mark-text' }, text)));
        if (m.kind === 'start') lastTrackYear.set(m.calendar, m.date);
        continue;
      }
      const i = r.item;
      const par = new Map((i.parallel || []).map((p) => [p.calendar, p]));
      // Un separatore quando cambia l'anno del fondamentale o di una linea parallela.
      const newYear = i.year && i.year !== lastYear;
      const trackYears = tracks.map((t) => {
        const p = par.get(t.id);
        return p && p.year !== lastTrackYear.get(t.id) ? p.year : null;
      });
      if (newYear || trackYears.some(Boolean)) {
        line.append(el('li', { class: 'timeline-year', 'aria-hidden': 'true', style: gap ? `--pt: ${gap}px` : null },
          el('span', { class: 'timeline-year-main' }, newYear ? el('span', { class: 'chip' }, i.year) : null),
          el('span'),
          ...tracks.map((t, k) => trackCell(t, i.pos, trackYears[k] ? el('span', { class: 'chip' }, trackYears[k]) : null)),
          el('span')));
        lastYear = i.year || lastYear;
        tracks.forEach((t, k) => { if (trackYears[k]) lastTrackYear.set(t.id, trackYears[k]); });
      }
      const id = i.block ? `${i.object}:${i.block}` : i.object;
      const own = i.calendar_id !== (fund && fund.id);
      const date = el('div', { class: 'timeline-date', title: own ? `Calcolata dal calendario «${i.calendar}»: ${i.date}` : null }, i.main || i.date);
      // Nel pannello stretto le linee parallele non ci stanno: le loro date vanno sotto.
      const inline = (i.parallel || []).filter((p) => !hidden.has(p.calendar));
      if (inline.length) {
        date.append(el('span', { class: 'timeline-own timeline-par-inline' }, inline.map((p) => {
          const c = d.calendars.find((x) => x.id === p.calendar);
          return `${p.date}${c ? ` (${c.name})` : ''}`;
        }).join(' · ')));
      }
      if (own && !inline.some((p) => p.own)) {
        date.append(el('span', { class: 'timeline-own' }, `${i.date} (${i.calendar})`));
      }
      const card = el(
        'div',
        { class: 'timeline-card' },
        el('div', { class: 'timeline-head' },
          i.title ? el('strong', { class: 'timeline-title' }, i.title) : el('em', { class: 'timeline-title' }, tr('untitled')),
          el('span', { class: 'timeline-kind' }, i.block ? tr('w-paragrafo', { type_label: i.type_label }) : i.type_label)),
        i.excerpt ? el('p', { class: 'timeline-excerpt' }, i.excerpt) : null,
      );
      line.append(
        el('li', {
          class: `timeline-item${i.block ? ' is-paragraph' : ''}${own ? ' is-other' : ''}${this.selected === id ? ' selected' : ''}`,
          'data-id': i.object,
          'data-block': i.block || null,
          tabindex: '0',
          style: gap && !(newYear || trackYears.some(Boolean)) ? `--pt: ${gap}px` : null,
          onclick: () => this.select(id, i.object),
          ondblclick: () => this.onOpen(i.object, i.block),
          onkeydown: (e) => { if (e.key === 'Enter') this.onOpen(i.object, i.block); },
        },
        date,
        el('span', { class: 'timeline-dot', 'aria-hidden': 'true' }),
        ...tracks.map((t) => {
          const p = par.get(t.id);
          return trackCell(t, i.pos, p ? p.date : '', { dot: p ? (p.own ? 'own' : 'tick') : null, cls: p && p.own ? 'is-own' : '' });
        }),
        card),
      );
    }
    this.body.append(line);
    if (d.problems.length) {
      const list = el('ul');
      for (const p of d.problems) {
        list.append(el('li', {}, el('a', { href: '#', 'data-open': p.object, 'data-space': this.tab.space }, p.title || tr('untitled')), `: ${p.problem}`));
      }
      this.body.append(el('div', { class: 'timeline-problems', role: 'note' }, el('strong', {}, tr('w-date-senza-posto-sulla-linea')), list));
    }
    const warn = d.calendars.filter((c) => c.warnings.length);
    if (warn.length) {
      const list = el('ul');
      for (const c of warn) for (const w of c.warnings) list.append(el('li', {}, `${c.name}: ${w}`));
      this.body.append(el('div', { class: 'timeline-problems', role: 'note' }, el('strong', {}, tr('w-calendari')), list));
    }
  }

  select(key, object) {
    this.selected = key;
    this.tab.selected = object;
    for (const li of this.body.querySelectorAll('.timeline-item')) {
      li.classList.toggle('selected', (li.dataset.block ? `${li.dataset.id}:${li.dataset.block}` : li.dataset.id) === key);
    }
    this.onSelect(object);
  }

  destroy() {
    this.el.remove();
  }
}
