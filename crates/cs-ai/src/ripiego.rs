//! Comments and proposals also from models that do not use tools (phase 11.3).
//!
//! Some local models (Ollama, llama.cpp without `--jinja`) answer with an error when the
//! request has tools. [`ConRipiego`] tries with tools; if the service says it cannot handle
//! them, it remembers that for the model and asks instead for a **fixed format** in the text
//! of the answer:
//!
//! ```text
//! ::: commento b3 «le parole citate»
//! Il commento.
//! :::
//! ::: modifica b3
//! Il nuovo testo del blocco.
//! :::
//! ::: elimina b4
//! ::: inserisci dopo b3
//! Il blocco nuovo.
//! :::
//! ::: inserisci inizio o1
//! Il primo blocco.
//! :::
//! ```
//!
//! At the end of the answer the blocks are taken out of the text and become calls of the same
//! tools (`commenta`, `proponi_modifica`), executed by the same [`Esecutore`]: permissions,
//! errors and cards in the dialogue are the same. The failed request produced nothing, so
//! repeating it without tools duplicates nothing.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::codec::ModificaAi;
use crate::dialogo::Azioni;
use crate::motore::{Capacita, ErroreMotore, Esecutore, Esito, Evento, Motore, Richiesta, StatoStrumento};
use crate::strumenti::{self, COMMENTA, PROPONI_MODIFICA};

/// The models that cannot handle tools, keyed by "engine|model" (in memory, until restart).
pub type SenzaStrumenti = Arc<Mutex<HashSet<String>>>;

/// An engine wrapped with Scrivistorie's tools, with the fixed format as a fallback for the
/// models whose service rejects tools.
pub struct ConRipiego {
    /// The wrapped engine (an API model or an agent).
    pub interno: Arc<dyn Motore>,
    /// What the AI may do with this message.
    pub azioni: Azioni,
    /// "engine|model", to remember the models without tools.
    pub chiave: String,
    /// The in-memory set of models known not to handle tools.
    pub memo: SenzaStrumenti,
}

/// Whether the engine error (an HTTP 400+ answer) says the model does not support tools,
/// recognized from the error message containing "tool".
pub fn non_regge_strumenti(e: &ErroreMotore) -> bool {
    match e {
        ErroreMotore::Http { stato, messaggio } => *stato >= 400 && messaggio.to_lowercase().contains("tool"),
        _ => false,
    }
}

/// The fixed-format instructions describing to the model how to comment on blocks and how to
/// propose changes, insertions and deletions — or the plain-tool instructions when neither
/// comments nor changes are allowed.
pub fn istruzioni(azioni: Azioni) -> String {
    let mut s = String::new();
    if !azioni.commenti && !azioni.modifiche {
        return strumenti::istruzioni(azioni);
    }
    s.push_str(
        "\n\nPer scrivere nel testo dell'autore usa questi blocchi, in fondo alla risposta, ognuno su righe sue; \
         ogni blocco si chiude con una riga che contiene solo `:::`. Gli id (b3, o1) sono quelli tra parentesi \
         quadre del testo letto.",
    );
    if azioni.commenti {
        s.push_str(
            "\n\nUn commento su un blocco (la citazione tra « » è facoltativa: le parole esatte a cui si riferisce):\n\
             ::: commento b3 «le parole citate»\nIl commento.\n:::",
        );
    } else {
        s.push_str("\n\nNon aggiungere commenti al testo: rispondi solo qui.");
    }
    if azioni.modifiche {
        s.push_str(
            "\n\nUna proposta di modifica (il blocco riscritto per intero; più paragrafi separati da una riga vuota), \
             un'eliminazione, un inserimento dopo un blocco o all'inizio di un oggetto:\n\
             ::: modifica b3\nIl nuovo testo del blocco.\n:::\n\
             ::: elimina b4\n:::\n\
             ::: inserisci dopo b3\nIl blocco nuovo.\n:::\n\
             ::: inserisci inizio o1\nIl primo blocco.\n:::\n\
             Ogni proposta l'autore la accetta o la rifiuta. Conserva i riferimenti [[r…]].",
        );
    } else {
        s.push_str(
            "\n\nNon hai il permesso di proporre modifiche al testo: se suggerisci una riscrittura, scrivila nella \
             risposta indicando il blocco.",
        );
    }
    s
}

/// One block of the fixed format, as parsed from the answer text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fisso {
    /// A comment on a block (with the optional quoted words it refers to).
    Commento { blocco: String, citazione: Option<String>, testo: String },
    /// A change proposal (edit, delete or insert), on an object when it is an insertion at
    /// the beginning.
    Modifica { oggetto: Option<String>, modifica: ModificaAi },
}

