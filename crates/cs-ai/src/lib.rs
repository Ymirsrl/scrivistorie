//! Scrivistorie's AI integration (phase 11): see `docs/ai.md` for the design and
//! `docs/ai-piano.md` for the decisions and phases.
//!
//! The crate gives every client (the app and the server) the same engine over any model: an
//! API provider compatible with OpenAI Chat Completions ([`openai`]) or a CLI agent speaking
//! ACP ([`acp`]), each wrapped with the tools of Scrivistorie ([`strumenti`]), with a
//! fixed-format fallback for the models that cannot handle tools ([`ripiego`]) and the MCP
//! server that offers the same tools to the agents ([`mcp`]).
//!
//! The dialogue lives in [`dialogo`] (messages, runs, tool use, costs) and is stored in
//! private archives outside the spaces folder ([`archivio`]); a response is executed and
//! streamed by [`esecuzione`]. Providers, agents and limits come from the `[ai]` section of
//! the configuration ([`config`]), and provider keys are never stored in the clear
//! ([`chiavi`]). The [`codec`] module turns an object's text into what the model reads and
//! its proposals into phase-9 suggestions; [`prompt`] builds the system prompt.
//!
//! The crate sits between the model services and the rest of the workspace: it depends on
//! `cs-core`, `cs-model`, `cs-crypto` and `cs-i18n`, and is used by `cs-web` and
//! `cs-desktop`.
//!
//! Key invariants:
//! - the engine never chooses a user or a space: the tools run with the permissions of
//!   whoever started the dialogue;
//! - a stopped or failed response still saves the text received so far, and nothing is ever
//!   retried automatically (a request that may have reached the engine is not sent twice);
//! - unknown configuration keys are preserved, and keys never appear in the configuration in
//!   the clear.

pub mod acp;
pub mod archivio;
pub mod chiavi;
pub mod codec;
pub mod config;
pub mod dialogo;
pub mod esecuzione;
pub mod mcp;
pub mod motore;
pub mod openai;
pub mod prompt;
pub mod ripiego;
pub mod strumenti;

/// The libraries that the users of the engines need to depend on (the HTTP client and the
/// cancellation token).
pub use reqwest;
pub use tokio_util::sync::CancellationToken;

pub use archivio::{Archivio, Chiamata, ChiaveSpazio, Sigillo, SigilloSpazi, Sintesi};
pub use codec::{ErroreCodec, Lettura, ModificaAi, Registro};
pub use config::{
    comandi_predefiniti, Agente, AiConfig, Comando, Destinazione, FonteChiave, Formato, Fornitore,
    Predefinito,
};
pub use dialogo::{
    AmbitoLettura, Azioni, Contributo, CorpoEvento, Dialogo, Etichetta, EventoAi, Gettone, InfoMotore,
    Messaggio, Record, Riga, Run, Ruolo, StatoRun,
};
pub use motore::{
    Capacita, Costo, DefStrumento, ErroreMotore, Esecutore, Esito, Evento, Limiti, MessaggioModello,
    MotivoFine, Motore, Richiesta, RisultatoStrumento, StatoStrumento, Uso,
};
pub use openai::{InfoModello, InfoProvider, MotoreOpenai};

/// Errors of the AI integration, as returned by the crate's operations.
#[derive(Debug, thiserror::Error)]
pub enum AiError {
    /// An input/output error while reading or writing on disk.
    #[error("{}", cs_i18n::tr!("ai-errore-lettura-scrittura", v0 = .0))]
    Io(#[from] std::io::Error),
    /// The data was not valid JSON.
    #[error("{}", cs_i18n::tr!("ai-dato-non-valido", v0 = .0))]
    Json(#[from] serde_json::Error),
    /// The dialogue was not found.
    #[error("{}", cs_i18n::tr!("ai-dialogo-non-trovato"))]
    NonTrovato,
    /// A dialogue already has a response in progress: one at a time.
    #[error("{}", cs_i18n::tr!("ai-risposta-gia-corso-questo-dialogo"))]
    Occupato,
    /// The value or argument was not valid.
    #[error("{0}")]
    NonValido(String),
}

/// The crate's result type.
pub type Result<T> = std::result::Result<T, AiError>;

/// The current instant in RFC 3339 (UTC), as in the rest of Scrivistorie (used as the
/// timestamp of messages, runs and rows).
pub(crate) fn adesso() -> String {
    cs_core::now_rfc3339()
}
