// Le lingue dell'interfaccia (Vista → Lingue…, docs/lingua.md): le installate, i file che non si
// caricano, l'installazione da un file `.lingua.json` e la rimozione. Un pacchetto non ufficiale
// (non firmato dal progetto) chiede prima una conferma, scritta nella pagina.
//
// I testi dei pacchetti (nome, avvisi) non sono fidati: si mostrano sempre con `textContent`.

import { request as api, ApiError } from './api.js';
import { el } from './people.js';
import { t } from './i18n.js';
import { saveFile } from './nativa.js';

/** Manda il file al server; senza `conferma` un pacchetto non ufficiale risponde 409 con l'anteprima. */
async function invia(file, conferma) {
  try {
    await api('POST', `/api/lingue${conferma ? '?conferma=1' : ''}`, file, { grezzo: true });
    return { fatto: true };
  } catch (err) {
    if (err instanceof ApiError && err.status === 409 && err.body && err.body.non_ufficiale) return { anteprima: err.body };
    throw err;
  }
}

/** Il riquadro dell'anteprima di un pacchetto non ufficiale, con l'avviso e i due pulsanti. */
function conferma(anteprima, { onSi, onNo }) {
  const avvisi = anteprima.avvisi || [];
  const si = el('button', { type: 'button', class: 'btn-primary', 'data-lingue-conferma': '' }, t('lingue-installa-comunque'));
  const no = el('button', { type: 'button', 'data-lingue-annulla': '' }, t('lingue-annulla'));
  si.addEventListener('click', () => {
    si.disabled = no.disabled = true;
    onSi();
  });
  no.addEventListener('click', onNo);
  return el(
    'div',
    { class: 'lingue-conferma', role: 'alert' },
    el('p', { class: 'lingue-avviso' }, t('lingue-non-ufficiale-avviso')),
    el('p', {}, el('strong', {}, anteprima.nome), ` (${anteprima.lingua}) · ${t('lingue-versione', { versione: anteprima.versione })} · ${t('lingue-completezza', { percento: anteprima.completezza })}`),
    avvisi.length ? el('ul', { class: 'lingue-avvisi' }, ...avvisi.map((a) => el('li', {}, a))) : null,
    el('div', { class: 'dialog-buttons' }, no, si),
  );
}

