//! A response, from start to finish: the engine works, the events reach the client with their
//! number, and at the end the assistant message, the usage and the state are saved.
//!
//! - The mid-text is kept in memory ([`Parziali`]): a client that reconnects or reloads the
//!   dialogue sees it; it is saved as a message only at the end.
//! - Stop, error, limit: the text received so far is still saved, with the right state.
//!   Nothing repeats on its own.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::archivio::Archivio;
use crate::dialogo::{CorpoEvento, EventoAi, Messaggio, Record, Riga, Ruolo, StatoRun, UsoStrumento};
use crate::motore::{Esecutore, Evento, MotivoFine, Motore, Richiesta, StatoStrumento};
use crate::{adesso, Result};

/// The text of the responses in progress, per dialogue id.
pub type Parziali = Arc<Mutex<HashMap<Uuid, String>>>;

/// Where the events go (the WebSocket): a sendable, sync closure over each [`EventoAi`].
pub type Emetti = Arc<dyn Fn(EventoAi) + Send + Sync>;

/// Everything a response needs: the archive to save to, who and where, the run id, where to
/// emit events and the shared partial-text map.
pub struct Contesto {
    /// The archive holding the dialogue (the sequence of rows).
    pub archivio: Arc<Archivio>,
    /// The user the dialogue belongs to.
    pub utente: Uuid,
    /// The space the dialogue lives in.
    pub spazio: Uuid,
    /// The dialogue id.
    pub dialogo: Uuid,
    /// The run (response) being executed.
    pub run: Uuid,
    /// Where the events go (the WebSocket).
    pub emetti: Emetti,
    /// The shared partial texts, for reconnecting clients.
    pub parziali: Parziali,
}

impl Contesto {
    /// Emits a saved row to the client, stamped with the dialogue's ids.
    fn riga(&self, riga: Riga) {
        (self.emetti)(EventoAi {
            utente: self.utente,
            spazio: self.spazio,
            dialogo: self.dialogo,
            seq: riga.seq,
            corpo: CorpoEvento::Riga { riga },
        });
    }

    /// Appends `record` to the dialogue in the archive and emits the resulting (numbered) row
    /// to the client. Returns the archive's error when the save fails.
    pub fn salva(&self, record: Record) -> Result<()> {
        let riga = self.archivio.aggiungi(self.dialogo, record)?;
        self.riga(riga);
        Ok(())
    }

    /// Emits a chunk of the running response with the next sequence number, when the archive
    /// can provide one (a numbering gap tells the client to reload the dialogue).
    fn pezzo(&self, evento: Evento) {
        if let Ok(seq) = self.archivio.prossimo_seq(self.dialogo) {
            (self.emetti)(EventoAi {
                utente: self.utente,
                spazio: self.spazio,
                dialogo: self.dialogo,
                seq,
                corpo: CorpoEvento::Pezzo { run: self.run, evento },
            });
        }
    }
}

/// Runs the response `ctx.run` (already queued) to completion: every record is saved and every
/// event forwarded. On any error the failure is logged (the response is then lost). Always
/// clears the partial text for the dialogue, so nothing stale stays in memory.
pub async fn esegui(
    ctx: Contesto,
    motore: Arc<dyn Motore>,
    richiesta: Richiesta,
    esecutore: Arc<dyn Esecutore>,
    stop: CancellationToken,
) {
    if let Err(e) = esegui_dentro(&ctx, motore, richiesta, esecutore, stop).await {
        tracing::warn!(dialogo = %ctx.dialogo, "risposta non salvata: {e}");
    }
    ctx.parziali.lock().unwrap().remove(&ctx.dialogo);
}

