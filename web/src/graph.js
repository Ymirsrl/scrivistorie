// Vista "Grafo": le relazioni disegnate con Cytoscape.js.
//
// Di solito mostra il **gruppo** di un elemento (`tab.root`): l'elemento, tutto ciò che contiene
// nell'albero, i collegamenti tra loro e quelli verso elementi esterni, che si vedono più
// chiari e tratteggiati. Tutto lo spazio solo quando lo si chiede (`tab.root` vuoto): in uno
// spazio grande con gruppi separati, caricarli tutti è lento e confonde.
//
// Il server manda il gruppo già pronto, con i nomi dello schema; qui si filtrano tipi,
// collegamenti dell'albero ed elementi senza collegamenti. Lo stato sta nella scheda e si
// ricorda con la disposizione dei pannelli.
//
// Clic su un elemento: i suoi dettagli nella colonna destra. Doppio clic: lo apre.
// Clic destro: il grafo passa al gruppo di quell'elemento (← per tornare indietro).

import cytoscape from 'cytoscape';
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

/** Forma e colore dei tipi del nucleo; gli altri prendono un colore dalla tavolozza. */
const TYPE_STYLE = {
  personaggio: ['ellipse', '#c8604f'],
  luogo: ['round-diamond', '#4f8f6a'],
  oggetto: ['round-hexagon', '#c3962c'],
  scena: ['round-rectangle', '#3b6e8f'],
  capitolo: ['round-rectangle', '#5d82ab'],
  racconto: ['round-rectangle', '#7a6fb0'],
  libro: ['barrel', '#6b5ca5'],
  articolo: ['round-rectangle', '#8a7d62'],
  progetto: ['round-tag', '#5f5a52'],
  appunto: ['round-rectangle', '#9a9488'],
};
const PALETTE = ['#a0527a', '#2f8f9d', '#8f6d3b', '#5b8c3a', '#9c5fb5', '#b5654a', '#3f7f6f'];

export function typeStyle(type) {
  if (TYPE_STYLE[type]) return TYPE_STYLE[type];
  let h = 0;
  for (const ch of type) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return ['ellipse', PALETTE[h % PALETTE.length]];
}

const LAYOUTS = [
  ['cose', tr('w-forze')],
  ['concentric', tr('w-cerchi-concentrici')],
  ['breadthfirst', tr('tab-tree')],
  ['circle', tr('w-cerchio')],
];

/**
 * Gli elementi da mostrare, dati il grafo e i filtri: `{ nodes, edges }` con gli id visibili.
 * Pura, per le prove.
 */
export function visibleGraph(graph, { hidden = [], tree = true, isolated = false } = {}) {
  const hide = new Set(hidden);
  const nodes = new Map(graph.nodes.filter((n) => !hide.has(n.type)).map((n) => [n.id, n]));
  const edges = graph.edges.filter((e) => (tree || !e.structural) && nodes.has(e.source) && nodes.has(e.target));
  const keep = new Set(isolated ? nodes.keys() : edges.flatMap((e) => [e.source, e.target]));
  // La radice del gruppo si vede sempre, anche senza collegamenti.
  if (graph.root && nodes.has(graph.root)) keep.add(graph.root);
  return { nodes: [...keep].map((id) => nodes.get(id)), edges };
}

function cssVar(name, fallback) {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || fallback;
}

