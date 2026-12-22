//! The [`Motore`] trait: what sits behind a dialogue, an API model or a CLI agent.
//!
//! An engine receives a [`Richiesta`] (system prompt, messages, tools, limits), sends the
//! [`Evento`]s of the response as they arrive and returns an [`Esito`]. Scrivistorie's tools
//! are executed by an [`Esecutore`] given by the caller, with the permissions of whoever
//! started the dialogue: the engine never chooses a user or a space.
//!
//! Cancellation goes through a `CancellationToken`: the engine must stop reading the
//! response, not start further tool rounds and return [`MotivoFine::Fermata`]. It never
//! repeats on its own a request that might have already arrived (see docs/ai-piano.md).

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::dialogo::Ruolo;

/// A piece of the response, as it arrives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Evento {
    /// A piece of the response text.
    Testo { testo: String },
    /// A piece of the reasoning, when the engine shows it.
    Pensiero { testo: String },
    /// The model uses a tool.
    Strumento { id: String, nome: String, stato: StatoStrumento },
    /// Token and cost, when the engine gives them (also mid-way, for the tool rounds).
    Uso { uso: Uso },
    /// An agent has opened a session that can be resumed (`session/load`).
    Sessione { id: String },
}

/// The state of a tool call, as reported to the client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "esito", rename_all = "snake_case")]
pub enum StatoStrumento {
    /// The tool call started.
    Avviato,
    /// It succeeded, with a summary line for the thread.
    Riuscito { riassunto: String },
    /// It failed, with the error message.
    Fallito { errore: String },
}

/// Tokens and cost. What the engine does not give stays `None`: never zero in place of
/// "unknown".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Uso {
    /// The input tokens, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_in: Option<u64>,
    /// The output tokens, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_out: Option<u64>,
    /// The cost, when the engine reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub costo: Option<Costo>,
}

impl Uso {
    /// Sums two usages (the tool rounds of one answer). Unknown values keep the sum partial
    /// (marked on the cost), never replaced by zero; a count known on only one side stays as
    /// known. Costs in different currencies are not added: the first one stays, partial.
    pub fn somma(&self, altro: &Uso) -> Uso {
        /// Adds two optional counts, keeping whichever is known when only one is.
        fn add(a: Option<u64>, b: Option<u64>) -> Option<u64> {
            match (a, b) {
                (Some(a), Some(b)) => Some(a + b),
                (a, b) => a.or(b),
            }
        }
        let costo = match (&self.costo, &altro.costo) {
            (Some(a), Some(b)) if a.valuta == b.valuta => Some(Costo {
                valore: a.valore + b.valore,
                valuta: a.valuta.clone(),
                parziale: a.parziale || b.parziale,
            }),
            (Some(c), None) | (None, Some(c)) => Some(Costo { parziale: true, ..c.clone() }),
            (Some(a), Some(_)) => Some(Costo { parziale: true, ..a.clone() }),
            (None, None) => None,
        };
        Uso {
            token_in: add(self.token_in, altro.token_in),
            token_out: add(self.token_out, altro.token_out),
            costo,
        }
    }
}

/// A cost, in the currency the provider gives it (OpenRouter: USD).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Costo {
    /// The amount.
    pub valore: f64,
    /// The currency code, e.g. "USD".
    pub valuta: String,
    /// A part of the cost is unknown (e.g. a response stopped half-way).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub parziale: bool,
}

/// Limits of a response. Configured in `[ai.limiti]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limiti {
    /// Tool rounds at most in one response.
    pub giri: u32,
    /// Maximum duration of a response, in seconds.
    pub secondi: u64,
    /// Maximum response tokens per call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_uscita: Option<u32>,
    /// Maximum spend per response, in the provider's currency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spesa: Option<f64>,
    /// Maximum spend per dialogue: beyond it, no next message is sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spesa_dialogo: Option<f64>,
    /// Maximum daily spend (UTC), across all spaces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spesa_giorno: Option<f64>,
}

/// Default limits for a response.
impl Default for Limiti {
    /// 8 tool rounds and 300 seconds per answer, no spending caps.
    fn default() -> Self {
        Limiti {
            giri: 8,
            secondi: 300,
            token_uscita: None,
            spesa: None,
            spesa_dialogo: None,
            spesa_giorno: None,
        }
    }
}

impl Limiti {
    /// Whether these limits are exactly the defaults (used to leave `[ai.limiti]` out on save).
    pub fn is_default(&self) -> bool {
        *self == Limiti::default()
    }
}

/// What an engine can do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Capacita {
    /// Uses Scrivistorie's tools (otherwise changes arrive in a fixed format).
    pub strumenti: bool,
    /// Shows the reasoning.
    pub ragionamento: bool,
    /// Resumes a session after a restart (agents with `session/load`).
    pub ripresa: bool,
    /// Has its own session (the agents): engine and model cannot change after the first
    /// message.
    pub sessione_propria: bool,
}

