//! The `[ai]` section of Scrivistorie's configuration (`config.toml`): API model providers,
//! CLI agents, the default engine, limits.
//!
//! Keys never appear here in the clear: the configuration says where to find them
//! ([`FonteChiave`]). Configuration keys this version does not know are kept (`altro`), so a
//! save does not erase what a newer version wrote.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::motore::Limiti;

/// The `[ai]` configuration: the API providers, the CLI agents, the default engine for new
/// dialogues and the response limits. Fields absent from the file keep their defaults, and
/// unknown keys are preserved in `altro`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiConfig {
    /// The API model providers configured (see [`Fornitore`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fornitori: Vec<Fornitore>,
    /// The CLI agents that speak ACP (see [`Agente`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agenti: Vec<Agente>,
    /// The default engine (and model/provider) proposed for new dialogues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predefinito: Option<Predefinito>,
    /// The default limits for a response (`[ai.limiti]`).
    #[serde(default, skip_serializing_if = "Limiti::is_default")]
    pub limiti: Limiti,
    /// The quick actions and `/name` commands; when absent, the defaults
    /// ([`comandi_predefiniti`]) are used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comandi: Option<Vec<Comando>>,
    /// Unknown configuration keys, preserved across a save.
    #[serde(flatten)]
    pub altro: BTreeMap<String, Value>,
}

impl AiConfig {
    /// Whether the config has nothing set (every field is at its default).
    pub fn is_empty(&self) -> bool {
        *self == AiConfig::default()
    }

    /// The configured provider with the given `id`, if any.
    pub fn fornitore(&self, id: &str) -> Option<&Fornitore> {
        self.fornitori.iter().find(|f| f.id == id)
    }

    /// The configured agent with the given `id`, if any.
    pub fn agente(&self, id: &str) -> Option<&Agente> {
        self.agenti.iter().find(|a| a.id == id)
    }

    /// The commands in use: the configured ones or, if none, the built-in defaults
    /// ([`comandi_predefiniti`]).
    pub fn comandi(&self) -> Vec<Comando> {
        self.comandi.clone().unwrap_or_else(comandi_predefiniti)
    }
}

/// An API model service compatible with OpenAI (Chat Completions): OpenRouter, Ollama,
/// llama.cpp, LM Studio, OpenAI, Mistral… They all look alike: the user gives a name, a base
/// address and, when needed, a key. If the service lists the providers of a model
/// (OpenRouter), one of them can be chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fornitore {
    /// The provider's id, used in the config and by the dialogues (`motore`).
    pub id: String,
    /// The display name.
    pub nome: String,
    /// The wire format of the requests (Chat Completions by default).
    #[serde(default)]
    pub formato: Formato,
    /// The base address, e.g. `https://openrouter.ai/api/v1`.
    pub indirizzo: String,
    /// Where the key can be found (none for local services).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chiave: Option<FonteChiave>,
    /// Preferred models; the full list comes from `GET /models`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modelli: Vec<String>,
    /// Extra HTTP headers sent with every request to the service.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub intestazioni: BTreeMap<String, String>,
}

/// The wire format of the requests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formato {
    /// Chat Completions (OpenAI, OpenRouter, Ollama, LM Studio, Mistral…).
    #[default]
    Openai,
    /// Anthropic's Messages API. Not implemented: a service configured with it answers with a
    /// configuration error ([`crate::openai`]).
    Anthropic,
}

/// Where a key can be found: never the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FonteChiave {
    /// In the system keyring, under this name.
    Portachiavi(String),
    /// In an environment variable.
    Env(String),
    /// Printed by a command (`pass show openrouter`).
    Comando(String),
}

/// A CLI agent that speaks ACP (Agent Client Protocol).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agente {
    /// The agent's id, used in the config and by the dialogues (`motore`).
    pub id: String,
    /// The display name.
    pub nome: String,
    /// The executable (searched in the `PATH`, never through a shell).
    pub comando: String,
    /// Extra arguments passed to the executable.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub argomenti: Vec<String>,
    /// Extra environment variables (the starting environment is reduced).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ambiente: BTreeMap<String, String>,
}

/// Where the result of a command goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destinazione {
    /// Change proposals to accept or reject (default).
    #[default]
    Proposta,
    /// Comments in the text.
    Commento,
    /// Only the answer in the dialogue panel.
    Pannello,
    /// Changes applied immediately, when the person using the AI can change the text
    /// (otherwise they remain proposals).
    Applica,
    /// A new document, child of the selected one, created immediately when the person using
    /// the AI can create elements (otherwise it remains a new-element proposal).
    Figlio,
}

