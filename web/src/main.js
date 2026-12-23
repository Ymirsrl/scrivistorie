// Interfaccia di Scrivistorie.
//
// - Colonna sinistra: tutti gli spazi, ognuno apribile con il suo albero, anche più d'uno insieme.
// - Colonna centrale: pannelli con schede, divisibili in orizzontale e in verticale. Ogni scheda
//   ricorda il proprio spazio, quindi oggetti di spazi diversi possono stare affiancati.
// - Colonna destra: dettagli del documento attivo.
//
// Le parti generate dal server (albero, viste, dettagli) arrivano con htmx; qui c'è solo lo
// stato che vive nel browser.

// Per primo: i testi dell'interfaccia, prima che gli altri moduli li usino.
import './locales.js';
// `tr`: in questo file `t` è spesso il bersaglio di un evento.
import { setupUiLang, t as tr, uiLang } from './i18n.js';
import { trackReading } from './lettura.js';
import { TextSelection } from '@tiptap/pm/state';
import { createFindBar } from './find.js';
import { moveToSpace } from './spostamento.js';
import { makeApi } from './api.js';
import { ObjectSession } from './session.js';
import { selectionAnchor } from './model.js';
import { uuidv7 } from './uuid.js';
import { createToolbar } from './toolbar.js';
import { languagesDialog } from './lingue.js';
import { dictionariesDialog, setSpellEnabled, spellEnabled } from './correttore.js';
import { linkBookmarkDialog, addBookmark, bookmarkDialog, findBookmarks, goToBookmark, nextColor, removeBookmark, updateBookmark } from './segnalibri.js';
import { pickImages } from './images.js';
import { setupTheme } from './theme.js';
import { closeDrawers, openDrawer, setupColumns, toggleColumn } from './columns.js';
import { mountSetup, openFoldersDialog } from './folders.js';
import { shutdownServer } from './spegni.js';
import { APP, saveFile, savedMessage, setupAppWindow } from './nativa.js';
import { buttonBusy } from './busy.js';
import { Importer } from './importer.js';
import { RowMenu, copyText } from './rowmenu.js';
import { confirmDialog } from './conferma.js';
import { GraphView } from './graph.js';
import { TableView } from './tabella.js';
import { TimelineView } from './tempo.js';
import { setupTypeGroups } from './tipi.js';
import { textBlockAt } from './datestoria.js';
import { DialogView, aiApi, openAiSettings, openConsumi, openDialogList, openQuickActions, openSpaceInstructions } from './ai.js';
import { blockAt } from './ailabels.js';
import { aggiornaCartelle, apriCaratteriPerCartella } from './cartelle.js';
import { openHistoryDialog, openSaveVersionDialog } from './history.js';
import { blockText, planBlock } from './merge.js';
import { openMergeDialog } from './mergedialog.js';
import { openCategoriesDialog } from './categorie.js';
import { openGitDialog } from './archiviogit.js';
import { openTemplatesDialog, reportFromResponse, showExportReport } from './modelli.js';
import { importOpenedPackages, importPackage } from './pacchetto.js';
import { fillSharedWith, syncDialog } from './sincronizzazione.js';
import { checkOffers } from './offerte.js';
import { setupTelefono, TELEFONO } from './telefono.js';
import { createEncryptedSpace, keyringDialog, lockAll, sealedSpaces, unlockSpace } from './cifratura.js';
import { dialog as plainDialog, roleCanEdit, roleCanComment } from './people.js';

const STATUS_LABEL = {
  loading: tr('w-caricamento'),
  saved: 'salvato',
  dirty: tr('w-modifiche-salvare'),
  saving: tr('w-salvataggio'),
  conflict: 'conflitto',
  review: tr('w-suggerimenti-inviare'),
  stale: tr('w-modificato-altrove'),
  error: 'errore',
  deleted: 'eliminato',
};

// Le schede aperte si ricordano per spazio: tornando in uno spazio si riaprono le sue.
const LAYOUT_KEY = 'cs-layout-v2';
const layoutKey = (space) => `cs-layout-v3:${space}`;
const EXPANDED_KEY = 'cs-expanded';
const OPEN_SPACES_KEY = 'cs-open-spaces';

const storage = {
  get(key) {
    try {
      return JSON.parse(localStorage.getItem(key) || 'null');
    } catch (_) {
      return null;
    }
  },
  set(key, value) {
    try {
      localStorage.setItem(key, JSON.stringify(value));
    } catch (_) {
      /* archiviazione non disponibile: la disposizione non viene ricordata */
    }
  },
};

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

/** Nome del file da `Content-Disposition`, preferendo la forma UTF-8 (`filename*`). */
function fileNameFrom(header) {
  if (!header) return null;
  const star = /filename\*=UTF-8''([^;]+)/i.exec(header);
  if (star) {
    try {
      return decodeURIComponent(star[1]);
    } catch (_) {
      /* codifica non valida: si usa la forma semplice */
    }
  }
  const plain = /filename="([^"]*)"/i.exec(header);
  return plain ? plain[1] : null;
}

/** «Cerca il server»: prova subito il server di sincronizzazione e dice com'è andata. */
async function searchServer() {
  const r = await fetch('/api/sincro/cerca', { method: 'POST', credentials: 'same-origin' }).catch(() => null);
  const v = r ? await r.json().catch(() => null) : null;
  if (!r || !v) return toast(tr('w-app-non-risponde'), 'error');
  if (!r.ok) {
    if (v.error === 'not_linked') return toast(tr('w-app-non-collegata-server-collegala'));
    return toast(v.message || tr('w-errore-2', { status: r.status }), 'error');
  }
  if (v.raggiungibile) toast(tr('w-server-raggiungibile-sincronizzazione-corso', { server: v.server }));
  else toast(tr('w-server-non-risponde-riprovo-solo', { server: v.server, v1: Math.round((v.riprova_ogni || 120) / 60) }), 'error');
}

export function toast(message, kind = 'info', ms = 5000) {
  const box = document.getElementById('toasts');
  if (!box) return;
  const t = el('div', { class: `toast toast-${kind}`, role: kind === 'error' ? 'alert' : 'status' }, message);
  box.append(t);
  setTimeout(() => t.remove(), ms);
}

/** Avviso fisso in cima: il token non è più valido (per esempio dopo un riavvio con un token nuovo). */
export function authLost() {
  if (document.querySelector('.auth-banner')) return;
  document.body.prepend(el('div', { class: 'auth-banner', role: 'alert' }, tr('w-sessione-non-piu-valida-apri')));
}

/** Errori delle richieste htmx: dentro il modulo che le ha fatte, altrimenti in un avviso. */
function setupGlobalErrors() {
  document.body.addEventListener('htmx:beforeRequest', (e) => {
    const box = e.detail.elt.closest && e.detail.elt.closest('form')?.querySelector('.dialog-error');
    if (box) box.hidden = true;
  });
  document.body.addEventListener('htmx:responseError', (e) => {
    const xhr = e.detail.xhr;
    let msg = tr('w-errore-2', { status: xhr.status });
    try {
      msg = JSON.parse(xhr.responseText).message || msg;
    } catch (_) {
      /* risposta non JSON */
    }
    if (xhr.status === 401) {
      msg = tr('w-sessione-non-piu-valida-riapri');
      authLost();
    }
    const box = e.detail.elt.closest && e.detail.elt.closest('form')?.querySelector('.dialog-error');
    if (box) {
      box.textContent = msg;
      box.hidden = false;
    } else {
      toast(msg, 'error');
    }
    // Un valore rifiutato in un campo dei dettagli: si torna a mostrare quello salvato.
    if (e.detail.elt.closest && e.detail.elt.closest('#details form.field[data-field]') && window.scrivistorie) {
      window.scrivistorie.refreshDetails(true);
    }
  });
  setupTypeGroups();
  // Dialogo "Tipi e campi": decimali e unità solo per i numeri, opzioni solo per le scelte.
  const kindFields = (root) => {
    for (const sel of root.querySelectorAll('.schema-kind-select')) {
      const form = sel.closest('form');
      form.querySelectorAll('.kind-number').forEach((x) => { x.hidden = sel.value !== 'number'; });
      form.querySelectorAll('.kind-options').forEach((x) => { x.hidden = !['select', 'multi_select'].includes(sel.value); });
    }
  };
  document.addEventListener('change', (e) => {
    if (e.target.matches && e.target.matches('.schema-kind-select')) kindFields(e.target.closest('form'));
  });
  // Pacchetto standard: il file scelto va al server; se lo rifiuta, i motivi sotto.
  document.addEventListener('change', async (e) => {
    if (!e.target.matches || !e.target.matches('.schema-standard-upload input[type=file]')) return;
    const file = e.target.files[0];
    if (!file) return;
    const page = e.target.closest('.schema-main');
    const box = page.querySelector('.schema-standard-errors');
    const r = await fetch('/api/schema/standard', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: await file.text() });
    e.target.value = '';
    if (r.ok) {
      const info = await r.json();
      toast(tr('w-pacchetto-standard-versione', { version: info.version }));
      ajax('GET', '/ui/schema?standard=1', { target: '#schema-editor', swap: 'outerHTML' });
      return;
    }
    const err = await r.json().catch(() => ({ message: r.statusText }));
    const list = box.querySelector('ul');
    list.innerHTML = '';
    for (const d of err.details && err.details.length ? err.details : [err.message]) list.append(Object.assign(document.createElement('li'), { textContent: d }));
    box.hidden = false;
  });
  // Relazione nuova simmetrica: niente nome inverso, tipi di arrivo e limite dall'altro lato.
  const symmetricFields = (root) => {
    root.querySelectorAll('.schema-new-relation').forEach((form) => {
      const sym = form.querySelector('.schema-symmetric').checked;
      form.querySelectorAll('.not-symmetric').forEach((el) => (el.hidden = sym));
    });
  };
  document.addEventListener('change', (e) => {
    if (e.target.matches && e.target.matches('.schema-symmetric')) symmetricFields(e.target.closest('form').parentElement);
  });
  document.body.addEventListener('htmx:afterSwap', (e) => symmetricFields(e.detail.target.isConnected ? e.detail.target : document));
  document.body.addEventListener('htmx:afterSwap', (e) => kindFields(e.detail.target.isConnected ? e.detail.target : document));
  // Invio in un campo dei dettagli: il valore si salva con l'evento "change" (che arriva prima);
  // l'invio del modulo non deve ricaricare la pagina.
  document.addEventListener('submit', (e) => {
    if (e.target.matches && e.target.matches('#details form.field[data-field], #schema-editor form[hx-trigger="change"]')) e.preventDefault();
  });
  document.body.addEventListener('htmx:sendError', () => toast(tr('w-server-non-risponde-ancora-esecuzione'), 'error'));
  window.addEventListener('cs:auth-lost', authLost);
  window.addEventListener('cs:toast', (e) => toast(e.detail.message, e.detail.kind, e.detail.ms));
}

function showFormError(form, message) {
  const box = form.querySelector('.dialog-error');
  box.textContent = message;
  box.hidden = false;
}

const sameTab = (a, b) => a && b && a.space === b.space && a.id === b.id;
/** La scheda del grafo di uno spazio (una sola per spazio): l'id non è quello di un elemento. */
const isGraph = (tab) => !!tab && tab.kind === 'graph';
/** Un dialogo con l'AI (vedi ai.js): l'id è `dialogo:<id>`. */
const isDialog = (tab) => !!tab && tab.kind === 'dialogo';
/** Le viste di uno spazio: la tabella di un tipo (`tabella:<spazio>:<tipo>`) e la linea del tempo (`tempo:<spazio>`). */
const isView = (tab) => !!tab && (tab.kind === 'tabella' || tab.kind === 'tempo');
/** Una scheda che non è il testo di un elemento. */
const isSpecial = (tab) => isGraph(tab) || isDialog(tab) || isView(tab);
/** L'elemento di cui la scheda mostra i dettagli: quello aperto, o quello scelto nel grafo. */
const tabObject = (tab) => (isDialog(tab) ? null : isGraph(tab) || isView(tab) ? tab.selected || null : tab ? tab.id : null);

// --- pannello ----------------------------------------------------------------

class Pane {
  constructor(app) {
    this.app = app;
    this.tabs = []; // [{space, id}] o, per il grafo, {kind: 'graph', space, id: 'graph:<spazio>', ...filtri}
    this.graph = null;
    this.active = -1;
    this.editor = null;
    this.toolbar = null;
    this.session = null;
    this.unsubscribe = null;
    this.tabsEl = el('div', { class: 'pane-tabs', role: 'tablist' });
    this.bodyEl = el('div', { class: 'pane-body' });
    const btn = (label, title, fn) => el('button', { class: 'pane-button', title, onclick: (e) => { e.stopPropagation(); fn(); } }, label);
    this.el = el(
      'section',
      { class: 'pane', onmousedown: () => app.setActive(this) },
      el(
        'header',
        { class: 'pane-head' },
        this.tabsEl,
        // Sul telefono non c'è posto per due riquadri.
        TELEFONO ? null : btn('◫', tr('menu-split-right'), () => app.split(this, 'row')),
        TELEFONO ? null : btn('⊟', tr('menu-split-down'), () => app.split(this, 'col')),
        btn('×', tr('w-chiudi-pannello'), () => app.closePane(this)),
      ),
      this.bodyEl,
    );
  }

  get activeTab() {
    return this.tabs[this.active] ?? null;
  }

  open(tab) {
    let i = this.tabs.findIndex((t) => sameTab(t, tab));
    if (i === -1) {
      this.tabs.push(isSpecial(tab) ? { ...tab } : { space: tab.space, id: tab.id, title: tab.title });
      i = this.tabs.length - 1;
    } else if (isGraph(tab) && tab.root !== undefined && this.tabs[i].root !== tab.root) {
      // Grafo già aperto: passa al gruppo chiesto (o allo spazio intero).
      if (i === this.active && this.graph) this.graph.setRoot(tab.root);
      else {
        this.tabs[i].history = [...(this.tabs[i].history || []), this.tabs[i].root ?? null].slice(-20);
        this.tabs[i].root = tab.root;
      }
    }
    this.activate(i);
  }

  activate(i) {
    if (i === this.active && (this.editor || this.graph || this.dialog || this.view)) return this.renderTabs();
    this.unmount();
    this.active = i;
    this.renderTabs();
    if (this.activeTab) this.mount(this.activeTab);
    this.app.persist();
    if (this.app.activePane === this) this.app.activeChanged();
  }

  close(i) {
    const tab = this.tabs[i];
    this.app.sessions.get(tab.id)?.flush();
    const wasActive = i === this.active;
    if (wasActive) this.unmount();
    this.tabs.splice(i, 1);
    if (this.active > i || (wasActive && this.active >= this.tabs.length)) this.active -= 1;
    if (!this.tabs.length) return this.app.closePane(this);
    if (wasActive) {
      const next = Math.max(0, this.active);
      this.active = -1;
      this.activate(next);
    } else {
      this.renderTabs();
      this.app.persist();
    }
  }

  renderTabs() {
    this.tabsEl.innerHTML = '';
    this.tabs.forEach((tab, i) => {
      if (isDialog(tab)) {
        const spaceName = this.app.spaceName(tab.space);
        const running = this.dialog && i === this.active && this.dialog.active;
        this.tabsEl.append(
          el(
            'div',
            { class: `tab tab-dialog${i === this.active ? ' active' : ''}${running ? ' running' : ''}`, role: 'tab', 'data-index': i, title: tr('w-dialogo-ai', { spaceName }), onclick: () => this.activate(i) },
            el('span', { class: 'tab-icon', 'aria-hidden': 'true' }, '✨'),
            el('span', { class: 'tab-title' }, tab.title || tr('w-dialogo')),
            this.app.multiSpace() ? el('span', { class: 'tab-space' }, spaceName) : null,
            el('button', { class: 'tab-close', title: tr('close'), onclick: (e) => { e.stopPropagation(); this.close(i); } }, '×'),
          ),
        );
        return;
      }
      if (isView(tab)) {
        const spaceName = this.app.spaceName(tab.space);
        const table = tab.kind === 'tabella';
        this.tabsEl.append(
          el(
            'div',
            { class: `tab tab-view${i === this.active ? ' active' : ''}`, role: 'tab', 'data-index': i, title: `${table ? tr('tab-table') : tr('menu-timeline')} — ${spaceName}`, onclick: () => this.activate(i) },
            el('span', { class: 'tab-icon', 'aria-hidden': 'true' }, table ? '▦' : '⏳'),
            el('span', { class: 'tab-title' }, table ? tr('w-tabella', { v0: tab.label || tab.type }) : tr('menu-timeline')),
            this.app.multiSpace() ? el('span', { class: 'tab-space' }, spaceName) : null,
            el('button', { class: 'tab-close', title: tr('close'), onclick: (e) => { e.stopPropagation(); this.close(i); } }, '×'),
          ),
        );
        return;
      }
      if (isGraph(tab)) {
        const spaceName = this.app.spaceName(tab.space);
        this.tabsEl.append(
          el(
            'div',
            { class: `tab tab-graph${i === this.active ? ' active' : ''}`, role: 'tab', 'data-index': i, title: tr('w-grafo-relazioni', { spaceName }), onclick: () => this.activate(i) },
            el('span', { class: 'tab-icon', 'aria-hidden': 'true' }, '⬡'),
            el('span', { class: 'tab-title' }, tab.root ? tr('w-grafo', { v0: tab.rootTitle || '…' }) : tr('w-grafo-spazio')),
            this.app.multiSpace() ? el('span', { class: 'tab-space' }, spaceName) : null,
            el('button', { class: 'tab-close', title: tr('close'), onclick: (e) => { e.stopPropagation(); this.close(i); } }, '×'),
          ),
        );
        return;
      }
      const s = this.app.sessions.get(tab.id);
      const status = s ? s.status : 'loading';
      // Il titolo si ricorda nella scheda: dopo un ricaricamento le schede non ancora aperte lo
      // mostrano senza caricare l'elemento.
      if (s && s.status !== 'loading' && s.title && tab.title !== s.title) {
        tab.title = s.title;
        this.app.persistSoon();
      }
      const spaceName = this.app.spaceName(tab.space);
      this.tabsEl.append(
        el(
          'div',
          { class: `tab${i === this.active ? ' active' : ''} status-${status}`, role: 'tab', 'data-index': i, title: `${spaceName} — ${STATUS_LABEL[status] || ''}`, onclick: () => this.activate(i) },
          el('span', { class: 'tab-dot' }),
          el('span', { class: 'tab-title' }, s && s.status !== 'loading' ? s.title || tr('untitled') : tab.title || '…'),
          this.app.multiSpace() ? el('span', { class: 'tab-space' }, spaceName) : null,
          el('button', { class: 'tab-close', title: tr('close'), onclick: (e) => { e.stopPropagation(); this.close(i); } }, '×'),
        ),
      );
    });
  }