/// Removes the fixed-format blocks from the answer text and returns them, in order, together
/// with the cleaned text. A block that is not closed (an answer stopped half-way) is left in
/// the text; only an `elimina` block may have no closing line. Blocks with an unknown verb stay
/// in the text too.
pub fn estrai(testo: &str) -> (String, Vec<Fisso>) {
    let righe: Vec<&str> = testo.lines().collect();
    let mut pulito: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < righe.len() {
        let r = righe[i].trim();
        let Some(testa) = r.strip_prefix(":::").map(str::trim).filter(|t| !t.is_empty()) else {
            pulito.push(righe[i]);
            i += 1;
            continue;
        };
        let mut parole = testa.splitn(2, char::is_whitespace);
        let verbo = parole.next().unwrap_or_default().to_lowercase();
        let resto = parole.next().unwrap_or_default().trim();
        // Il corpo fino a ":::" (l'eliminazione può non averlo).
        let fine = (i + 1..righe.len()).find(|&j| righe[j].trim() == ":::");
        let prossima_testa = (i + 1..righe.len()).find(|&j| righe[j].trim().starts_with(":::"));
        let (corpo, dopo) = match (verbo.as_str(), fine) {
            ("elimina", Some(f))
                if prossima_testa == Some(f) && righe[i + 1..f].iter().all(|l| l.trim().is_empty()) =>
            {
                (String::new(), f + 1)
            }
            ("elimina", _) => (String::new(), i + 1),
            (_, Some(f)) => (righe[i + 1..f].join("\n").trim().to_string(), f + 1),
            (_, None) => {
                pulito.push(righe[i]);
                i += 1;
                continue;
            }
        };
        let id = |s: &str| s.trim().trim_matches(['[', ']']).to_string();
        let primo = resto.split_whitespace().next().map(id).unwrap_or_default();
        let blocco = match verbo.as_str() {
            "commento" | "commenta" => {
                let citazione = resto
                    .find(['«', '"'])
                    .map(|a| resto[a..].trim_matches(['«', '»', '"', ' ']).to_string())
                    .filter(|c| !c.is_empty());
                Some(Fisso::Commento { blocco: primo, citazione, testo: corpo })
            }
            "modifica" => Some(Fisso::Modifica {
                oggetto: None,
                modifica: ModificaAi::Modifica { blocco: primo, testo: corpo },
            }),
            "elimina" => {
                Some(Fisso::Modifica { oggetto: None, modifica: ModificaAi::Elimina { blocco: primo } })
            }
            "inserisci" => {
                let parti: Vec<String> = resto.split_whitespace().map(id).collect();
                let testi = vec![corpo];
                match parti.first().map(String::as_str) {
                    Some("inizio") => Some(Fisso::Modifica {
                        oggetto: parti.get(1).cloned(),
                        modifica: ModificaAi::Inserisci { dopo: None, testi },
                    }),
                    Some("dopo") => Some(Fisso::Modifica {
                        oggetto: None,
                        modifica: ModificaAi::Inserisci { dopo: parti.get(1).cloned(), testi },
                    }),
                    Some(b) => Some(Fisso::Modifica {
                        oggetto: None,
                        modifica: ModificaAi::Inserisci { dopo: Some(b.to_string()), testi },
                    }),
                    None => None,
                }
            }
            _ => None,
        };
        match blocco {
            Some(b) => out.push(b),
            None => pulito.extend(&righe[i..dopo]),
        }
        i = dopo;
    }
    (pulito.join("\n").trim_end().to_string(), out)
}

impl ConRipiego {
    /// The request enriched with Scrivistorie's tool instructions in the system prompt and
    /// the tool definitions for the allowed actions.
    fn con_strumenti(&self, mut r: Richiesta) -> Richiesta {
        r.sistema.push_str(&strumenti::istruzioni(self.azioni));
        r.strumenti = strumenti::definizioni(self.azioni);
        r
    }

    /// Sends the request without tools (no reading, no labels), asks for the fixed format,
    /// extracts the blocks from the answer and executes each of them through the executor,
    /// emitting a start and end tool event per block. The cleaned text replaces the answer's
    /// text (or a localized "the AI wrote in the text" note when nothing is left).
    async fn formato_fisso(
        &self,
        mut r: Richiesta,
        esecutore: Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
    ) -> Result<Esito, ErroreMotore> {
        // Nel formato fisso non si legge: niente strumenti.
        r.sistema.push_str(&istruzioni(Azioni {
            lettura: crate::dialogo::AmbitoLettura::Nessuno,
            etichette: false,
            ..self.azioni
        }));
        r.strumenti = Vec::new();
        let mut esito = self.interno.invia(r, esecutore.clone(), out.clone(), stop).await?;
        let (pulito, blocchi) = estrai(&esito.testo);
        for (n, b) in blocchi.into_iter().enumerate() {
            let (nome, args): (&str, Value) = match b {
                Fisso::Commento { blocco, citazione, testo } => {
                    (COMMENTA, json!({ "blocco": blocco, "testo": testo, "citazione": citazione }))
                }
                Fisso::Modifica { oggetto, modifica } => (
                    PROPONI_MODIFICA,
                    json!({ "oggetto": oggetto.unwrap_or_default(), "modifiche": [modifica] }),
                ),
            };
            let id = format!("fisso-{n}");
            let _ = out
                .send(Evento::Strumento { id: id.clone(), nome: nome.into(), stato: StatoStrumento::Avviato })
                .await;
            let ris = esecutore.esegui(nome, args).await;
            let stato = if ris.errore {
                StatoStrumento::Fallito { errore: ris.riassunto }
            } else {
                StatoStrumento::Riuscito { riassunto: ris.riassunto }
            };
            let _ = out.send(Evento::Strumento { id, nome: nome.into(), stato }).await;
        }
        esito.testo = if pulito.trim().is_empty() {
            cs_i18n::tr!("ai-wrote-in-text")
        } else {
            pulito
        };
        Ok(esito)
    }
}

