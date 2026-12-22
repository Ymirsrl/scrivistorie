// Segnale di attesa per le operazioni lunghe.
//
// - `busy(messaggio, fn)`: se `fn` dura più di DELAY ms, compare una finestra con l'icona di
//   attesa e il messaggio, sopra tutto (anche sopra i dialoghi aperti) e senza permettere altri
//   clic finché l'operazione non è finita. Le operazioni brevi non fanno lampeggiare nulla.
//   `fn` riceve una funzione per aggiornare il messaggio (avanzamento).
// - `buttonBusy(pulsante, testo)`: un pulsante disattivato con l'icona di attesa e un testo
//   ("Analisi…"); restituisce la funzione che lo rimette com'era.

const DELAY = 300;

let dialog = null;
let depth = 0;
let timer = null;

function spinner() {
  const s = document.createElement('span');
  s.className = 'spinner';
  s.setAttribute('aria-hidden', 'true');
  return s;
}

function ensureDialog() {
  if (dialog) return dialog;
  dialog = document.createElement('dialog');
  dialog.className = 'dialog busy-dialog';
  dialog.setAttribute('aria-busy', 'true');
  const text = document.createElement('p');
  text.className = 'busy-text';
  text.setAttribute('role', 'status');
  text.setAttribute('aria-live', 'polite');
  dialog.append(spinner(), text);
  // Esc non chiude: l'operazione continua comunque sul server.
  dialog.addEventListener('cancel', (e) => e.preventDefault());
  document.body.append(dialog);
  return dialog;
}

function setText(message) {
  ensureDialog().querySelector('.busy-text').textContent = message;
}

export async function busy(message, fn) {
  depth += 1;
  setText(message);
  document.body.classList.add('is-busy');
  if (depth === 1) {
    timer = setTimeout(() => {
      timer = null;
      const d = ensureDialog();
      if (!d.open) d.showModal();
    }, DELAY);
  }
  try {
    return await fn(setText);
  } finally {
    depth -= 1;
    if (depth === 0) {
      clearTimeout(timer);
      timer = null;
      document.body.classList.remove('is-busy');
      if (dialog && dialog.open) dialog.close();
    }
  }
}

export function buttonBusy(button, text) {
  const old = [...button.childNodes];
  const wasDisabled = button.disabled;
  button.disabled = true;
  button.classList.add('btn-busy');
  button.replaceChildren(spinner(), document.createTextNode(text));
  return () => {
    button.classList.remove('btn-busy');
    button.replaceChildren(...old);
    button.disabled = wasDisabled;
  };
}

export { spinner };