  async mount(tab) {
    if (isGraph(tab)) return this.mountGraph(tab);
    if (isView(tab)) return this.mountView(tab);
    if (isDialog(tab)) {
      this.bodyEl.innerHTML = '';
      this.dialog = new DialogView(this.bodyEl, tab, this.app);
      return;
    }
    const session = this.app.session(tab.space, tab.id);
    this.session = session;
    this.bodyEl.innerHTML = '';
    const banner = el('div', { class: 'pane-banner', hidden: true });
    const host = el('div', { class: 'editor-host' });
    // In basso: dove si trova il cursore (paragrafo e, se l'AI l'ha letto, il suo id) e lo
    // stato del salvataggio.
    const posEl = el('span', { class: 'pane-pos' });
    const stateEl = el('span', { class: 'pane-state' });
    const status = el('div', { class: 'pane-status' }, posEl, stateEl);
    this.bodyEl.append(banner, host, status);
    const showPos = () => {
      const ed = this.editor;
      const b = ed && !ed.isDestroyed ? blockAt(ed.state.doc, ed.state.selection.from) : null;
      if (!b) return (posEl.textContent = '');
      const label = b.id && session.aiLabels && session.aiLabels.get(b.id);
      posEl.textContent = label ? tr('block-pos-ai', { n: b.index + 1, total: b.total, label }) : tr('block-pos', { n: b.index + 1, total: b.total });
      posEl.title = label ? tr('w-ai-chiama-questo-blocco', { label }) : tr('w-blocco-paragrafo-titolo-cambio-scena');
    };
    this.showPos = showPos;
    const update = () => {
      this.renderTabs();
      this.renderBanner(banner, session);
      this.app.syncDetailsReview();
      stateEl.textContent = STATUS_LABEL[session.status] || '';
      status.dataset.status = session.status;
      showPos();
    };
    this.unsubscribe = session.on(update);
    await session.ready;
    if (this.session !== session) return; // nel frattempo è stata aperta un'altra scheda
    if (session.status === 'deleted' || session.status === 'error') return update();
    if (!session.hasBody) {
      host.append(el('p', { class: 'no-body' }, tr('w-questo-elemento-non-ha-testo')));
    } else {
      // Nel cestino, e da lettore o commentatore, si legge soltanto: niente salvataggi.
      session.readonly = this.app.isTrash(tab.space) || !roleCanEdit(session.role);
      this.editor = session.createEditor(host);
      this.editor.on('selectionUpdate', () => this.showPos && this.showPos());
      // Il punto di lettura: riaprendo il documento (anche dopo un riavvio) si torna lì.
      this.stopReading = trackReading({ editor: this.editor, scroller: this.bodyEl, space: tab.space, id: tab.id, focus: () => this.app.activePane === this && (!document.activeElement || document.activeElement === document.body) });
      // Un clic accanto alla pagina (nel margine grigio) porta il cursore nel punto più vicino
      // del testo: si scrive anche senza centrare la pagina.
      host.addEventListener('mousedown', (e) => {
        const ed = this.editor;
        if (e.button !== 0 || !ed || ed.isDestroyed || e.target.closest('.cs-editor, .cs-drag-handle, button, a, input')) return;
        const r = ed.view.dom.getBoundingClientRect();
        const left = Math.min(Math.max(e.clientX, r.left + 60), r.right - 60);
        const top = Math.min(Math.max(e.clientY, r.top + 44), r.bottom - 8);
        const hit = e.clientY > r.bottom ? null : ed.view.posAtCoords({ left, top });
        const pos = hit ? hit.pos : ed.state.doc.content.size;
        e.preventDefault();
        // Subito (non al fotogramma dopo, come `chain().focus()`): un tasto premuto appena
        // dopo il clic va già nel testo.
        ed.view.dispatch(ed.state.tr.setSelection(TextSelection.near(ed.state.doc.resolve(pos))));
        ed.view.focus();
      });
      this.app.refreshAiLabels();
      // L'editor propone le modifiche al testo: modalità revisione sempre attiva.
      if (session.proposesOnly && !session.review) session.forceReview();
      this.toolbar = createToolbar(this.editor, {
        onComment: () => this.app.commentSelection(this.editor),
        onBookmark: () => this.app.bookmarkHere(this.editor, session),
        onAi: (button) => openQuickActions(this.app, tab.space, button),
        hasAi: () => !!(this.app.ai?.disponibile && (this.app.ai.motori || []).length),
        onSuggest: async () => {
          await session.setReview(!session.review);
          this.toolbar.update?.();
        },
        isSuggesting: () => session.review,
        // La lente: apre (o chiude) «Cerca nel documento».
        onFind: () => {
          if (this.find?.isOpen()) this.find.close();
          else {
            this.app.setActive(this);
            this.app.openFind();
          }
          this.toolbar.update?.();
        },
        isFinding: () => !!this.find?.isOpen(),
        onDate: () => this.app.storyDateDialog(tab.space, session, this.editor),
        isDated: () => {
          const b = textBlockAt(this.editor.state, this.editor.state.selection.from);
          return !!(b && session.blockDates && session.blockDates.has(b.id));
        },
        onImage: async () => {
          const files = await pickImages();
          if (files.length) this.session.addImages(this.editor, files, this.editor.state.selection.to);
        },
      });
      if (!session.canSuggest()) this.toolbar.el.querySelector('[data-cmd="suggest"]')?.remove();
      if (session.readonly) {
        // Si legge soltanto; chi commenta tiene solo il commento e la modalità revisione.
        this.editor.setEditable(false);
        // La lente resta sempre: cercare nel testo si può anche leggendo soltanto.
        if (!this.app.isTrash(tab.space) && roleCanComment(session.role)) this.toolbar.el.classList.add('toolbar-comment-only');
        else this.toolbar.el.classList.add('toolbar-find-only');
      }
      this.el.insertBefore(this.toolbar.el, this.bodyEl); // fuori dall'area che scorre
      // Cerca nel documento (Ctrl+F): sotto la barra degli strumenti.
      this.find = createFindBar(this.editor);
      this.el.insertBefore(this.find.el, this.bodyEl);
    }
    update();
  }

  mountGraph(tab) {
    this.bodyEl.innerHTML = '';
    const app = this.app;
    this.graph = new GraphView(this.bodyEl, tab, {
      fetchGraph: async (root) => {
        const g = await app.apiFor(tab.space).graph(root);
        // Il titolo della radice, per la linguetta della scheda.
        const r = root && g.nodes.find((n) => n.id === root);
        tab.rootTitle = r ? r.title || tr('untitled') : '';
        this.renderTabs();
        return g;
      },
      onSelect: () => app.activeChanged(),
      onOpen: (id) => app.openObject(tab.space, id, { newPane: true }),
      onChange: () => {
        this.renderTabs();
        app.persist();
      },
    });
    this.graph.load();
  }

  mountView(tab) {
    this.bodyEl.innerHTML = '';
    const app = this.app;
    const api = app.apiFor(tab.space);
    const common = {
      onSelect: (id) => { tab.selected = id; app.activeChanged(); },
      onChange: () => {
        this.renderTabs();
        app.persist();
      },
    };
    if (tab.kind === 'tabella') {
      this.view = new TableView(this.bodyEl, tab, {
        ...common,
        fetchTable: async () => {
          const t = await api.table(tab.type);
          tab.label = t.plural;
          this.renderTabs();
          return t;
        },
        onOpen: (id) => app.openObject(tab.space, id, { newPane: true }),
      });
    } else {
      this.view = new TimelineView(this.bodyEl, tab, {
        ...common,
        fetchTimeline: (q) => api.timeline(q),
        onOpen: (id, block) => app.openObject(tab.space, id, { newPane: true, block }),
      });
    }
    this.view.load();
  }

  unmount() {
    if (this.view) this.view.destroy();
    this.view = null;
    if (this.graph) this.graph.destroy();
    this.graph = null;
    if (this.dialog) {
      this.dialog.destroy();
      this.dialog = null;
      this.app.refreshAiLabels();
    }
    if (this.toolbar) this.toolbar.destroy();
    this.toolbar = null;
    if (this.find) this.find.el.remove();
    this.find = null;
    if (this.unsubscribe) this.unsubscribe();
    this.unsubscribe = null;
    if (this.stopReading) this.stopReading();
    this.stopReading = null;
    if (this.editor && this.session) {
      this.session.flush();
      this.session.dropEditor(this.editor);
    }
    this.editor = null;
    this.session = null;
    this.bodyEl.innerHTML = '';
  }

  renderBanner(banner, session) {
    banner.innerHTML = '';
    let content = null;
    if (session.status === 'conflict' || session.status === 'stale') {
      const msg =
        session.status === 'conflict'
          ? tr('w-questo-testo-stato-modificato-altrove')
          : tr('w-questo-testo-stato-modificato-altrove-2');
      content = [
        el('span', {}, msg),
        el('button', { class: 'btn-primary', 'data-merge': '', onclick: () => session.mergeWithSaved() }, tr('w-unisci-modifiche-2')),
        el('button', { onclick: async () => { await navigator.clipboard.writeText(session.plainText()).catch(() => {}); toast(tr('w-tuo-testo-stato-copiato-negli')); } }, tr('w-copia-mio-testo')),
        el('button', { 'data-reload': '', onclick: () => session.reload() }, tr('w-scarta-mie-carica-versione-salvata')),
      ];
    } else if (session.review) {
      const n = session.pendingProposals;
      content = [
        el('span', {}, n
          ? tr('review-pending', { n })
          : session.proposesOnly
            ? tr('w-sei-editor-modifiche-fai-testo')
            : tr('w-modalita-revisione-modifiche-testo-spostamenti')),
      ];
      if (n) {
        content.push(
          el('button', { class: 'btn-primary', 'data-send-suggestions': '', onclick: () => session.sendSuggestions() }, tr('w-invia-suggerimenti')),
          el('button', { 'data-discard-suggestions': '', onclick: () => session.discardSuggestions() }, tr('w-scarta')),
        );
      } else if (!session.proposesOnly) {
        content.push(el('button', { 'data-exit-review': '', onclick: async () => { await session.setReview(false); this.toolbar?.update?.(); } }, tr('w-esci-dalla-modalita-revisione')));
      }
    } else if (session.status === 'deleted') {
      content = [el('span', {}, tr('w-questo-elemento-stato-spostato-cestino'))];
    } else if (session.status === 'error') {
      content = [el('span', {}, (tr('w-errore-caricamento') + ' ')), el('button', { onclick: () => session.reload() }, tr('w-riprova'))];
    }
    if (!content && this.app.isTrash(session.space)) {
      content = [el('span', {}, tr('w-questo-elemento-cestino-modificarlo-ripristinalo'))];
    } else if (!content && !roleCanEdit(session.role) && !session.review) {
      const role = session.role;
      content = [el('span', {}, role === 'commentatore'
        ? tr('w-sola-lettura-qui-sei-commentatore')
        : tr('w-sola-lettura-qui-sei-lettore'))];
    }
    banner.hidden = !content;
    banner.classList.toggle('pane-banner-info', !!content && session.status !== 'conflict' && session.status !== 'stale' && session.status !== 'error');
    if (content) banner.append(...content);
  }

  destroy() {
    this.unmount();
    this.el.remove();
  }
}

// --- disposizione: albero di divisioni ----------------------------------------
//
// Un nodo è {kind: 'pane', pane} oppure {kind: 'split', dir: 'row'|'col', children, sizes}.
// 'row' mette i figli affiancati, 'col' uno sopra l'altro.

function findParent(node, target, parent = null) {
  if (node === target) return { parent };
  if (node.kind === 'split') {
    for (const c of node.children) {
      const r = findParent(c, target, node);
      if (r) return r;
    }
  }
  return null;
}

/**
 * Una disposizione salvata ridotta a un riquadro solo (sul telefono): le schede di tutti, senza
 * doppioni, con attiva quella del riquadro che aveva il fuoco.
 */
function onePane(saved) {
  if (!saved || saved.kind === 'pane') return saved;
  const tabs = [];
  let active = 0;
  const walk = (s) => {
    if (!s) return;
    if (s.kind !== 'pane') {
      (s.children || []).forEach(walk);
      return;
    }
    (s.tabs || []).forEach((t, i) => {
      if (!t) return;
      let at = tabs.findIndex((x) => sameTab(x, t));
      if (at < 0) at = tabs.push(t) - 1;
      if (s.focused && i === s.active) active = at;
    });
  };
  walk(saved);
  return { kind: 'pane', tabs, active, focused: true };
}

function panesOf(node, out = []) {
  if (!node) return out;
  if (node.kind === 'pane') out.push(node.pane);
  else node.children.forEach((c) => panesOf(c, out));
  return out;
}

// Nota su htmx.ajax: va sempre indicato `source`. Senza, htmx usa <body> come origine di
// tutte le richieste, e quelle partite insieme (più alberi o più rami da caricare) si
// annullano a vicenda.
//
// Senza rete, o con il server già spento, htmx rifiuta la promessa con `undefined` dopo aver
// mandato `htmx:sendError` (che basta): `ajax` la raccoglie, perché non diventi un errore della
// pagina.
function ajax(verb, url, spec) {
  return htmx.ajax(verb, url, spec).catch(() => {});
}

/** Segna le richieste di `refreshDetails(true)`: ridisegnano anche mentre si scrive. */
const DETTAGLI_FORZA = 'X-Dettagli-Forza';

// --- applicazione ------------------------------------------------------------

class App {
  constructor(root) {
    this.root = root;
    this.initialSpace = root.dataset.space;
    this.apis = new Map();
    this.sessions = new Map();
    /** "Mostra gli autori" (menu Vista), ricordato nel browser. */
    this.showAuthors = storage.get('cs-show-authors') === true;
    for (const b of document.querySelectorAll('[data-action="toggle-authors"]')) b.classList.toggle('checked', this.showAuthors);
    for (const b of document.querySelectorAll('[data-action="toggle-spell"]')) b.classList.toggle('checked', spellEnabled());
    this.layout = null;
    this.paneNodes = new Map(); // Pane → nodo
    this.activePane = null;
    this.editorsEl = document.getElementById('editors');
    this.emptyEl = this.editorsEl.querySelector('.empty-state');
    this.expanded = new Set(storage.get(EXPANDED_KEY) || []);
    this.openSpaces = new Set(storage.get(OPEN_SPACES_KEY) || []);
    this.openSpaces.add(this.initialSpace);
    this.toast = toast;
    this.bindUi();
    this.restore();
    this.connect();
    this.loadAi();
    // Uno spazio cifrato bloccato (all'apertura della pagina, o una richiesta che risponde
    // «bloccato»): si propone di aprirlo.
    window.addEventListener('cs:space-locked', (e) => this.askUnlock(e.detail && e.detail.space));
    if (root.dataset.locked) this.askUnlock(this.initialSpace, true);
    // Spazi e documenti condivisi o ceduti a chi usa l'app: un riquadro li propone (anche
    // quelli arrivati mentre l'app era chiusa).
    setTimeout(checkOffers, 1500);
  }

  // --- spazi cifrati (vedi cifratura.js) -------------------------------------------------

  /** Propone di aprire uno spazio cifrato bloccato; una domanda alla volta per spazio. */
  async askUnlock(space, reload = false) {
    if (!space || (this.unlocking && this.unlocking.has(space))) return;
    this.unlocking = this.unlocking || new Set();
    this.unlocking.add(space);
    try {
      if (await unlockSpace(space)) {
        if (reload) window.location.reload();
        htmx.trigger(document.body, 'cs:reload-nav');
        for (const s of this.sessions.values()) if (s.space === space) s.remoteChange();
        return true;
      }
      return false;
    } catch (e) {
      toast(e.message, 'error');
    } finally {
      this.unlocking.delete(space);
    }
  }

  /** Uno spazio cifrato si è bloccato: le sue schede si chiudono. */
  spaceLocked(space) {
    let closed = 0;
    for (const p of panesOf(this.layout)) {
      for (let i = p.tabs.length - 1; i >= 0; i -= 1) {
        if (p.tabs[i].space === space) {
          p.close(i);
          closed += 1;
        }
      }
    }
    this.setSpaceOpen(space, false);
    htmx.trigger(document.body, 'cs:reload-nav');
    if (closed) toast(tr('w-spazio-cifrato-bloccato-sue-schede'));
  }

  // --- AI (vedi ai.js) -----------------------------------------------------------

  toast(message, kind) {
    return toast(message, kind);
  }

  /** Lo stato dell'AI: il menu compare solo se è disponibile (versione desktop). */
  async loadAi() {
    try {
      this.ai = await aiApi.stato();
    } catch {
      this.ai = { disponibile: false };
    }
    const menu = document.getElementById('ai-menu');
    if (menu) menu.hidden = !this.ai.disponibile;
    // I pulsanti dell'AI nei dettagli (proposte dell'AI) solo se l'AI c'è.
    document.body.classList.toggle('no-ai', !this.ai.disponibile);
  }

  dialogViews(id) {
    return panesOf(this.layout).filter((p) => p.dialog && p.dialog.id === id).map((p) => p.dialog);
  }

  /** Apre un dialogo in una scheda, accanto al testo. */
  openDialog(space, id, title, contesto) {
    const tab = { kind: 'dialogo', space, id: `dialogo:${id}`, dialogo: id, title, contesto };
    for (const p of panesOf(this.layout)) {
      if (p.tabs.some((t) => sameTab(t, tab))) {
        p.open(tab);
        this.setActive(p);
        return this.activeChanged();
      }
    }
    let pane = this.activePane;
    if (!this.layout) {
      const { pane: p, node } = this.newPane();
      this.layout = node;
      this.render();
      pane = p;
    } else {
      pane = this.paneToTheRight(pane) || this.split(pane || panesOf(this.layout)[0], 'row', null);
    }
    pane.open(tab);
    this.setActive(pane);
    this.activeChanged();
  }

  /** Un dialogo nuovo, con il testo aperto come contesto. */
  async newDialog(space) {
    if (!this.ai?.disponibile) return toast(this.ai?.motivo || tr('w-ai-non-disponibile'), 'error');
    if (!(this.ai.motori || []).length) {
      toast(tr('w-prima-configura-servizio-ai-impostazioni'));
      return openAiSettings(this);
    }
    const o = this.recentObject(space);
    try {
      const d = await aiApi.crea(space, { titolo: o ? `Su «${o.title}»` : tr('menu-ai-new') });
      this.openDialog(space, d.id, d.titolo, o ? [{ tipo: 'oggetto', id: o.id, titolo: o.title }] : []);
    } catch (e) {
      toast(e.message, 'error');
    }
  }

  /**
   * Gli id dell'AI a margine dei testi: per ogni testo aperto, quelli dei dialoghi aperti che
   * l'hanno letto (se due dialoghi l'hanno letto, vale quello nel pannello attivo).
   */
  refreshAiLabels() {
    const perObject = new Map();
    const withDialog = panesOf(this.layout).filter((p) => p.dialog && p.dialog.d);
    // Il pannello attivo per ultimo, così i suoi id prevalgono.
    const views = [...withDialog.filter((p) => p !== this.activePane), ...withDialog.filter((p) => p === this.activePane)];
    for (const p of views) {
      for (const [breve, { oggetto, blocco }] of Object.entries(p.dialog.d.blocchi || {})) {
        if (!perObject.has(oggetto)) perObject.set(oggetto, new Map());
        perObject.get(oggetto).set(blocco, breve);
      }
    }
    for (const s of this.sessions.values()) s.setAiLabels(perObject.get(s.id) || null);
  }