export class GraphView {
  /**
   * `tab`: la scheda, con lo stato dei filtri (si modifica qui).
   * `fetchGraph(root)`: il gruppo di `root`, o tutto lo spazio se `root` è vuoto.
   * `onSelect(id|null)`, `onOpen(id)`, `onChange()` (stato della scheda cambiato).
   */
  constructor(host, tab, { fetchGraph, onSelect, onOpen, onChange }) {
    this.tab = tab;
    this.fetchGraph = fetchGraph;
    this.onSelect = onSelect;
    this.onOpen = onOpen;
    this.onChange = onChange;
    this.graph = { nodes: [], edges: [] };
    // Le schede salvate da una versione precedente avevano "focus" al posto di "root".
    if (tab.root === undefined) tab.root = tab.focus || null;
    delete tab.focus;
    delete tab.depth;
    tab.history = tab.history || [];
    tab.hidden = tab.hidden || [];
    tab.layout = tab.layout || 'cose';
    if (tab.tree === undefined) tab.tree = true;

    this.focusBox = el('span', { class: 'graph-focus' });
    this.legend = el('div', { class: 'graph-legend', role: 'group', 'aria-label': tr('tab-types') });
    this.canvas = el('div', { class: 'graph-canvas' });
    this.empty = el('div', { class: 'graph-empty', hidden: true }, tr('w-nessun-collegamento-mostrare-questi-filtri'));
    const check = (key, label, title) => {
      const input = el('input', { type: 'checkbox', onchange: (e) => { tab[key] = e.target.checked; this.changed(); } });
      input.checked = !!tab[key];
      return el('label', { class: 'graph-check', title }, input, ` ${label}`);
    };
    const layout = el('select', { class: 'graph-layout', 'aria-label': tr('w-disposizione'), onchange: (e) => { tab.layout = e.target.value; this.onChange(); this.runLayout(); } });
    for (const [k, l] of LAYOUTS) layout.append(el('option', { value: k }, l));
    layout.value = tab.layout;
    this.find = el('input', { class: 'graph-find', type: 'search', placeholder: tr('w-trova'), 'aria-label': tr('w-trova-elemento'), onkeydown: (e) => this.findKey(e), oninput: () => this.highlightFind() });
    this.bar = el(
      'div',
      { class: 'graph-bar' },
      this.focusBox,
      check('tree', tr('tab-tree'), tr('w-mostra-anche-collegamenti-dell-albero')),
      check('isolated', tr('w-senza-collegamenti'), tr('w-mostra-anche-elementi-non-hanno')),
      layout,
      el('button', { class: 'btn-small', type: 'button', title: tr('w-mostra-tutto-grafo'), onclick: () => this.cy && this.fit() }, tr('w-adatta')),
      this.find,
    );
    this.el = el('div', { class: 'graph-view' }, this.bar, this.legend, el('div', { class: 'graph-stage' }, this.canvas, this.empty));
    host.append(this.el);

    this.cy = cytoscape({
      container: this.canvas,
      style: this.style(),
      minZoom: 0.2,
      maxZoom: 3,
      wheelSensitivity: 0.3,
      boxSelectionEnabled: false,
    });
    this.canvas.graphView = this; // per le prove nel browser
    this.cy.on('tap', 'node', (e) => this.select(e.target.id()));
    this.cy.on('tap', (e) => { if (e.target === this.cy) this.select(null); });
    this.cy.on('dbltap', 'node', (e) => this.onOpen(e.target.id()));
    this.cy.on('cxttap', 'node', (e) => this.setRoot(e.target.id()));
    this.cy.on('mouseover', 'node', (e) => this.hover(e.target));
    this.cy.on('mouseout', 'node', () => this.hover(null));
    // Tema chiaro o scuro: i colori di etichette e collegamenti seguono quelli dell'app.
    this.themeObserver = new MutationObserver(() => this.cy.style(this.style()));
    this.themeObserver.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    this.media = window.matchMedia('(prefers-color-scheme: dark)');
    this.onMedia = () => this.cy.style(this.style());
    this.media.addEventListener('change', this.onMedia);
    this.resize = new ResizeObserver(() => this.cy.resize());
    this.resize.observe(this.canvas);
  }

  style() {
    const text = cssVar('--text', '#2b2924');
    const text2 = cssVar('--text-2', '#6b665c');
    const surface = cssVar('--surface', '#fffefb');
    const border = cssVar('--border', '#d9d4c9');
    const accent = cssVar('--accent', '#3b6e8f');
    return [
      {
        selector: 'node',
        style: {
          shape: 'data(shape)',
          'background-color': 'data(color)',
          width: 'data(size)',
          height: 'data(size)',
          label: 'data(label)',
          color: text,
          'font-size': 11,
          'text-valign': 'bottom',
          'text-margin-y': 4,
          'text-wrap': 'ellipsis',
          'text-max-width': 120,
          'text-background-color': surface,
          'text-background-opacity': 0.75,
          'text-background-padding': 1,
          'border-width': 0,
        },
      },
      { selector: 'node.focus', style: { 'border-width': 3, 'border-color': accent } },
      { selector: 'node.external', style: { 'background-opacity': 0.45, 'border-width': 1.5, 'border-style': 'dashed', 'border-color': text2, color: text2 } },
      { selector: 'node:selected', style: { 'border-width': 3, 'border-color': text, 'overlay-opacity': 0 } },
      { selector: 'node.found', style: { 'border-width': 3, 'border-color': '#e9a15f' } },
      {
        selector: 'edge',
        style: {
          width: 1.5,
          'line-color': border,
          'curve-style': 'bezier',
          'target-arrow-shape': 'triangle',
          'target-arrow-color': border,
          'arrow-scale': 0.8,
          label: 'data(label)',
          'font-size': 9,
          color: text2,
          'text-rotation': 'autorotate',
          'text-background-color': surface,
          'text-background-opacity': 0.85,
          'text-background-padding': 1,
          'text-opacity': 0,
        },
      },
      { selector: 'edge.symmetric', style: { 'target-arrow-shape': 'none' } },
      { selector: 'edge.structural', style: { 'line-style': 'dashed', 'line-dash-pattern': [5, 4] } },
      { selector: 'edge.free', style: { 'line-style': 'dotted' } },
      { selector: 'edge.labels, edge.near', style: { 'text-opacity': 1 } },
      { selector: 'edge.near', style: { 'line-color': text2, 'target-arrow-color': text2, width: 2 } },
      { selector: '.faded', style: { opacity: 0.15 } },
    ];
  }

