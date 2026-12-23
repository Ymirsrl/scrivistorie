// Immagini nell'editor: il nodo `image` (un blocco con la didascalia come testo), il
// caricamento (pulsante, trascinamento, incolla) e i comandi sull'immagine selezionata.
//
// Il file sta nella cartella `media/` dello spazio; il blocco lo cita con `src`. Un `src`
// che non si trova (per esempio un percorso rimasto da un'importazione) rende l'immagine
// *mancante*: si vede un riquadro con il testo alternativo e un pulsante per scegliere il file.

import { Node } from '@tiptap/core';
import { Plugin, PluginKey, NodeSelection } from '@tiptap/pm/state';
import { t } from './i18n.js';

/** Formati accettati (gli stessi del server). */
export const IMAGE_TYPES = ['image/jpeg', 'image/png', 'image/gif', 'image/webp', 'image/svg+xml'];
const ACCEPT = IMAGE_TYPES.join(',');

const SIZES = [
  ['small', '⅓', t('w-piccola-terzo-larghezza-testo')],
  ['medium', '⅔', t('w-media-due-terzi-larghezza-testo')],
  ['full', '▭', t('w-piena-tutta-larghezza-testo')],
];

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

/** Chiede uno o più file immagine all'utente. */
export function pickImages(multiple = true) {
  return new Promise((resolve) => {
    const input = el('input', { type: 'file', accept: ACCEPT, hidden: true });
    if (multiple) input.multiple = true;
    input.addEventListener('change', () => {
      resolve([...input.files]);
      input.remove();
    });
    input.addEventListener('cancel', () => {
      resolve([]);
      input.remove();
    });
    document.body.append(input);
    input.click();
  });
}

/** I file immagine tra quelli di un trascinamento o di un incolla. */
export function imageFiles(dataTransfer) {
  if (!dataTransfer) return [];
  return [...(dataTransfer.files || [])].filter((f) => f.type.startsWith('image/') || /\.(jpe?g|png|gif|webp|svg|heic|heif|avif|tiff?|bmp)$/i.test(f.name));
}

/** L'indirizzo web da cui veniva un'immagine mancante (`source` o `src`), o `null`. */
export function externalUrl(attrs) {
  const u = (attrs.source || attrs.src || '').trim();
  return /^https?:\/\/[^\s]+$/i.test(u) && !/^media\//.test(attrs.src || '') ? u : null;
}

/** Attributi di un'immagine appena caricata (risposta del server). */
export function uploadedAttrs(up) {
  return { src: up.src, width: up.width ?? null, height: up.height ?? null, name: up.name ?? null, source: null };
}

/**
 * Nodo immagine. Opzioni:
 * - `url(src)`: indirizzo da cui il browser carica l'immagine, o `null` se il `src` non è
 *   un file della cartella `media/`;
 * - `upload(file)`: carica un file e restituisce `{src, width, height, name}` (o lancia un errore);
 * - `reveal(src)`: mostra il file nella cartella del computer;
 * - `download(url)`: scarica un'immagine esterna e restituisce `{src, width, height, name}`;
 * - `space`: lo spazio dell'editor (va negli appunti con le immagini copiate).
 */