  /** Porta al blocco citato dall'AI: il testo si apre accanto al dialogo, non al suo posto. */
  revealBlock(space, oggetto, blocco) {
    const shown = panesOf(this.layout).find((p) => p.activeTab && !isDialog(p.activeTab) && p.activeTab.id === oggetto);
    if (shown) {
      this.setActive(shown);
      this.activeChanged();
      return this.session(space, oggetto).ready.then(() => this.session(space, oggetto).scrollToBlock(blocco));
    }
    const other = this.recentObjectPane && panesOf(this.layout).includes(this.recentObjectPane) && !(this.recentObjectPane.activeTab && isDialog(this.recentObjectPane.activeTab))
      ? this.recentObjectPane : null;
    if (other) this.activePane = other;
    this.openObject(space, oggetto, { block: blocco, newPane: !other });
  }

  dialogTitleChanged() {
    for (const p of panesOf(this.layout)) if (p.tabs.some(isDialog)) p.renderTabs();
    this.persist();
  }

  dialogDeleted(id) {
    for (const p of panesOf(this.layout)) {
      const i = p.tabs.findIndex((t) => isDialog(t) && t.dialogo === id);
      if (i >= 0) p.close(i);
    }
  }

  /** Il testo aperto nel pannello usato per ultimo (di uno spazio). */
  recentObject(space) {
    const panes = [this.recentObjectPane, this.activePane, ...panesOf(this.layout)].filter(Boolean);
    for (const p of panes) {
      const t = p.activeTab;
      if (t && !isSpecial(t) && (!space || t.space === space)) {
        const s = this.sessions.get(t.id);
        return { space: t.space, id: t.id, title: (s && s.title) || t.title || tr('untitled'), pane: p };
      }
    }
    return null;
  }

  /** La selezione nel testo aperto per ultimo: i blocchi toccati e il testo selezionato. */
  recentSelection(space) {
    const o = this.recentObject(space);
    const ed = o && o.pane.editor;
    if (!ed) return null;
    const { from, to } = ed.state.selection;
    if (from === to) return null;
    const blocchi = [];
    ed.state.doc.forEach((node, offset) => {
      if (offset + node.nodeSize > from && offset < to && node.attrs && node.attrs.id) blocchi.push(node.attrs.id);
    });
    const testo = ed.state.doc.textBetween(from, to, ' ').slice(0, 1000);
    return { ...o, blocchi, testo };
  }

  objectTitle(space, id) {
    const s = this.sessions.get(id);
    return s && s.title ? s.title : null;
  }

  apiFor(space) {
    if (!this.apis.has(space)) this.apis.set(space, makeApi(space));
    return this.apis.get(space);
  }

  spaceName(space) {
    const n = document.querySelector(`.space[data-space-node="${space}"] .space-name`);
    return n ? n.textContent.trim() : '';
  }

  /** Ci sono schede di più spazi aperte? Allora le schede mostrano anche lo spazio. */
  multiSpace() {
    const spaces = new Set();
    for (const p of panesOf(this.layout)) for (const t of p.tabs) spaces.add(t.space);
    return spaces.size > 1;
  }

  // --- controllo ortografico (correttore.js) --------------------------------------

  /** I dizionari: quelli disponibili, il catalogo da cui scaricarli, le parole aggiunte. */
  openDictionaries(highlight = null) {
    return dictionariesDialog({ toast, highlight });
  }

  /** Per la lingua di un testo non c'è un dizionario: un avviso, con il pulsante per scaricarlo. */
  spellMissing(lang) {
    const box = document.getElementById('toasts');
    if (!box) return;
    let name = lang;
    try {
      name = new Intl.DisplayNames([uiLang()], { type: 'language' }).of(lang) || lang;
    } catch (_) {
      /* resta l'etichetta */
    }
    const b = el('button', { type: 'button', class: 'btn-small' }, tr('spell-dictionaries'));
    const box2 = el('div', { class: 'toast toast-info spell-missing', role: 'status' }, el('span', {}, tr('spell-missing', { lang: name })), b);
    b.addEventListener('click', () => {
      box2.remove();
      this.openDictionaries(lang);
    });
    box.append(box2);
    setTimeout(() => box2.remove(), 15000);
  }

  // --- sessioni ----------------------------------------------------------------


  session(space, id) {
    let s = this.sessions.get(id);
    // Lo stesso oggetto in un altro spazio (spostato nel cestino o ripristinato): sessione nuova.
    if (s && s.space !== space) s = null;
    if (!s) {
      s = new ObjectSession(this, space, id);
      s.on(() => this.sessionChanged(s));
      this.sessions.set(id, s);
      this.loadComments(s);
      if (this.showAuthors) s.ready.then(() => s.showAuthors(true));
    }
    return s;
  }

  /**
   * "Mostra gli autori": i blocchi colorati per chi li ha scritti, in tutti i documenti aperti
   * che l'utente può modificare. La scelta si ricorda nel browser.
   */
  setShowAuthors(on) {
    this.showAuthors = on;
    storage.set('cs-show-authors', on);
    for (const b of document.querySelectorAll('[data-action="toggle-authors"]')) b.classList.toggle('checked', on);
    for (const s of this.sessions.values()) s.showAuthors(on);
    if (on && ![...this.sessions.values()].some((s) => roleCanEdit(s.role))) {
      toast(tr('w-autori-vedono-nei-documenti-puoi'));
    }
  }

  // --- suggerimenti ----------------------------------------------------------------

  /** Accetta o rifiuta un suggerimento (dal testo o dai dettagli). */
  async suggestionAction(action, space, objectId, sid) {
    if (action === 'open-dialog' || action === 'redo') return this.aiSuggestion(action, space, objectId, sid);
    const api = this.apiFor(space);
    if (action === 'open-copy') {
      // Il figlio con la copia del testo (da «Dividi…»), accanto, per confrontare.
      const c = (await api.listComments(objectId)).find((x) => x.id === sid);
      if (c?.proposta?.copiati_in) this.openObject(space, c.proposta.copiati_in, { newPane: true });
      return;
    }
    await this.sessions.get(objectId)?.settle();
    try {
      if (action === 'withdraw') {
        // Chi l'ha proposto la ritira: la proposta si cancella.
        await api.deleteComment(sid);
        toast(tr('sugg-withdrawn'));
      } else if (action === 'reject') {
        await api.rejectSuggestion(sid);
        toast(tr('sugg-rejected'));
      } else {
        await api.acceptSuggestion(sid);
        toast(tr('sugg-accepted'));
      }
    } catch (e) {
      if (e.status === 409 && action === 'accept' && e.body?.error === 'changed') {
        const c = (await api.listComments(objectId).catch(() => [])).find((x) => x.id === sid);
        return this.forceFieldSuggestion(space, objectId, sid, e.message, c?.proposta?.azione === 'eliminazione');
      }
      if (e.status === 409 && action === 'accept') return this.mergeSuggestion(space, objectId, sid);
      toast(e.message, 'error');
    }
    this.afterSuggestion(space, objectId);
  }

  /**
   * Una proposta dell'AI: si apre il dialogo da cui viene; con «Chiedi di rifarla» il campo
   * del messaggio si prepara con la richiesta e il testo attuale come contesto (si manda con
   * Invio, dopo aver detto che cosa non va).
   */
  async aiSuggestion(action, space, objectId, sid) {
    try {
      const comments = await this.apiFor(space).listComments(objectId);
      const c = comments.find((x) => x.id === sid);
      if (!c || !c.dialogo_ai) return toast(tr('w-dialogo-questa-proposta-non-c'), 'error');
      const view = await this.apiFor(space).getObject(objectId);
      const title = view.object.fields?.titolo || view.object.fields?.nome || 'testo';
      const d = await aiApi.leggi(space, c.dialogo_ai);
      if (action === 'open-dialog') return this.openDialog(space, d.id, d.titolo);
      const block = (view.object.body || []).find((b) => b.id === c.block);
      const inizio = block ? blockText(block).slice(0, 40) : '';
      const dove = c.proposta?.azione === 'campo' ? tr('w-sul-campo', { campo: c.proposta.campo })
        : c.proposta?.azione === 'oggetto' ? tr('w-elemento-nuovo')
        : inizio ? tr('w-sul-blocco-comincia', { inizio, v1: inizio.length === 40 ? '…' : '' }) : '';
      this.openDialog(space, d.id, d.titolo);
      const testo = (tr('w-rifai-proposta-partendo-dal-testo', { dove, title }) + ' ');
      requestAnimationFrame(() => this.dialogViews(d.id)[0]?.prefill(testo, { tipo: 'oggetto', id: objectId, titolo: title }));
    } catch (e) {
      toast(e.message, 'error');
    }
  }

  /** Un campo proposto è cambiato dopo la proposta: si accetta solo confermando. */
  forceFieldSuggestion(space, objectId, sid, message, range = false) {
    const api = this.apiFor(space);
    const upper = `${message.charAt(0).toUpperCase()}${message.slice(1)}`;
    // `range`: blocchi da eliminare cambiati dopo «Dividi…»; il messaggio è già la domanda.
    const d = plainDialog('suggestion-field-dialog', tr(range ? 'sugg-range-changed' : 'sugg-field-changed'),
      el('p', {}, range ? upper : tr('sugg-field-changed-question', { message: upper })),
      el('div', { class: 'row' },
        el('button', { type: 'button', class: 'btn-primary', onclick: async () => {
          d.close();
          try {
            await api.acceptSuggestion(sid, { forza: true });
            toast(tr('sugg-accepted'));
          } catch (err) {
            toast(err.message, 'error');
          }
          this.afterSuggestion(space, objectId);
        } }, tr('sugg-accept-anyway')),
        el('button', { type: 'button', class: 'btn-small', onclick: () => d.close() }, tr('cancel')),
      ));
  }

  /** Dopo una decisione: testo, commenti e dettagli aggiornati subito (gli eventi arrivano comunque). */
  afterSuggestion(space, objectId) {
    const s = this.sessions.get(objectId);
    if (s) {
      s.remoteChange();
      this.loadComments(s);
    }
    this.refreshDetailsSoon?.();
  }

  /**
   * Il testo è cambiato dopo la proposta: si unisce a tre vie (la base della proposta, la
   * proposta, il testo attuale). Se non ci sono scelte da fare si accetta subito.
   */
  async mergeSuggestion(space, objectId, sid) {
    const api = this.apiFor(space);
    const [view, comments] = await Promise.all([api.getObject(objectId), api.listComments(objectId)]);
    const c = comments.find((x) => x.id === sid);
    if (!c || !c.proposta) return;
    const p = c.proposta;
    const id = p.prima ? p.prima.id : p.dopo && p.dopo.id;
    const current = (view.object.body || []).find((b) => b.id === id);
    const base = view.hashes[id];
    const accept = async (body) => {
      try {
        await api.acceptSuggestion(sid, body);
        toast(tr('w-suggerimento-accettato-unito-testo-attuale'));
      } catch (e) {
        toast(e.message, 'error');
      }
      this.afterSuggestion(space, objectId);
    };
    if (!current) {
      toast(tr('w-blocco-suggerimento-non-c-piu'), 'error');
      return;
    }
    if (p.azione === 'eliminazione') {
      const d = plainDialog('suggestion-delete-dialog', tr('w-eliminare-blocco'),
        el('p', {}, tr('w-blocco-cambiato-dopo-proposta-eliminarlo')),
        el('div', { class: 'row' },
          el('button', { type: 'button', class: 'btn-primary', onclick: () => { d.close(); accept({ base }); } }, tr('w-elimina-comunque')),
          el('button', { type: 'button', class: 'btn-small', onclick: () => d.close() }, tr('menu-undo')),
        ));
      return;
    }
    const plan = planBlock(p.prima, p.dopo, current);
    if (plan.kind === 'clean') return accept({ block: plan.block || current, base });
    openMergeDialog({ plans: new Map([[id, plan]]), order: [id] }, {
      title: c.autore_nome ? tr('w-suggerimento', { autore_nome: c.autore_nome }) : 'suggerimento',
      labels: { mine: tr('w-suggerimento-2'), theirs: tr('w-testo-attuale') },
      onApply: (blocks) => accept({ block: blocks[0] || current, base }),
    });
  }

  /** Accetta o rifiuta tutti i suggerimenti aperti di un documento. */
  async decideAllSuggestions(space, objectId, accept) {
    const api = this.apiFor(space);
    await this.sessions.get(objectId)?.settle();
    try {
      const out = accept ? await api.acceptAll(objectId) : await api.rejectAll(objectId);
      const left = out.conflicts.length;
      toast(accept
        ? tr(left ? 'sugg-accepted-n-left' : 'sugg-accepted-n', { n: out.done, left })
        : tr('sugg-rejected-n', { n: out.done }));
    } catch (e) {
      toast(e.message, 'error');
    }
    this.afterSuggestion(space, objectId);
  }

  /** I commenti dell'oggetto, per evidenziarli nel testo. */
  async loadComments(s) {
    try {
      s.setComments(await this.apiFor(s.space).listComments(s.id));
    } catch (_) {
      /* senza commenti il testo si mostra comunque */
    }
  }

  sessionChanged(s) {
    for (const p of panesOf(this.layout)) if (p.tabs.some((t) => t.id === s.id)) p.renderTabs();
  }

  // --- pannelli ------------------------------------------------------------------

  newPane() {
    const pane = new Pane(this);
    const node = { kind: 'pane', pane };
    this.paneNodes.set(pane, node);
    return { pane, node };
  }

  /**
   * Divide un pannello: il nuovo pannello va a destra ('row') o sotto ('col') e mostra la stessa
   * scheda; con `before` va a sinistra o sopra.
   */
  split(pane, dir, tab = pane.activeTab, before = false) {
    // Sul telefono un riquadro solo: quello che si aprirebbe accanto va in una scheda.
    if (TELEFONO && pane) return pane;
    const { pane: fresh, node: freshNode } = this.newPane();
    if (!this.layout) {
      this.layout = freshNode;
    } else {
      const node = this.paneNodes.get(pane);
      const { parent } = findParent(this.layout, node);
      if (parent && parent.dir === dir) {
        const i = parent.children.indexOf(node);
        parent.children.splice(before ? i : i + 1, 0, freshNode);
        parent.sizes = parent.children.map(() => 1);
      } else {
        const split = { kind: 'split', dir, children: before ? [freshNode, node] : [node, freshNode], sizes: [1, 1] };
        if (parent) parent.children[parent.children.indexOf(node)] = split;
        else this.layout = split;
      }
    }
    this.render();
    if (tab) fresh.open(tab);
    this.setActive(fresh);
    this.persist();
    return fresh;
  }

  closePane(pane) {
    for (const t of pane.tabs) this.sessions.get(t.id)?.flush();
    const node = this.paneNodes.get(pane);
    const { parent } = findParent(this.layout, node) || {};
    pane.destroy();
    this.paneNodes.delete(pane);
    if (!parent) {
      this.layout = null;
    } else {
      const i = parent.children.indexOf(node);
      parent.children.splice(i, 1);
      parent.sizes.splice(i, 1);
      if (parent.children.length === 1) {
        // Una divisione con un solo figlio sparisce.
        const only = parent.children[0];
        const up = findParent(this.layout, parent);
        if (up && up.parent) up.parent.children[up.parent.children.indexOf(parent)] = only;
        else this.layout = only;
      }
    }
    this.render();
    if (this.activePane === pane) this.setActive(panesOf(this.layout)[0] || null);
    this.persist();
  }

  /**
   * Sposta la scheda `i` di `src` nella posizione `index` di `dst` (anche lo stesso pannello:
   * cambia solo l'ordine). Un pannello rimasto senza schede si chiude.
   */
  moveTab(src, i, dst, index = dst.tabs.length) {
    const tab = src.tabs[i];
    if (!tab) return;
    if (src === dst) {
      if (index > i) index -= 1;
      if (index === i) return;
      const active = src.activeTab;
      src.tabs.splice(i, 1);
      src.tabs.splice(index, 0, tab);
      src.active = src.tabs.indexOf(active);
      src.renderTabs();
      this.persist();
      return;
    }
    const existing = dst.tabs.findIndex((t) => sameTab(t, tab));
    if (existing === -1) {
      dst.tabs.splice(index, 0, isSpecial(tab) ? tab : { space: tab.space, id: tab.id, title: tab.title });
      if (dst.active >= index) dst.active += 1;
    }
    dst.activate(existing === -1 ? index : existing);
    src.close(src.tabs.indexOf(tab));
    this.setActive(dst);
    this.persist();
  }

  /** Sposta la scheda `i` di `src` in un pannello nuovo accanto a `dst`, dal lato `side`. */
  splitWithTab(src, i, dst, side) {
    if (TELEFONO) return;
    const tab = src.tabs[i];
    // L'unica scheda di un pannello accanto a sé stessa: non cambierebbe niente.
    if (!tab || (src === dst && src.tabs.length === 1)) return;
    const dir = side === 'left' || side === 'right' ? 'row' : 'col';
    const fresh = this.split(dst, dir, null, side === 'left' || side === 'top');
    fresh.open(isSpecial(tab) ? tab : { space: tab.space, id: tab.id, title: tab.title });
    src.close(src.tabs.indexOf(tab));
    this.setActive(fresh);
    this.persist();
  }