impl Destinazione {
    /// Whether the destination applies the proposals as soon as they are created, without
    /// waiting for the author's acceptance.
    pub fn applica_subito(self) -> bool {
        matches!(self, Destinazione::Applica | Destinazione::Figlio)
    }
}

/// A quick action (the ✨ menu on a selection) and a `/id` command in the dialogue. The
/// instruction is the message for the model, with the placeholders `{selezione}` (the
/// selected text), `{titolo}` (of the document) and `{richiesta}` (what is typed after
/// `/id`, or the answer to `chiede`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comando {
    /// For `/id`: lowercase letters, digits and hyphens.
    pub id: String,
    /// The display name.
    pub nome: String,
    /// The instruction template sent to the model.
    pub istruzione: String,
    /// Where the result goes (proposal, comments, panel, applied, child document).
    #[serde(default)]
    pub destinazione: Destinazione,
    /// A question asked before starting, to fill `{richiesta}` (e.g. "In which language?").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chiede: Option<String>,
    /// Whether the command appears in the ✨ selection menu.
    #[serde(default = "vero")]
    pub menu: bool,
    /// The engine (the id of a service or an agent); when absent, the default one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motore: Option<String>,
}

/// Serde default for `Comando::menu`: a command is shown in the ✨ menu.
fn vero() -> bool {
    true
}

/// The built-in quick actions of a fresh installation: correct, rewrite, shorten, lengthen,
/// continue, translate (asks for the target language) and summarize.
pub fn comandi_predefiniti() -> Vec<Comando> {
    let c =
        |id: &str, nome: &str, istruzione: &str, destinazione: Destinazione, chiede: Option<&str>| Comando {
            id: id.into(),
            nome: nome.into(),
            istruzione: istruzione.into(),
            destinazione,
            chiede: chiede.map(str::to_string),
            menu: true,
            motore: None,
        };
    vec![
        c("correggi", "Correggi", "Correggi ortografia, grammatica e punteggiatura della selezione, senza cambiare stile, tono né contenuto.", Destinazione::Proposta, None),
        c("riscrivi", "Riscrivi", "Riscrivi la selezione in modo più chiaro e scorrevole, mantenendo senso, tono e punto di vista. {richiesta}", Destinazione::Proposta, None),
        c("accorcia", "Accorcia", "Accorcia la selezione di circa un terzo senza perdere nulla di importante.", Destinazione::Proposta, None),
        c("allunga", "Allunga", "Sviluppa la selezione con più dettagli concreti, nello stesso stile, allungandola di circa la metà.", Destinazione::Proposta, None),
        c("continua", "Continua", "Continua il testo dopo la selezione con uno o due paragrafi nello stesso stile: inseriscili dopo l'ultimo blocco selezionato.", Destinazione::Proposta, None),
        c("traduci", "Traduci", "Traduci la selezione in {richiesta}, conservando stile e formattazione.", Destinazione::Proposta, Some(&cs_i18n::tr!("ai-lingua"))),
        c("riassumi", "Riassumi", "Riassumi la selezione in poche righe.", Destinazione::Pannello, None),
    ]
}