export const ImageNode = Node.create({
  name: 'image',
  group: 'block',
  content: 'inline*',
  marks: '_',
  draggable: true,
  // La didascalia non si unisce ai paragrafi vicini con Canc o Backspace.
  isolating: true,
  defining: true,

  addOptions() {
    return { url: () => null, upload: null, reveal: null, download: null, space: null };
  },

  addAttributes() {
    const plain = { parseHTML: () => null, renderHTML: () => ({}) };
    return {
      src: { default: '', ...plain },
      alt: { default: '', ...plain },
      size: { default: 'medium', ...plain },
      width: { default: null, ...plain },
      height: { default: null, ...plain },
      name: { default: null, ...plain },
      source: { default: null, ...plain },
      // Spazio da cui viene un'immagine incollata o trascinata: se è un altro, il file va
      // copiato in questo spazio (lo fa la sessione). Non si salva nel file.
      origin: { default: null, ...plain },
    };
  },

  parseHTML() {
    return [
      {
        tag: 'figure[data-cs-image]',
        contentElement: 'figcaption',
        getAttrs: (dom) => {
          try {
            return JSON.parse(dom.getAttribute('data-cs-image') || '{}');
          } catch (_) {
            return {};
          }
        },
      },
    ];
  },

  renderHTML({ node }) {
    const { src, alt, size, width, height, name, source } = node.attrs;
    const url = this.options.url(src);
    return [
      'figure',
      { 'data-cs-image': JSON.stringify({ src, alt, size, width, height, name, source, origin: this.options.space }), class: 'cs-figure' },
      ['img', { src: url || '', alt: alt || '' }],
      ['figcaption', 0],
    ];
  },

  addKeyboardShortcuts() {
    const inCaption = (state) => state.selection.$from.parent.type.name === this.name && !(state.selection instanceof NodeSelection);
    return {
      // Invio nella didascalia: un paragrafo nuovo dopo l'immagine.
      Enter: ({ editor }) => {
        const { state } = editor;
        if (!inCaption(state)) return false;
        const after = state.selection.$from.after();
        // Se dopo c'è già un paragrafo vuoto (per esempio quello che l'editor tiene in fondo), ci si va.
        const next = state.doc.resolve(after).nodeAfter;
        if (next && next.type.name === 'paragraph' && next.content.size === 0) return editor.commands.setTextSelection(after + 1);
        return editor.chain().insertContentAt(after, { type: 'paragraph' }).setTextSelection(after + 1).run();
      },
      // Backspace all'inizio della didascalia: seleziona l'immagine (un secondo Backspace la toglie).
      Backspace: ({ editor }) => {
        const { state } = editor;
        if (!inCaption(state) || !state.selection.empty || state.selection.$from.parentOffset > 0) return false;
        return editor.commands.setNodeSelection(state.selection.$from.before());
      },
    };
  },

  addNodeView() {
    const options = this.options;
    return ({ node, getPos, editor }) => {
      let current = node;
      const dom = el('figure', { class: 'cs-figure' });
      const frame = el('div', { class: 'cs-figure-frame', contenteditable: 'false', 'data-drag-handle': '' });
      const img = el('img', { class: 'cs-figure-img', draggable: 'false', loading: 'lazy', decoding: 'async' });
      const missing = el('div', { class: 'cs-figure-missing' });
      const tools = el('div', { class: 'cs-figure-tools', role: 'toolbar', 'aria-label': t('w-immagine') });
      const caption = el('figcaption', { class: 'cs-figcaption' });
      frame.append(img, missing, tools);
      dom.append(frame, caption);

      const pos = () => (typeof getPos === 'function' ? getPos() : null);
      const setAttrs = (attrs) => {
        const p = pos();
        if (p == null) return;
        editor.view.dispatch(editor.state.tr.setNodeMarkup(p, undefined, { ...current.attrs, ...attrs }));
      };
      const select = () => {
        const p = pos();
        if (p != null) editor.chain().focus().setNodeSelection(p).run();
      };

      const replace = async () => {
        if (!options.upload) return;
        const [file] = await pickImages(false);
        if (!file) return;
        const up = await options.upload(file).catch(() => null);
        if (up) setAttrs(uploadedAttrs(up));
      };

      // Un'immagine esterna mancante: la si scarica dal suo indirizzo.
      const download = async () => {
        const url = externalUrl(current.attrs);
        if (!url || !options.download) return;
        const up = await options.download(url).catch(() => null);
        if (up) setAttrs(uploadedAttrs(up));
      };

      // Testo alternativo: un campo nella barra dell'immagine; Invio salva, Esc annulla.
      const editAlt = () => {
        const input = el('input', { class: 'cs-figure-alt-input', type: 'text', placeholder: t('w-descrivi-immagine-testo-alternativo'), 'aria-label': t('w-testo-alternativo') });
        input.value = current.attrs.alt || '';
        let done = false;
        const close = (save) => {
          if (done) return;
          done = true;
          if (save && input.value.trim() !== (current.attrs.alt || '')) setAttrs({ alt: input.value.trim() });
          input.remove();
          tools.classList.remove('is-editing');
          editor.commands.focus();
        };
        input.addEventListener('keydown', (e) => {
          if (e.key === 'Enter') { e.preventDefault(); close(true); }
          if (e.key === 'Escape') { e.preventDefault(); close(false); }
        });
        input.addEventListener('blur', () => close(true));
        tools.classList.add('is-editing');
        tools.append(input);
        input.focus();
        input.select();
      };

      const button = (label, title, onclick, cls = '') =>
        el('button', { type: 'button', class: `cs-figure-btn ${cls}`, title, 'aria-label': title, onclick: (e) => { e.preventDefault(); onclick(); } }, label);

      const sizeButtons = SIZES.map(([value, label, title]) => {
        const b = button(label, title, () => setAttrs({ size: value }), 'cs-figure-size');
        b.dataset.size = value;
        return b;
      });
      tools.append(
        ...sizeButtons,
        button(t('w-alt'), t('w-testo-alternativo-descrive-immagine-chi'), editAlt, 'cs-figure-alt'),
        button('⇄', t('w-sostituisci-altro-file'), replace, 'cs-figure-replace'),
      );
      const revealBtn = button('📁', t('w-mostra-file-cartella'), () => options.reveal && options.reveal(current.attrs.src), 'cs-figure-reveal');
      tools.append(revealBtn);

      const showMissing = (n) => {
        dom.classList.add('is-missing');
        const where = n.attrs.source || n.attrs.src || '';
        missing.replaceChildren(...[
          el('strong', {}, t('det-image-missing')),
          n.attrs.alt ? el('span', { class: 'cs-figure-missing-alt' }, n.attrs.alt) : null,
          where ? el('code', { class: 'cs-figure-missing-src', title: t('w-percorso-originale') }, where) : null,
          options.download && externalUrl(n.attrs) ? button(t('w-scarica'), t('w-scarica-immagine-questo-indirizzo'), download, 'cs-figure-download') : null,
          options.upload ? button(t('w-scegli-file'), t('w-carica-file-questa-immagine'), replace, 'cs-figure-choose') : null,
        ].filter(Boolean));
      };

      let shownUrl = null;
      const render = (n) => {
        // L'id del blocco, come negli altri blocchi (per arrivarci dai dettagli o dai commenti).
        if (n.attrs.id) dom.dataset.id = n.attrs.id;
        else delete dom.dataset.id;
        dom.dataset.size = n.attrs.size || 'medium';
        dom.classList.toggle('caption-empty', n.content.size === 0);
        for (const b of sizeButtons) b.classList.toggle('is-active', b.dataset.size === (n.attrs.size || 'medium'));
        const url = options.url(n.attrs.src);
        revealBtn.hidden = !url || !options.reveal;
        img.alt = n.attrs.alt || '';
        img.title = n.attrs.name || '';
        img.dataset.file = (n.attrs.src || '').replace(/^media\//, '');
        if (!url) {
          shownUrl = null;
          img.removeAttribute('src');
          showMissing(n);
          return;
        }
        if (url !== shownUrl) {
          shownUrl = url;
          dom.classList.remove('is-missing');
          // Proporzioni note prima del caricamento: niente salti del testo.
          if (n.attrs.width && n.attrs.height) img.style.aspectRatio = `${n.attrs.width} / ${n.attrs.height}`;
          else img.style.aspectRatio = '';
          // Un'immagine piccola non si ingrandisce oltre la sua dimensione (gli SVG sì).
          img.style.maxWidth = n.attrs.width && !/\.svg$/.test(n.attrs.src) ? `${n.attrs.width}px` : '';
          img.src = url;
        }
      };
      img.addEventListener('error', () => {
        if (img.getAttribute('src')) showMissing(current);
      });
      img.addEventListener('load', () => dom.classList.remove('is-missing'));
      // Un clic sull'immagine la seleziona (per spostarla, cancellarla o usare la barra).
      img.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        select();
      });
      render(node);

      return {
        dom,
        contentDOM: caption,
        update: (n) => {
          if (n.type !== current.type) return false;
          current = n;
          render(n);
          return true;
        },
        selectNode: () => dom.classList.add('is-selected'),
        deselectNode: () => dom.classList.remove('is-selected'),
        // I clic sulla barra e sul riquadro dell'immagine mancante sono nostri, non dell'editor.
        stopEvent: (e) => tools.contains(e.target) || missing.contains(e.target) || (e.type === 'mousedown' && e.target === img),
        ignoreMutation: (m) => m.type !== 'selection' && !caption.contains(m.target),
      };
    };
  },
});

