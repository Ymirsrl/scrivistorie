// Stato di un oggetto aperto, condiviso da tutti i pannelli che lo mostrano.
//
// Tiene l'ultima versione confermata dal server (blocchi e hash). Quando un
// editor cambia, il contenuto passa agli altri editor dello stesso oggetto e,
// dopo una breve pausa, le differenze partono come operazioni. Un conflitto
// blocca il salvataggio finché l'utente non sceglie cosa fare.

import { capture, restore } from './lettura.js';
import { Editor } from '@tiptap/core';
import StarterKit from '@tiptap/starter-kit';
import Subscript from '@tiptap/extension-subscript';
import Superscript from '@tiptap/extension-superscript';
import Highlight from '@tiptap/extension-highlight';
import { CommentMarks, commentsKey } from './comments.js';
import { AuthorMarks, authorsKey } from './authors.js';
import { AiLabels, aiLabelsKey } from './ailabels.js';
import { BlockDates, blockDatesKey } from './datestoria.js';
import { SyncConflicts } from './conflitti.js';
import { BookmarkMark, BookmarkPoint, goToBookmark } from './segnalibri.js';
import { SpellCheck, spellMenu } from './correttore.js';
import { applyRebase, rebase, rebaseConflicts } from './merge.js';
import { openMergeDialog } from './mergedialog.js';
import { SuggestionMarks, opsToProposals } from './suggestions.js';
import { canonical, diffOps, fromPM, isEmptyBody, titleOf, toPM } from './model.js';
import { Slice } from '@tiptap/pm/model';
import { dropPoint } from '@tiptap/pm/transform';
import { FindHighlight } from './find.js';
import { BlockDrag, BlockIds, CsTable, CsTableCell, CsTableHeader, CsTableRow, RefNode, UnknownBlock, UnknownInline, UnknownMark, stripIds } from './extensions.js';
import { RefMenu } from './refmenu.js';
import { ImageNode, ImageDropPlugin, insertImages, markOrigin, uploadedAttrs, externalUrl } from './images.js';
import { busy } from './busy.js';
import { roleCanComment, roleCanEdit } from './people.js';
import { Extension } from '@tiptap/core';
import { openRefEditor } from './refedit.js';
import { t } from './i18n.js';

const SAVE_DELAY_MS = 600;

export class ObjectSession {
  constructor(app, space, id) {
    this.app = app;
    this.space = space;
    this.api = app.apiFor(space);
    this.id = id;
    this.object = null;
    this.blocks = [];
    this.hashes = {};
    this.editors = new Set();
    /** I commenti dell'oggetto, per evidenziarli nel testo (vedi `comments.js`). */
    this.comments = [];
    /** Gli autori dei blocchi, quando "Mostra gli autori" è attivo (vedi `authors.js`). */
    this.authors = null;
    /** Gli id dei blocchi usati dall'AI (id del blocco → "b2"), dai dialoghi aperti. */
    this.aiLabels = null;
    /** Le date della storia dei paragrafi (id del blocco → testo), vedi `datestoria.js`. */
    this.blockDates = null;
    this.blockDatesRaw = '';
    /** Modalità revisione: le modifiche diventano proposte (vedi `suggestions.js`). */
    this.review = false;
    /** Proposte pronte da inviare, in modalità revisione. */
    this.pendingProposals = 0;
    this.listeners = new Set();
    this.status = 'loading'; // loading | saved | dirty | saving | conflict | stale | error | deleted
    this.conflicts = null;
    this.timer = null;
    this.saving = false;
    this.again = false;
    this.ready = this.load();
  }

