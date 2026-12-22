//! The dialogue: messages, runs (the responses), tool use, costs.
//!
//! On disk a dialogue is a sequence of [`Riga`] rows, one per line of a JSONL file: each has
//! a growing `seq` number and a [`Record`]. The dialogue state ([`Dialogo`]) is rebuilt by
//! applying the rows in order. The WebSocket events ([`EventoAi`]) share the numbering: the
//! chunks of the response in progress (not saved) and the saved records. A client that sees a
//! gap in the numbering reloads the dialogue from the server.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::codec::{Registro, VoceRegistro};
use crate::motore::{Evento, MotivoFine, Uso};

/// Who is speaking in a message of the thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ruolo {
    /// A message from the user.
    Utente,
    /// A message from the assistant (the AI).
    Assistente,
}

/// An element of the context sent with a message (the "tokens" of the panel).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Gettone {
    /// An object, in full.
    Oggetto { id: Uuid },
    /// A selection: the selected blocks of an object (and the selected text, when it is a
    /// part of a block).
    Selezione {
        oggetto: Uuid,
        blocchi: Vec<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        testo: Option<String>,
    },
    /// The children of an object.
    Figli { id: Uuid },
    /// The elements linked to an object.
    Collegati { id: Uuid },
}

/// A message of the thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Messaggio {
    /// The message's own id.
    pub id: Uuid,
    /// Who said it (user or assistant).
    pub ruolo: Ruolo,
    /// The text of the message.
    pub testo: String,
    /// When it was written, RFC 3339.
    pub il: String,
    /// The context sent with the user's message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contesto: Vec<Gettone>,
    /// The response it belongs to (assistant messages).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Uuid>,
    /// What the model really received: the text plus the context read at send time. So the
    /// following messages repeat exactly the same history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_il_modello: Option<String>,
    /// The id the client gave the send: a second send with the same id is not repeated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub richiesta: Option<String>,
    /// What the user allowed the AI to do with this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azioni: Option<Azioni>,
}

/// What the AI may do besides answering: comment on the text, propose changes, read other
/// documents. It is chosen each time in the dialogue window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Azioni {
    /// May write comments on the text.
    #[serde(default)]
    pub commenti: bool,
    /// May propose changes to the text.
    #[serde(default)]
    pub modifiche: bool,
    /// Which other documents it may read by itself (phase 11.2).
    #[serde(default)]
    pub lettura: AmbitoLettura,
    /// May assign tags and categories to objects (immediately, with "Undo" in the dialogue).
    #[serde(default)]
    pub etichette: bool,
}

/// How far the AI may read with its tools, beyond the texts given in the message (always
/// with the permissions of whoever uses the AI). Each scope includes the narrower ones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbitoLettura {
    /// Only the texts of the message.
    #[default]
    Nessuno,
    /// The documents linked to those of the message (relations and references, both ways).
    Collegati,
    /// Also those with the same parent (and the children of the message's documents).
    Genitore,
    /// All the documents of the dialogue's space.
    Spazio,
    /// The documents of every space.
    Tutti,
}

/// Comments or suggestions created by a response on an object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Contributo {
    /// The response that created the contributions.
    pub run: Uuid,
    /// "commenti", "proposte", "applicate" (quick actions with «Applica subito»), "creati"
    /// (child documents created by a quick action: `ids` are the documents) or "etichette".
    pub genere: String,
    /// The object the contributions refer to.
    pub oggetto: Uuid,
    /// A short title for the group, when there is one.
    #[serde(default)]
    pub titolo: String,
    /// The ids of the comments (or of the proposal-comments).
    pub ids: Vec<Uuid>,
    /// The short ids of the touched blocks, to show them.
    #[serde(default)]
    pub blocchi: Vec<String>,
    /// Genre "etichette": the tags and categories added or removed (to show and undo them).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub etichette: Vec<Etichetta>,
}

