// La verifica automatica dei moduli pubblici del server (accesso, iscrizione, password
// dimenticata, nuova mail di conferma): docs/utenti.md, «Captcha». Uno script a parte, solo
// per quelle pagine.
//
// Il server mette nel modulo `<div class="captcha" data-captcha="{sfida}">`. Appena la pagina
// è pronta, un worker cerca il numero n (da 0 a maxnumber) per cui SHA-256(salt + n) è
// `challenge`, mentre si scrive; trovato, lo mette nel campo nascosto `captcha`. Se si spedisce
// prima, il modulo aspetta la fine (di solito qualche decimo di secondo) e parte da solo.
//
// SHA-256 è scritto qui (non `crypto.subtle`): funziona anche su indirizzi senza HTTPS ed è
// più veloce per tante stringhe corte.

import { t } from './i18n.js';

/** SHA-256 di una stringa ASCII, in esadecimale. */
export function sha256(text) {
  const K = sha256.K || (sha256.K = (() => {
    const k = [];
    const prime = (n) => { for (let i = 2; i * i <= n; i++) if (n % i === 0) return false; return true; };
    for (let n = 2, i = 0; i < 64; n++) {
      if (prime(n)) k[i++] = (Math.cbrt(n) * 4294967296) | 0;
    }
    return k;
  })());
  const H = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
  const bytes = [];
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c < 0x80) bytes.push(c);
    else if (c < 0x800) bytes.push(0xc0 | (c >> 6), 0x80 | (c & 63));
    else bytes.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
  }
  const bitLen = bytes.length * 8;
  bytes.push(0x80);
  while (bytes.length % 64 !== 56) bytes.push(0);
  for (let i = 7; i >= 0; i--) bytes.push(i >= 4 ? 0 : (bitLen >>> (i * 8)) & 255);
  const w = new Array(64);
  for (let off = 0; off < bytes.length; off += 64) {
    for (let i = 0; i < 16; i++) {
      const j = off + i * 4;
      w[i] = (bytes[j] << 24) | (bytes[j + 1] << 16) | (bytes[j + 2] << 8) | bytes[j + 3];
    }
    for (let i = 16; i < 64; i++) {
      const a = w[i - 15], b = w[i - 2];
      const s0 = ((a >>> 7) | (a << 25)) ^ ((a >>> 18) | (a << 14)) ^ (a >>> 3);
      const s1 = ((b >>> 17) | (b << 15)) ^ ((b >>> 19) | (b << 13)) ^ (b >>> 10);
      w[i] = (w[i - 16] + s0 + w[i - 7] + s1) | 0;
    }
    let [a, b, c, d, e, f, g, h] = H;
    for (let i = 0; i < 64; i++) {
      const S1 = ((e >>> 6) | (e << 26)) ^ ((e >>> 11) | (e << 21)) ^ ((e >>> 25) | (e << 7));
      const ch = (e & f) ^ (~e & g);
      const t1 = (h + S1 + ch + K[i] + w[i]) | 0;
      const S0 = ((a >>> 2) | (a << 30)) ^ ((a >>> 13) | (a << 19)) ^ ((a >>> 22) | (a << 10));
      const maj = (a & b) ^ (a & c) ^ (b & c);
      const t2 = (S0 + maj) | 0;
      h = g; g = f; f = e; e = (d + t1) | 0; d = c; c = b; b = a; a = (t1 + t2) | 0;
    }
    H[0] = (H[0] + a) | 0; H[1] = (H[1] + b) | 0; H[2] = (H[2] + c) | 0; H[3] = (H[3] + d) | 0;
    H[4] = (H[4] + e) | 0; H[5] = (H[5] + f) | 0; H[6] = (H[6] + g) | 0; H[7] = (H[7] + h) | 0;
  }
  return H.map((x) => (x >>> 0).toString(16).padStart(8, '0')).join('');
}

/** Il numero che risolve la sfida, o -1. */
export function solve(salt, challenge, max) {
  for (let n = 0; n <= max; n++) {
    if (sha256(salt + n) === challenge) return n;
  }
  return -1;
}

/** La soluzione nel campo `captcha`: base64 del JSON. */
export function encode(sfida, number) {
  const sol = { algorithm: sfida.algorithm, challenge: sfida.challenge, number, salt: sfida.salt, signature: sfida.signature, maxnumber: sfida.maxnumber };
  return btoa(JSON.stringify(sol));
}

/** Risolve in un worker (la pagina non si blocca); senza worker, a pezzi. */
function solveInBackground(sfida) {
  return new Promise((resolve) => {
    try {
      // Le funzioni come testo, con i loro nomi (anche dopo la minificazione).
      const src = `${sha256.toString()}\n${solve.toString()}\nonmessage = (e) => postMessage(${solve.name}(e.data.salt, e.data.challenge, e.data.maxnumber));`;
      const url = URL.createObjectURL(new Blob([src], { type: 'text/javascript' }));
      const worker = new Worker(url);
      worker.onmessage = (e) => { worker.terminate(); URL.revokeObjectURL(url); resolve(e.data); };
      worker.onerror = () => { worker.terminate(); URL.revokeObjectURL(url); resolve(solveInSlices(sfida)); };
      worker.postMessage({ salt: sfida.salt, challenge: sfida.challenge, maxnumber: sfida.maxnumber });
    } catch (_) {
      resolve(solveInSlices(sfida));
    }
  });
}

function solveInSlices(sfida) {
  return new Promise((resolve) => {
    let n = 0;
    const step = () => {
      const end = Math.min(n + 20000, sfida.maxnumber + 1);
      for (; n < end; n++) {
        if (sha256(sfida.salt + n) === sfida.challenge) return resolve(n);
      }
      if (n > sfida.maxnumber) return resolve(-1);
      setTimeout(step, 0);
    };
    step();
  });
}

function setup(box) {
  const form = box.closest('form');
  if (!form) return;
  let sfida;
  try {
    sfida = JSON.parse(box.dataset.captcha);
  } catch (_) {
    return;
  }
  const field = form.querySelector('input[name="captcha"]');
  const status = box.querySelector('.captcha-stato');
  const say = (text) => { if (status) status.textContent = text; };
  let ready = false;
  let waiting = false;
  say(t('w-verifica-automatica-corso'));
  const started = performance.now();
  solveInBackground(sfida).then((n) => {
    if (n < 0) {
      say(t('w-verifica-automatica-non-riuscita-ricarica'));
      return;
    }
    field.value = encode(sfida, n);
    ready = true;
    box.classList.add('ok');
    say(t('w-verifica-automatica-fatta'));
    box.dataset.ms = String(Math.round(performance.now() - started));
    if (waiting) form.requestSubmit ? form.requestSubmit() : form.submit();
  });
  form.addEventListener('submit', (e) => {
    if (ready) return;
    e.preventDefault();
    waiting = true;
    const button = form.querySelector('button[type="submit"]');
    if (button) button.disabled = true;
    say(t('w-attimo-finisce-verifica-automatica-poi'));
  });
}

if (typeof document !== 'undefined') {
  const start = () => document.querySelectorAll('.captcha[data-captcha]').forEach(setup);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
  else start();
}