impl Comando {
    /// The full message for the model for this command.
    ///
    /// Replaces the `{selezione}`, `{titolo}` and `{richiesta}` placeholders in the
    /// instruction (appending a bare `{richiesta}` value when the template has no placeholder)
    /// and appends the per-destination instructions on how to answer (which tools to use and
    /// what to put in the answer, or to answer plainly). `tipo` is the type key of the
    /// document, used for a child document of the same type.
    pub fn messaggio(&self, selezione: &str, titolo: &str, tipo: &str, richiesta: &str) -> String {
        let mut t = self
            .istruzione
            .replace("{selezione}", selezione.trim())
            .replace("{titolo}", titolo.trim())
            .replace("{richiesta}", richiesta.trim())
            .trim()
            .to_string();
        if !self.istruzione.contains("{richiesta}") && !richiesta.trim().is_empty() {
            t.push_str(&format!("\n\n{}", richiesta.trim()));
        }
        t.push_str(match self.destinazione {
            Destinazione::Proposta | Destinazione::Applica => {
                "\n\nScrivi il risultato con lo strumento `proponi_modifica` sui blocchi della selezione (il testo \
                 tra parentesi quadre nel contesto); nella risposta spiega in una riga che cosa hai cambiato."
            }
            Destinazione::Commento => {
                "\n\nScrivi le osservazioni con lo strumento `commenta` sui blocchi della selezione; nella risposta \
                 riassumile in una riga."
            }
            Destinazione::Pannello => "\n\nRispondi qui, senza cambiare il testo.",
            Destinazione::Figlio => "",
        });
        if self.destinazione == Destinazione::Figlio {
            let tipo =
                if tipo.trim().is_empty() { String::new() } else { format!(", tipo \"{}\"", tipo.trim()) };
            t.push_str(&format!(
                "\n\nNon cambiare il testo della selezione: scrivi il risultato in un elemento nuovo, figlio del \
                 documento, con lo strumento `proponi_oggetto` (oggetto: quello della selezione, posizione \"dentro\"{tipo}; \
                 nei campi un titolo breve che dica che cos'è; nel testo i paragrafi del risultato). Nella risposta \
                 spiega in una riga che cosa hai scritto."
            ));
        }
        t
    }

    /// What the AI may do for this command: comments, text changes, or neither, derived from
    /// the command's destination.
    pub fn azioni(&self) -> crate::Azioni {
        crate::Azioni {
            commenti: self.destinazione == Destinazione::Commento,
            modifiche: matches!(
                self.destinazione,
                Destinazione::Proposta | Destinazione::Applica | Destinazione::Figlio
            ),
            ..Default::default()
        }
    }
}

/// The engine and model proposed for a new dialogue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predefinito {
    /// The id of the provider or agent in the configuration.
    pub motore: String,
    /// The model to use, when the engine has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modello: Option<String>,
    /// The provider chosen for the model, when the service lists several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Commands and their placeholders; a configured command set replaces the defaults.
    #[test]
    fn comandi_e_segnaposto() {
        let cfg = AiConfig::default();
        let tr = cfg.comandi().into_iter().find(|c| c.id == "traduci").unwrap();
        let m = tr.messaggio("Ciao", "Il rifugio", "scena", "inglese");
        assert!(m.starts_with("Traduci la selezione in inglese,"), "{m}");
        assert!(m.contains("proponi_modifica"));
        assert!(tr.azioni().modifiche && !tr.azioni().commenti);
        let r = cfg.comandi().into_iter().find(|c| c.id == "riassumi").unwrap();
        assert!(
            !r.azioni().modifiche
                && r.messaggio("", "", "", "breve")
                    .ends_with("breve\n\nRispondi qui, senza cambiare il testo.")
        );
        // Una configurazione con i suoi comandi non ha più quelli predefiniti.
        let c: AiConfig = serde_json::from_value(serde_json::json!({ "comandi": [{ "id": "stile", "nome": "Stile", "istruzione": "Commenta lo stile di {titolo}.", "destinazione": "commento" }] })).unwrap();
        assert_eq!(c.comandi().len(), 1);
        assert!(c.comandi()[0].menu && c.comandi()[0].azioni().commenti);
        // Lo stesso comando, con il risultato in un documento figlio.
        let f = Comando { destinazione: Destinazione::Figlio, ..tr };
        let m = f.messaggio("Ciao", "Il rifugio", "scena", "inglese");
        assert!(
            m.contains("`proponi_oggetto`")
                && m.contains("tipo \"scena\"")
                && !m.contains("`proponi_modifica`"),
            "{m}"
        );
        assert!(f.azioni().modifiche && f.destinazione.applica_subito());
    }

    /// Unknown config keys survive a serialization round-trip.
    #[test]
    fn json_con_chiavi_sconosciute() {
        let v = serde_json::json!({
            "fornitori": [{ "id": "ollama", "nome": "Ollama", "indirizzo": "http://localhost:11434/v1" }],
            "limiti": { "giri": 4 },
            "futuro": { "x": 1 }
        });
        let c: AiConfig = serde_json::from_value(v).unwrap();
        assert_eq!(c.fornitori[0].formato, Formato::Openai);
        assert_eq!(c.limiti.giri, 4);
        assert_eq!(c.limiti.secondi, Limiti::default().secondi);
        let back = serde_json::to_value(&c).unwrap();
        assert_eq!(back["futuro"]["x"], 1, "le chiavi sconosciute restano");
    }
}