/// Runs one response from start to finish: forwards the engine events to the client
/// (including the streamed text, kept in [`Parziali`]), then saves the assistant message, the
/// usage and the run state — also when the run is stopped, errors out or hits a limit; the
/// text received so far is saved nonetheless. Nothing is retried: a request that may have
/// reached the engine is never sent again. Records the call in the usage log and stores an
/// agent session when the engine announces one.
async fn esegui_dentro(
    ctx: &Contesto,
    motore: Arc<dyn Motore>,
    richiesta: Richiesta,
    esecutore: Arc<dyn Esecutore>,
    stop: CancellationToken,
) -> Result<()> {
    let run = ctx.run;
    if stop.is_cancelled() {
        // Fermata prima di cominciare.
        return ctx.salva(Record::Run {
            run,
            stato: StatoRun::Fermato,
            motivo: Some(MotivoFine::Fermata),
            errore: None,
        });
    }
    ctx.salva(Record::Run { run, stato: StatoRun::InCorso, motivo: None, errore: None })?;
    ctx.parziali.lock().unwrap().insert(ctx.dialogo, String::new());
    let (tx, mut rx) = mpsc::channel::<Evento>(256);
    let lavoro = async { motore.invia(richiesta, esecutore, tx, stop.clone()).await };
    let inoltro = async {
        while let Some(ev) = rx.recv().await {
            match &ev {
                Evento::Testo { testo } => {
                    if let Some(p) = ctx.parziali.lock().unwrap().get_mut(&ctx.dialogo) {
                        p.push_str(testo);
                    }
                }
                Evento::Sessione { id } => {
                    let motore = ctx
                        .archivio
                        .leggi(ctx.utente, ctx.dialogo)
                        .map(|d| d.motore.motore)
                        .unwrap_or_default();
                    if let Err(e) = ctx.salva(Record::SessioneAgente { motore, id: id.clone() }) {
                        tracing::warn!("sessione dell'agente non salvata: {e}");
                    }
                    continue;
                }
                Evento::Strumento { id, nome, stato } => {
                    let fine = match stato {
                        StatoStrumento::Avviato => None,
                        StatoStrumento::Riuscito { riassunto } => Some((riassunto.clone(), false)),
                        StatoStrumento::Fallito { errore } => Some((errore.clone(), true)),
                    };
                    if let Some((riassunto, errore)) = fine {
                        let uso = UsoStrumento { run, id: id.clone(), nome: nome.clone(), riassunto, errore };
                        if let Err(e) = ctx.salva(Record::Strumento { uso }) {
                            tracing::warn!("strumento non salvato: {e}");
                        }
                        continue;
                    }
                }
                _ => {}
            }
            ctx.pezzo(ev);
        }
    };
    let (esito, ()) = tokio::join!(lavoro, inoltro);
    let parziale = ctx.parziali.lock().unwrap().get(&ctx.dialogo).cloned().unwrap_or_default();
    let (testo, uso, stato, motivo, errore) = match esito {
        Ok(e) => {
            let stato = if e.motivo == MotivoFine::Fermata { StatoRun::Fermato } else { StatoRun::Finito };
            let testo = if e.testo.is_empty() { parziale } else { e.testo };
            (testo, e.uso, stato, Some(e.motivo), None)
        }
        Err(e) => (parziale, None, StatoRun::Errore, None, Some(e.to_string())),
    };
    if !testo.trim().is_empty() {
        ctx.salva(Record::Messaggio {
            messaggio: Messaggio {
                id: cs_model::new_id(),
                ruolo: Ruolo::Assistente,
                testo,
                il: adesso(),
                contesto: vec![],
                run: Some(run),
                per_il_modello: None,
                richiesta: None,
                azioni: None,
            },
        })?;
    }
    if let Some(uso) = &uso {
        ctx.salva(Record::Uso { run, uso: uso.clone() })?;
    }
    // Nel registro delle chiamate, per i consumi e i limiti di spesa.
    if let Ok(d) = ctx.archivio.leggi(ctx.utente, ctx.dialogo) {
        let c = crate::archivio::Chiamata {
            il: adesso(),
            utente: ctx.utente,
            spazio: ctx.spazio,
            dialogo: ctx.dialogo,
            run,
            motore: d.motore.motore.clone(),
            modello: d.motore.modello.clone(),
            stato,
            token_in: uso.as_ref().and_then(|u| u.token_in),
            token_out: uso.as_ref().and_then(|u| u.token_out),
            costo: uso.as_ref().and_then(|u| u.costo.as_ref()).map(|c| c.valore),
            valuta: uso.as_ref().and_then(|u| u.costo.as_ref()).map(|c| c.valuta.clone()),
        };
        if let Err(e) = ctx.archivio.registra_chiamata(&c) {
            tracing::warn!("chiamata non registrata: {e}");
        }
    }
    ctx.salva(Record::Run { run, stato, motivo, errore })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogo::InfoMotore;
    use crate::motore::{Capacita, ErroreMotore, Esito, Limiti, NessunoStrumento, Uso};
    use async_trait::async_trait;

    /// A fake engine: sends the given text chunks and a tool event, then either finishes,
    /// errors, or waits for the stop token.
    struct Finto {
        pezzi: Vec<&'static str>,
        errore: bool,
        aspetta_stop: bool,
    }

    #[async_trait]
    impl Motore for Finto {
        /// Reports the fake engine's capabilities.
        fn capacita(&self) -> Capacita {
            Capacita::default()
        }

        /// Sends the configured text chunks and a tool event, then finishes, errors,
        /// or waits for the stop token.
        async fn invia(
            &self,
            _: Richiesta,
            _: Arc<dyn Esecutore>,
            out: mpsc::Sender<Evento>,
            stop: CancellationToken,
        ) -> std::result::Result<Esito, ErroreMotore> {
            let mut testo = String::new();
            for p in &self.pezzi {
                testo.push_str(p);
                out.send(Evento::Testo { testo: p.to_string() }).await.unwrap();
            }
            out.send(Evento::Strumento {
                id: "c1".into(),
                nome: "cerca".into(),
                stato: StatoStrumento::Avviato,
            })
            .await
            .unwrap();
            out.send(Evento::Strumento {
                id: "c1".into(),
                nome: "cerca".into(),
                stato: StatoStrumento::Riuscito { riassunto: "ha cercato «neve»".into() },
            })
            .await
            .unwrap();
            if self.aspetta_stop {
                stop.cancelled().await;
                return Ok(Esito { testo, motivo: MotivoFine::Fermata, uso: None });
            }
            if self.errore {
                return Err(ErroreMotore::Rete("caduta".into()));
            }
            Ok(Esito {
                testo,
                motivo: MotivoFine::Completata,
                uso: Some(Uso { token_in: Some(3), token_out: Some(2), costo: None }),
            })
        }
    }

    /// A minimal request with default limits, no model, no tools and an empty system prompt,
    /// for the tests.
    fn richiesta() -> Richiesta {
        Richiesta {
            modello: None,
            provider: None,
            sistema: String::new(),
            messaggi: vec![],
            strumenti: vec![],
            limiti: Limiti::default(),
        }
    }

    type Preparato = (Arc<Archivio>, Uuid, Uuid, Uuid, Arc<Mutex<Vec<EventoAi>>>, Emetti);

    /// Opens a temporary archive, creates a dialogue (with a fresh space and user) and
    /// returns the archive, ids and event collector used by the tests.
    fn prepara(dir: &std::path::Path) -> Preparato {
        let a = Arc::new(Archivio::apri(dir).unwrap());
        let (sp, u) = (cs_model::new_id(), cs_model::new_id());
        let d = a
            .crea(sp, u, "Prova", InfoMotore { motore: "finto".into(), modello: None, provider: None })
            .unwrap()
            .id;
        let eventi = Arc::new(Mutex::new(Vec::new()));
        let e2 = Arc::clone(&eventi);
        let emetti: Emetti = Arc::new(move |e| e2.lock().unwrap().push(e));
        (a, sp, u, d, eventi, emetti)
    }

    /// A completed run saves the assistant message, usage and run state, and emits
    /// numbered events without gaps.
    #[tokio::test]
    async fn risposta_salvata_con_eventi_numerati() {
        let dir = tempfile::tempdir().unwrap();
        let (a, sp, u, d, eventi, emetti) = prepara(dir.path());
        let (run, _) = a.inizia_run(d).unwrap();
        let parziali = Parziali::default();
        let ctx = Contesto {
            archivio: Arc::clone(&a),
            utente: u,
            spazio: sp,
            dialogo: d,
            run,
            emetti,
            parziali: parziali.clone(),
        };
        let m = Arc::new(Finto { pezzi: vec!["Anna ", "entrò."], errore: false, aspetta_stop: false });
        esegui(ctx, m, richiesta(), Arc::new(NessunoStrumento), CancellationToken::new()).await;
        let dlg = a.leggi(u, d).unwrap();
        assert_eq!(dlg.messaggi[0].testo, "Anna entrò.");
        assert_eq!(dlg.runs[0].stato, StatoRun::Finito);
        assert_eq!(dlg.runs[0].uso.as_ref().unwrap().token_in, Some(3));
        assert_eq!(dlg.strumenti[0].riassunto, "ha cercato «neve»");
        assert!(parziali.lock().unwrap().is_empty());
        // Numeri crescenti senza buchi, dal primo all'ultimo.
        let seq: Vec<u64> = eventi.lock().unwrap().iter().map(|e| e.seq).collect();
        assert!(seq.windows(2).all(|w| w[1] == w[0] + 1), "{seq:?}");
        assert_eq!(*seq.last().unwrap(), dlg.seq);
        // Nel registro delle chiamate.
        let c = a.chiamate(u, Some(sp));
        assert_eq!((c.len(), c[0].token_in, c[0].motore.as_str()), (1, Some(3), "finto"));
        assert!(a.chiamate(cs_model::new_id(), None).is_empty(), "privato");
    }

    /// An engine error or a stop still saves the text received so far, with the
    /// appropriate run state.
    #[tokio::test]
    async fn errore_e_fermata_salvano_il_testo_arrivato() {
        let dir = tempfile::tempdir().unwrap();
        let (a, sp, u, d, _eventi, emetti) = prepara(dir.path());
        let ctx = |run| Contesto {
            archivio: Arc::clone(&a),
            utente: u,
            spazio: sp,
            dialogo: d,
            run,
            emetti: Arc::clone(&emetti),
            parziali: Parziali::default(),
        };
        let (run, _) = a.inizia_run(d).unwrap();
        let m = Arc::new(Finto { pezzi: vec!["Mezza "], errore: true, aspetta_stop: false });
        esegui(ctx(run), m, richiesta(), Arc::new(NessunoStrumento), CancellationToken::new()).await;
        let dlg = a.leggi(u, d).unwrap();
        assert_eq!(dlg.runs[0].stato, StatoRun::Errore);
        assert!(dlg.runs[0].errore.as_ref().unwrap().contains("caduta"));
        assert_eq!(dlg.messaggi[0].testo, "Mezza ");

        let (run, _) = a.inizia_run(d).unwrap();
        let stop = CancellationToken::new();
        let m = Arc::new(Finto { pezzi: vec!["Pri"], errore: false, aspetta_stop: true });
        let s2 = stop.clone();
        let a2 = Arc::clone(&a);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            a2.aggiungi(d, Record::Run { run, stato: StatoRun::InArresto, motivo: None, errore: None })
                .unwrap();
            s2.cancel();
        });
        esegui(ctx(run), m, richiesta(), Arc::new(NessunoStrumento), stop).await;
        let dlg = a.leggi(u, d).unwrap();
        assert_eq!(dlg.runs[1].stato, StatoRun::Fermato);
        assert_eq!(dlg.messaggi.last().unwrap().testo, "Pri");
        assert!(dlg.run_attivo().is_none());
    }
}