  on(fn) {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  emit() {
    for (const fn of this.listeners) fn(this);
  }

  get title() {
    return this.object ? titleOf(this.object) : '…';
  }

  get hasBody() {
    return !!this.object && Array.isArray(this.object.body);
  }

  setStatus(status) {
    this.status = status;
    this.emit();
  }

  async load() {
    try {
      const view = await this.api.getObject(this.id);
      this.accept(view);
      this.replaceEditors();
      this.conflicts = null;
      this.setStatus('saved');
    } catch (e) {
      this.setStatus(e.status === 404 ? 'deleted' : 'error');
    }
  }

  accept(view) {
    // Il ruolo dell'utente sul documento (nello spazio o dato al documento o a un antenato).
    if (view.role !== undefined) this.role = view.role;
    // Cambia il testo direttamente (l'autore: proprietario o chi ha creato il documento)?
    if (view.can_edit_text !== undefined) this.canEditText = view.can_edit_text;
    if (view.lang !== undefined) {
      this.lang = view.lang;
      this.applyLang();
    }
    this.object = view.object;
    this.blocks = view.object.body || [];
    this.hashes = view.hashes || {};
    // Le date dei paragrafi sono cambiate: il testo da mostrare lo dà il server (calendari).
    const raw = JSON.stringify((view.object.fields || {}).date_paragrafi || null);
    if (raw !== this.blockDatesRaw) {
      this.blockDatesRaw = raw;
      if (raw === 'null') this.setBlockDates(null);
      else this.loadBlockDates();
    }
  }

  async loadBlockDates() {
    try {
      const r = await this.api.blockDates(this.id);
      this.setBlockDates(new Map(r.date.map((d) => [d.blocco, d.testo])));
    } catch (_) {
      /* le date restano quelle di prima */
    }
  }

  /** Mostra (o toglie, con `null`) le date accanto ai paragrafi. */
  setBlockDates(map) {
    this.blockDates = map && map.size ? map : null;
    for (const ed of this.editors) {
      if (!ed.isDestroyed) ed.view.dispatch(ed.state.tr.setMeta(blockDatesKey, this.blockDates));
    }
  }

  /**
   * L'editor che non è l'autore non cambia il testo: lo propone (modalità revisione sempre
   * attiva). Nei documenti che ha creato, invece, scrive.
   */
  get proposesOnly() {
    return roleCanEdit(this.role) && !this.canEditText && !this.app.isTrash(this.space);
  }

  /** Modalità revisione senza uscita, per l'editor. */
  forceReview() {
    this.review = true;
    this.pendingProposals = 0;
    this.readonly = false;
    for (const ed of this.editors) if (!ed.isDestroyed) ed.setEditable(true);
    this.emit();
  }

  /** Contenuto attuale degli editor, nel modello. */
  editorBlocks() {
    const ed = this.editors.values().next().value;
    if (!ed) return this.blocks;
    const blocks = fromPM(ed.getJSON());
    return isEmptyBody(blocks) && this.blocks.length === 0 ? [] : blocks;
  }

  replaceEditors() {
    const doc = toPM(this.blocks);
    for (const ed of this.editors) {
      // Il testo cambiato altrove non sposta chi legge: stesso paragrafo in cima, stesso
      // cursore (`lettura.js`).
      const scroller = ed.view.dom.closest('.pane-body');
      const point = scroller ? capture(ed, scroller) : null;
      const focused = ed.view.hasFocus();
      ed.commands.setContent(doc, { emitUpdate: false });
      if (point) restore(ed, scroller, point, focused);
    }
  }

  // --- editor ----------------------------------------------------------------

  createEditor(element) {
    const app = this.app;
    const editor = new Editor({
      element,
      extensions: [
        StarterKit.configure({
          dropcursor: { class: 'cs-dropcursor', color: 'var(--accent)' },
          codeBlock: false,
          hardBreak: false,
          link: { openOnClick: false, autolink: true },
        }),
        Subscript,
        Superscript,
        Highlight,
        CsTable,
        CsTableRow,
        CsTableHeader,
        CsTableCell,
        BlockIds,
        FindHighlight,
        // Gli spostamenti non sono (ancora) suggerimenti: in modalità revisione niente maniglia.
        BlockDrag.configure({ enabled: () => !this.readonly && !this.review }),
        RefNode.configure({ title: (id, cb) => app.watchTitle(this.space, id, cb) }),
        UnknownBlock,
        UnknownInline,
        UnknownMark,
        BookmarkMark,
        BookmarkPoint,
        // Il controllo ortografico (correttore.js): al posto di quello del browser.
        SpellCheck.configure({
          onMissing: (lang) => app.spellMissing(lang),
          onMenu: (view, info, e) => spellMenu(view, info, e, { toast: (m, k) => app.toast(m, k), openDictionaries: () => app.openDictionaries() }),
        }),
        ImageNode.configure({
          space: this.space,
          url: (src) => this.mediaUrl(src),
          upload: (file) => this.uploadImage(file),
          reveal: (src) => this.revealImage(src),
          download: (url) => busy(t('w-scaricamento-dell-immagine'), () => this.downloadImage(url)),
        }),
        Extension.create({
          name: 'csImageDrop',
          addProseMirrorPlugins: () => [ImageDropPlugin((files, pos) => this.addImages(editor, files, pos))],
        }),
        CommentMarks.configure({ comments: () => this.comments }),
        AuthorMarks.configure({ authors: () => this.authors }),
        AiLabels.configure({ labels: () => this.aiLabels }),
        BlockDates.configure({ dates: () => this.blockDates }),
        SyncConflicts.configure({ onResolved: () => app.toast(t('conflict-resolved')) }),
        SuggestionMarks.configure({
          comments: () => this.comments,
          canDecide: () => this.canEditText && !this.app.isTrash(this.space),
          canWithdraw: () => roleCanComment(this.role) && !this.app.isTrash(this.space),
          aiAvailable: () => !!this.app.ai?.disponibile,
          onAction: (action, sid) => this.app.suggestionAction(action, this.space, this.id, sid),
        }),
        RefMenu.configure({
          search: (q) => app.searchObjects(this.space, q),
          create: (type, title) => app.createObjectQuick(this.space, type, title),
        }),
      ],
      content: toPM(this.blocks),
      editorProps: {
        attributes: { class: 'cs-editor', spellcheck: 'false', lang: 'it' },
        // Trascinamento tra pannelli: vedi `dropFromOtherEditor`.
        handleDOMEvents: {
          // Uno spazio ricevuto senza il permesso di esportare, copiare e duplicare (fase
          // 10.8): niente copia, taglia e trascinamento del testo fuori dal documento.
          copy: (_view, event) => this.blockExport(event),
          cut: (_view, event) => this.blockExport(event),
          dragstart: (view, event) => {
            if (this.blockExport(event)) return true;
            const { from, to } = view.state.selection;
            app.drag = { view, session: this, from, to };
            return false;
          },
          dragend: () => {
            setTimeout(() => {
              app.drag = null;
            }, 0);
            return false;
          },
          drop: (view, event) => this.dropFromOtherEditor(view, event),
          // Doppio clic su un riferimento: si modifica. Si usa l'evento del browser perché il
          // riconoscimento del doppio clic dell'editor non scatta se il nodo è già selezionato.
          dblclick: (view, event) => {
            const el = event.target.closest && event.target.closest('.cs-ref');
            if (!el || !view.dom.contains(el)) return false;
            let pos = view.posAtDOM(el, 0);
            if (view.state.doc.nodeAt(pos)?.type.name !== 'ref') pos -= 1;
            if (view.state.doc.nodeAt(pos)?.type.name !== 'ref') return false;
            clearTimeout(this.refClickTimer);
            event.preventDefault();
            openRefEditor(app, view, pos, this.space);
            return true;
          },
        },
        // Clic su un riferimento: lo apre, ma con un attimo di attesa, perché un doppio clic
        // serve invece a modificarlo.
        handleClickOn: (_view, _pos, node, _nodePos, event) => {
          if (node.type.name !== 'ref') return false;
          clearTimeout(this.refClickTimer);
          if (event.detail > 1) return true;
          const newPane = event.ctrlKey || event.metaKey;
          this.refClickTimer = setTimeout(() => app.openRef(this.space, node.attrs.target, { newPane }), 260);
          return true;
        },
      },
      onUpdate: ({ editor: ed, transaction }) => {
        if (transaction.getMeta('cs-mirror')) return;
        this.localChange(ed, transaction);
      },
    });
    this.editors.add(editor);
    this.applyLang(editor);
    return editor;
  }

  /** Rilegge la lingua (sua o ereditata) e la mette sugli editor. */
  async refreshLang() {
    try {
      const view = await this.api.getObject(this.id);
      if (view.lang !== undefined && view.lang !== this.lang) {
        this.lang = view.lang;
        this.applyLang();
      }
    } catch (_) {
      /* resta quella di prima */
    }
  }

  /**
   * La lingua del testo sull'editor (attributo `lang`): il controllo ortografico del browser
   * usa quella. È la lingua del documento o del primo antenato che ne indica una
   * (docs/lingua.md); senza, l'italiano.
   */
  applyLang(only) {
    const lang = this.lang || 'it';
    for (const ed of only ? [only] : this.editors) {
      if (ed.view && ed.view.dom.getAttribute('lang') !== lang) ed.view.dom.setAttribute('lang', lang);
    }
  }

  /**
   * Rilascio di testo trascinato da un altro pannello. Dentro lo stesso editor ci pensa
   * ProseMirror; tra editor diversi lo gestiamo tutto qui (e Tiptap non interviene, perché
   * toglierebbe sempre il testo dall'origine):
   * - senza tasti il testo si sposta, con Ctrl (Alt sul Mac) si copia;
   * - se l'origine è lo stesso oggetto aperto in un altro pannello, lo spostamento avviene
   *   dentro il documento, come un trascinamento normale;
   * - il testo inserito riceve id di blocco nuovi, come quando si incolla.
   * Restituisce `true` se il rilascio è stato gestito qui.
   */
  /** Ferma copia, taglia e trascinamento in uno spazio che non lo permette; `true` se fermato. */
  blockExport(event) {
    if (!this.app.noExport?.(this.space)) return false;
    event.preventDefault();
    this.app.toast(t('w-copia-non-permessa'), 'error');
    return true;
  }

  dropFromOtherEditor(view, event) {
    const drag = this.app.drag;
    if (!drag || drag.view === view) return false;
    this.app.drag = null;
    event.preventDefault();
    const src = drag.view;
    const at = view.posAtCoords({ left: event.clientX, top: event.clientY });
    if (!at || src.isDestroyed || drag.to > src.state.doc.content.size || drag.from === drag.to) return true;
    const copy = event[/Mac|iPhone|iPad/.test(navigator.platform) ? 'altKey' : 'ctrlKey'];
    // Ogni editor ha il suo schema: il frammento passa per il JSON.
    const raw = Slice.fromJSON(view.state.schema, src.state.doc.slice(drag.from, drag.to).toJSON());
    // Le immagini ricordano lo spazio da cui vengono: se è un altro, il file si copia qui.
    const slice = new Slice(markOrigin(stripIds(raw.content), drag.session.space), raw.openStart, raw.openEnd);
    const tr = view.state.tr;
    const sameObject = drag.session === this;
    if (sameObject && !copy) {
      if (at.pos > drag.from && at.pos < drag.to) return true; // rilasciato dentro sé stesso
      tr.delete(drag.from, drag.to);
    }
    const mapped = tr.mapping.map(at.pos);
    const pos = dropPoint(tr.doc, mapped, slice) ?? mapped;
    tr.replaceRange(pos, pos, slice);
    view.dispatch(tr.setMeta('uiEvent', 'drop').scrollIntoView());
    view.focus();
    if (!sameObject && !copy) src.dispatch(src.state.tr.delete(drag.from, drag.to));
    return true;
  }

  dropEditor(editor) {
    this.editors.delete(editor);
    editor.destroy();
  }

  // --- immagini ----------------------------------------------------------------

  /**
   * Indirizzo di un'immagine della cartella `media/` dello spazio, o `null`. Nell'editor la
   * copia ridotta per lo schermo (lato lungo 1600 px): il server manda l'originale se è già
   * piccola.
   */
  mediaUrl(src) {
    const m = /^media\/([0-9a-f]{32}\.(jpg|png|gif|webp|svg))$/.exec(src || '');
    return m ? `/api/spaces/${this.space}/media/${m[1]}?w=1600` : null;
  }

  /** Carica un file nello spazio; un errore si mostra e si rilancia. */
  async uploadImage(file) {
    const resp = await fetch(`/api/spaces/${this.space}/media`, {
      method: 'POST',
      headers: { 'X-File-Name': encodeURIComponent(file.name || ''), 'Content-Type': file.type || 'application/octet-stream' },
      body: file,
      credentials: 'same-origin',
    });
    const data = await resp.json().catch(() => null);
    if (!resp.ok) {
      const msg = (data && data.message) || t('w-errore', { status: resp.status });
      this.app.toast(t('w-non-caricata', { name: file.name, msg }), 'error');
      throw new Error(msg);
    }
    return data;
  }

  /** Scarica un'immagine esterna nello spazio; un errore si mostra e si rilancia. */
  async downloadImage(url, quiet = false) {
    const resp = await fetch(`/api/spaces/${this.space}/media/scarica`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ url }),
      credentials: 'same-origin',
    });
    const data = await resp.json().catch(() => null);
    if (!resp.ok) {
      const msg = (data && data.message) || t('w-errore', { status: resp.status });
      if (!quiet) this.app.toast(t('w-immagine-non-scaricata', { msg }), 'error');
      throw new Error(msg);
    }
    return data;
  }

  /**
   * Scarica tutte le immagini esterne mancanti del documento (dal pannello dei dettagli).
   * Le immagini si aggiornano nell'editor, che poi salva come sempre.
   */
  async downloadExternalImages() {
    const editor = this.editors.values().next().value;
    if (!editor || this.readonly) return;
    const todo = [];
    editor.state.doc.descendants((node) => {
      if (node.type.name === 'image' && externalUrl(node.attrs) && !this.mediaUrl(node.attrs.src)) todo.push(node.attrs.id);
      return true;
    });
    if (!todo.length) return;
    let ok = 0;
    const failed = [];
    await busy(t('img-downloading', { n: todo.length }), async (progress) => {
      for (const [i, id] of todo.entries()) {
        if (todo.length > 1) progress(t('w-scaricamento-immagini', { v0: i + 1, length: todo.length }));
        let at = null;
        let attrs = null;
        editor.state.doc.descendants((node, pos) => {
          if (at == null && node.type.name === 'image' && node.attrs.id === id) { at = pos; attrs = node.attrs; }
          return at == null;
        });
        const url = attrs && externalUrl(attrs);
        if (!url) continue;
        try {
          const up = await this.downloadImage(url, true);
          if (editor.isDestroyed) return;
          // La posizione può essere cambiata mentre si scaricava: la si ritrova dall'id.
          let now = null;
          editor.state.doc.descendants((node, pos) => {
            if (now == null && node.type.name === 'image' && node.attrs.id === id) now = { pos, node };
            return now == null;
          });
          if (now) {
            editor.view.dispatch(editor.state.tr.setNodeMarkup(now.pos, undefined, { ...now.node.attrs, ...uploadedAttrs(up) }));
            ok += 1;
          }
        } catch (e) {
          failed.push(`${url}: ${e.message}`);
        }
      }
    });
    if (failed.length) this.app.toast(t('img-download-failed', { ok, n: failed.length, list: failed.slice(0, 3).join('; ') + (failed.length > 3 ? '…' : '') }), 'error');
    else this.app.toast(t('img-downloaded', { n: ok }));
  }

  /** Carica i file e inserisce le immagini nel punto `pos` dell'editor. */
  async addImages(editor, files, pos) {
    if (this.readonly) return;
    const done = [];
    await busy(files.length > 1 ? t('w-caricamento-immagini', { length: files.length }) : t('w-caricamento-dell-immagine'), async (progress) => {
      for (const [i, file] of files.entries()) {
        if (files.length > 1) progress(t('w-caricamento-immagini-2', { v0: i + 1, length: files.length }));
        try {
          done.push(uploadedAttrs(await this.uploadImage(file)));
        } catch (_) {
          /* già segnalato */
        }
      }
    });
    if (!editor.isDestroyed) insertImages(editor, pos, done);
  }

  async revealImage(src) {
    const file = (src || '').replace(/^media\//, '');
    try {
      const resp = await fetch(`/api/spaces/${this.space}/media/${file}/reveal`, { method: 'POST', credentials: 'same-origin' });
      const data = await resp.json().catch(() => null);
      if (!resp.ok) throw new Error((data && data.message) || t('w-errore', { status: resp.status }));
      if (data.revealed === 'folder') this.app.toast(t('w-cartella-aperta-gestore-file-non'));
    } catch (e) {
      this.app.toast(t('w-cartella-non-aperta', { message: e.message }), 'error');
    }
  }

  /**
   * Immagini arrivate da un altro spazio (incollate o trascinate): il file si copia in questo
   * spazio, poi l'origine si toglie. Dallo stesso spazio basta togliere l'origine.
   */
  adoptImages(editor) {
    const foreign = [];
    editor.state.doc.descendants((node, pos) => {
      if (node.type.name === 'image' && node.attrs.origin) foreign.push({ pos, node });
    });
    if (!foreign.length) return;
    const tr = editor.state.tr.setMeta('addToHistory', false);
    for (const { pos, node } of foreign) tr.setNodeMarkup(pos, undefined, { ...node.attrs, origin: null });
    editor.view.dispatch(tr);
    for (const { node } of foreign) {
      const { origin, src } = node.attrs;
      const file = (src || '').replace(/^media\//, '');
      if (origin === this.space || !this.mediaUrl(src)) continue;
      fetch(`/api/spaces/${this.space}/media/copy`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ from: origin, file }),
        credentials: 'same-origin',
      })
        .then((r) => {
          if (!r.ok) throw new Error(t('w-errore', { status: r.status }));
          // L'immagine ora c'è: si ricarica (il nodo mostrava il segnaposto).
          this.refreshImages(file);
        })
        .catch(() => this.app.toast(t('w-immagine-incollata-altro-spazio-non'), 'error'));
    }
  }

  /** Ricarica le immagini con quel file (dopo una copia arrivata in ritardo). */
  refreshImages(file) {
    for (const ed of this.editors) {
      ed.view.dom.querySelectorAll('img.cs-figure-img').forEach((img) => {
        if (img.dataset.file === file) img.src = `/api/spaces/${this.space}/media/${file}?w=1600&r=${Date.now()}`;
      });
    }
  }

  localChange(source, transaction) {
    if (transaction && transaction.docChanged) this.adoptImages(source);
    if (this.readonly || this.status === 'conflict' || this.status === 'deleted') return;
    // Lo stesso oggetto aperto in un altro pannello si aggiorna subito: gli si passano
    // solo i passi della modifica; se i documenti risultano diversi (per esempio gli id
    // di un paragrafo appena creato) si ricarica il documento intero.
    for (const ed of this.editors) {
      if (ed === source) continue;
      try {
        const tr = ed.state.tr;
        for (const step of transaction ? transaction.steps : []) tr.step(step);
        tr.setMeta('cs-mirror', true).setMeta('addToHistory', false);
        ed.view.dispatch(tr);
      } catch (_) {
        /* i passi non si applicano: si ricarica sotto */
      }
      if (!ed.state.doc.eq(source.state.doc)) ed.commands.setContent(source.getJSON(), { emitUpdate: false });
    }
    if (this.status !== 'saving') this.setStatus('dirty');
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.save(), SAVE_DELAY_MS);
  }

  /** Salva subito ciò che è in sospeso (per esempio prima di chiudere la scheda). */
  flush() {
    if (this.timer) {
      clearTimeout(this.timer);
      this.timer = null;
      return this.save();
    }
    return Promise.resolve();
  }

  /**
   * Aspetta che sul server ci sia tutto ciò che è nell'editor: salva subito quello in
   * sospeso, e se un salvataggio è già in corso ne attende la fine (e quello che segue).
   * Serve prima di un'azione che fa riferimento ai blocchi, per esempio un commento su un
   * paragrafo appena scritto.
   */
  async settle() {
    if (this.review) return; // in modalità revisione non si salva niente
    for (let i = 0; i < 50; i++) {
      if (this.saving) {
        await new Promise((r) => setTimeout(r, 40));
        continue;
      }
      if (this.status === 'conflict' || this.status === 'deleted' || !this.hasBody) return;
      const pending = this.timer || this.again || diffOps(this.blocks, this.editorBlocks(), this.hashes).length > 0;
      if (!pending) return;
      clearTimeout(this.timer);
      this.timer = null;
      this.again = false;
      await this.save();
    }
  }

  async save() {
    this.timer = null;
    if (this.saving) {
      this.again = true;
      return;
    }
    if (this.status === 'conflict' || this.status === 'deleted' || !this.hasBody) return;
    const ops = diffOps(this.blocks, this.editorBlocks(), this.hashes);
    if (this.review) {
      // In modalità revisione non si scrive nel testo: si contano le proposte da inviare.
      this.pendingProposals = opsToProposals(ops, this.blocks, this.hashes, this.editorBlocks()).proposte.length;
      this.setStatus(this.pendingProposals ? 'review' : 'saved');
      return;
    }
    if (!ops.length) {
      this.setStatus('saved');
      return;
    }
    this.saving = true;
    this.setStatus('saving');
    try {
      const view = await this.api.applyOps(this.id, ops);
      this.accept(view);
      const pending = diffOps(this.blocks, this.editorBlocks(), this.hashes).length > 0;
      this.setStatus(pending ? 'dirty' : 'saved');
      if (pending) this.again = true;
      if (this.authors) this.loadAuthorsSoon();
    } catch (e) {
      if (e.status === 409) {
        this.conflicts = (e.body && e.body.conflicts) || [];
        this.setStatus('conflict');
      } else if (e.status === 404) {
        this.setStatus('deleted');
      } else {
        this.app.toast(t('w-salvataggio-non-riuscito', { message: e.message }), 'error');
        this.setStatus('error');
      }
    } finally {
      this.saving = false;
      if (this.again) {
        this.again = false;
        this.timer = setTimeout(() => this.save(), SAVE_DELAY_MS);
      }
    }
  }

  /** Un evento dice che l'oggetto è cambiato: da qui, altrove o fuori dall'app. */
  async remoteChange() {
    if (this.saving || this.status === 'deleted') return;
    // Proposte in corso: il testo dell'editor resta, le proposte portano la loro base.
    // Si riprende dopo l'invio o lo scarto (`catchUp`).
    if (this.review && this.pendingProposals) {
      this.missedRemote = true;
      return;
    }
    let view;
    try {
      view = await this.api.getObject(this.id);
    } catch (e) {
      if (e.status === 404) this.setStatus('deleted');
      return;
    }
    const bodyChanged = canonical(view.hashes || {}) !== canonical(this.hashes);
    if (!bodyChanged) {
      // Cambiati solo campi o relazioni: l'editor resta com'è (la lingua può essere cambiata).
      this.object = view.object;
      if (view.lang !== undefined) {
        this.lang = view.lang;
        this.applyLang();
      }
      this.emit();
      return;
    }
    if (this.status === 'dirty' || this.status === 'conflict') {
      this.setStatus('stale');
      return;
    }
    this.accept(view);
    this.replaceEditors();
    this.setStatus('saved');
  }

  /**
   * Unisce le modifiche locali con la versione salvata (dopo un conflitto, o quando il testo
   * è cambiato altrove mentre si scriveva). I blocchi cambiati da una parte sola si uniscono
   * da soli; per gli altri si apre l'unione guidata. Poi si salva.
   */
  async mergeWithSaved() {
    clearTimeout(this.timer);
    this.timer = null;
    let view;
    try {
      view = await this.api.getObject(this.id);
    } catch (e) {
      if (e.status === 404) this.setStatus('deleted');
      return;
    }
    const r = rebase(this.blocks, this.editorBlocks(), view.object.body || []);
    const finish = (merged) => {
      this.accept(view);
      this.conflicts = null;
      const doc = toPM(merged);
      for (const ed of this.editors) ed.commands.setContent(doc, { emitUpdate: false });
      this.setStatus('dirty');
      this.save();
    };
    if (rebaseConflicts(r) === 0) {
      finish(applyRebase(r));
      this.app.toast(t('w-modifiche-unite-tue-quelle-fatte'));
      return;
    }
    openMergeDialog(r, { title: titleOf(view.object), onApply: finish });
  }

  // --- modalità revisione ------------------------------------------------------

  /** Si può suggerire? Chi modifica e chi commenta (non nel cestino). */
  canSuggest() {
    return this.hasBody && roleCanComment(this.role) && !this.app.isTrash(this.space);
  }

  /**
   * Entra o esce dalla modalità revisione. Per chi commenta è l'unico modo di cambiare il
   * testo: l'editor diventa modificabile, ma solo per proporre. Non si esce con proposte
   * ancora da inviare.
   */
  async setReview(on) {
    if (on === this.review) return true;
    if (on && !this.canSuggest()) return false;
    if (!on && this.proposesOnly) {
      this.app.toast(t('w-come-editor-tue-modifiche-testo'));
      return false;
    }
    if (!on && this.pendingProposals) {
      this.app.toast(t('w-prima-invia-scarta-suggerimenti'));
      return false;
    }
    if (on) {
      // Le modifiche normali ancora da salvare si salvano prima.
      await this.settle();
    }
    this.review = on;
    this.pendingProposals = 0;
    this.readonly = on ? false : this.app.isTrash(this.space) || !roleCanEdit(this.role);
    for (const ed of this.editors) if (!ed.isDestroyed) ed.setEditable(!this.readonly);
    this.emit();
    return true;
  }

  /** Invia le modifiche fatte in modalità revisione come suggerimenti; il testo torna quello salvato. */
  async sendSuggestions() {
    clearTimeout(this.timer);
    this.timer = null;
    const ops = diffOps(this.blocks, this.editorBlocks(), this.hashes);
    const { proposte } = opsToProposals(ops, this.blocks, this.hashes, this.editorBlocks());
    if (!proposte.length) {
      this.app.toast(t('w-nessuna-modifica-proporre'));
      return;
    }
    try {
      await this.api.suggest(this.id, proposte);
    } catch (e) {
      this.app.toast(t('w-suggerimenti-non-inviati', { message: e.message }), 'error');
      return;
    }
    this.pendingProposals = 0;
    this.replaceEditors();
    this.setStatus('saved');
    this.app.toast(proposte.length === 1 ? t('w-suggerimento-inviato') : t('w-suggerimenti-inviati', { length: proposte.length }));
    this.app.loadComments(this);
    this.catchUp();
  }

  /** Scarta le modifiche fatte in modalità revisione. */
  discardSuggestions() {
    clearTimeout(this.timer);
    this.timer = null;
    this.pendingProposals = 0;
    this.replaceEditors();
    this.setStatus('saved');
    this.catchUp();
  }

  /** Il testo cambiato altrove mentre c'erano proposte in sospeso: lo si carica ora. */
  catchUp() {
    if (!this.missedRemote) return;
    this.missedRemote = false;
    this.remoteChange();
  }

  /** Scarta le modifiche locali e ricarica la versione salvata. */
  async reload() {
    clearTimeout(this.timer);
    this.timer = null;
    this.setStatus('loading');
    await this.load();
  }

  /** Testo semplice degli editor, per copiarlo prima di ricaricare. */
  plainText() {
    const ed = this.editors.values().next().value;
    return ed ? ed.getText({ blockSeparator: '\n\n' }) : '';
  }

  /**
   * Mostra (o toglie, con `false`) i colori per autore. Solo chi può modificare: per gli
   * altri la richiesta è rifiutata e non si mostra niente.
   */
  async showAuthors(on) {
    clearTimeout(this.authorsTimer);
    if (!on || !this.hasBody || !roleCanEdit(this.role)) {
      this.setAuthors(null);
      return;
    }
    try {
      const data = await this.api.authors(this.id);
      this.setAuthors(data.blocks || {});
    } catch (_) {
      this.setAuthors(null);
    }
  }

  loadAuthorsSoon() {
    clearTimeout(this.authorsTimer);
    this.authorsTimer = setTimeout(() => this.showAuthors(true), 1200);
  }

  setAuthors(map) {
    this.authors = map;
    for (const ed of this.editors) {
      if (!ed.isDestroyed) ed.view.dispatch(ed.state.tr.setMeta(authorsKey, map));
    }
  }

  /** Nuovo elenco dei commenti: gli editor aggiornano le evidenziazioni. */
  setComments(list) {
    this.comments = list || [];
    for (const ed of this.editors) {
      if (!ed.isDestroyed) ed.view.dispatch(ed.state.tr.setMeta(commentsKey, this.comments));
    }
  }

  /** Porta il cursore al segnalibro `id` del testo (vero se c'è). */
  goToBookmark(id) {
    for (const ed of this.editors) {
      if (!ed.isDestroyed && goToBookmark(ed, id)) return true;
    }
    return false;
  }

  /**
   * Porta al testo di un commento: lo seleziona (o mostra il blocco, se il commento è sul
   * blocco intero) e lo fa lampeggiare. `false` se nel testo non c'è.
   */
  focusComment(id) {
    for (const ed of this.editors) {
      const range = commentsKey.getState(ed.state)?.ranges.get(id);
      if (!range) continue;
      if (range.block) {
        const blockId = ed.state.doc.nodeAt(range.from)?.attrs.id;
        if (blockId) this.scrollToBlock(blockId);
      } else {
        ed.chain().focus().setTextSelection(range).scrollIntoView().run();
        for (const el of ed.view.dom.querySelectorAll(`.cs-comment-mark[data-comment="${CSS.escape(id)}"]`)) {
          el.classList.add('cs-flash');
          setTimeout(() => el.classList.remove('cs-flash'), 1400);
        }
      }
      return true;
    }
    return false;
  }

  /** Mostra (o toglie, con `null`) gli id dell'AI accanto ai blocchi. */
  setAiLabels(map) {
    const same = (a, b) => (!a && !b) || (a && b && a.size === b.size && [...a].every(([k, v]) => b.get(k) === v));
    if (same(this.aiLabels, map)) return;
    this.aiLabels = map;
    for (const ed of this.editors) {
      if (!ed.isDestroyed) ed.view.dispatch(ed.state.tr.setMeta(aiLabelsKey, map));
    }
    this.emit();
  }

  /**
   * Sposta un capitolo (un titolo con tutto quello che c'è fino al titolo dopo dello stesso
   * livello o più alto) prima del blocco `beforeId`, o in fondo con `null`: dalla «Struttura»
   * dei dettagli. I blocchi tengono i loro id. `false` se non si può.
   */
  moveSection(headingId, beforeId) {
    // In modalità revisione lo spostamento resta nell'editor e diventa una proposta.
    if (this.readonly) return false;
    const ed = [...this.editors].find((e) => !e.isDestroyed);
    if (!ed) return false;
    const doc = ed.state.doc;
    const items = [];
    doc.forEach((node, offset) => items.push({ node, pos: offset }));
    const i = items.findIndex((x) => x.node.type.name === 'heading' && x.node.attrs.id === headingId);
    if (i < 0) return false;
    const level = items[i].node.attrs.level;
    let j = i + 1;
    while (j < items.length && !(items[j].node.type.name === 'heading' && items[j].node.attrs.level <= level)) j += 1;
    const from = items[i].pos;
    const to = j < items.length ? items[j].pos : doc.content.size;
    const target = beforeId == null ? doc.content.size : items.find((x) => x.node.attrs.id === beforeId)?.pos;
    // Dentro sé stesso, o dov'è già: niente da fare.
    if (target == null || (target >= from && target <= to)) return false;
    const content = doc.slice(from, to).content;
    const tr = ed.state.tr.delete(from, to);
    tr.insert(tr.mapping.map(target), content);
    ed.view.dispatch(tr.scrollIntoView());
    return true;
  }

  scrollToBlock(blockId) {
    for (const ed of this.editors) {
      const el = ed.view.dom.querySelector(`[data-id="${CSS.escape(blockId)}"]`);
      if (el) {
        // Il cursore va all'inizio del blocco (così si vede dove si è), poi il blocco lampeggia.
        let at = null;
        ed.state.doc.descendants((node, pos) => {
          if (at == null && node.attrs && node.attrs.id === blockId) at = pos;
          return at == null;
        });
        if (at != null) ed.chain().focus().setTextSelection(Math.min(at + 1, ed.state.doc.content.size)).run();
        // Si va a un punto preciso: il punto di lettura salvato non si rimette (`lettura.js`).
        ed.view.dom.dispatchEvent(new CustomEvent('cs-goto'));
        el.scrollIntoView({ block: 'center', behavior: 'smooth' });
        // Un'animazione, non una classe o un attributo: ProseMirror ridisegna il blocco quando
        // vede cambiare il suo DOM.
        el.animate?.([{ backgroundColor: 'var(--accent-soft)' }, { backgroundColor: 'transparent' }], { duration: 1400, easing: 'ease-out' });
        return;
      }
    }
  }
}