/** Il dialogo delle lingue. `toast`: gli avvisi della pagina. */
export async function languagesDialog({ toast }) {
  let data;
  try {
    data = await api('GET', '/api/lingue');
  } catch (err) {
    toast(err.message, 'error');
    return;
  }
  const list = el('ul', { class: 'lingue-lista' });
  const guasti = el('div', { class: 'lingue-guasti' });
  const area = el('div', { class: 'lingue-area' });
  const catalogo = el('section', { class: 'lingue-catalogo' }, el('h3', {}, t('lingue-catalogo-titolo')));
  /** Dopo installare o togliere una lingua la pagina si ricarica: il menu Vista e i testi vengono dal server. */
  const aggiorna = () => location.reload();
  const gestione = data.gestione !== false;
  catalogo.hidden = !gestione || !data.catalogo;
  const voci = el('ul', { class: 'lingue-lista', 'data-lingue-catalogo-lista': '' });
  const stato = el('p', { class: 'muted' });
  const aggiornaElenco = el('button', { type: 'button', class: 'btn-small', 'data-lingue-catalogo-aggiorna': '' }, t('lingue-catalogo-aggiorna'));
  catalogo.append(stato, voci, el('div', { class: 'dialog-buttons' }, aggiornaElenco));

  /** Scarica l'elenco dal server (la rete si usa solo qui, a un gesto della persona). */
  const caricaCatalogo = async () => {
    aggiornaElenco.disabled = true;
    stato.textContent = t('lingue-catalogo-carico');
    voci.replaceChildren();
    try {
      const r = await api('GET', '/api/lingue/catalogo');
      stato.textContent = r.lingue.length ? '' : t('lingue-catalogo-vuoto');
      voci.replaceChildren(
        ...r.lingue.map((v) => {
          const pari = v.installata === v.versione;
          const nuova = v.installata != null && v.installata < v.versione;
          let azione;
          if (pari) {
            azione = el('span', { class: 'muted' }, t('lingue-catalogo-gia'));
          } else if (v.installata != null && v.installata > v.versione) {
            azione = el('span', { class: 'muted' }, t('lingue-catalogo-piu-nuova', { versione: v.installata }));
          } else {
            azione = el('button', { type: 'button', class: 'btn-small', 'data-lingue-catalogo-installa': v.lingua }, nuova ? t('lingue-catalogo-aggiorna-lingua') : t('lingue-catalogo-installa'));
            azione.addEventListener('click', async () => {
              azione.disabled = true;
              try {
                await api('POST', `/api/lingue/catalogo/${encodeURIComponent(v.lingua)}`);
                aggiorna();
              } catch (err) {
                azione.disabled = false;
                stato.textContent = err.message;
              }
            });
          }
          return el(
            'li',
            { 'data-lingua-catalogo': v.lingua },
            el('span', { class: 'lingue-nome' }, v.nome, el('small', {}, ` ${v.lingua}`)),
            el('span', { class: 'lingue-stato' }, [t('lingue-versione', { versione: v.versione }), t('lingue-completezza', { percento: v.completezza })].join(' · ')),
            el('span', { class: 'dict-actions' }, azione),
          );
        }),
      );
    } catch (err) {
      stato.textContent = err.message;
    } finally {
      aggiornaElenco.disabled = false;
    }
  };
  aggiornaElenco.addEventListener('click', caricaCatalogo);


  const render = () => {
    list.replaceChildren(
      ...data.lingue.map((l) => {
        const p = l.pacchetto;
        const stato = p
          ? [p.ufficiale ? t('lingue-ufficiale') : t('lingue-non-ufficiale'), t('lingue-versione', { versione: p.versione }), t('lingue-completezza', { percento: p.completezza })].join(' · ')
          : t('lingue-incorporata');
        const azioni = [];
        if (p && gestione) {
          const b = el('button', { type: 'button', class: 'btn-small', 'data-lingua-togli': l.tag }, t('lingue-togli'));
          b.addEventListener('click', async () => {
            b.disabled = true;
            try {
              await api('DELETE', `/api/lingue/${encodeURIComponent(l.tag)}`);
              aggiorna();
            } catch (err) {
              b.disabled = false;
              toast(err.message, 'error');
            }
          });
          azioni.push(b);
        }
        return el(
          'li',
          { 'data-lingua': l.tag },
          el('span', { class: 'lingue-nome', lang: l.tag, dir: l.direzione }, l.nome, el('small', {}, ` ${l.tag}`)),
          el('span', { class: 'lingue-stato' }, stato),
          el('span', { class: 'dict-actions' }, ...azioni),
          p && p.avvisi && p.avvisi.length ? el('ul', { class: 'lingue-avvisi' }, ...p.avvisi.map((a) => el('li', {}, a))) : null,
        );
      }),
    );
    guasti.replaceChildren(
      ...(data.guasti && data.guasti.length
        ? [el('h3', {}, t('lingue-guasti-titolo')), el('ul', { class: 'lingue-avvisi' }, ...data.guasti.map((g) => el('li', {}, el('code', {}, g.file), `: ${g.errore}`)))]
        : []),
    );
  };
  render();

  const scelta = el('input', { type: 'file', accept: '.json,.zip,application/json,application/zip', hidden: true, 'data-lingue-file': '' });
  const installa = el('button', { type: 'button', class: 'btn-primary', 'data-lingue-installa': '' }, t('lingue-installa-file'));
  installa.addEventListener('click', () => scelta.click());
  scelta.addEventListener('change', async () => {
    const file = scelta.files[0];
    scelta.value = '';
    if (!file) return;
    area.replaceChildren();
    try {
      const esito = await invia(file, false);
      if (esito.anteprima) {
        area.replaceChildren(
          conferma(esito.anteprima, {
            onSi: async () => {
              try {
                await invia(file, true);
                aggiorna();
              } catch (err) {
                area.replaceChildren();
                toast(err.message, 'error');
              }
            },
            onNo: () => area.replaceChildren(),
          }),
        );
        return;
      }
      aggiorna();
    } catch (err) {
      toast(err.message, 'error');
    }
  });

  // Il pacchetto base per tradurre: lo vede anche chi non può installare.
  const base = el('button', { type: 'button', 'data-lingue-base': '' }, t('lingue-base-scarica'));
  base.addEventListener('click', async () => {
    base.disabled = true;
    try {
      const resp = await fetch('/api/lingue/base.zip', { credentials: 'same-origin' });
      if (!resp.ok) {
        const dati = await resp.json().catch(() => ({}));
        throw new Error(dati.message || t('w-errore', { status: resp.status }));
      }
      const nome = /filename="([^"]+)"/.exec(resp.headers.get('Content-Disposition') || '');
      const res = await saveFile(await resp.blob(), nome ? nome[1] : 'scrivistorie-lingua-base.zip');
      if (res) toast(`${t('lingue-base-salvato')}: ${res.name}`);
    } catch (err) {
      toast(err.message, 'error');
    } finally {
      base.disabled = false;
    }
  });

  const d = el(
    'dialog',
    { class: 'dialog lingue-dialog' },
    el(
      'form',
      { method: 'dialog' },
      el('h2', {}, t('lingue-titolo')),
      el('p', { class: 'muted' }, t('lingue-intro')),
      list,
      guasti,
      area,
      catalogo,
      el('div', { class: 'dialog-buttons' }, scelta, base, gestione ? installa : null, el('button', { type: 'submit' }, t('spell-close'))),
    ),
  );
  d.addEventListener('close', () => d.remove());
  document.body.append(d);
  d.showModal();
  if (gestione && data.catalogo) caricaCatalogo();
}