/**
 * Carica immagini trascinate o incollate nell'editor. `upload(files, pos)` le inserisce.
 * Le immagini copiate da una pagina web arrivano come file; il testo HTML che le accompagna
 * si ignora (le `<img>` remote non diventano immagini).
 */
export function ImageDropPlugin(onFiles) {
  return new Plugin({
    key: new PluginKey('csImageDrop'),
    props: {
      handleDrop(view, event) {
        const files = imageFiles(event.dataTransfer);
        if (!files.length) return false;
        event.preventDefault();
        const at = view.posAtCoords({ left: event.clientX, top: event.clientY });
        onFiles(files, at ? at.pos : view.state.selection.to);
        return true;
      },
      handlePaste(view, event) {
        const files = imageFiles(event.clipboardData);
        if (!files.length) return false;
        event.preventDefault();
        onFiles(files, view.state.selection.to);
        return true;
      },
    },
  });
}

/**
 * Inserisce i blocchi immagine (attributi già caricati) nel punto `pos`: dopo il blocco che lo
 * contiene, o al suo posto se è un paragrafo vuoto.
 */
export function insertImages(editor, pos, list) {
  if (!list.length) return;
  const { state } = editor;
  const $pos = state.doc.resolve(Math.min(pos, state.doc.content.size));
  const nodes = list.map((attrs) => ({ type: 'image', attrs: { ...attrs, size: 'medium', alt: attrs.alt || '' } }));
  // Il blocco di primo livello o annidato più vicino che contiene il punto.
  let depth = $pos.depth;
  while (depth > 0 && !$pos.node(depth).isBlock) depth -= 1;
  const parent = depth > 0 ? $pos.node(depth) : null;
  let chain = editor.chain().focus();
  if (parent && parent.type.name === 'paragraph' && parent.content.size === 0) {
    chain = chain.insertContentAt({ from: $pos.before(depth), to: $pos.after(depth) }, nodes);
  } else if (parent) {
    chain = chain.insertContentAt($pos.after(depth), nodes);
  } else {
    chain = chain.insertContentAt(pos, nodes);
  }
  chain.run();
}

/** Copia di un frammento con l'origine indicata sulle immagini (trascinamento tra pannelli). */
export function markOrigin(fragment, space) {
  const nodes = [];
  fragment.forEach((node) => {
    if (node.isText) {
      nodes.push(node);
      return;
    }
    const attrs = node.type.name === 'image' ? { ...node.attrs, origin: space } : node.attrs;
    nodes.push(node.type.create(attrs, markOrigin(node.content, space), node.marks));
  });
  return fragment.constructor.from(nodes);
}