  async load() {
    const root = this.tab.root;
    this.empty.textContent = tr('loading');
    this.empty.hidden = false;
    let graph;
    try {
      graph = await this.fetchGraph(root);
    } catch (_) {
      // L'elemento non c'è più (eliminato, nel cestino): si torna allo spazio intero? No: può
      // essere grande. Si mostra il motivo.
      graph = { root, nodes: [], edges: [], missing: true };
    }
    if (this.tab.root !== root) return; // nel frattempo si è passati a un altro gruppo
    this.graph = graph;
    this.render(true);
  }

  /** Ricarica i dati (relazioni cambiate) senza toccare filtri e disposizione se non serve. */
  async refresh() {
    const root = this.tab.root;
    const before = JSON.stringify(this.graph);
    let graph;
    try {
      graph = await this.fetchGraph(root);
    } catch (_) {
      return;
    }
    if (this.tab.root !== root) return;
    this.graph = graph;
    if (JSON.stringify(graph) !== before) this.render(true);
  }

  changed() {
    this.onChange();
    this.render(true);
  }

  /** Passa al gruppo di un altro elemento (o allo spazio intero con `null`). */
  setRoot(id, { back = false } = {}) {
    id = id || null;
    if (id === this.tab.root) return;
    if (!back) this.tab.history = [...this.tab.history, this.tab.root].slice(-20);
    this.tab.root = id;
    this.onChange();
    this.load();
  }

  back() {
    if (!this.tab.history.length) return;
    const prev = this.tab.history[this.tab.history.length - 1];
    this.tab.history = this.tab.history.slice(0, -1);
    this.setRoot(prev, { back: true });
  }

  select(id) {
    this.tab.selected = id || null;
    this.onChange();
    this.onSelect(id || null);
  }

  title(id) {
    const n = this.graph.nodes.find((x) => x.id === id);
    return n ? n.title || tr('untitled') : '';
  }

  render(relayout) {
    const tab = this.tab;
    this.renderBar();
    this.renderLegend();
    const { nodes, edges } = visibleGraph(this.graph, tab);
    const degree = new Map();
    for (const e of edges) for (const id of [e.source, e.target]) degree.set(id, (degree.get(id) || 0) + 1);
    const elements = [
      ...nodes.map((n) => {
        const [shape, color] = typeStyle(n.type);
        return {
          group: 'nodes',
          data: { id: n.id, label: n.title || tr('untitled'), type: n.type, shape, color, size: 18 + Math.min(18, 3 * (degree.get(n.id) || 0)) },
          classes: [n.id === this.graph.root ? 'focus' : '', n.external ? 'external' : ''].join(' ').trim(),
        };
      }),
      ...edges.map((e, i) => ({
        group: 'edges',
        data: { id: `e${i}`, source: e.source, target: e.target, label: e.label, rel: e.rel },
        classes: [e.structural ? 'structural' : '', e.symmetric ? 'symmetric' : '', e.declared ? '' : 'free'].join(' ').trim(),
      })),
    ];
    this.cy.batch(() => {
      this.cy.elements().remove();
      this.cy.add(elements);
      // Pochi collegamenti: i nomi si leggono sempre; tanti: solo passando sopra.
      if (edges.length <= 40) this.cy.edges().addClass('labels');
      if (tab.selected) this.cy.$id(tab.selected).select();
    });
    this.empty.textContent = this.graph.missing
      ? tr('w-questo-elemento-non-c-piu')
      : tr('w-nessun-collegamento-mostrare-questi-filtri');
    this.empty.hidden = nodes.length > 0;
    if (relayout) this.runLayout();
    this.highlightFind();
  }