#[async_trait]
impl Motore for ConRipiego {
    /// The capacity of the inner engine.
    fn capacita(&self) -> Capacita {
        self.interno.capacita()
    }

    /// Sends the request with tools first; when the service says the model does not support
    /// tools, it remembers the model and falls back to the fixed format. When the allowed
    /// actions are none (no comments, changes, labels or reading), there are no tools to
    /// offer and the request goes straight to the inner engine, with no fallback.
    async fn invia(
        &self,
        richiesta: Richiesta,
        esecutore: Arc<dyn Esecutore>,
        out: mpsc::Sender<Evento>,
        stop: CancellationToken,
    ) -> Result<Esito, ErroreMotore> {
        let nessuna = !self.azioni.commenti
            && !self.azioni.modifiche
            && !self.azioni.etichette
            && self.azioni.lettura == crate::dialogo::AmbitoLettura::Nessuno;
        let noto = self.memo.lock().unwrap_or_else(|e| e.into_inner()).contains(&self.chiave);
        if nessuna {
            return self.interno.invia(self.con_strumenti(richiesta), esecutore, out, stop).await;
        }
        if !noto {
            match self
                .interno
                .invia(self.con_strumenti(richiesta.clone()), esecutore.clone(), out.clone(), stop.clone())
                .await
            {
                Err(e) if non_regge_strumenti(&e) => {
                    tracing::info!(modello = %self.chiave, "il modello non regge gli strumenti: formato fisso");
                    self.memo.lock().unwrap_or_else(|e| e.into_inner()).insert(self.chiave.clone());
                }
                altro => return altro,
            }
        }
        self.formato_fisso(richiesta, esecutore, out, stop).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses comment, edit, delete and insert blocks of the fixed format.
    #[test]
    fn blocchi_del_formato_fisso() {
        let t = "Ecco le mie note.\n\n::: commento b1 «il fuoco»\nPerché spento?\n:::\n::: modifica [b2]\nUno.\n\nDue.\n:::\n::: elimina b3\n::: elimina b4\n:::\n::: inserisci dopo b2\nTre.\n:::\n::: inserisci inizio o1\nZero.\n:::\nFine.\n::: modifica b9\nnon chiuso";
        let (pulito, b) = estrai(t);
        assert_eq!(pulito, "Ecco le mie note.\n\nFine.\n::: modifica b9\nnon chiuso");
        assert_eq!(b.len(), 6);
        assert_eq!(
            b[0],
            Fisso::Commento {
                blocco: "b1".into(),
                citazione: Some("il fuoco".into()),
                testo: "Perché spento?".into()
            }
        );
        assert_eq!(
            b[1],
            Fisso::Modifica {
                oggetto: None,
                modifica: ModificaAi::Modifica { blocco: "b2".into(), testo: "Uno.\n\nDue.".into() }
            }
        );
        assert_eq!(
            b[2],
            Fisso::Modifica { oggetto: None, modifica: ModificaAi::Elimina { blocco: "b3".into() } }
        );
        assert_eq!(
            b[3],
            Fisso::Modifica { oggetto: None, modifica: ModificaAi::Elimina { blocco: "b4".into() } }
        );
        assert_eq!(
            b[4],
            Fisso::Modifica {
                oggetto: None,
                modifica: ModificaAi::Inserisci { dopo: Some("b2".into()), testi: vec!["Tre.".into()] }
            }
        );
        assert_eq!(
            b[5],
            Fisso::Modifica {
                oggetto: Some("o1".into()),
                modifica: ModificaAi::Inserisci { dopo: None, testi: vec!["Zero.".into()] }
            }
        );
    }

    /// Only HTTP errors mentioning tools count as "no tools supported".
    #[test]
    fn errori_che_dicono_niente_strumenti() {
        let e = |s: u16, m: &str| ErroreMotore::Http { stato: s, messaggio: m.into() };
        assert!(non_regge_strumenti(&e(400, "registry.ollama.ai/library/gemma:2b does not support tools")));
        assert!(non_regge_strumenti(&e(404, "No endpoints found that support tool use")));
        assert!(!non_regge_strumenti(&e(401, "invalid api key")));
        assert!(!non_regge_strumenti(&ErroreMotore::Rete("tool".into())));
    }
}