  /**
   * Trascinamento delle schede, con il mouse (come le righe dell'albero, per non incrociare il
   * trascinamento del testo negli editor):
   * - sulla barra delle schede di un pannello: la scheda va lì, nel punto indicato;
   * - sul contenuto di un pannello: al centro ci si sposta in quel pannello, sui bordi lo si
   *   divide (sinistra, destra, sopra, sotto) e la scheda va nel pannello nuovo.
   */
  bindTabDrag() {
    let pending = null;
    let drag = null;
    let suppressClick = false;
    const paneOf = (node) => panesOf(this.layout).find((p) => p.el.contains(node)) || null;
    const clear = () => {
      document.querySelectorAll('.tab.drop-before, .tab.drop-after').forEach((t) => t.classList.remove('drop-before', 'drop-after'));
      document.querySelectorAll('.pane-drop-zone').forEach((z) => z.remove());
    };
    const stop = () => {
      clear();
      if (drag) {
        drag.ghost.remove();
        drag.tabEl.classList.remove('dragging');
      }
      document.body.classList.remove('dragging-tab');
      drag = null;
      pending = null;
    };
    const targetAt = (x, y) => {
      const under = document.elementFromPoint(x, y);
      const pane = under && paneOf(under);
      if (!pane) return null;
      // Sulla testata: la posizione tra le schede.
      if (under.closest('.pane-head')) {
        const tabs = [...pane.tabsEl.querySelectorAll('.tab')];
        let index = tabs.length;
        for (const [k, t] of tabs.entries()) {
          const r = t.getBoundingClientRect();
          if (x < r.left + r.width / 2) {
            index = k;
            break;
          }
        }
        return { pane, kind: 'tabs', index, tabs };
      }
      // Sul contenuto: bordi per dividere, centro per spostare.
      const r = pane.el.getBoundingClientRect();
      const fx = (x - r.left) / r.width;
      const fy = (y - r.top) / r.height;
      const edge = Math.min(fx, 1 - fx, fy, 1 - fy);
      let zone = 'center';
      if (edge < 0.22) zone = edge === fx ? 'left' : edge === 1 - fx ? 'right' : edge === fy ? 'top' : 'bottom';
      return { pane, kind: 'body', zone };
    };
    const show = (t) => {
      clear();
      if (!t) return;
      if (t.kind === 'tabs') {
        if (t.index < t.tabs.length) t.tabs[t.index].classList.add('drop-before');
        else if (t.tabs.length) t.tabs[t.tabs.length - 1].classList.add('drop-after');
      } else {
        t.pane.el.append(el('div', { class: `pane-drop-zone zone-${t.zone}` }));
      }
    };
    document.addEventListener('mousedown', (e) => {
      const tabEl = e.target.closest && e.target.closest('.pane-tabs .tab');
      if (e.button !== 0 || !tabEl || e.target.closest('.tab-close')) return;
      const pane = paneOf(tabEl);
      if (pane) pending = { pane, index: Number(tabEl.dataset.index), tabEl, x: e.clientX, y: e.clientY };
    });
    document.addEventListener('mousemove', (e) => {
      if (pending && !drag) {
        if (Math.hypot(e.clientX - pending.x, e.clientY - pending.y) < 6) return;
        const title = pending.tabEl.querySelector('.tab-title')?.textContent || '';
        const ghost = el('div', { class: 'drag-ghost' }, title);
        document.body.append(ghost);
        drag = { ...pending, ghost, target: null };
        drag.tabEl.classList.add('dragging');
        document.body.classList.add('dragging-tab');
      }
      if (!drag) return;
      e.preventDefault();
      drag.ghost.style.left = `${e.clientX + 12}px`;
      drag.ghost.style.top = `${e.clientY + 8}px`;
      drag.target = targetAt(e.clientX, e.clientY);
      show(drag.target);
    });
    document.addEventListener('mouseup', () => {
      if (!drag) {
        pending = null;
        return;
      }
      const { pane, index, target } = drag;
      stop();
      suppressClick = true;
      setTimeout(() => (suppressClick = false), 0);
      if (!target) return;
      if (target.kind === 'tabs') this.moveTab(pane, index, target.pane, target.index);
      else if (target.zone === 'center') {
        if (target.pane !== pane) this.moveTab(pane, index, target.pane);
      } else this.splitWithTab(pane, index, target.pane, target.zone);
    });
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && drag) stop();
    });
    // Il clic che chiude un trascinamento non deve attivare la scheda sotto il mouse.
    document.addEventListener('click', (e) => {
      if (suppressClick && e.target.closest && e.target.closest('.pane-tabs')) {
        e.stopPropagation();
        e.preventDefault();
      }
    }, true);
  }

  render() {
    for (const p of panesOf(this.layout)) p.el.remove();
    this.editorsEl.querySelectorAll(':scope > .split, :scope > .pane').forEach((e) => e.remove());
    this.emptyEl.hidden = !!this.layout;
    if (this.layout) this.editorsEl.append(this.build(this.layout));
  }

  build(node) {
    if (node.kind === 'pane') return node.pane.el;
    const box = el('div', { class: `split split-${node.dir}` });
    node.children.forEach((child, i) => {
      if (i > 0) box.append(this.divider(node, i - 1, box));
      const cell = this.build(child);
      cell.style.flex = `${node.sizes[i] || 1} 1 0`;
      box.append(cell);
    });
    return box;
  }

  /** Bordo trascinabile tra il figlio `i` e il figlio `i + 1` di una divisione. */
  divider(node, i, box) {
    const d = el('div', { class: `divider divider-${node.dir}`, title: tr('w-trascina-ridimensionare') });
    d.addEventListener('mousedown', (e) => {
      e.preventDefault();
      const cells = [...box.children].filter((c) => !c.classList.contains('divider'));
      const horizontal = node.dir === 'row';
      const a = cells[i].getBoundingClientRect();
      const b = cells[i + 1].getBoundingClientRect();
      const total = horizontal ? a.width + b.width : a.height + b.height;
      const start = horizontal ? e.clientX : e.clientY;
      const startA = horizontal ? a.width : a.height;
      const weight = node.sizes[i] + node.sizes[i + 1];
      document.body.classList.add(horizontal ? 'resizing-row' : 'resizing-col');
      const move = (ev) => {
        const delta = (horizontal ? ev.clientX : ev.clientY) - start;
        const newA = Math.min(Math.max(startA + delta, 120), total - 120);
        node.sizes[i] = (weight * newA) / total;
        node.sizes[i + 1] = weight - node.sizes[i];
        cells[i].style.flex = `${node.sizes[i]} 1 0`;
        cells[i + 1].style.flex = `${node.sizes[i + 1]} 1 0`;
      };
      const up = () => {
        document.removeEventListener('mousemove', move);
        document.removeEventListener('mouseup', up);
        document.body.classList.remove('resizing-row', 'resizing-col');
        this.persist();
      };
      document.addEventListener('mousemove', move);
      document.addEventListener('mouseup', up);
    });
    return d;
  }

  setActive(pane) {
    // Il pannello con un testo usato per ultimo: è il contesto proposto ai dialoghi con l'AI.
    if (pane && pane.activeTab && !isSpecial(pane.activeTab)) this.recentObjectPane = pane;
    if (this.activePane === pane) return;
    this.activePane = pane;
    for (const p of panesOf(this.layout)) p.el.classList.toggle('active', p === pane);
    this.activeChanged();
    this.persist();
  }

  /**
   * «Cerca nel documento» nel pannello attivo, con il testo selezionato (se è breve); con
   * `replace` anche la riga «Sostituisci con».
   */
  openFind(replace = false) {
    const pane = this.activePane;
    if (!pane || !pane.find) return;
    const ed = pane.editor;
    const { from, to } = ed.state.selection;
    const picked = from < to ? ed.state.doc.textBetween(from, to, ' ') : '';
    pane.find.open(picked && picked.length <= 200 && !picked.includes('\n') ? picked : null, null, { replace });
  }

  /** Apre un oggetto nel pannello attivo; con `newPane` in quello a destra (creandolo se serve). */
  openObject(space, id, { newPane = false, block = null, find = null, bookmark = null } = {}) {
    const tab = { space, id };
    let pane = this.activePane;
    if (!this.layout) {
      const { pane: p, node } = this.newPane();
      this.layout = node;
      this.render();
      pane = p;
    } else if (newPane) {
      pane = this.paneToTheRight(pane) || this.split(pane || panesOf(this.layout)[0], 'row', null);
    } else if (!pane) {
      pane = panesOf(this.layout)[0];
    }
    pane.open(tab);
    this.setActive(pane);
    this.activeChanged();
    // Da un risultato della ricerca: le parole evidenziate nel testo, dal punto trovato.
    if (find) {
      this.session(space, id).ready.then(() => setTimeout(() => {
        if (pane.find && pane.session === this.session(space, id)) pane.find.open(find, block);
        else if (block) this.session(space, id).scrollToBlock(block);
      }, 50));
    } else if (block) this.session(space, id).ready.then(() => setTimeout(() => this.session(space, id).scrollToBlock(block), 50));
    // Da un legame tra segnalibri: al segnalibro dell'altro testo, a sessione pronta.
    if (bookmark) this.session(space, id).ready.then(() => setTimeout(() => this.session(space, id).goToBookmark(bookmark), 50));
  }

  /**
   * Apre (o porta in primo piano) il grafo di uno spazio: il gruppo di `root` (l'elemento, ciò
   * che contiene e i collegamenti verso fuori) o, con `root` vuoto, tutto lo spazio.
   */
  openGraph(space, root = null) {
    const tab = { kind: 'graph', space, id: `graph:${space}`, root };
    // Se è già aperto in un pannello, si usa quello.
    for (const p of panesOf(this.layout)) {
      if (p.tabs.some((t) => sameTab(t, tab))) {
        p.open(tab);
        this.setActive(p);
        return this.activeChanged();
      }
    }
    let pane = this.activePane;
    if (!this.layout) {
      const { pane: p, node } = this.newPane();
      this.layout = node;
      this.render();
      pane = p;
    } else {
      // Accanto al testo, non al suo posto.
      pane = this.paneToTheRight(pane) || this.split(pane || panesOf(this.layout)[0], 'row', null);
    }
    pane.open(tab);
    this.setActive(pane);
    this.activeChanged();
  }

  /** Ricarica i grafi (e le viste) aperti dopo un cambiamento (poco dopo, una volta sola). */
  refreshGraphsSoon(space) {
    clearTimeout(this.graphTimer);
    this.graphTimer = setTimeout(() => {
      for (const p of panesOf(this.layout)) {
        if (p.graph && (!space || p.activeTab.space === space)) p.graph.refresh();
        if (p.view && (!space || p.activeTab.space === space)) p.view.refresh();
      }
    }, 300);
  }

  /** Apre (o porta in primo piano) una vista: la tabella di un tipo o la linea del tempo. */
  openView(tab) {
    for (const p of panesOf(this.layout)) {
      if (p.tabs.some((t) => sameTab(t, tab))) {
        const i = p.tabs.findIndex((t) => sameTab(t, tab));
        const changed = ['calendar', 'family', 'near'].filter((k) => tab[k] !== undefined && p.tabs[i][k] !== tab[k]);
        for (const k of changed) p.tabs[i][k] = tab[k];
        if (changed.length && i === p.active && p.view) p.view.load();
        p.open(tab);
        this.setActive(p);
        return this.activeChanged();
      }
    }
    let pane = this.activePane;
    if (!this.layout) {
      const { pane: p, node } = this.newPane();
      this.layout = node;
      this.render();
      pane = p;
    } else {
      pane = this.paneToTheRight(pane) || this.split(pane || panesOf(this.layout)[0], 'row', null);
    }
    pane.open(tab);
    this.setActive(pane);
    this.activeChanged();
  }

  /** Il pannello subito a destra di `pane`, se c'è. */
  paneToTheRight(pane) {
    if (!pane) return null;
    let node = this.paneNodes.get(pane);
    let r = findParent(this.layout, node);
    while (r && r.parent) {
      if (r.parent.dir === 'row') {
        const i = r.parent.children.indexOf(node);
        const next = r.parent.children[i + 1];
        if (next) return panesOf(next)[0];
      }
      node = r.parent;
      r = findParent(this.layout, node);
    }
    return null;
  }

  /**
   * Titolo attuale di un oggetto (o dell'oggetto che contiene un blocco), per i riferimenti
   * che seguono il titolo. `cb` è chiamata subito se il titolo è noto, poi a ogni cambio.
   * Restituisce la funzione per smettere di ascoltare.
   */
  watchTitle(space, target, cb) {
    if (!this.titles) this.titles = new Map(); // "spazio:id" → { title, listeners, loading }
    const key = `${space}:${target}`;
    let entry = this.titles.get(key);
    if (!entry) {
      entry = { title: null, listeners: new Set(), loading: false };
      this.titles.set(key, entry);
    }
    entry.listeners.add(cb);
    if (entry.title !== null) cb(entry.title);
    else this.loadTitle(space, target, entry);
    return () => entry.listeners.delete(cb);
  }

  async loadTitle(space, target, entry) {
    if (entry.loading) return;
    entry.loading = true;
    try {
      const r = await this.apiFor(space).resolve(target);
      entry.title = r.title || '';
    } catch (_) {
      entry.title = entry.title ?? ''; // target sparito: resta il testo salvato
    } finally {
      entry.loading = false;
    }
    for (const cb of entry.listeners) cb(entry.title);
  }

  /** I titoli dello spazio possono essere cambiati: si richiedono quelli in uso. */
  refreshTitles(space) {
    if (!this.titles) return;
    for (const [key, entry] of this.titles) {
      if (!key.startsWith(`${space}:`)) continue;
      if (!entry.listeners.size) this.titles.delete(key);
      else this.loadTitle(space, key.slice(space.length + 1), entry);
    }
  }

  async openRef(space, target, opts = {}) {
    try {
      const r = await this.apiFor(space).resolve(target);
      this.openObject(space, r.object, { ...opts, block: r.block });
    } catch (_) {
      toast(tr('w-questo-riferimento-punta-qualcosa-non'), 'error');
    }
  }

  activeChanged() {
    const tab = this.activePane ? this.activePane.activeTab : null;
    document.querySelectorAll('.tree .row.current').forEach((r) => r.classList.remove('current'));
    if (!tab) {
      this.showEmptyDetails(tr('w-div-class-empty-state-nessun'));
      return;
    }
    const id = tabObject(tab);
    if (!id) {
      this.showEmptyDetails(
        isDialog(tab)
          ? tr('w-div-class-empty-state-dialogo')
          : tab.kind === 'tabella'
            ? tr('w-div-class-empty-state-tabella')
            : tab.kind === 'tempo'
              ? tr('w-div-class-empty-state-linea')
              : tr('w-div-class-empty-state-grafo'),
      );
      return;
    }
    document.querySelectorAll(`.tree .row[data-open="${id}"]`).forEach((r) => r.classList.add('current'));
    this.refreshDetails();
  }

  /** Il pannello dei dettagli senza elemento: un messaggio, come solo testo. */
  showEmptyDetails(text) {
    const box = document.createElement('div');
    box.className = 'empty-state';
    box.textContent = text;
    document.getElementById('details').replaceChildren(box);
  }

  /** Ridisegna il pannello dei dettagli; senza `force` non lo fa mentre si scrive in un campo. */
  refreshDetails(force = false) {
    const tab = this.activePane && this.activePane.activeTab;
    if (!tab) return;
    const details = document.getElementById('details');
    // Pagina sostituita (per esempio dopo lo spegnimento): niente da aggiornare.
    if (!details || this.stopped) return;
    // Non sostituire il pannello mentre l'utente sta scrivendo in un campo.
    if (!force && this.typingInDetails()) return;
    const id = tabObject(tab);
    if (!id) return;
    ajax('GET', `/ui/spaces/${tab.space}/objects/${id}/details`, {
      source: details,
      target: details,
      swap: 'innerHTML',
      headers: force ? { [DETTAGLI_FORZA]: '1' } : {},
    });
  }

  /** Il cursore è in un campo del pannello dei dettagli. */
  typingInDetails() {
    const details = document.getElementById('details');
    const active = document.activeElement;
    return !!details && details.contains(active) && ['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName);
  }

  /** La risposta di `refreshDetails` arrivata mentre si è cominciato a scrivere in un campo dello
      stesso elemento: non si ridisegna, il testo non ancora salvato andrebbe perso. */
  keepTypedDetails(e) {
    const { target, requestConfig: req } = e.detail;
    if (target.id !== 'details' || !req || req.verb !== 'get' || req.headers[DETTAGLI_FORZA]) return;
    const shown = target.querySelector('.details[data-object]')?.dataset.object;
    if (shown && req.path.endsWith(`/objects/${shown}/details`) && this.typingInDetails()) e.detail.shouldSwap = false;
  }

  persistSoon() {
    clearTimeout(this.persistTimer);
    this.persistTimer = setTimeout(() => this.persist(), 300);
  }

  persist() {
    // I titoli dei documenti degli spazi cifrati non si ricordano nel browser (su disco).
    const sealed = sealedSpaces();
    const tabs = (list) => list.map((t) => (sealed.has(t.space) ? { ...t, title: '' } : t));
    const ser = (node) =>
      node.kind === 'pane'
        ? { kind: 'pane', tabs: tabs(node.pane.tabs), active: node.pane.active, focused: node.pane === this.activePane }
        : { kind: 'split', dir: node.dir, sizes: node.sizes, children: node.children.map(ser) };
    storage.set(layoutKey(this.initialSpace), this.layout ? ser(this.layout) : null);
  }

  restore() {
    // Le schede di questo spazio; la prima volta, quelle ricordate prima che si ricordassero
    // per spazio (`cs-layout-v2`), che poi si dimenticano.
    let saved = storage.get(layoutKey(this.initialSpace));
    if (saved === null && storage.get(LAYOUT_KEY)) {
      saved = storage.get(LAYOUT_KEY);
      try { localStorage.removeItem(LAYOUT_KEY); } catch (_) { /* niente */ }
    }
    // Solo le schede di spazi che ci sono (non eliminati, non di un'altra cartella di lavoro).
    const known = new Set((this.root.dataset.spaces || '').split(' ').filter(Boolean));
    const exists = (t) => !known.size || known.has(t.space);
    let focused = null;
    const build = (s) => {
      if (!s) return null;
      if (s.kind === 'pane') {
        const tabs = (s.tabs || []).filter((t) => t && t.space && t.id && exists(t));
        if (!tabs.length) return null;
        const { pane, node } = this.newPane();
        pane.tabs = tabs;
        pane.pendingActive = Math.min(Math.max(0, s.active), tabs.length - 1);
        if (s.focused) focused = pane;
        return node;
      }
      const children = (s.children || []).map(build).filter(Boolean);
      if (!children.length) return null;
      if (children.length === 1) return children[0];
      return { kind: 'split', dir: s.dir === 'col' ? 'col' : 'row', children, sizes: children.map((_, i) => (s.sizes && s.sizes[i]) || 1) };
    };
    this.layout = build(TELEFONO ? onePane(saved) : saved);
    this.render();
    for (const p of panesOf(this.layout)) {
      const i = p.pendingActive;
      delete p.pendingActive;
      p.activate(i);
    }
    this.setActive(focused || panesOf(this.layout)[0] || null);
    // Le schede senza titolo ricordato (quelle degli spazi cifrati): il titolo dal server.
    for (const p of panesOf(this.layout)) {
      for (const t of p.tabs) {
        if (t.title || isSpecial(t)) continue;
        let stop = null;
        stop = this.watchTitle(t.space, t.id, (title) => {
          if (!title) return;
          t.title = title;
          p.renderTabs();
          if (stop) stop();
        });
      }
    }
  }

  activeEditor() {
    const pane = this.activePane;
    return pane && pane.editor && !pane.editor.isDestroyed ? pane.editor : null;
  }

  // --- servizi per l'editor --------------------------------------------------

  async searchObjects(space, query) {
    const hits = await this.apiFor(space).search(query, 30);
    const seen = new Map();
    for (const h of hits) {
      const prev = seen.get(h.object);
      // Le corrispondenze nel titolo (senza blocco) vengono prima.
      if (!prev || (prev.block && !h.block)) seen.set(h.object, h);
    }
    return [...seen.values()]
      .sort((a, b) => (a.block ? 1 : 0) - (b.block ? 1 : 0))
      .map((h) => ({ id: h.object, title: h.title, type: h.type || '', aliases: h.aliases || [] }));
  }

  async createObjectQuick(space, type, title) {
    const field = this.schemaInfo().title[type] || 'titolo';
    try {
      const view = await this.apiFor(space).createObject({ type, fields: { [field]: title } });
      toast(tr('w-creato', { type, title }));
      return view.object.id;
    } catch (e) {
      toast(tr('w-creazione-non-riuscita', { message: e.message }), 'error');
      return null;
    }
  }

  // --- colonna sinistra: spazi e alberi ----------------------------------------

  saveTreeState() {
    storage.set(EXPANDED_KEY, [...this.expanded]);
    storage.set(OPEN_SPACES_KEY, [...this.openSpaces]);
  }

  spaceTree(space) {
    return document.querySelector(`.tree-root[data-space-tree="${space}"]`);
  }

  loadSpaceTree(space) {
    const box = this.spaceTree(space);
    if (box) ajax('GET', `/ui/spaces/${space}/tree`, { source: box, target: box, swap: 'innerHTML' });
  }

  setSpaceOpen(space, open) {
    const box = this.spaceTree(space);
    if (!box) return;
    box.hidden = !open;
    box.closest('.space').classList.toggle('open', open);
    if (open) {
      this.openSpaces.add(space);
      this.loadSpaceTree(space);
    } else {
      this.openSpaces.delete(space);
    }
    this.saveTreeState();
  }

  /** Dopo che la lista degli spazi è stata caricata, riapre quelli che erano aperti. */
  navLoaded() {
    for (const node of document.querySelectorAll('.space[data-space-node]')) {
      // Uno spazio cifrato bloccato non ha albero da mostrare: resta chiuso finché non si apre.
      if (node.querySelector(':scope > .space-row[data-sealed="locked"]')) continue;
      if (this.openSpaces.has(node.dataset.spaceNode)) this.setSpaceOpen(node.dataset.spaceNode, true);
    }
    for (const p of panesOf(this.layout)) p.renderTabs();
  }

  loadChildren(id) {
    const box = document.querySelector(`.children[data-children-of="${id}"]`);
    const row = box && box.parentElement.querySelector(':scope > .row');
    if (!box || !row) return;
    ajax('GET', `/ui/spaces/${row.dataset.space}/tree?parent=${id}`, { source: box, target: box, swap: 'innerHTML' });
  }

  toggleNode(id) {
    const box = document.querySelector(`.children[data-children-of="${id}"]`);
    if (!box) return;
    const node = box.closest('.node');
    if (box.hidden) {
      box.hidden = false;
      node.classList.add('open');
      this.expanded.add(id);
      this.loadChildren(id);
    } else {
      box.hidden = true;
      node.classList.remove('open');
      this.expanded.delete(id);
    }
    this.saveTreeState();
  }

  /** Dopo che un pezzo di albero è stato caricato: riapre i nodi aperti e segna quello attivo. */
  treeLoaded(container) {
    for (const box of container.querySelectorAll('.children[data-children-of]')) {
      const id = box.dataset.childrenOf;
      if (this.expanded.has(id)) {
        box.hidden = false;
        box.closest('.node').classList.add('open');
        this.loadChildren(id);
      }
    }
    const tab = this.activePane && this.activePane.activeTab;
    if (tab) container.querySelectorAll(`.row[data-open="${tab.id}"]`).forEach((r) => r.classList.add('current'));
  }

  /**
   * «Nell'albero» (6 dicembre 2026): apre lo spazio e i genitori dell'elemento, lo mette in
   * vista e lo segna. Gli antenati li dà il server: i rami chiusi non sono mai stati caricati.
   */
  async revealInTree(space, id) {
    const spaceRow = document.querySelector(`.space-row[data-toggle-space="${CSS.escape(space)}"]`);
    if (spaceRow?.dataset.sealed === 'locked') return toast(tr('tree-reveal-locked'));
    let ancestors;
    try {
      const r = await fetch(`/api/spaces/${space}/objects/${id}/antenati`);
      const data = await r.json().catch(() => ({}));
      if (!r.ok) throw new Error(data.message || r.status);
      ancestors = data.antenati || [];
    } catch (e) {
      return toast(tr('tree-reveal-failed', { message: e.message }), 'error');
    }
    this.showView('tree');
    for (const a of ancestors) this.expanded.add(a);
    this.saveTreeState();
    if (!this.spaceTree(space) || this.spaceTree(space).hidden) {
      // Lo spazio si apre: l'albero caricato riapre da sé i nodi in `expanded`.
      this.setSpaceOpen(space, true);
    } else {
      for (const a of ancestors) {
        const box = document.querySelector(`.children[data-children-of="${CSS.escape(a)}"]`);
        if (box && box.hidden) {
          box.hidden = false;
          box.closest('.node').classList.add('open');
          this.loadChildren(a);
        }
      }
    }
    // Si aspetta che i rami arrivino (si caricano uno dopo l'altro).
    const sel = `.tree-root[data-space-tree="${CSS.escape(space)}"] .row[data-open="${CSS.escape(id)}"]`;
    for (let i = 0; i < 50; i += 1) {
      const row = document.querySelector(sel);
      if (row && row.offsetParent !== null) {
        row.classList.add('current');
        row.scrollIntoView({ block: 'center', behavior: 'smooth' });
        row.classList.add('cs-flash');
        setTimeout(() => row.classList.remove('cs-flash'), 1400);
        return;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    toast(tr('tree-reveal-not-found'));
  }

  // --- riordino e spostamento nell'albero -----------------------------------
  //
  // Il trascinamento usa gli eventi del mouse e non il drag and drop di HTML5, che
  // si comporta in modo diverso da un browser all'altro. Rilasciando nella fascia alta
  // o bassa di una riga l'oggetto va prima o dopo di essa; al centro diventa suo figlio;
  // sulla riga di uno spazio va in fondo al primo livello.

  /** Dove sta una riga: spazio, genitore (null al primo livello), posizione tra i fratelli. */
  rowContext(row) {
    const li = row.closest('.node');
    const list = li.parentElement;
    const box = list.closest('.children[data-children-of]');
    return {
      id: row.dataset.open,
      space: row.dataset.space,
      parent: box ? box.dataset.childrenOf : null,
      index: [...list.children].indexOf(li),
      count: list.children.length,
    };
  }

  async move(space, id, parent, position) {
    try {
      await this.apiFor(space).moveObject(id, parent, position);
      if (parent) {
        this.expanded.add(parent);
        this.saveTreeState();
      }
    } catch (err) {
      toast(err.message, 'error');
    }
  }

  moveRow(row, dir) {
    const c = this.rowContext(row);
    const to = dir === 'up' ? c.index - 1 : c.index + 1;
    if (to < 0 || to >= c.count) return;
    this.move(c.space, c.id, c.parent, to);
  }

  bindTreeDrag() {
    const left = document.getElementById('left');
    let pending = null; // pressione del mouse non ancora diventata trascinamento
    let drag = null;
    let suppressClick = false;

    const clear = () => left.querySelectorAll('.drop-before, .drop-after, .drop-inside').forEach((r) => r.classList.remove('drop-before', 'drop-after', 'drop-inside'));
    const stop = () => {
      clear();
      if (drag) {
        drag.ghost.remove();
        drag.row.classList.remove('dragging');
      }
      document.body.classList.remove('dragging-tree');
      drag = null;
      pending = null;
    };

    const targetAt = (x, y) => {
      const under = document.elementFromPoint(x, y);
      const row = under && under.closest('#left .row[data-drop]');
      if (row && row !== drag.row) {
        const r = row.getBoundingClientRect();
        const rel = (y - r.top) / r.height;
        return { row, zone: rel < 0.3 ? 'before' : rel > 0.7 ? 'after' : 'inside' };
      }
      const spaceRow = under && under.closest('#left .space-row[data-drop-space]');
      if (spaceRow) return { spaceRow, zone: 'inside' };
      return null;
    };

    left.addEventListener('mousedown', (e) => {
      const row = e.target.closest('.row[data-open]');
      if (e.button !== 0 || !row || e.target.closest('button, input') || row.hasAttribute('data-in-trash')) return;
      pending = { row, x: e.clientX, y: e.clientY };
    });

    document.addEventListener('mousemove', (e) => {
      if (pending && !drag) {
        if (Math.hypot(e.clientX - pending.x, e.clientY - pending.y) < 5) return;
        const ghost = el('div', { class: 'drag-ghost' }, pending.row.querySelector('.title').textContent.trim());
        document.body.append(ghost);
        drag = { row: pending.row, from: { ...this.rowContext(pending.row), row: pending.row }, ghost, target: null };
        drag.row.classList.add('dragging');
        document.body.classList.add('dragging-tree');
      }
      if (!drag) return;
      e.preventDefault();
      drag.ghost.style.left = `${e.clientX + 12}px`;
      drag.ghost.style.top = `${e.clientY + 8}px`;
      clear();
      drag.target = targetAt(e.clientX, e.clientY);
      if (drag.target) (drag.target.row || drag.target.spaceRow).classList.add(`drop-${drag.target.zone}`);
    });

    document.addEventListener('mouseup', () => {
      if (!drag) {
        pending = null;
        return;
      }
      const { from, target } = drag;
      suppressClick = true; // il clic che segue il rilascio non deve aprire l'oggetto
      stop();
      if (!target) return;
      const space = target.row ? target.row.dataset.space : target.spaceRow.dataset.dropSpace;
      const title = from.row.querySelector('.title')?.textContent.trim() || '';
      const to = target.row ? this.rowContext(target.row) : null;
      // Su un altro spazio (la sua riga, o un suo elemento): spostamento tra spazi.
      if (space !== from.space) {
        if (target.spaceRow && target.spaceRow.dataset.sealed === 'locked') return toast(tr('w-spazio-cifrato-bloccato-aprilo-prima'), 'error');
        const where = !to ? { parent: null, position: null }
          : target.zone === 'inside' ? { parent: to.id, position: null }
            : { parent: to.parent, position: to.index + (target.zone === 'after' ? 1 : 0) };
        return moveToSpace(this, { from: from.space, id: from.id, to: space, title, ...where });
      }
      if (target.spaceRow) return this.move(space, from.id, null, null);
      if (target.zone === 'inside') return this.move(space, from.id, to.id, null);
      let position = to.index + (target.zone === 'after' ? 1 : 0);
      // Il server toglie l'oggetto e poi lo inserisce: la posizione conta senza di lui.
      if (to.parent === from.parent && from.index < position) position -= 1;
      if (to.parent === from.parent && position === from.index) return undefined;
      return this.move(space, from.id, to.parent, position);
    });

    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && drag) stop();
    });

    // Cattura: blocca il clic generato dal rilascio prima che arrivi agli altri gestori.
    document.addEventListener(
      'click',
      (e) => {
        if (suppressClick) {
          suppressClick = false;
          e.stopPropagation();
          e.preventDefault();
        }
      },
      true,
    );

    left.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-move]');
      if (!btn) return;
      e.stopPropagation();
      this.moveRow(btn.closest('.row'), btn.dataset.move);
    });
  }

  /** Il dialogo "Tipi e campi"; con `type`, aperto su quel tipo (di default il tipo attivo). */
  openSchemaDialog(type) {
    const dialog = document.getElementById('schema-dialog');
    const active = document.querySelector('#details .details .type-select');
    const key = type || (active && active.value) || '';
    ajax('GET', `/ui/schema?type=${encodeURIComponent(key)}`, { target: '#schema-editor', swap: 'outerHTML' });
    if (!dialog.open) dialog.showModal();
  }

  /**
   * Lo schema è cambiato (qui o altrove): si rileggono i tipi per i menu (nuovo elemento,
   * importazione), i figli proposti e i campi del titolo, e si ridisegnano i dettagli.
   */
  async reloadSchema() {
    let schema;
    try {
      // Lo schema dello spazio della pagina (in modalità server, quello del suo proprietario).
      const r = await fetch(`/api/schema?space=${this.initialSpace}`, { credentials: 'same-origin' });
      if (!r.ok) return;
      schema = await r.json();
    } catch (_) {
      return;
    }
    const creatable = schema.types.filter((t) => !t.hidden && !t.deprecated);
    const isCreatable = (k) => creatable.some((t) => t.key === k);
    const children = {};
    for (const t of creatable) {
      const list = [];
      for (const r of schema.relations) {
        if (r.structural && !r.deprecated && r.from.includes(t.key)) for (const k of r.to) if (!list.includes(k) && isCreatable(k)) list.push(k);
      }
      for (const k of t.children) if (!list.includes(k) && isCreatable(k)) list.push(k);
      children[t.key] = list;
    }
    const title = Object.fromEntries(schema.types.map((t) => [t.key, t.title_field]));
    this._schemaInfo = { children, title };
    for (const sel of document.querySelectorAll('#new-object-dialog select[name=type], #import-dialog select[name=folder_type], #import-dialog select[name=file_type]')) {
      const current = sel.value;
      const other = [...sel.options].find((o) => o.value === '');
      sel.replaceChildren(...creatable.map((t) => new Option(t.label, t.key)));
      if (other) sel.append(other);
      if ([...sel.options].some((o) => o.value === current)) sel.value = current;
    }
    this.refreshDetails();
  }

  /** Un campo immagine: `choose` carica un file e lo mette nel campo, altrimenti lo toglie. */
  async setImageField(form, choose) {
    const input = form.querySelector('input[name="value"]');
    const space = form.closest('.details').dataset.space;
    if (choose) {
      const [file] = await pickImages(false);
      if (!file) return;
      const resp = await fetch(`/api/spaces/${space}/media`, {
        method: 'POST',
        headers: { 'X-File-Name': encodeURIComponent(file.name || ''), 'Content-Type': file.type || 'application/octet-stream' },
        body: file,
        credentials: 'same-origin',
      });
      const data = await resp.json().catch(() => null);
      if (!resp.ok) return toast(tr('w-non-caricata-2', { name: file.name, v1: (data && data.message) || resp.status }), 'error');
      input.value = data.src;
    } else {
      input.value = '';
    }
    form.dispatchEvent(new Event('change', { bubbles: true }));
  }

  // --- dialoghi --------------------------------------------------------------

  /** Le informazioni sullo schema scritte dal server nella pagina (figli proposti, titoli). */
  schemaInfo() {
    if (!this._schemaInfo) {
      try {
        this._schemaInfo = JSON.parse(document.getElementById('schema-info').textContent);
      } catch (_) {
        this._schemaInfo = { children: {}, title: {} };
      }
    }
    return this._schemaInfo;
  }

  openNewObjectDialog(space, parentId = '', parentTitle = '', parentType = '', type = '') {
    const dialog = document.getElementById('new-object-dialog');
    const form = dialog.querySelector('form');
    form.reset();
    // Dentro un elemento si propone il primo dei suoi figli tipici (un capitolo in un libro).
    const proposed = type || (this.schemaInfo().children[parentType] || [])[0];
    if (proposed && [...form.elements.type.options].some((o) => o.value === proposed)) form.elements.type.value = proposed;
    form.elements.space.value = space;
    form.elements.parent.value = parentId;
    dialog.querySelector('.dialog-parent strong').textContent = parentTitle || this.spaceName(space);
    dialog.querySelector('.custom-type').hidden = true;
    dialog.querySelector('.dialog-error').hidden = true;
    dialog.showModal();
    form.elements.title.focus();
  }

  async submitNewObject(form) {
    const f = form.elements;
    const space = f.space.value;
    const type = (f.type.value || f.custom_type.value).trim();
    const title = f.title.value.trim();
    const parent = f.parent.value || null;
    if (!type) return showFormError(form, tr('w-scegli-scrivi-tipo'));
    const field = this.schemaInfo().title[type] || 'titolo';
    try {
      const view = await this.apiFor(space).createObject({ type, parent, fields: { [field]: title } });
      form.closest('dialog').close();
      if (parent) this.expanded.add(parent);
      this.openSpaces.add(space);
      this.saveTreeState();
      if (this.spaceTree(space)?.hidden) this.setSpaceOpen(space, true);
      this.openObject(space, view.object.id);
    } catch (e) {
      showFormError(form, e.status === 401 ? tr('w-sessione-non-piu-valida-riapri') : e.message);
    }
  }

  // --- commenti ------------------------------------------------------------------

  /** Mette in vista un commento nel pannello dei dettagli e lo fa lampeggiare. */
  showCommentCard(id) {
    const card = document.querySelector(`#details .comment[data-comment="${CSS.escape(id)}"]`);
    if (!card) return;
    card.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    card.classList.add('cs-flash');
    setTimeout(() => card.classList.remove('cs-flash'), 1400);
  }

  /** Il pulsante 💬 della barra: apre il dialogo sul testo selezionato nell'editor attivo. */
  /**
   * La data della storia dal pulsante 📅: del paragrafo dove sta il cursore, o dell'elemento
   * intero (il campo «Quando»). I calendari sono quelli che valgono per l'elemento.
   */
  async storyDateDialog(space, session, editor) {
    const b = textBlockAt(editor.state, editor.state.selection.from);
    // Il paragrafo deve essere già salvato, perché la data si lega al suo id.
    await session.settle();
    const api = this.apiFor(space);
    let cals;
    let dates;
    try {
      [cals, dates] = await Promise.all([api.calendars(session.id).then((r) => r.calendari), api.blockDates(session.id)]);
    } catch (e) {
      return toast(e.message, 'error');
    }
    if (!cals.length) return toast(tr('w-qui-non-c-ancora-calendario'), 'error');
    const blockDate = b ? dates.date.find((d) => d.blocco === b.id) : null;
    const mk = (tag, attrs = {}, ...kids) => {
      const e = document.createElement(tag);
      for (const [k, v] of Object.entries(attrs)) if (v !== null && v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v);
      e.append(...kids.filter((k) => k !== null));
      return e;
    };
    // Di cosa: il paragrafo (se il cursore è in uno) o l'elemento intero.
    let target = b ? 'block' : 'object';
    const current = () => (target === 'block' ? blockDate : dates.elemento);
    const sel = mk('select', { name: 'calendario', 'aria-label': tr('w-calendario') });
    for (const c of cals) sel.append(mk('option', { value: c.id }, c.nome));
    const input = mk('input', { name: 'testo', autocomplete: 'off', placeholder: tr('w-3-brumaio-312-brumaio-312') });
    const fill = () => {
      const cur = current();
      input.value = cur ? cur.testo : '';
      const cal = cur && cur.valore && cur.valore.calendario;
      sel.value = cal && cals.some((c) => c.id === cal) ? cal : cals[0].id;
      removeBtn.hidden = !cur;
    };
    const err = mk('p', { class: 'dialog-error', role: 'alert' });
    err.hidden = true;
    const excerpt = b ? (b.text.length > 120 ? `${b.text.slice(0, 120)}…` : b.text) : '';
    const radio = (value, label, hint) => {
      const r = mk('input', { type: 'radio', name: 'di', value, checked: value === target });
      r.addEventListener('change', () => { target = value; fill(); });
      return mk('label', { class: 'check' }, r, ` ${label}`, hint ? mk('span', { class: 'hint' }, ` ${hint}`) : null);
    };
    const title = session.title ? `«${session.title}»` : tr('w-elemento-2');
    const which = mk('fieldset', { class: 'story-date-which' },
      mk('legend', {}, tr('w-data')),
      b ? radio('block', tr('w-questo-paragrafo'), excerpt ? `«${excerpt}»` : '') : null,
      radio('object', tr('w-tutto', { title }), dates.elemento ? `(ora: ${dates.elemento.testo})` : ''));
    const removeBtn = mk('button', { type: 'button', value: 'remove', class: 'btn-danger' }, tr('w-togli-data'));
    const d = mk(
      'dialog',
      { class: 'dialog story-date-dialog' },
      mk('form', { method: 'dialog' },
        mk('h2', {}, tr('w-data-storia-2')),
        which,
        cals.length > 1 ? mk('label', {}, (tr('w-calendario-2') + ' '), sel) : null,
        mk('label', {}, (tr('w-data-2') + ' '), input),
        mk('p', { class: 'hint' }, tr('w-nome-mese-se-c-dell')),
        err,
        mk('div', { class: 'dialog-buttons' },
          removeBtn,
          mk('button', { type: 'button', value: 'cancel' }, tr('menu-undo')),
          mk('button', { type: 'submit', value: 'ok', class: 'btn-primary' }, tr('w-salva')))),
    );
    if (cals.length === 1) d.querySelector('form').append(Object.assign(sel, { hidden: true }));
    fill();
    document.body.append(d);
    const done = () => { d.close(); d.remove(); editor.commands.focus(); };
    const apply = async (fn) => {
      try {
        const r = await fn();
        session.setBlockDates(new Map(r.date.map((x) => [x.blocco, x.testo])));
        this.refreshGraphsSoon(space);
        this.refreshDetails(true);
        done();
      } catch (e) {
        err.textContent = e.message;
        err.hidden = false;
      }
    };
    const clear = () => (target === 'block' ? api.clearBlockDate(session.id, b.id) : api.clearObjectDate(session.id));
    d.querySelector('form').addEventListener('submit', (e) => {
      e.preventDefault();
      if (!input.value.trim()) return apply(clear);
      const body = { testo: input.value, calendario: sel.value };
      apply(() => (target === 'block' ? api.setBlockDate(session.id, b.id, body) : api.setObjectDate(session.id, body)));
    });
    d.querySelector('[value="cancel"]').addEventListener('click', done);
    removeBtn.addEventListener('click', () => apply(clear));
    d.addEventListener('cancel', (e) => { e.preventDefault(); done(); });
    d.showModal();
    input.focus();
    input.select();
  }

  /**
   * Segnalibro (🔖, `segnalibri.js`): sulla parola selezionata, o sul punto del cursore. Si
   * chiede il titolo (facoltativo) e il colore; l'elenco è nella colonna di destra.
   */
  async bookmarkHere(editor, session) {
    if (session.readonly) return toast(tr('bm-readonly'));
    if (session.review) return toast(tr('bm-in-review'));
    const { from, to, empty } = editor.state.selection;
    const quote = empty ? '' : editor.state.doc.textBetween(from, to, ' ', ' ').trim();
    if (!empty && !quote) return toast(tr('bm-select-text'));
    const inside = editor.isActive('bookmark') ? editor.getAttributes('bookmark') : null;
    if (inside && inside.id) return this.editBookmark(inside.id);
    const short = quote.length > 80 ? `${quote.slice(0, 79)}…` : quote;
    const res = await bookmarkDialog({ color: nextColor(editor.state.doc), quote: short });
    if (!res || res.remove) return;
    editor.commands.focus();
    addBookmark(editor, res);
    toast(tr('bm-added'));
  }

  /** «Titolo e colore» di un segnalibro (anche «Togli»). */
  async editBookmark(id) {
    const editor = this.activeEditor();
    if (!editor || !editor.isEditable) return;
    const b = findBookmarks(editor.state.doc).find((x) => x.id === id);
    if (!b) return;
    const quote = b.point ? '' : editor.state.doc.textBetween(b.from, b.to, ' ', ' ');
    const res = await bookmarkDialog({ title: b.title, color: b.color, quote, isNew: false, canRemove: true });
    if (!res) return;
    if (res.remove) removeBookmark(editor, id);
    else updateBookmark(editor, id, res);
  }

  commentSelection(editor) {
    const tab = this.activePane && this.activePane.activeTab;
    if (!tab) return toast(tr('w-apri-prima-documento'));
    const anchor = selectionAnchor(editor.state);
    if (!anchor) return toast(tr('w-seleziona-prima-pezzo-testo'));
    this.openCommentDialog(tab.space, anchor, null);
  }

  /** Apre il dialogo di un commento: `anchor` è `{ block, da, a, citazione }`, `parentId` la risposta. */
  openCommentDialog(space, anchor, parentId) {
    const dialog = document.getElementById('comment-dialog');
    const form = dialog.querySelector('form');
    form.reset();
    form.elements.space.value = space;
    form.elements.blocco.value = anchor.block;
    form.elements.da.value = anchor.da ?? '';
    form.elements.a.value = anchor.a ?? '';
    form.elements.citazione.value = anchor.citazione || '';
    form.elements.in_risposta_a.value = parentId || '';
    const quote = dialog.querySelector('.comment-quote');
    if (anchor.citazione) {
      quote.textContent = `«${anchor.citazione}»`;
      quote.hidden = false;
    } else quote.hidden = true;
    dialog.querySelector('.dialog-error').hidden = true;
    dialog.showModal();
    form.elements.testo.focus();
  }

  async submitComment(form) {
    const f = form.elements;
    const body = {
      blocco: f.blocco.value,
      body: [{ id: uuidv7(), type: 'paragraph', content: [{ text: f.testo.value }] }],
    };
    if (f.da.value !== '') body.da = Number(f.da.value);
    if (f.a.value !== '') body.a = Number(f.a.value);
    if (f.citazione.value) body.citazione = f.citazione.value;
    if (f.in_risposta_a.value) body.in_risposta_a = f.in_risposta_a.value;
    const button = form.querySelector('button[type="submit"]');
    button.disabled = true;
    try {
      // Il blocco commentato può essere appena stato scritto: prima lo si salva.
      await Promise.all([...this.sessions.values()].map((s) => s.settle()));
      await this.apiFor(f.space.value).createComment(body);
      form.closest('dialog').close();
      this.refreshDetailsSoon();
    } catch (e) {
      showFormError(form, e.status === 401 ? tr('w-sessione-non-piu-valida-riapri') : e.message);
    } finally {
      button.disabled = false;
    }
  }

  /** «Collega…» di un segnalibro: salva il testo, chiede relazione, documento e segnalibro. */
  async linkBookmark(bookmark) {
    const tab = this.activePane && this.activePane.activeTab;
    const id = tab && tabObject(tab);
    if (!id) return;
    const s = this.sessions.get(tab.id);
    if (s) await s.settle();
    const space = tab.space;
    const v = await linkBookmarkDialog({ space, id, bookmark, search: (q) => this.searchObjects(space, q) });
    if (!v) return;
    ajax('POST', `/ui/spaces/${space}/objects/${id}/link`, {
      target: '#details',
      swap: 'innerHTML',
      values: { rel: v.rel, side: v.side, target: v.target, qui: v.qui, altro: v.altro },
    });
  }

  // --- relazioni (pannello dettagli) ------------------------------------------

  /**
   * Modulo "Collega" del pannello dettagli: il nome della relazione ha i suggerimenti del
   * server, l'oggetto si cerca per titolo e testo (come nel menu `[[`). Si può inviare solo
   * dopo aver scelto un oggetto dall'elenco.
   */
  bindRelationForm() {
    let timer = null;
    const formOf = (t) => t.closest && t.closest('form.rel-add');
    const choose = (form, li) => {
      form.querySelector('input[name="target"]').value = li.dataset.id;
      form.querySelector('.rel-search').value = li.dataset.title;
      form.querySelector('.rel-results').hidden = true;
    };
    const search = async (form) => {
      const input = form.querySelector('.rel-search');
      const list = form.querySelector('.rel-results');
      const q = input.value.trim();
      if (!q) {
        list.hidden = true;
        return;
      }
      let hits = [];
      try {
        // Solo i tipi che la relazione ammette (se la sezione li indica).
        const types = (form.dataset.types || '').split(' ').filter(Boolean);
        hits = (await this.searchObjects(form.dataset.space, q))
          .filter((h) => h.id !== form.dataset.self && (!types.length || types.includes(h.type)))
          .slice(0, 8);
      } catch (_) {
        /* ricerca non riuscita: elenco vuoto */
      }
      if (input.value.trim() !== q) return; // nel frattempo si è scritto altro
      list.innerHTML = '';
      for (const [i, h] of hits.entries()) {
        const li = el('li', { role: 'option', class: i === 0 ? 'active' : '' }, h.title || tr('untitled'));
        li.dataset.id = h.id;
        li.dataset.title = h.title || '';
        list.append(li);
      }
      if (!hits.length) list.append(el('li', { class: 'empty' }, tr('w-nessun-elemento-trovato')));
      list.hidden = false;
    };
    document.addEventListener('input', (e) => {
      const form = formOf(e.target);
      if (!form || !e.target.matches('.rel-search')) return;
      form.querySelector('input[name="target"]').value = ''; // il testo è cambiato: va riscelto
      clearTimeout(timer);
      timer = setTimeout(() => search(form), 150);
    });
    document.addEventListener('keydown', (e) => {
      const form = formOf(e.target);
      if (!form || !e.target.matches('.rel-search')) return;
      const items = [...form.querySelectorAll('.rel-results li[data-id]')];
      const list = form.querySelector('.rel-results');
      if (e.key === 'Escape' && !list.hidden) {
        list.hidden = true;
        return;
      }
      if (list.hidden || !items.length) return;
      let i = items.findIndex((li) => li.classList.contains('active'));
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        e.preventDefault();
        i = (i + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length;
        items.forEach((li, j) => li.classList.toggle('active', j === i));
      } else if (e.key === 'Enter' && i >= 0) {
        e.preventDefault();
        choose(form, items[i]);
      } else if (e.key === 'Escape') {
        list.hidden = true;
      }
    });
    // Uscendo dalla casella l'elenco si chiude (la scelta con il mouse non toglie il fuoco).
    document.addEventListener('focusout', (e) => {
      const form = formOf(e.target);
      if (form && e.target.matches('.rel-search')) form.querySelector('.rel-results').hidden = true;
    });
    document.addEventListener('mousedown', (e) => {
      const li = e.target.closest && e.target.closest('.rel-results li[data-id]');
      if (li) {
        e.preventDefault();
        choose(formOf(li), li);
      }
    });
    // Prima di htmx (fase di cattura): senza oggetto scelto il modulo non parte.
    document.addEventListener(
      'submit',
      (e) => {
        const form = formOf(e.target);
        if (!form) return;
        if (form.querySelector('input[name="target"]').value) {
          // Il nome di una relazione libera resta per il collegamento successivo allo stesso oggetto.
          if (!form.classList.contains('rel-link')) this.lastRelation = { self: form.dataset.self, rel: form.elements.rel.value };
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        const search = form.querySelector('.rel-search');
        search.focus();
        toast(tr('w-scegli-dall-elenco-elemento-collegare'));
      },
      true,
    );
  }

  // --- esportazione -----------------------------------------------------------

  /** Apre il dialogo per l'oggetto indicato dal comando, o per il documento attivo. */
  openExportDialog(target) {
    const tab = this.activePane && this.activePane.activeTab;
    const space = target.dataset.space || (tab && tab.space);
    const id = target.dataset.id || tabObject(tab);
    if (!space || !id) return toast(tr('w-apri-prima-documento'));
    const title = target.dataset.title || this.session(space, id).title;
    const d = document.getElementById('export-dialog');
    const f = d.querySelector('form');
    f.elements.space.value = space;
    f.elements.id.value = id;
    // Una versione della cronologia: solo quel testo, senza figli.
    f.elements.rev.value = target.dataset.rev || '';
    d.classList.toggle('export-version', !!target.dataset.rev);
    d.querySelector('.dialog-parent strong').textContent = (title || tr('untitled')) + (target.dataset.revLabel ? ` — ${target.dataset.revLabel}` : '');
    d.querySelector('.dialog-error').hidden = true;
    // Le ultime scelte si ricordano (nel browser).
    const saved = storage.get('cs-export') || {};
    for (const [k, v] of Object.entries(saved)) {
      const el = f.elements[k];
      if (!el || typeof v === 'object') continue;
      if (el instanceof RadioNodeList) el.value = v;
      else if (el.type === 'checkbox') el.checked = v;
      else if (el.tagName === 'SELECT' && !el.querySelector(`option[value="${CSS.escape(v)}"]:not([disabled])`)) continue;
      else el.value = v;
    }
    this.untitledTypes = Array.isArray(saved.untitled) ? saved.untitled : ['scena'];
    this.excludedTypes = Array.isArray(saved.exclude) ? saved.exclude : [];
    this.updateExportForm(f);
    d.showModal();
    this.loadTemplates(f, saved.template);
    this.loadExportTypes(f);
  }

  /**
   * Caselle "Titoli da stampare": una per ogni tipo tra i discendenti dell'oggetto, con il
   * numero di oggetti. Le scelte valgono per tipo e si ricordano (di default la scena è
   * senza titolo). Il titolo della radice si stampa sempre.
   */
  async loadExportTypes(f) {
    const box = f.querySelector('.export-title-list');
    const contents = f.querySelector('.export-content-list');
    box.innerHTML = '';
    contents.innerHTML = '';
    try {
      const resp = await fetch(`/api/spaces/${f.elements.space.value}/objects/${f.elements.id.value}/export/types`);
      if (resp.status === 401) authLost();
      if (!resp.ok) throw new Error(tr('w-errore', { status: resp.status }));
      const types = await resp.json();
      for (const t of types) {
        const count = () => el('span', { class: 'count' }, `(${t.count})`);
        const content = el('input', { type: 'checkbox', name: 'content_type', value: t.type });
        content.checked = !this.excludedTypes.includes(t.type);
        contents.append(el('label', { class: 'check' }, content, ` ${t.label} `, count()));
        const input = el('input', { type: 'checkbox', name: 'title_type', value: t.type });
        input.checked = !this.untitledTypes.includes(t.type);
        box.append(el('label', { class: 'check' }, input, ` ${t.label} `, count()));
      }
      this.syncTitleBoxes(f);
      f.dataset.hasTypes = types.length ? '1' : '';
    } catch (e) {
      f.dataset.hasTypes = '';
      showFormError(f, tr('w-tipi-non-disponibili', { message: e.message }));
    }
    this.updateExportForm(f);
  }

  /** Un tipo che non si esporta non ha titoli da stampare: la sua casella dei titoli si spegne. */
  syncTitleBoxes(f) {
    for (const c of f.querySelectorAll('input[name="content_type"]')) {
      const title = f.querySelector(`input[name="title_type"][value="${CSS.escape(c.value)}"]`);
      if (!title) continue;
      title.disabled = !c.checked;
      title.closest('label').classList.toggle('disabled', !c.checked);
    }
  }

  /** Mostra il menu dei modelli solo per i formati che lo usano (Typst e PDF). */
  updateExportForm(f) {
    const usesTemplate = ['typ', 'pdf'].includes(f.elements.format.value);
    // Il pacchetto Scrivistorie porta gli oggetti come sono: niente impaginazione.
    const pkg = f.elements.format.value === 'scrivistorie';
    f.querySelector('.export-template').hidden = !usesTemplate;
    f.querySelector('.export-md-only').hidden = usesTemplate || pkg;
    f.querySelector('.export-package-note').hidden = !pkg;
    // Le caselle dei titoli contano solo esportando anche i figli.
    const tree = Boolean(f.dataset.hasTypes) && f.elements.scope.value === 'tree' && !pkg;
    for (const fs of f.querySelectorAll('.export-titles')) fs.hidden = !tree;
    // Indice e file separati hanno senso solo con dei figli.
    f.querySelector('.export-tree-only').hidden = !tree;
    const opt = f.elements.template.selectedOptions[0];
    f.querySelector('.template-description').textContent = opt ? opt.dataset.description || '' : '';
  }

  /** Modelli di pagina dal server: sono file nella cartella dati, possono cambiare in ogni momento. */
  async loadTemplates(f, wanted) {
    const select = f.elements.template;
    try {
      const resp = await fetch('/api/export/templates');
      if (resp.status === 401) authLost();
      const list = await resp.json();
      // La scelta si legge dopo la risposta: chi ha cambiato modello nel frattempo non va riportato indietro.
      const current = select.value || wanted;
      select.innerHTML = '';
      for (const t of list) {
        const o = el('option', { value: t.key }, t.name);
        o.dataset.description = t.description || '';
        select.append(o);
      }
      if (current && list.some((t) => t.key === current)) select.value = current;
      else if (list.some((t) => t.key === 'romanzo-a5')) select.value = 'romanzo-a5';
    } catch (e) {
      showFormError(f, tr('w-modelli-non-disponibili', { message: e.message }));
    }
    this.updateExportForm(f);
  }

  async submitExport(form) {
    const el = form.elements;
    // Tipi senza titolo: quelli senza spunta, più quelli già scelti in passato che qui non compaiono.
    const shown = [...form.querySelectorAll('input[name="title_type"]')];
    const untitled = [
      ...this.untitledTypes.filter((t) => !shown.some((i) => i.value === t)),
      ...shown.filter((i) => !i.checked).map((i) => i.value),
    ];
    this.untitledTypes = untitled;
    // Tipi esclusi: come per i titoli, si ricordano anche quelli che qui non compaiono.
    const shownContent = [...form.querySelectorAll('input[name="content_type"]')];
    const exclude = [
      ...this.excludedTypes.filter((t) => !shownContent.some((i) => i.value === t)),
      ...shownContent.filter((i) => !i.checked).map((i) => i.value),
    ];
    this.excludedTypes = exclude;
    const choice = {
      scope: el.scope.value,
      format: el.format.value,
      untitled,
      metadata: el.metadata.checked,
      template: el.template.value,
      toc: el.toc.checked,
      split: el.split.value,
      exclude,
    };
    storage.set('cs-export', choice);
    const q = new URLSearchParams({
      format: choice.format,
      scope: choice.scope,
      untitled: untitled.join(','),
      metadata: choice.metadata ? '1' : '0',
      toc: choice.toc ? '1' : '0',
      exclude: choice.scope === 'tree' ? exclude.join(',') : '',
      split: choice.scope === 'tree' && choice.split === '1' ? '1' : '0',
    });
    if (choice.template && ['typ', 'pdf'].includes(choice.format)) q.set('template', choice.template);
    if (el.rev.value) q.set('rev', el.rev.value);
    const button = form.querySelector('button[type="submit"]');
    const many = choice.scope === 'tree' && choice.split === '1';
    const done = buttonBusy(button, choice.format === 'pdf' ? (many ? tr('w-composizione-pdf') : tr('w-composizione-pdf-2')) : tr('w-esportazione'));
    const endpoint = choice.format === 'scrivistorie'
      ? `/api/spaces/${el.space.value}/pacchetto?${new URLSearchParams({ object: el.id.value, scope: choice.scope })}`
      : `/api/spaces/${el.space.value}/objects/${el.id.value}/export?${q}`;
    try {
      const resp = await fetch(endpoint);
      if (resp.status === 401) authLost();
      if (!resp.ok) {
        const data = await resp.json().catch(() => ({}));
        throw new Error(data.message || tr('w-errore', { status: resp.status }));
      }
      const blob = await resp.blob();
      const name = fileNameFrom(resp.headers.get('Content-Disposition')) || `esportazione.${choice.format}`;
      const report = reportFromResponse(resp);
      const saved = await saveFile(blob, name);
      // Nella finestra dell'app, «Annulla» nel salva con nome: il dialogo resta aperto.
      if (!saved) return;
      form.closest('dialog').close();
      // Immagini mancanti o a bassa risoluzione, avvisi del modello: un dialogo; se no un avviso.
      if (!showExportReport(report, savedMessage(tr('w-esportato'), saved))) toast(savedMessage(tr('w-esportato'), saved));
    } catch (e) {
      showFormError(form, e.message);
    } finally {
      done();
    }
  }

  /** Il cestino è uno spazio speciale: si riconosce dalla colonna sinistra. */
  isTrash(space) {
    return !!document.querySelector(`[data-trash-space="${space}"]`);
  }

  /** Il ruolo nello spazio (modalità server); vuoto in locale, dove si può tutto. */
  roleOf(space) {
    return document.querySelector(`.space[data-space-node="${space}"]`)?.dataset.role || '';
  }

  /** Lo spazio è stato ricevuto senza il permesso di esportare, copiare e duplicare? */
  noExport(space) {
    return !!document.querySelector(`.space[data-space-node="${space}"]`)?.hasAttribute('data-no-export');
  }

  /** Si possono modificare gli elementi dello spazio (non nel cestino, non da lettore)? */
  canEdit(space) {
    return !this.isTrash(space) && roleCanEdit(this.roleOf(space));
  }

  reloadTrash() {
    const t = document.querySelector('[data-trash-space]');
    if (t) this.reloadSpaceTreeSoon(t.dataset.trashSpace);
  }

  /** Apre uno spazio nella colonna sinistra e ne ricarica l'albero. */
  showSpace(space) {
    if (this.spaceTree(space)) this.setSpaceOpen(space, true);
    else {
      // Lo spazio non è ancora nell'elenco (per esempio rinasce con un ripristino): si aprirà
      // al prossimo caricamento dell'elenco.
      this.openSpaces.add(space);
      this.saveTreeState();
    }
    this.reloadSpaceTreeSoon(space);
  }

  /**
   * Uno spazio è stato eliminato: via dall'elenco e le sue schede si chiudono; se era quello
   * dell'indirizzo, si passa a un altro. Eliminandolo dall'app gli oggetti vanno nel cestino uno
   * per uno (`object_deleted` chiude già le schede); una copia eliminata senza cestino (spazio
   * ceduto, accesso tolto) manda solo questo evento (1 dicembre 2026).
   */
  spaceDeleted(space) {
    // Prima di chiudere: lo spazio non c'è più, un salvataggio in sospeso non si tenta.
    for (const s of this.sessions.values()) if (s.space === space) s.setStatus('deleted');
    for (const p of panesOf(this.layout)) {
      for (let i = p.tabs.length - 1; i >= 0; i -= 1) if (p.tabs[i].space === space) p.close(i);
    }
    this.openSpaces.delete(space);
    try { localStorage.removeItem(layoutKey(space)); } catch (_) { /* niente */ }
    this.saveTreeState();
    const node = document.querySelector(`.space[data-space-node="${space}"]`);
    if (node) node.remove();
    htmx.trigger(document.body, 'cs:reload-nav');
    if (this.initialSpace !== space) return;
    // Un altro spazio; se era l'ultimo, il cestino, dove sta ciò che era nello spazio
    // eliminato (la pagina iniziale non mostrerebbe come ripristinarlo).
    const other =
      document.querySelector('.space[data-space-node]:not(.space-trash)') ||
      document.querySelector('.space.space-trash[data-space-node]');
    if (!other) {
      window.location.replace('/');
      return;
    }
    this.initialSpace = other.dataset.spaceNode;
    this.root.dataset.space = this.initialSpace;
    this.openSpaces.add(this.initialSpace);
    this.saveTreeState();
    history.replaceState(null, '', `/s/${this.initialSpace}`);
    document.title = `${other.querySelector('.space-name').textContent.trim()} — Scrivistorie`;
  }

  /**
   * Chi aveva condiviso con noi uno spazio o dei documenti ci ha tolto l'accesso. Se qualcosa
   * di tolto è aperto, lo si dice in un riquadro (e le sue schede si chiudono, se la copia qui
   * si elimina); altrimenti basta un avviso.
   */
  accessRevoked(ev) {
    document.body.dispatchEvent(new CustomEvent('cs:access-revoked', { detail: ev }));
    const hit = (t) => t.space === ev.space && (ev.whole || ev.ids.includes(t.id));
    const open = panesOf(this.layout).some((p) => p.tabs.some(hit));
    const what = ev.owner
      ? tr('w-accesso-tolto-da', { owner: ev.owner, name: ev.name })
      : tr('w-accesso-tolto', { name: ev.name });
    const copy = ev.deleted ? tr('w-accesso-tolto-copia-eliminata') : tr('w-accesso-tolto-copia-resta');
    if (ev.deleted) {
      for (const p of panesOf(this.layout)) {
        for (let i = p.tabs.length - 1; i >= 0; i--) if (hit(p.tabs[i])) p.close(i);
      }
    }
    if (!open && this.initialSpace !== ev.space) {
      toast(`${what} ${copy}`);
      return;
    }
    const d = el('dialog', { class: 'dialog confirm-dialog access-revoked', role: 'alertdialog' },
      el('h2', {}, tr('w-accesso-tolto-titolo')),
      el('p', {}, what),
      el('p', { class: 'meta' }, copy),
      el('div', { class: 'dialog-buttons' }, el('button', { type: 'button', class: 'btn-primary', onclick: () => { d.close(); d.remove(); } }, tr('w-ho-capito'))));
    document.body.append(d);
    d.showModal();
  }

  /**
   * Rilegge la lingua dei testi aperti dello spazio (`docs/lingua.md`): dopo che un elemento
   * ha cambiato lingua o posto nell'albero, i discendenti aperti la ereditano. Più eventi di
   * seguito danno una lettura sola.
   */
  refreshLangsSoon(space) {
    this.langTimers = this.langTimers || new Map();
    clearTimeout(this.langTimers.get(space));
    this.langTimers.set(space, setTimeout(() => {
      this.langTimers.delete(space);
      for (const s of this.sessions.values()) if (s.space === space) s.refreshLang();
    }, 300));
  }

  /** Dopo un'importazione: lo spazio si apre nella colonna sinistra. */
  imported(space, created, images = 0, missing = 0, fieldsCreated = 0, unconverted = 0) {
    const n = (x) => x.toLocaleString(uiLang());
    let extra = '';
    if (images || missing) extra += tr('import-images', { n: images, count: n(images) });
    if (missing) extra += tr('import-missing', { n: missing, count: n(missing) });
    if (fieldsCreated) extra += tr('import-fields-created', { n: fieldsCreated, count: n(fieldsCreated) });
    if (unconverted) extra += tr('import-unconverted', { n: unconverted, count: n(unconverted) });
    toast(tr('import-done', { n: created, count: n(created), extra }));
    this.openSpaces.add(space);
    this.saveTreeState();
    htmx.trigger(document.body, 'cs:reload-nav');
    this.reloadSpaceTreeSoon(space);
  }

  async submitNewSpace(form) {
    const name = form.elements.name.value.trim();
    try {
      let data;
      if (form.elements.cifrato && form.elements.cifrato.checked) {
        data = await createEncryptedSpace(name);
        if (!data) return;
      } else {
        const resp = await fetch('/api/spaces', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ name }) });
        data = await resp.json();
        if (resp.status === 401) authLost();
        if (!resp.ok) throw new Error(data.message || tr('w-errore', { status: resp.status }));
      }
      form.closest('dialog').close();
      this.openSpaces.add(data.id);
      this.saveTreeState();
      htmx.trigger(document.body, 'cs:reload-nav');
    } catch (e) {
      showFormError(form, e.message);
    }
  }

  // --- eventi dal server -----------------------------------------------------

  connect() {
    if (!this.stopHook) {
      this.stopHook = true;
      window.addEventListener('cs:shutdown', () => {
        this.stopped = true;
        if (this.ws) this.ws.close();
      });
      // Tornando alla finestra si riallineano testi e commenti aperti, nel caso qualche
      // evento sia andato perso (rete, finestra sospesa).
      document.addEventListener('visibilitychange', () => {
        if (document.visibilityState !== 'visible') return;
        for (const s of this.sessions.values()) {
          s.remoteChange();
          this.loadComments(s);
        }
        this.refreshDetailsSoon?.();
      });
    }
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const ws = new WebSocket(`${proto}//${location.host}/api/ws`);
    let alive = false;
    ws.onopen = () => {
      alive = true;
      document.body.classList.remove('offline');
    };
    ws.onmessage = (msg) => this.onEvent(JSON.parse(msg.data));
    ws.onclose = () => {
      // Spento dall'app: non si riprova.
      if (this.stopped) return;
      document.body.classList.add('offline');
      setTimeout(() => this.connect(), alive ? 500 : 3000);
    };
    this.ws = ws;
  }

  onEvent(ev) {
    const activeId = this.activePane && tabObject(this.activePane.activeTab);
    switch (ev.event) {
      case 'schema_changed':
        this.reloadSchema();
        break;
      case 'categories_changed':
        this.categoriesChanged();
        break;
      case 'object_changed': {
        const s = this.sessions.get(ev.id);
        if (s) s.remoteChange();
        if (activeId === ev.id) this.refreshDetailsSoon();
        break;
      }
      case 'object_deleted': {
        const s = this.sessions.get(ev.id);
        if (s && s.space === ev.space) s.setStatus('deleted');
        // Le schede dell'oggetto eliminato (o spostato nel cestino) si chiudono.
        for (const p of panesOf(this.layout)) {
          const i = p.tabs.findIndex((t) => t.id === ev.id && t.space === ev.space);
          if (i >= 0) p.close(i);
        }
        break;
      }
      case 'relations_changed':
        if (ev.ids.includes(activeId)) this.refreshDetailsSoon();
        this.refreshGraphsSoon(ev.space);
        break;
      case 'comments_changed': {
        // I commenti del documento attivo sono cambiati: si ricarica il pannello dettagli.
        if (activeId === ev.object) this.refreshDetailsSoon();
        // Le evidenziazioni nel testo, in tutti i pannelli in cui l'oggetto è aperto.
        const s = this.sessions.get(ev.object);
        if (s && s.space === ev.space) {
          this.loadComments(s);
          // Un suggerimento accettato cambia anche il testo: lo si rilegge (se è uguale non cambia nulla).
          s.remoteChange();
        }
        break;
      }
      case 'lang_changed':
        // La lingua di un elemento: vale anche per i discendenti aperti che la ereditano.
        this.refreshLangsSoon(ev.space);
        break;
      case 'tree_changed':
        // Il titolo di un oggetto è cambiato (o la struttura): i riferimenti dinamici si aggiornano.
        // Un elemento spostato può ereditare un'altra lingua.
        this.refreshLangsSoon(ev.space);
        this.refreshTitles(ev.space);
        this.refreshGraphsSoon(ev.space);
      // falls through
      case 'object_created':
        this.reloadSpaceTreeSoon(ev.space);
        if (activeId) this.refreshDetailsSoon();
        break;
      case 'space_created':
      case 'space_renamed':
        htmx.trigger(document.body, 'cs:reload-nav');
        break;
      case 'space_members_changed':
        // Condivisione cambiata: l'elenco degli spazi, i ruoli e quindi cosa si può modificare.
        htmx.trigger(document.body, 'cs:reload-nav');
        if (activeId) this.refreshDetailsSoon();
        break;
      case 'space_deleted':
        this.spaceDeleted(ev.space);
        break;
      case 'access_revoked':
        this.accessRevoked(ev);
        break;
      case 'space_handed_over':
        // Ceduto uscendo: chi lo riceve ha accettato, la copia qui si elimina (subito dopo).
        toast(tr('offer-handed-over', { name: ev.name || tr('offer-unnamed'), to: ev.to || tr('sync-other-person') }), 'info', 10000);
        break;
      case 'sync_offers':
        checkOffers();
        break;
      case 'space_locked':
        this.spaceLocked(ev.space);
        break;
      case 'space_unlocked':
      case 'sync_status':
        htmx.trigger(document.body, 'cs:reload-nav');
        break;
      case 'resync':
        htmx.trigger(document.body, 'cs:reload-nav');
        for (const s of this.sessions.values()) s.remoteChange();
        for (const p of panesOf(this.layout)) if (p.dialog) p.dialog.load();
        break;
      case 'ai':
        for (const v of this.dialogViews(ev.dialogo)) v.onEvent(ev);
        // La linguetta mostra se il dialogo sta rispondendo.
        if (ev.genere === 'riga' && ev.riga.tipo === 'run') setTimeout(() => this.dialogTitleChanged(), 0);
        break;
      default:
        break;
    }
  }

  reloadSpaceTreeSoon(space) {
    this.treeTimers = this.treeTimers || new Map();
    clearTimeout(this.treeTimers.get(space));
    this.treeTimers.set(
      space,
      setTimeout(() => {
        const box = this.spaceTree(space);
        if (box && !box.hidden) this.loadSpaceTree(space);
      }, 150),
    );
  }

  refreshDetailsSoon() {
    clearTimeout(this.detailsTimer);
    this.detailsTimer = setTimeout(() => this.refreshDetails(), 300);
  }

  // --- interfaccia -----------------------------------------------------------

  showView(name) {
    openDrawer('left');
    for (const b of document.querySelectorAll('.view-tabs [data-view]')) b.classList.toggle('active', b.dataset.view === name);
    for (const s of document.querySelectorAll('section.view')) s.hidden = s.dataset.view !== name;
    if (name === 'types') htmx.trigger(document.body, 'cs:load-types');
    if (name === 'search') document.getElementById('search-input').focus();
    if (name === 'categories') htmx.trigger(document.body, 'cs:load-categories');
  }

  /** Categorie cambiate: la scheda (se si vede) e i dettagli. */
  categoriesChanged() {
    if (!document.querySelector('section.view[data-view="categories"]')?.hidden) htmx.trigger(document.body, 'cs:load-categories');
    this.refreshDetails(true);
  }

  action(name, target) {
    switch (name) {
      case 'new-object': {
        const space = target.dataset.space || (this.activePane && this.activePane.activeTab && this.activePane.activeTab.space) || this.initialSpace;
        return this.openNewObjectDialog(space, target.dataset.parent || '', target.dataset.parentTitle || '', target.dataset.parentType || '', target.dataset.type || '');
      }
      case 'reveal-tree': {
        const tab = this.activePane && this.activePane.activeTab;
        const space = target.dataset.space || (tab && tab.space);
        const id = target.dataset.id || tabObject(tab);
        if (!space || !id) return undefined;
        return this.revealInTree(space, id);
      }
      case 'graph': {
        // Il gruppo dell'elemento indicato, o di quello attivo.
        const tab = this.activePane && this.activePane.activeTab;
        const space = target.dataset.space || (tab && tab.space);
        const id = target.dataset.id || (isGraph(tab) ? tab.selected || tab.root : tabObject(tab));
        if (!space || !id) return toast(tr('w-scegli-prima-elemento-tutto-spazio'));
        return this.openGraph(space, id);
      }
      case 'timeline': {
        const tab = this.activePane && this.activePane.activeTab;
        const space = target.dataset.space || (tab && tab.space) || this.initialSpace;
        if (!space) return toast(tr('w-apri-prima-spazio'));
        const t = { kind: 'tempo', space, id: `tempo:${space}` };
        // Dal calendario: la sua famiglia, con le date lette in lui. Da un elemento: la
        // famiglia che vale per lui (il calendario del suo progetto).
        if (target.dataset.calendar) {
          t.calendar = target.dataset.calendar;
          t.family = null;
          t.near = null;
        } else if (target.dataset.near) {
          t.near = target.dataset.near;
          t.family = null;
          t.calendar = null;
        }
        return this.openView(t);
      }
      case 'type-table': {
        const space = target.dataset.space || this.initialSpace;
        const type = target.dataset.type;
        if (!space || !type) return;
        return this.openView({ kind: 'tabella', space, type, label: target.dataset.label || type, id: `tabella:${space}:${type}` });
      }
      case 'graph-space': {
        const tab = this.activePane && this.activePane.activeTab;
        const space = target.dataset.space || (tab && tab.space) || this.initialSpace;
        if (!space) return toast(tr('w-apri-prima-spazio'));
        return this.openGraph(space, null);
      }
      case 'new-space': {
        const d = document.getElementById('new-space-dialog');
        d.querySelector('form').reset();
        d.querySelector('.dialog-error').hidden = true;
        d.showModal();
        return d.querySelector('input[name="name"]').focus();
      }
      case 'export':
        return this.openExportDialog(target);
      case 'git':
        return openGitDialog({ toast });
      case 'templates': {
        // Dal dialogo di esportazione: il modello scelto e il documento da esportare per
        // l'anteprima; dal menu: il documento attivo.
        const f = document.getElementById('export-form');
        const fromExport = target.closest && target.closest('#export-form');
        const tab = this.activePane && this.activePane.activeTab;
        const space = fromExport ? f.elements.space.value : tab && tab.space;
        const object = fromExport ? f.elements.id.value : tabObject(tab);
        const title = fromExport ? f.querySelector('.dialog-parent strong').textContent : space && object ? this.session(space, object).title : '';
        return openTemplatesDialog({
          selected: fromExport ? f.elements.template.value : undefined,
          space,
          object,
          title,
          onClose: (key) => {
            if (fromExport && f.closest('dialog').open) this.loadTemplates(f, key || f.elements.template.value);
          },
        });
      }
      case 'download-images': {
        // Le immagini esterne del documento: le scarica l'editor aperto, che poi salva.
        const s = this.sessions.get(target.dataset.id);
        if (!s) return toast(tr('w-apri-prima-documento-2'));
        return s.downloadExternalImages();
      }
      case 'categories':
        return openCategoriesDialog(() => this.categoriesChanged());
      case 'browse-categories':
        return this.showView('categories');
      case 'history':
      case 'save-version': {
        // Il documento indicato (dettagli, menu ⋮) o quello attivo.
        const tab = this.activePane && this.activePane.activeTab;
        const space = target.dataset.space || (tab && tab.space);
        const id = target.dataset.id || tabObject(tab);
        if (!space || !id) return toast(tr('w-apri-prima-documento'));
        const title = target.dataset.title || this.session(space, id).title;
        return name === 'history' ? openHistoryDialog(this, space, id, title) : openSaveVersionDialog(this, space, id, title);
      }
      case 'ai-new':
      case 'ai-list': {
        const tab = this.activePane && this.activePane.activeTab;
        const space = (tab && tab.space) || this.initialSpace;
        return name === 'ai-new' ? this.newDialog(space) : openDialogList(this, space);
      }
      case 'ai-settings':
        return openAiSettings(this);
      case 'ai-consumi':
        return openConsumi(this);
      case 'ai-istruzioni': {
        const tab = this.activePane && this.activePane.activeTab;
        const space = (tab && tab.space) || this.initialSpace;
        if (!space) return toast(tr('w-apri-prima-spazio'));
        const role = this.roleOf(space);
        return openSpaceInstructions(this, space, !role || role === 'proprietario');
      }
      case 'cartella':
        return apriCaratteriPerCartella();
      case 'toggle-authors':
        return this.setShowAuthors(!this.showAuthors);
      case 'toggle-spell': {
        const on = !spellEnabled();
        setSpellEnabled(on);
        for (const b of document.querySelectorAll('[data-action="toggle-spell"]')) b.classList.toggle('checked', on);
        return toast(on ? tr('spell-on') : tr('spell-off'));
      }
      case 'dictionaries':
        return this.openDictionaries();
      case 'languages':
        return languagesDialog({ toast });
      case 'suggestion-accept':
      case 'suggestion-reject':
      case 'suggestion-withdraw':
      case 'suggestion-open-dialog':
      case 'suggestion-redo':
        return this.suggestionAction(name.slice('suggestion-'.length), target.dataset.space, target.dataset.id, target.dataset.suggestion);
      case 'suggestions-accept-all':
      case 'suggestions-reject-all':
        return this.decideAllSuggestions(target.dataset.space, target.dataset.id, name === 'suggestions-accept-all');
      case 'import':
        if (!this.importer) this.importer = new Importer(this, document.getElementById('import-dialog'));
        return this.importer.open();
      case 'search':
        return this.showView('search');
      case 'shutdown':
        return shutdownServer({ before: () => Promise.all([...this.sessions.values()].map((s) => s.settle())) }).catch((e) =>
          toast(tr('w-scrivistorie-non-spento', { message: e.message }), 'error'),
        );
      case 'import-package': {
        // Nello spazio del documento attivo (o della pagina), al primo livello.
        const tab = this.activePane && this.activePane.activeTab;
        const space = (tab && tab.space) || this.initialSpace;
        return importPackage(space)
          .then((n) => {
            if (n == null) return;
            toast(tr('rm-imported', { n }));
            this.openSpaces.add(space);
            this.saveTreeState();
            htmx.trigger(document.body, 'cs:reload-nav');
          })
          .catch((e) => toast(e.message, 'error'));
      }
      case 'sync':
        return syncDialog().catch((e) => toast(e.message, 'error'));
      case 'sync-search':
        return searchServer();
      case 'keyring':
        return keyringDialog(() => htmx.trigger(document.body, 'cs:reload-nav'));
      case 'lock-all':
        return lockAll()
          .then(() => { if (!document.querySelector('.toast')) toast(tr('w-spazi-cifrati-bloccati')); })
          .catch((e) => toast(e.message, 'error'));
      case 'schema':
        return this.openSchemaDialog();
      case 'folders':
        // Prima di cambiare cartella, tutto ciò che è in sospeso va salvato.
        return openFoldersDialog({ before: () => Promise.all([...this.sessions.values()].map((s) => s.settle())) });
      case 'comment-reply': {
        // "Rispondi" su un commento del pannello dettagli: il dialogo si apre sul suo blocco.
        const tab = this.activePane && this.activePane.activeTab;
        if (!tab || !target.dataset.block) return;
        return this.openCommentDialog(tab.space, { block: target.dataset.block, da: null, a: null, citazione: '' }, target.dataset.comment);
      }
      case 'find':
        return this.openFind();
      case 'replace':
        return this.openFind(true);
      case 'undo':
        return this.activeEditor()?.commands.undo();
      case 'redo':
        return this.activeEditor()?.commands.redo();
      case 'toggle-left':
        return toggleColumn('left');
      case 'toggle-right':
        return toggleColumn('right');
      case 'split-right':
      case 'split-down':
        if (!this.activePane) return toast(tr('w-apri-prima-documento'));
        return this.split(this.activePane, name === 'split-right' ? 'row' : 'col');
      default:
        return undefined;
    }
  }

  /**
   * La «Struttura» nei dettagli: un capitolo si trascina sopra o sotto un altro titolo, e nel
   * testo si sposta con tutto quello che contiene (fino al titolo dopo dello stesso livello).
   */
  bindOutlineDrag() {
    let dragged = null;
    const clear = () => document.querySelectorAll('#details .outline li.drop-before, #details .outline li.drop-after')
      .forEach((li) => li.classList.remove('drop-before', 'drop-after'));
    // Sopra la metà di una riga: prima di quel titolo; sotto: prima del titolo dopo (o in fondo).
    const place = (li, e) => {
      const r = li.getBoundingClientRect();
      return e.clientY < r.top + r.height / 2 ? 'before' : 'after';
    };
    document.addEventListener('dragstart', (e) => {
      const li = e.target.closest && e.target.closest('#details .outline li[draggable="true"]');
      if (!li) return;
      dragged = li;
      li.classList.add('dragging');
      e.dataTransfer.effectAllowed = 'move';
      e.dataTransfer.setData('text/plain', li.textContent.trim());
    });
    document.addEventListener('dragover', (e) => {
      if (!dragged) return;
      const li = e.target.closest && e.target.closest('#details .outline li');
      if (!li || li.parentElement !== dragged.parentElement) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = 'move';
      clear();
      if (li !== dragged) li.classList.add(place(li, e) === 'before' ? 'drop-before' : 'drop-after');
    });
    document.addEventListener('drop', (e) => {
      if (!dragged) return;
      const li = e.target.closest && e.target.closest('#details .outline li');
      clear();
      if (!li || li === dragged || li.parentElement !== dragged.parentElement) return;
      e.preventDefault();
      const before = place(li, e) === 'before' ? li : li.nextElementSibling;
      const tab = this.activePane && this.activePane.activeTab;
      const s = tab && this.sessions.get(tab.id);
      const moved = s && s.moveSection(dragged.dataset.heading, before ? before.dataset.heading : null);
      if (moved) {
        // La struttura si aggiorna subito (i dettagli si ridisegnano dopo il salvataggio).
        const list = dragged.parentElement;
        const ids = s.editorBlocks().filter((b) => b.type === 'heading').map((b) => b.id);
        const rows = new Map([...list.children].map((x) => [x.dataset.heading, x]));
        list.replaceChildren(...ids.map((id) => rows.get(id)).filter(Boolean));
      }
    });
    document.addEventListener('dragend', () => {
      if (dragged) dragged.classList.remove('dragging');
      dragged = null;
      clear();
    });
  }

  /**
   * Modalità revisione e pannello dei dettagli: con il ✎ acceso (non per l'editor, che i
   * campi li cambia direttamente), i campi del documento si possono cambiare anche da
   * commentatore e ogni cambiamento diventa una proposta (`…/fields/proponi`); la Struttura
   * si trascina e lo spostamento resta nell'editor, da proporre con gli altri. Il resto dei
   * dettagli resta com'è (in sola lettura per chi non modifica).
   */
  syncDetailsReview() {
    const box = document.querySelector('#details .details');
    if (!box) return;
    const s = this.sessions.get(box.dataset.object);
    const on = !!(s && s.review && !s.proposesOnly && roleCanComment(s.role) && !this.isTrash(box.dataset.space));
    const fieldset = box.querySelector('fieldset.details-body');
    if (!fieldset || (box.classList.contains('details-review') === on && fieldset.dataset.reviewSeen)) return;
    fieldset.dataset.reviewSeen = '1';
    if (!('wasDisabled' in fieldset.dataset)) fieldset.dataset.wasDisabled = fieldset.disabled ? '1' : '';
    box.classList.toggle('details-review', on);
    const controls = fieldset.querySelectorAll('input, select, textarea, button');
    if (on) {
      fieldset.disabled = false;
      for (const c of controls) {
        const proposable = c.closest('form.field[data-field]') && !c.matches('[data-field-image], [data-field-clear]');
        if (!proposable && !c.disabled) {
          c.disabled = true;
          c.dataset.reviewOff = '1';
        }
      }
      for (const li of box.querySelectorAll('.outline li[data-heading]')) {
        if (li.getAttribute('draggable') !== 'true') {
          li.setAttribute('draggable', 'true');
          li.dataset.reviewDrag = '1';
        }
      }
    } else {
      for (const c of fieldset.querySelectorAll('[data-review-off]')) {
        c.disabled = false;
        delete c.dataset.reviewOff;
      }
      for (const li of box.querySelectorAll('[data-review-drag]')) {
        li.removeAttribute('draggable');
        delete li.dataset.reviewDrag;
      }
      fieldset.disabled = fieldset.dataset.wasDisabled === '1';
    }
  }

  bindUi() {
    // Le cartelle editoriali nei conteggi, ogni volta che i dettagli si ridisegnano.
    document.body.addEventListener('htmx:afterSettle', () => aggiornaCartelle());
    // Modalità revisione: i campi dei dettagli si propongono.
    document.body.addEventListener('htmx:afterSettle', () => this.syncDetailsReview());
    document.body.addEventListener('htmx:afterSettle', () => fillSharedWith());
    document.body.addEventListener('htmx:beforeSwap', (e) => this.keepTypedDetails(e));
    document.body.addEventListener('htmx:configRequest', (e) => {
      const form = e.detail.elt.closest && e.detail.elt.closest('form.field[data-field]');
      if (form && form.closest('.details.details-review') && /\/fields$/.test(e.detail.path)) e.detail.path += '/proponi';
    });
    document.body.addEventListener('htmx:afterRequest', (e) => {
      if (e.detail.successful && /\/fields\/proponi$/.test(e.detail.pathInfo?.requestPath || '')) toast(tr('field-proposal-sent'));
    });
    aggiornaCartelle();
    this.bindOutlineDrag();
    document.addEventListener('click', (e) => {
      const t = e.target;
      // Pulsanti "copia" (l'id nei dettagli).
      const copy = t.closest('[data-copy]');
      if (copy) {
        copyText(copy.dataset.copy).then(
          () => toast(tr('copied', { text: copy.dataset.copy })),
          (err) => toast(tr('not-copied', { error: err.message }), 'error'),
        );
        return;
      }
      // Campi immagine nei dettagli: scegli (carica nello spazio) o togli.
      const pick = t.closest('[data-field-image]');
      const clear = t.closest('[data-field-clear]');
      if (pick || clear) {
        this.setImageField((pick || clear).closest('form'), !!pick);
        return;
      }
      // Menu della barra in alto.
      const menuButton = t.closest('.menu-button');
      document.querySelectorAll('.menu.open').forEach((m) => {
        if (!menuButton || m !== menuButton.parentElement) m.classList.remove('open');
      });
      if (menuButton) {
        menuButton.parentElement.classList.toggle('open');
        return;
      }
      const action = t.closest('[data-action]');
      if (action) {
        e.preventDefault();
        e.stopPropagation();
        document.querySelectorAll('.menu.open').forEach((m) => m.classList.remove('open'));
        this.action(action.dataset.action, action);
        return;
      }
      const spaceToggle = t.closest('[data-toggle-space]');
      if (spaceToggle && spaceToggle.dataset.sealed === 'locked' && !t.closest('[data-row-menu]')) {
        const id = spaceToggle.dataset.toggleSpace;
        this.askUnlock(id).then((ok) => { if (ok) this.openSpaces.add(id); });
        return;
      }
      if (spaceToggle) {
        const id = spaceToggle.dataset.toggleSpace;
        this.setSpaceOpen(id, this.spaceTree(id).hidden);
        return;
      }
      const toggle = t.closest('[data-toggle]');
      if (toggle) {
        e.stopPropagation();
        this.toggleNode(toggle.dataset.toggle);
        return;
      }
      const view = t.closest('.view-tabs [data-view]');
      if (view) return this.showView(view.dataset.view);
      // Testo commentato nell'editor: il commento si mostra nel pannello dei dettagli (il
      // clic resta all'editor, per scrivere).
      const mark = t.closest('.cs-editor [data-comment]');
      if (mark) this.showCommentCard(mark.dataset.comment);
      // Un commento del pannello (non i suoi pulsanti): si va al testo commentato.
      const card = t.closest('#details .comment');
      if (card && !t.closest('button, form, a, input')) {
        const tab = this.activePane && this.activePane.activeTab;
        const s = tab && this.sessions.get(tab.id);
        if (s && !s.focusComment(card.dataset.comment) && card.dataset.block) s.scrollToBlock(card.dataset.block);
        return;
      }
      // Segnalibri nella colonna di destra: andare al punto, titolo e colore, togliere.
      const bmGo = t.closest('[data-bookmark-go]');
      if (bmGo) {
        e.preventDefault();
        const editor = this.activeEditor();
        if (!editor || !goToBookmark(editor, bmGo.dataset.bookmarkGo)) {
          const tab = this.activePane && this.activePane.activeTab;
          if (tab) this.sessions.get(tab.id)?.scrollToBlock(bmGo.dataset.block);
        }
        return;
      }
      const bmEdit = t.closest('[data-bookmark-edit]');
      if (bmEdit) {
        e.preventDefault();
        this.editBookmark(bmEdit.dataset.bookmarkEdit);
        return;
      }
      const bmLink = t.closest('[data-bookmark-link]');
      if (bmLink) {
        e.preventDefault();
        this.linkBookmark(bmLink.dataset.bookmarkLink);
        return;
      }
      const bmRemove = t.closest('[data-bookmark-remove]');
      if (bmRemove) {
        e.preventDefault();
        const editor = this.activeEditor();
        if (editor && editor.isEditable) removeBookmark(editor, bmRemove.dataset.bookmarkRemove);
        return;
      }
      const scroll = t.closest('[data-scroll-block]');
      if (scroll) {
        e.preventDefault();
        const tab = this.activePane && this.activePane.activeTab;
        if (tab) this.sessions.get(tab.id)?.scrollToBlock(scroll.dataset.scrollBlock);
        return;
      }
      const open = t.closest('[data-open]');
      if (open && !t.closest('.cs-editor')) {
        e.preventDefault();
        const space = open.dataset.space || (open.closest('[data-space]') && open.closest('[data-space]').dataset.space);
        closeDrawers();
        this.openObject(space, open.dataset.open, { newPane: e.ctrlKey || e.metaKey, block: open.dataset.block || null, find: open.dataset.find || null, bookmark: open.dataset.bookmark || null });
      }
    });

    document.addEventListener('keydown', (e) => {
      // Ctrl+F: cerca nel documento del pannello attivo (se ce n'è uno con un testo).
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'f' && this.activePane?.find) {
        e.preventDefault();
        this.openFind();
        return;
      }
      // Ctrl+H: cerca e sostituisci (dentro la barra lo gestisce la barra).
      if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'h' && this.activePane?.find && !e.target.closest?.('.find-bar')) {
        e.preventDefault();
        this.openFind(true);
        return;
      }
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        this.showView('search');
      }
      if ((e.ctrlKey || e.metaKey) && e.key === '\\') {
        e.preventDefault();
        this.action('split-right');
      }
    });

    this.bindRelationForm();

    // Pannello dettagli: "Altro…" nel menu del tipo mostra il campo per un nome libero.
    document.addEventListener('change', (e) => {
      if (!e.target.matches('.type-select')) return;
      const input = e.target.form.querySelector('.custom-type-input');
      input.hidden = e.target.value !== '';
      if (!input.hidden) input.focus();
    });

    const objDialog = document.getElementById('new-object-dialog');
    objDialog.querySelector('select[name="type"]').addEventListener('change', (e) => {
      const custom = objDialog.querySelector('.custom-type');
      custom.hidden = e.target.value !== '';
      if (!custom.hidden) custom.querySelector('input').focus();
    });
    document.getElementById('new-object-form').addEventListener('submit', (e) => {
      e.preventDefault();
      this.submitNewObject(e.target);
    });
    document.getElementById('export-form').addEventListener('change', (e) => {
      if (['format', 'template', 'scope'].includes(e.target.name)) this.updateExportForm(e.currentTarget);
      if (e.target.name === 'content_type') this.syncTitleBoxes(e.currentTarget);
    });
    document.getElementById('export-form').addEventListener('submit', (e) => {
      e.preventDefault();
      this.submitExport(e.target);
    });
    document.getElementById('new-space-form').addEventListener('submit', (e) => {
      e.preventDefault();
      this.submitNewSpace(e.target);
    });
    document.getElementById('comment-form').addEventListener('submit', (e) => {
      e.preventDefault();
      this.submitComment(e.target);
    });

    // hx-confirm con il dialogo dell'app invece di quello del browser.
    document.body.addEventListener('htmx:confirm', (e) => {
      if (!e.detail.question) return;
      e.preventDefault();
      confirmDialog(e.detail.question, tr('det-delete')).then((ok) => ok && e.detail.issueRequest(true));
    });

    document.body.addEventListener('htmx:afterSwap', (e) => {
      const target = e.detail.target;
      if (target.id === 'details' && this.lastRelation) {
        const form = target.querySelector('form.rel-add:not(.rel-link)');
        if (form && form.dataset.self === this.lastRelation.self) {
          form.elements.rel.value = this.lastRelation.rel;
          form.closest('details')?.setAttribute('open', '');
        }
      }
      if (target.id === 'nav') this.navLoaded();
      else if (target.classList.contains('tree-root') || target.classList.contains('children')) this.treeLoaded(target);
    });

    this.bindTreeDrag();
    this.bindTabDrag();
    this.rowMenu = new RowMenu(this);

    window.addEventListener('beforeunload', () => {
      for (const s of this.sessions.values()) s.flush();
    });
    // Nella finestra dell'app: chiudere la finestra salva prima il testo in sospeso; i
    // pacchetti aperti con un doppio clic chiedono dove importarli.
    setupAppWindow(() => Promise.all([...this.sessions.values()].map((s) => s.settle())));
    if (APP) {
      const opened = () => {
        const tab = this.activePane && this.activePane.activeTab;
        importOpenedPackages((tab && tab.space) || this.initialSpace, (space, n) => {
          toast(tr('rm-imported', { n }));
          this.openSpaces.add(space);
          this.saveTreeState();
          htmx.trigger(document.body, 'cs:reload-nav');
        }).catch((e) => toast(e.message, 'error'));
      };
      window.__scrivistorieAperti = opened;
      opened();
    }
  }
}

