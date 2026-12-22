// Chiamate all'API JSON. L'autenticazione viaggia nel cookie impostato al primo accesso.

import { t } from './i18n.js';

export class ApiError extends Error {
  constructor(status, body) {
    super((body && body.message) || t('w-errore', { status }));
    this.status = status;
    this.body = body;
  }
}

/** Un avviso in basso a destra, da qualunque modulo (lo mostra main.js). */
export function say(message, kind = 'info', ms = 5000) {
  window.dispatchEvent(new CustomEvent('cs:toast', { detail: { message, kind, ms } }));
}

/**
 * Una chiamata all'API. `body` è un oggetto (si manda come JSON); con `opzioni.grezzo` è un
 * file o dei byte, mandati così come sono (`application/octet-stream`).
 */
export async function request(method, url, body, opzioni = {}) {
  const grezzo = Boolean(opzioni.grezzo);
  const resp = await fetch(url, {
    method,
    headers: body ? { 'Content-Type': grezzo ? 'application/octet-stream' : 'application/json' } : {},
    body: body ? (grezzo ? body : JSON.stringify(body)) : undefined,
    credentials: 'same-origin',
  });
  const text = await resp.text();
  const data = text ? JSON.parse(text) : null;
  if (resp.status === 401) window.dispatchEvent(new CustomEvent('cs:auth-lost'));
  // Uno spazio cifrato bloccato: l'app propone di aprirlo.
  if (resp.status === 423 && data && data.error === 'locked') {
    window.dispatchEvent(new CustomEvent('cs:space-locked', { detail: { space: data.details && data.details[0] } }));
  }
  if (!resp.ok) throw new ApiError(resp.status, data);
  return data;
}

export function makeApi(space) {
  const base = `/api/spaces/${space}`;
  return {
    getObject: (id) => request('GET', `${base}/objects/${id}`),
    applyOps: (object, ops) => request('POST', `${base}/ops`, { object, ops }),
    createObject: (body) => request('POST', `${base}/objects`, body),
    deleteObject: (id) => request('DELETE', `${base}/objects/${id}`),
    // «Dividi…»: con `anteprima` solo l'anteprima, senza creare niente (vedi `dividi.js`).
    split: (id, body) => request('POST', `${base}/objects/${id}/dividi`, body),
    moveObject: (id, parent, position) => request('POST', `${base}/objects/${id}/move`, { parent, position }),
    search: (q, limit = 20) => request('GET', `${base}/search?q=${encodeURIComponent(q)}&limit=${limit}`),
    resolve: (id) => request('GET', `${base}/resolve/${id}`),
    graph: (root) => request('GET', root ? `${base}/graph?root=${root}` : `${base}/graph`),
    // Viste per campo e linea del tempo (vedi docs/calendari.md).
    table: (type) => request('GET', `${base}/types/${encodeURIComponent(type)}/tabella`),
    calendars: (object) => request('GET', object ? `${base}/calendari?oggetto=${object}` : `${base}/calendari`),
    timeline: ({ family, calendar, near } = {}) => {
      const q = new URLSearchParams();
      if (family) q.set('famiglia', family);
      if (calendar) q.set('calendario', calendar);
      if (near) q.set('vicino', near);
      const s = q.toString();
      return request('GET', s ? `${base}/tempo?${s}` : `${base}/tempo`);
    },
    setObjectDate: (id, body) => request('PUT', `${base}/objects/${id}/date`, body),
    clearObjectDate: (id) => request('DELETE', `${base}/objects/${id}/date`),
    blockDates: (id) => request('GET', `${base}/objects/${id}/date`),
    setBlockDate: (id, block, body) => request('PUT', `${base}/objects/${id}/date/${block}`, body),
    clearBlockDate: (id, block) => request('DELETE', `${base}/objects/${id}/date/${block}`),
    // Cronologia e versioni (vedi docs/revisione.md).
    history: (id) => request('GET', `${base}/objects/${id}/history`),
    revision: (id, rev) => request('GET', `${base}/objects/${id}/history/${rev}`),
    diff: (id, rev, to) => request('GET', `${base}/objects/${id}/history/${rev}/diff${to ? `?to=${to}` : ''}`),
    saveVersion: (id, name, note) => request('POST', `${base}/objects/${id}/history/versions`, { name, note }),
    restore: (id, rev) => request('POST', `${base}/objects/${id}/history/${rev}/restore`),
    authors: (id) => request('GET', `${base}/objects/${id}/authors`),
    renameVersion: (id, rev, name, note) => request('PATCH', `${base}/objects/${id}/history/${rev}`, { name, note }),
    deleteVersion: (id, rev) => request('DELETE', `${base}/objects/${id}/history/${rev}`),
    // Suggerimenti.
    suggest: (id, proposte) => request('POST', `${base}/objects/${id}/suggestions`, { proposte }),
    acceptSuggestion: (sid, body) => request('POST', `${base}/suggestions/${sid}/accept`, body || {}),
    rejectSuggestion: (sid) => request('POST', `${base}/suggestions/${sid}/reject`),
    acceptAll: (id) => request('POST', `${base}/objects/${id}/suggestions/accept-all`),
    rejectAll: (id) => request('POST', `${base}/objects/${id}/suggestions/reject-all`),
    // Commenti: ancorati a un blocco, visti per oggetto o per blocco.
    createComment: (body) => request('POST', `${base}/comments`, body),
    listComments: (objectId) => request('GET', `${base}/objects/${objectId}/comments`),
    listBlockComments: (block) => request('GET', `${base}/blocks/${block}/comments`),
    setCommentStatus: (cid, stato) => request('POST', `${base}/comments/${cid}/status`, { stato }),
    deleteComment: (cid) => request('DELETE', `${base}/comments/${cid}`),
  };
}