/// A tag or category changed by the AI on an object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Etichetta {
    /// `true`: added; `false`: removed.
    pub aggiunta: bool,
    /// The tag name, when it is a tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// The category id, when it is a category.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categoria: Option<Uuid>,
    /// How to show it: the tag or the category path.
    pub nome: String,
}

/// The state of a response.
///
/// `in_coda → in_corso → (in_arresto) → finito | errore | fermato`; `interrotto` for the
/// responses in progress when the server stopped: they do not resume on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatoRun {
    /// Accepted and saved, but the engine has not started yet.
    InCoda,
    /// The engine is working on it.
    InCorso,
    /// Asked to stop; the engine is stopping.
    InArresto,
    /// Completed normally.
    Finito,
    /// Failed.
    Errore,
    /// Stopped by the user.
    Fermato,
    /// Interrupted when the server stopped: never resumes on its own.
    Interrotto,
}

impl StatoRun {
    /// Whether the run is still alive (no outcome yet).
    pub fn attivo(self) -> bool {
        matches!(self, StatoRun::InCoda | StatoRun::InCorso | StatoRun::InArresto)
    }

    /// Whether the transition from `self` to `a` is allowed.
    pub fn puo_passare(self, a: StatoRun) -> bool {
        use StatoRun::*;
        matches!(
            (self, a),
            (InCoda, InCorso | Fermato | Errore | Interrotto)
                | (InCorso, InArresto | Finito | Errore | Fermato | Interrotto)
                | (InArresto, Fermato | Finito | Errore | Interrotto)
        )
    }
}

/// A response of the AI (with its rounds of tools).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// The run's own id.
    pub id: Uuid,
    /// Its current state (see [`StatoRun`]).
    pub stato: StatoRun,
    /// When it started, RFC 3339.
    pub iniziato: String,
    /// When it reached its final state, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finito: Option<String>,
    /// Why it ended, when there is a reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motivo: Option<MotivoFine>,
    /// The error message, when it ended in error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub errore: Option<String>,
    /// The token usage and cost, summed over the tool rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uso: Option<Uso>,
}

/// The engine of a dialogue: which provider or agent id, model and provider are used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoMotore {
    /// The id of the provider or agent in the configuration.
    pub motore: String,
    /// The model to use, when the engine has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modello: Option<String>,
    /// The provider chosen for the model, when the service has several (OpenRouter: the slug
    /// of `provider.only`, e.g. `deepinfra/turbo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// A tool used in a response, as it appears in the thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsoStrumento {
    /// The response that used the tool.
    pub run: Uuid,
    /// The tool call's id, for the model's references.
    pub id: String,
    /// The tool's name (e.g. `commenta`).
    pub nome: String,
    /// A line summarizing what the tool did.
    pub riassunto: String,
    /// Whether the tool call failed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub errore: bool,
}

/// One saved entry of the dialogue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Record {
    /// The first row: who, where, and with what engine.
    Creato {
        id: Uuid,
        spazio: Uuid,
        utente: Uuid,
        titolo: String,
        motore: InfoMotore,
    },
    /// The dialogue's title changed.
    Titolo {
        titolo: String,
    },
    /// Engine or model changed (only before the first message, for the agents).
    Motore {
        motore: InfoMotore,
    },
    /// A message of the thread (assistant messages reference the run).
    Messaggio {
        messaggio: Messaggio,
    },
    /// A state change of a response.
    Run {
        run: Uuid,
        stato: StatoRun,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        motivo: Option<MotivoFine>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        errore: Option<String>,
    },
    /// A tool used during a response.
    Strumento {
        uso: UsoStrumento,
    },
    /// Token usage and cost of a response.
    Uso {
        run: Uuid,
        uso: Uso,
    },
    /// Suggestions created by the response (the ids of the proposal-comments).
    Proposte {
        run: Uuid,
        oggetto: Uuid,
        ids: Vec<Uuid>,
    },
    /// Comments or suggestions the AI created with its tools (phase 11.3).
    Contributo {
        contributo: Contributo,
    },
    /// New entries of the short-id registry (the model's readings).
    Registro {
        voci: Vec<VoceRegistro>,
    },
    /// The session of an ACP agent, to resume on the next message (phase 11.6).
    SessioneAgente {
        motore: String,
        id: String,
    },
}