  runLayout() {
    if (!this.cy.nodes().length) return;
    const focus = this.graph.root && this.cy.$id(this.graph.root);
    const options = {
      cose: {
        name: 'cose',
        animate: false,
        randomize: true,
        nodeDimensionsIncludeLabels: true,
        nodeRepulsion: () => 6000,
        nodeOverlap: 20,
        idealEdgeLength: () => 70,
        edgeElasticity: () => 100,
        gravity: 1,
        numIter: 2500,
        componentSpacing: 80,
        padding: 30,
      },
      concentric: {
        name: 'concentric',
        animate: false,
        padding: 30,
        minNodeSpacing: 40,
        nodeDimensionsIncludeLabels: true,
        // Con un elemento al centro, i cerchi sono i passi da lui; altrimenti il numero di collegamenti.
        concentric: focus && focus.length ? (n) => (n.id() === this.graph.root ? 10 : n.edgesWith(focus).length ? 5 : n.hasClass('external') ? 0 : 1) : (n) => n.degree(),
        levelWidth: () => 1,
      },
      breadthfirst: { name: 'breadthfirst', animate: false, padding: 30, directed: true, spacingFactor: 1.2, nodeDimensionsIncludeLabels: true, roots: focus && focus.length ? focus : undefined },
      circle: { name: 'circle', animate: false, padding: 30, nodeDimensionsIncludeLabels: true },
    }[this.tab.layout] || { name: 'cose', animate: false };
    this.cy.layout(options).run();
    this.fit();
  }

  /** Tutto il grafo in vista, senza ingrandire troppo quando gli elementi sono pochi. */
  fit() {
    this.cy.fit(undefined, 30);
    if (this.cy.zoom() > 1.1) {
      this.cy.zoom(1.1);
      this.cy.center();
    }
  }

  renderBar() {
    const tab = this.tab;
    this.focusBox.innerHTML = '';
    if (tab.history.length) {
      this.focusBox.append(el('button', { class: 'icon-btn graph-back', type: 'button', title: tr('w-torna-grafo-prima'), 'aria-label': tr('w-indietro'), onclick: () => this.back() }, '←'));
    }
    if (!tab.root) {
      this.focusBox.append(el('span', { class: 'graph-title' }, el('strong', {}, tr('w-tutto-spazio-2'))));
    } else {
      const ext = this.graph.nodes.filter((n) => n.external).length;
      this.focusBox.append(
        el('span', { class: 'graph-title' }, (tr('w-gruppo') + ' '), el('strong', {}, this.title(tab.root) || '…')),
        ...(ext ? [el('span', { class: 'graph-hint' }, tr('graph-linked-outside', { n: ext }))] : []),
      );
    }
    this.focusBox.title = tr('w-clic-dettagli-doppio-clic-apri');
  }

  renderLegend() {
    const counts = new Map();
    for (const n of this.graph.nodes) {
      const c = counts.get(n.type) || { label: n.type_label, n: 0 };
      c.n += 1;
      counts.set(n.type, c);
    }
    this.legend.innerHTML = '';
    for (const [type, { label, n }] of [...counts].sort((a, b) => a[1].label.localeCompare(b[1].label))) {
      const off = this.tab.hidden.includes(type);
      const [, color] = typeStyle(type);
      this.legend.append(
        el(
          'button',
          {
            type: 'button',
            class: `graph-type${off ? ' off' : ''}`,
            'data-type': type,
            'aria-pressed': off ? 'false' : 'true',
            title: off ? tr('w-mostra-questo-tipo') : tr('w-nascondi-questo-tipo'),
            onclick: () => {
              this.tab.hidden = off ? this.tab.hidden.filter((t) => t !== type) : [...this.tab.hidden, type];
              this.changed();
            },
          },
          el('span', { class: 'graph-dot', style: `background:${color}` }),
          `${label} `,
          el('span', { class: 'graph-count' }, String(n)),
        ),
      );
    }
  }

  hover(node) {
    this.cy.batch(() => {
      this.cy.elements().removeClass('faded near');
      if (!node) return;
      const near = node.closedNeighborhood();
      this.cy.elements().not(near).addClass('faded');
      near.edges().addClass('near');
    });
  }

  matches() {
    const q = this.find.value.trim().toLowerCase();
    if (!q) return this.cy.collection();
    return this.cy.nodes().filter((n) => n.data('label').toLowerCase().includes(q));
  }

  highlightFind() {
    this.cy.nodes().removeClass('found');
    this.matches().addClass('found');
  }

  findKey(e) {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    const m = this.matches();
    if (!m.length) return;
    this.cy.animate({ center: { eles: m[0] }, zoom: Math.max(this.cy.zoom(), 1) }, { duration: 200 });
    this.select(m[0].id());
  }

  destroy() {
    this.themeObserver.disconnect();
    this.media.removeEventListener('change', this.onMedia);
    this.resize.disconnect();
    this.cy.destroy();
    this.el.remove();
  }
}