/** Rilegge l'elenco degli spazi della pagina iniziale, senza ricaricarla. */
async function reloadHomeSpaces() {
  const list = 'main.home > .space-list, main.home > .empty';
  const old = document.querySelector(list);
  if (!old) return;
  const resp = await fetch('/', { credentials: 'same-origin' }).catch(() => null);
  if (!resp?.ok) return;
  const fresh = new DOMParser().parseFromString(await resp.text(), 'text/html').querySelector(list);
  if (fresh) old.replaceWith(fresh);
}

/**
 * Uno spazio al primo giro (21 dicembre 2026) ha ancora il nome provvisorio e la scritta
 * «Sincronizzazione in corso…»: l'elenco (pannello o pagina iniziale) si rilegge finché c'è.
 */
function watchSyncing(inApp) {
  setInterval(() => {
    if (document.hidden || !document.querySelector('.space-syncing:not(.sync-space .space-syncing)')) return;
    if (inApp) htmx.trigger(document.body, 'cs:reload-nav');
    else reloadHomeSpaces();
  }, 2500);
}

document.addEventListener('DOMContentLoaded', () => {
  setupGlobalErrors();
  setupTheme();
  setupUiLang();
  setupColumns();
  setupTelefono();
  const root = document.getElementById('app');
  watchSyncing(!!root);
  if (root) window.scrivistorie = new App(root);
  else {
    setupAppWindow();
    // Pagina iniziale e scelta della cartella: senza l'app, solo le cartelle di lavoro.
    document.addEventListener('click', (e) => {
      // Uno spazio cifrato bloccato: prima si apre.
      const locked = e.target.closest('[data-locked-space]');
      if (locked) {
        e.preventDefault();
        unlockSpace(locked.dataset.lockedSpace)
          .then((ok) => { if (ok) window.location.href = locked.getAttribute('href'); })
          .catch((err) => toast(err.message, 'error'));
        return;
      }
      const a = e.target.closest('[data-action="folders"], [data-action="shutdown"], [data-action="languages"], [data-action="sync"]');
      if (!a) return;
      e.preventDefault();
      if (a.dataset.action === 'shutdown') shutdownServer().catch((err) => window.console.error(err));
      else if (a.dataset.action === 'languages') languagesDialog({ toast });
      else if (a.dataset.action === 'sync') syncDialog().catch((err) => toast(err.message, 'error'));
      else openFoldersDialog();
    });
    // Uno spazio scaricato da qui: compare nell'elenco.
    document.body.addEventListener('cs:reload-nav', reloadHomeSpaces);
  }
  // Pagina iniziale: «Nuovo spazio» con «Cifrato» passa dal portachiavi.
  const newSpace = document.querySelector('form.new-space');
  if (newSpace && !root) {
    newSpace.addEventListener('submit', (e) => {
      if (!newSpace.elements.cifrato || !newSpace.elements.cifrato.checked) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      createEncryptedSpace(newSpace.elements.name.value.trim())
        .then((d) => { if (d) window.location.href = `/s/${d.id}`; })
        .catch((err) => toast(err.message, 'error'));
    }, true);
  }
  const setup = document.getElementById('folder-setup');
  if (setup) mountSetup(setup);
});