/// A row of the dialogue file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Riga {
    /// The growing sequence number of the row.
    pub seq: u64,
    /// When the row was written, RFC 3339.
    pub il: String,
    /// The record itself, flattened into the same JSON object on the wire.
    #[serde(flatten)]
    pub record: Record,
}

/// The state of a dialogue, rebuilt from its rows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Dialogo {
    /// The dialogue's id.
    pub id: Uuid,
    /// The space the dialogue lives in.
    pub spazio: Uuid,
    /// Who opened it: dialogues are private.
    pub utente: Uuid,
    /// The dialogue's title, shown in the list.
    pub titolo: String,
    /// The engine (and model) used for the responses.
    pub motore: InfoMotore,
    /// When the dialogue was created, RFC 3339.
    pub creato: String,
    /// When the last row was written, RFC 3339.
    pub aggiornato: String,
    /// The messages of the thread, in order.
    pub messaggi: Vec<Messaggio>,
    /// The responses, in order.
    pub runs: Vec<Run>,
    /// The tools used by the responses, in order.
    pub strumenti: Vec<UsoStrumento>,
    /// The change proposals created: (run, object, ids of the proposal-comments).
    pub proposte: Vec<(Uuid, Uuid, Vec<Uuid>)>,
    /// Comments and suggestions created by the responses.
    pub contributi: Vec<Contributo>,
    /// Last sequence number used.
    pub seq: u64,
    /// The agent session that can be resumed: (engine, id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sessione_agente: Option<(String, String)>,
    /// The registry of short ids, accumulated while the dialogue is read (not serialized).
    #[serde(skip)]
    pub registro: Registro,
}

impl Dialogo {
    /// The dialogue from its first row (a `Creato` record), or `None` when `r` is not a
    /// `Creato` row. The message, run, tool and other collections start empty.
    pub fn da_prima_riga(r: &Riga) -> Option<Dialogo> {
        let Record::Creato { id, spazio, utente, titolo, motore } = &r.record else { return None };
        Some(Dialogo {
            id: *id,
            spazio: *spazio,
            utente: *utente,
            titolo: titolo.clone(),
            motore: motore.clone(),
            creato: r.il.clone(),
            aggiornato: r.il.clone(),
            messaggi: Vec::new(),
            runs: Vec::new(),
            strumenti: Vec::new(),
            proposte: Vec::new(),
            contributi: Vec::new(),
            sessione_agente: None,
            seq: r.seq,
            registro: Registro::default(),
        })
    }

    /// Applies a row that follows the first one, updating the state (title, engine, messages,
    /// runs, tools, …), advancing `seq` and `aggiornato`. A stray `Creato` row is ignored.
    pub fn applica(&mut self, r: &Riga) {
        self.seq = self.seq.max(r.seq);
        self.aggiornato = r.il.clone();
        match &r.record {
            Record::Creato { .. } => {}
            Record::Titolo { titolo } => self.titolo = titolo.clone(),
            Record::Motore { motore } => self.motore = motore.clone(),
            Record::Messaggio { messaggio } => self.messaggi.push(messaggio.clone()),
            Record::Run { run, stato, motivo, errore } => match self.runs.iter_mut().find(|x| x.id == *run) {
                Some(x) => {
                    x.stato = *stato;
                    if !stato.attivo() {
                        x.finito = Some(r.il.clone());
                    }
                    if motivo.is_some() {
                        x.motivo = motivo.clone();
                    }
                    if errore.is_some() {
                        x.errore = errore.clone();
                    }
                }
                None => self.runs.push(Run {
                    id: *run,
                    stato: *stato,
                    iniziato: r.il.clone(),
                    finito: None,
                    motivo: motivo.clone(),
                    errore: errore.clone(),
                    uso: None,
                }),
            },
            Record::Strumento { uso } => self.strumenti.push(uso.clone()),
            Record::Uso { run, uso } => {
                if let Some(x) = self.runs.iter_mut().find(|x| x.id == *run) {
                    x.uso = Some(match &x.uso {
                        Some(u) => u.somma(uso),
                        None => uso.clone(),
                    });
                }
            }
            Record::Proposte { run, oggetto, ids } => self.proposte.push((*run, *oggetto, ids.clone())),
            Record::Contributo { contributo } => self.contributi.push(contributo.clone()),
            Record::Registro { voci } => voci.iter().for_each(|v| self.registro.aggiungi(v.clone())),
            Record::SessioneAgente { motore, id } => {
                self.sessione_agente = Some((motore.clone(), id.clone()))
            }
        }
    }