/// The description of a tool for the model.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefStrumento {
    /// The tool's name (e.g. `commenta`).
    pub nome: String,
    /// A description of what it does, for the model.
    pub descrizione: String,
    /// The arguments, in JSON Schema.
    pub schema: Value,
}

/// A message as the model sees it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MessaggioModello {
    /// Who says it.
    pub ruolo: Ruolo,
    /// The text of the message.
    pub testo: String,
}

/// A request to an engine: everything needed for one response.
#[derive(Debug, Clone)]
pub struct Richiesta {
    /// The model, when the engine has more than one; otherwise the default.
    pub modello: Option<String>,
    /// The only provider allowed for the model, without fallbacks (OpenRouter).
    pub provider: Option<String>,
    /// The system prompt.
    pub sistema: String,
    /// The conversation so far.
    pub messaggi: Vec<MessaggioModello>,
    /// The tool definitions available to the model.
    pub strumenti: Vec<DefStrumento>,
    /// The limits of this response.
    pub limiti: Limiti,
}

/// Why a response ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "motivo", rename_all = "snake_case")]
pub enum MotivoFine {
    /// Completed normally.
    Completata,
    /// The model reached the maximum response tokens.
    Troncata,
    /// The model refused to answer.
    Rifiutata,
    /// A Scrivistorie limit (rounds, time, spend).
    Limite {
        quale: String,
    },
    /// The user stopped it.
    Fermata,
}

/// The outcome of a response.
#[derive(Debug, Clone, PartialEq)]
pub struct Esito {
    /// The full text of the response (also when stopped: what arrived so far).
    pub testo: String,
    /// Why it ended.
    pub motivo: MotivoFine,
    /// Token usage and cost, when the engine gave them.
    pub uso: Option<Uso>,
}

/// Errors of an engine. After an error the caller does not repeat the request on its own.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ErroreMotore {
    /// The service cannot be reached, or the connection dropped.
    #[error("{}", cs_i18n::tr!("ai-servizio-non-risponde", v0 = .0))]
    Rete(String),
    /// Access denied: missing or wrong key, or an agent that asks to sign in.
    #[error("{}", cs_i18n::tr!("ai-accesso-negato", v0 = .0))]
    Accesso(String),
    /// The service answered with an HTTP error, with its message.
    #[error("{}", cs_i18n::tr!("ai-servizio-ha-risposto-errore", stato = .stato, messaggio = .messaggio))]
    Http { stato: u16, messaggio: String },
    /// The answer cannot be understood (unexpected format, cut off mid-way).
    #[error("{}", cs_i18n::tr!("ai-risposta-non-valida", v0 = .0))]
    Protocollo(String),
    /// Something is missing or wrong in the configuration (no model chosen, command not found).
    #[error("{0}")]
    Configurazione(String),
}

/// The result of a tool, to send back to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct RisultatoStrumento {
    /// The text for the model.
    pub contenuto: String,
    /// The tool failed: the model knows and can correct itself.
    pub errore: bool,
    /// A line for the dialogue thread ("ha letto *Anna*").
    pub riassunto: String,
}

/// Who executes Scrivistorie's tools on behalf of an engine.
#[async_trait]
pub trait Esecutore: Send + Sync {
    /// Runs a Scrivistorie tool with JSON `argomenti` and returns the result for the model.
    async fn esegui(&self, nome: &str, argomenti: Value) -> RisultatoStrumento;
}

/// An executor without tools (always answers with an error).
pub struct NessunoStrumento;

#[async_trait]
impl Esecutore for NessunoStrumento {
    /// Always fails: the tool does not exist.
    async fn esegui(&self, nome: &str, _: Value) -> RisultatoStrumento {
        RisultatoStrumento {
            contenuto: format!("lo strumento {nome} non esiste"),
            errore: true,
            riassunto: format!("strumento sconosciuto: {nome}"),
        }
    }
}

/// An engine: an API model or a CLI agent.
#[async_trait]
pub trait Motore: Send + Sync {
    /// What the engine can do.
    fn capacita(&self) -> Capacita;

    /// Sends the request, emitting the response events on `out` one at a time; returns the
    /// outcome when the answer ends, is stopped (`stop`) or exceeds a limit.
    async fn invia(
        &self,
        richiesta: Richiesta,
        strumenti: std::sync::Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
    ) -> Result<Esito, ErroreMotore>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Summing usages with partially unknown values keeps the parts it can, marking the
    /// cost as partial.
    #[test]
    fn uso_sommato_con_parti_ignote() {
        let usd = |v| Some(Costo { valore: v, valuta: "USD".into(), parziale: false });
        let a = Uso { token_in: Some(10), token_out: Some(5), costo: usd(0.01) };
        let b = Uso { token_in: Some(3), token_out: None, costo: None };
        let s = a.somma(&b);
        assert_eq!(s.token_in, Some(13));
        assert_eq!(s.token_out, Some(5));
        assert!(s.costo.as_ref().unwrap().parziale, "un costo ignoto rende la somma parziale");
        let c = a.somma(&a);
        assert!((c.costo.unwrap().valore - 0.02).abs() < 1e-9);
    }
}