    /// The most recent still-active run (queued, running or stopping), if any.
    pub fn run_attivo(&self) -> Option<&Run> {
        self.runs.iter().rev().find(|r| r.stato.attivo())
    }

    /// The history as sent to the model: user messages use `per_il_modello` (what the model
    /// really received) when there is one, assistant messages their own text, in order.
    pub fn messaggi_modello(&self) -> Vec<crate::motore::MessaggioModello> {
        self.messaggi
            .iter()
            .map(|m| crate::motore::MessaggioModello {
                ruolo: m.ruolo,
                testo: match m.ruolo {
                    Ruolo::Utente => m.per_il_modello.clone().unwrap_or_else(|| m.testo.clone()),
                    Ruolo::Assistente => m.testo.clone(),
                },
            })
            .collect()
    }

    /// The dialogue's total token usage and cost, summing every run's usage.
    pub fn uso_totale(&self) -> Uso {
        self.runs.iter().filter_map(|r| r.uso.as_ref()).fold(Uso::default(), |a, u| a.somma(u))
    }
}

/// An event of the dialogue on the WebSocket.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EventoAi {
    /// Who it goes to: dialogues are private.
    #[serde(skip)]
    pub utente: Uuid,
    /// The space the dialogue is in.
    pub spazio: Uuid,
    /// The dialogue it refers to.
    pub dialogo: Uuid,
    /// The sequence number, shared with the saved rows.
    pub seq: u64,
    /// The event's body (a chunk or a saved row), flattened into the same JSON object.
    #[serde(flatten)]
    pub corpo: CorpoEvento,
}

/// The body of an AI event, tagged by its `genere` (type).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "genere", rename_all = "snake_case")]
pub enum CorpoEvento {
    /// A chunk of the response in progress (not saved: the response is saved at the end).
    Pezzo { run: Uuid, evento: Evento },
    /// A saved row.
    Riga { riga: Riga },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Allowed state transitions: queued → running → (stopping) → finished/error/stopped,
    /// and interrupted runs never restart on their own.
    #[test]
    fn passaggi_di_stato() {
        use StatoRun::*;
        assert!(InCoda.puo_passare(InCorso));
        assert!(InCorso.puo_passare(InArresto));
        assert!(InArresto.puo_passare(Fermato));
        assert!(!Finito.puo_passare(InCorso), "un esito è definitivo");
        assert!(!Interrotto.puo_passare(InCorso), "una risposta interrotta non riparte da sola");
        assert!(!InCorso.puo_passare(InCoda));
    }

    /// A dialogue line serializes to the tagged JSON format and round-trips.
    #[test]
    fn riga_in_json() {
        let r = Riga {
            seq: 3,
            il: "2026-11-10T18:00:00Z".into(),
            record: Record::Titolo { titolo: "Capitolo 2".into() },
        };
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(s, r#"{"seq":3,"il":"2026-11-10T18:00:00Z","tipo":"titolo","titolo":"Capitolo 2"}"#);
        assert_eq!(serde_json::from_str::<Riga>(&s).unwrap(), r);
    }
}
