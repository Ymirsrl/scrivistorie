# Integrazione con l'AI (*fase 11, documento di sviluppo*)

Come Scrivistorie lavora con un'intelligenza artificiale sui testi. Le strade sono due:

- **CLI**: un agente installato sul computer, come Claude Code, Codex, Gemini CLI, Copilot CLI od OpenCode, avviato da Scrivistorie come processo figlio;
- **API**: un modello raggiunto via HTTP, con OpenRouter, OpenAI, Anthropic, Mistral, un server locale come Ollama o LM Studio, o qualsiasi servizio compatibile.

In tutti e due i casi l'utente lavora in un **pannello di dialogo** aperto accanto ai testi. Il pannello è lo stesso per le due strade: cambia solo il motore dietro.

Documento del 7 novembre 2026. Le domande che erano aperte sono in fondo, in "Da decidere": oggi hanno tutte una risposta (`docs/ai-piano.md`, §2).

## Da dove partiamo

| Cosa c'è | Dove | Perché serve all'AI |
| --- | --- | --- |
| Operazioni sul testo con l'impronta del blocco di partenza (`UpdateBlock { id, base, block }`) | `cs-core/src/ops.rs` | una modifica proposta dall'AI porta l'impronta del blocco che ha letto: se nel frattempo l'utente ha cambiato quel blocco, la proposta si riconosce come superata invece di sovrascriverlo |
| Commenti ancorati a un blocco e a un tratto di testo, con risposte e stato | `cs-model/src/comment.rs`, `/api/spaces/{space}/comments` | l'AI può rispondere con commenti sul testo invece che con modifiche |
| Esportazione Markdown di un oggetto | `cs-export::to_markdown` | il testo da mandare al modello, compatto e leggibile |
| Schema con tipi, campi e relazioni | `cs-schema` | il contesto: i personaggi e i luoghi collegati a una scena, i loro campi |
| Ricerca e indice | `cs-index`, `/api/spaces/{space}/search` | strumenti per l'AI: cercare nello spazio |
| Pannelli con schede, divisibili a destra e sotto | `web/src/main.js` (`Pane`, `split`) | il dialogo con l'AI è una scheda come le altre |
| WebSocket con gli eventi del servizio | `cs-web/src/ws.rs`, `cs-core/src/event.rs` | la risposta arriva un pezzo alla volta |
| Revisione (proposte da accettare o rifiutare) | fase 9, non ancora fatta | le modifiche dell'AI sono proposte: la fase 9 e questa condividono il meccanismo |

## Obiettivi

1. **Un pannello di dialogo** per ogni conversazione, aperto come scheda accanto al testo, con la risposta che arriva mentre il modello scrive.
2. **Contesto esplicito**: l'utente vede e sceglie che cosa parte verso il modello (la selezione, l'oggetto aperto, i figli, gli elementi collegati) e quanto pesa.
3. **Due motori dietro la stessa interfaccia**: agenti CLI e modelli via API.
4. **Nessuna modifica nascosta**: l'AI non cambia mai un testo da sola. Propone, e l'utente accetta o rifiuta ogni proposta. L'unica eccezione è una scelta esplicita dell'utente per quella conversazione.
5. **Azioni rapide sulla selezione**: riscrivi, accorcia, correggi, continua, traduci, più i comandi dell'utente.
6. **Nessun dato fuori senza volerlo**:
   - nessuna chiamata finché l'utente non scrive o non lancia un'azione;
   - chiavi e configurazioni fuori dagli spazi, mai nei file dei testi;
   - i modelli locali sono trattati come gli altri.
7. **Costi visibili**: token e costo di ogni risposta, quando il motore li dà.

Fuori da questa fase: completamento automatico mentre si scrive, generazione di immagini, voce.

## Architettura

```
 browser                       scrivistorie-server                            fuori
┌───────────────┐  WebSocket  ┌──────────────────────────────────────┐
│ scheda        │◄──────────► │ cs-ai                                │
│ "Dialogo"     │  eventi     │  Conversazione ── Motore ─┬─ Api ────┼──► OpenRouter, OpenAI,
│               │  ai_*       │      │                    │          │    Anthropic, Ollama…
│ proposte nel  │             │      │                    └─ Agente ─┼──► processo figlio:
│ testo         │   POST      │      ▼                       (ACP)   │    claude-agent-acp,
└───────────────┘ /api/ai/…   │  Strumenti di Scrivistorie ◄──────────┼─── codex-acp, gemini…
                              │  (leggi, cerca, proponi, commenta)   │    via MCP
                              │      │                               │
                              │      ▼                               │
                              │  cs-core: operazioni, commenti       │
                              └──────────────────────────────────────┘
```

Un crate nuovo, **`cs-ai`**, contiene:

- il modello della conversazione;
- il tratto `Motore`, con le due realizzazioni `Api` e `Agente`;
- gli strumenti di Scrivistorie;
- la costruzione del contesto.

Il server aggiunge le rotte `/api/ai/…`, gli eventi sul WebSocket e la scheda nel browser.

### Il tratto `Motore`

```rust
#[async_trait]
pub trait Motore: Send + Sync {
    /// Manda un messaggio dell'utente e restituisce gli eventi della risposta, uno alla volta.
    async fn invia(&self, conv: &mut Sessione, msg: Messaggio, out: mpsc::Sender<Evento>) -> Result<Esito>;
    /// Interrompe la risposta in corso.
    async fn ferma(&self, conv: &Sessione) -> Result<()>;
    /// Che cosa sa fare: strumenti, immagini in ingresso, ripresa di una sessione…
    fn capacita(&self) -> Capacita;
}

pub enum Evento {
    Testo(String),                 // un pezzo della risposta
    Pensiero(String),              // ragionamento, se il motore lo mostra
    Strumento { id, nome, stato }, // l'AI usa uno strumento (letto, cercato, proposto)
    Permesso { id, domanda, scelte }, // l'agente chiede il permesso per qualcosa
    Proposta(PropostaId),          // nuova proposta di modifica
    Uso { token_in, token_out, costo }, // costo della risposta
    Fine { motivo },
    Errore(String),
}
```

## Le due strade

### Agenti CLI: il protocollo ACP

Gli agenti da riga di comando non si guidano tutti allo stesso modo. Il modo comune è l'**Agent Client Protocol** (ACP): JSON-RPC su stdin e stdout, nato con Zed e ormai parlato da molti agenti, direttamente o con un adattatore. Scrivistorie fa la parte del "client", cioè dell'editor:

| Agente | Comando ACP |
| --- | --- |
| Claude Code | `claude-agent-acp` (adattatore di Zed, da installare a parte) |
| Codex | `codex-acp` |
| Gemini CLI | `gemini --experimental-acp` |
| GitHub Copilot CLI | `copilot --acp --stdio` |
| OpenCode | `opencode acp` |
| Goose | `goose acp` |
| Mistral Vibe, Kimi, Cline, Cursor… | ognuno il suo, configurabile |

Che cosa usa Scrivistorie del protocollo:

- `initialize`: versione e capacità. Scrivistorie dichiara `fs.readTextFile` e `fs.writeTextFile` (vedi sotto), non il terminale;
- `session/new`, con:
  - la cartella di lavoro;
  - i **server MCP** da dare all'agente, cioè il server di Scrivistorie;
- `session/prompt` per ogni messaggio. La risposta arriva come notifiche `session/update`:
  - pezzi di testo e di ragionamento;
  - uso degli strumenti;
  - piano;
- `session/request_permission`: l'agente chiede il permesso, e il pannello mostra la domanda con le scelte;
- `session/cancel` per fermare;
- `session/load`, se l'agente lo sa fare, per riprendere una conversazione dopo un riavvio.

L'accesso dell'agente, cioè l'abbonamento o la chiave, resta suo: Scrivistorie non lo tocca. Se l'agente non è autenticato, il pannello lo dice e mostra il comando per farlo (`claude setup-token`, `codex login`…).

Per il Rust c'è il crate `agent-client-protocol` (Zed), con i tipi del protocollo e la connessione su stdio.

**Ripiego senza ACP**, solo per Claude Code: `claude -p --input-format stream-json --output-format stream-json --verbose` con `--mcp-config`, `--permission-mode` e `--resume <sessione>`. Serve se l'adattatore non è installato. Lo si fa dopo, solo se serve davvero.

#### Che cosa vede e tocca l'agente

Un agente CLI nasce per lavorare su file: legge, modifica, lancia comandi. Due possibilità:

- **A. Solo gli strumenti di Scrivistorie** (*proposta*). L'agente parte in una cartella vuota sua (`<dati>/ai/agenti/<conversazione>/`) e vede i testi solo attraverso il server MCP di Scrivistorie:
  - legge un oggetto in Markdown;
  - cerca;
  - propone una modifica;
  - commenta.

  Le scritture su file chieste via `fs/write_text_file` diventano proposte, mai scritture vere. Le sue modifiche passano tutte dal sistema delle proposte, con l'impronta dei blocchi.
- **B. La cartella dello spazio**: l'agente lavora direttamente sui file JSON degli oggetti. Più potente, ma:
  - i file JSON non sono fatti per essere riscritti da un modello;
  - una modifica sbagliata rompe un oggetto;
  - si perde la revisione blocco per blocco.

  Il watcher vedrebbe le modifiche come cambiamenti esterni.

Con A, per Claude Code si disattivano gli strumenti di scrittura e la shell (`--disallowedTools` dove l'agente lo permette, o permessi negati a ogni richiesta). Gli agenti che non permettono di toglierli chiedono il permesso, e il pannello lo nega per tutto ciò che non è uno strumento di Scrivistorie, salvo scelta diversa dell'utente.

### Modelli via API

Una sola realizzazione copre quasi tutto: il formato **Chat Completions di OpenAI**, che parlano anche OpenRouter, Mistral, DeepSeek, Groq, Together, Ollama, LM Studio, llama.cpp server, vLLM e il punto d'accesso compatibile di Gemini. Non ancora realizzato: il formato **Messages di Anthropic**, per usare Claude direttamente con le sue funzioni (cache del prompt, ragionamento).

Un **fornitore** si configura con:

```toml
[[ai.fornitori]]
id = "openrouter"
nome = "OpenRouter"
formato = "openai"                       # l'unico per ora ("anthropic" non è realizzato)
indirizzo = "https://openrouter.ai/api/v1"
chiave = { env = "OPENROUTER_API_KEY" }  # oppure { portachiavi = "scrivistorie/openrouter" }
modelli = ["anthropic/claude-sonnet-4.5", "google/gemini-2.5-pro"]   # preferiti; l'elenco completo da /models
intestazioni = { "HTTP-Referer" = "https://scrivistorie.app", "X-Title" = "Scrivistorie" }

[[ai.fornitori]]
id = "ollama"
nome = "Ollama (locale)"
formato = "openai"
indirizzo = "http://localhost:11434/v1"
```

Che cosa fa il motore API:

- **risposta a pezzi** (SSE), con l'uso dei token e il costo nell'ultimo pezzo. OpenRouter dà anche il costo;
- **strumenti** (`tools` / `tool_calls`). Sono gli stessi strumenti di Scrivistorie che l'agente CLI riceve via MCP. Scrivistorie li esegue e rimanda il risultato al modello, fino a una risposta senza strumenti, con un limite di giri;
- **modelli senza strumenti**: per i modelli locali piccoli il contesto va tutto nel messaggio, e le modifiche si chiedono in un formato fisso, cioè blocchi con l'id, che Scrivistorie trasforma in proposte;
- **elenco dei modelli** da `GET /models`, dove c'è, con prezzo e lunghezza del contesto per OpenRouter.

Client HTTP: `reqwest` con lo streaming, già usabile da tokio; nessun SDK in più.

#### Le chiavi

Mai nei file degli spazi, mai nel `config.toml` in chiaro. Tre modi, in quest'ordine:

1. il **portachiavi del sistema**, con il crate `keyring` (Secret Service su Linux, Keychain su macOS, Credential Manager su Windows). L'interfaccia scrive lì la chiave inserita;
2. una **variabile d'ambiente** indicata nella configurazione;
3. un **comando** che stampa la chiave (`chiave = { comando = "pass show openrouter" }`).

L'API di Scrivistorie non restituisce mai una chiave: dice solo se c'è.

## Gli strumenti di Scrivistorie

Gli stessi per i due motori: via MCP per gli agenti, come `tools` per le API. Un solo elenco in `cs-ai`, con la descrizione in JSON Schema.

| Strumento | Che cosa fa | Scrive? |
| --- | --- | --- |
| `leggi_oggetto(id, da?, a?)` | testo in Markdown, con l'id di ogni blocco come commento (`<!-- b:018f… -->`); campi e relazioni in testa | no |
| `albero(id?)` | figli di un oggetto o radici dello spazio, con tipo e titolo | no |
| `cerca(testo, tipo?)` | ricerca nello spazio: oggetti e frammenti | no |
| `collegati(id)` | relazioni e "collegato da", con i campi principali | no |
| `schema()` | tipi e campi, per sapere che cosa esiste | no |
| `proponi_modifica(oggetto, blocchi)` | sostituisce, inserisce o cancella blocchi. Ogni blocco porta l'id e l'impronta letta; il testo è in Markdown | proposta |
| `proponi_campo(oggetto, campo, valore)` | valore di un campo, controllato con lo schema | proposta |
| `proponi_oggetto(genitore, tipo, titolo, testo)` | elemento nuovo, per esempio una scheda personaggio | proposta |
| `commenta(oggetto, blocco, citazione, testo)` | commento sul testo, con autore l'AI | sì, subito (un commento non cambia il testo) |

Le proposte non toccano il file finché l'utente non accetta. Con la modalità "applica subito" (scelta per conversazione) diventano operazioni normali, con autore l'AI.

### Server MCP

Il server di Scrivistorie espone gli strumenti come server MCP, con il crate `rmcp` (l'SDK Rust ufficiale). Due trasporti:

- **HTTP** su `/mcp`, sullo stesso indirizzo dell'app, con un token di sessione legato a una conversazione. È quello che Scrivistorie passa agli agenti in `session/new` (o con `--mcp-config`);
- **stdio**, con `scrivistorie-server mcp --data <cartella> --space <id>`. Serve per usare Scrivistorie da un agente aperto in un terminale, fuori dall'app, per esempio Claude Code con `claude mcp add scrivistorie -- scrivistorie-server mcp …`.

Il token MCP di una conversazione vale solo per il suo spazio, con i permessi di chi l'ha aperta, e scade quando la conversazione si chiude.

## Le proposte

Una modifica dell'AI è una **proposta**: un insieme di operazioni (`UpdateBlock`, `InsertBlock`, `DeleteBlock`, `SetField`…) con le impronte dei blocchi di partenza, legato a una conversazione.

- **Nell'editor**:
  - il testo proposto si vede sopra quello attuale, come differenza: tolto barrato, aggiunto sottolineato, a colori;
  - ogni blocco ha Accetta e Rifiuta;
  - in testa c'è "Accetta tutto" e "Rifiuta tutto".
- **Nel pannello di dialogo** la proposta compare come scheda nel filo della conversazione, con un riassunto ("3 paragrafi in *Capitolo 2*") e un collegamento che apre il testo.
- **Superata**: se l'utente cambia un blocco dopo la lettura dell'AI, l'impronta non torna e quella parte della proposta si segna come superata. Si può:
  - rifiutare;
  - chiedere all'AI di rifarla sul testo nuovo;
  - accettare lo stesso, dopo aver visto la differenza.
- **Accettata**: diventa una normale `apply_ops`, con autore l'utente e una nota "proposta da <motore>". Si annulla come ogni altra modifica.

Dove stanno le proposte aperte: vedi "Da decidere", punto 4. La fase 9 ("suggerimenti da accettare o rifiutare") userà lo stesso meccanismo per le proposte delle persone: si costruisce qui in modo che vada bene a tutte e due.

## Il contesto

Prima di ogni messaggio il pannello mostra in una riga che cosa parte, con i **gettoni** del contesto, ognuno si può togliere:

- 📄 **l'oggetto aperto** nella scheda accanto, per intero o solo la selezione;
- ✂️ **la selezione**, se c'è, con i blocchi intorno come contesto breve;
- 🌳 **i figli** (un capitolo con le sue scene);
- 🔗 **gli elementi collegati** dallo schema: personaggi, luoghi e oggetti di una scena, con i loro campi (alias, descrizione);
- 📌 **elementi aggiunti a mano**, trascinati dall'albero nel pannello o scelti con `@`.

Accanto, una stima dei token e la lunghezza massima del modello. Con gli strumenti, il modello può leggere da sé altri oggetti; ogni lettura compare nel filo ("ha letto *Anna*"), così si sa sempre che cosa ha visto.

Il **prompt di sistema** dice al modello:

- che lavora su un testo narrativo in Scrivistorie;
- come sono fatti i blocchi;
- che le modifiche si propongono con gli strumenti;
- la lingua dell'utente.

Ogni spazio può aggiungere le sue **istruzioni**, per esempio "romanzo in prima persona, passato remoto, registro asciutto", in un campo dello spazio.

## Il pannello di dialogo

È una scheda nuova nei pannelli dell'editor, tipo `dialogo`, accanto alle schede dei testi. Si apre:

- dal menu **AI → Nuovo dialogo** (scorciatoia `Ctrl+Shift+A`), a destra del testo attivo;
- dal menu contestuale di una selezione: **Chiedi all'AI…**;
- dal menu di una riga dell'albero: **Parla di questo elemento con l'AI**.

```
┌─ Dialogo: Capitolo 2 ───────────────────────────── ✕ ┐
│ Motore: [Claude Code ▾]   Modello: [predefinito ▾]   │
├──────────────────────────────────────────────────────┤
│  Tu: Il dialogo tra Anna e Mario è troppo lungo,     │
│      accorcialo senza perdere la lite.               │
│                                                      │
│  AI: ha letto Capitolo 2 · ha letto Anna, Mario      │
│      Ho tolto le ripetizioni nella seconda metà…     │
│   ┌ Proposta: 4 paragrafi in Capitolo 2 ─────────┐   │
│   │ Mostra nel testo · Accetta tutto · Rifiuta   │   │
│   └──────────────────────────────────────────────┘   │
│      1.240 token · 0,004 €                           │
├──────────────────────────────────────────────────────┤
│ [📄 Capitolo 2 ✕] [🔗 Anna ✕] [🔗 Mario ✕]  ~3.100 tok │
│ ┌──────────────────────────────────────────────────┐ │
│ │ Scrivi…                                   [Invia]│ │
│ └──────────────────────────────────────────────────┘ │
└──────────────────────────────────────────────────────┘
```

Dettagli:

- **intestazione**: il motore e il modello, cambiabili prima del primo messaggio. Dopo, per gli agenti, il motore resta quello: la sessione è sua;
- **filo**:
  - messaggi in Markdown;
  - uso degli strumenti compresso in una riga;
  - ragionamento ripiegato;
  - proposte come schede;
  - richieste di permesso con i pulsanti;
- **durante la risposta**: il pulsante Invia diventa Ferma;
- **conversazioni passate** in un elenco (menu AI → Dialoghi), per spazio, con titolo e data; si riaprono e si continuano.

### Azioni rapide

Sulla selezione, nella barra degli strumenti e nel menu contestuale, c'è **✨ AI ▾** con:

- Correggi (ortografia e grammatica, senza toccare lo stile);
- Riscrivi;
- Accorcia;
- Allunga;
- Continua da qui;
- Traduci in…;
- Riassumi (risposta nel pannello, non nel testo).

Ogni azione è un **comando**: un prompt con segnaposto (`{selezione}`, `{oggetto}`, `{lingua}`), il motore preferito e dove va il risultato (proposta nel testo, commento, risposta nel pannello). L'utente può:

- cambiare i comandi di partenza;
- aggiungerne di suoi, per esempio "Controlla la coerenza con la scheda del personaggio";
- usarli nel pannello con `/nome`.

Un'azione rapida non apre per forza un pannello. La proposta compare direttamente nel testo, con una conversazione breve legata, da aprire se si vuole continuare.

## Dove stanno i dati

| Cosa | Dove |
| --- | --- |
| Fornitori, agenti, modello predefinito, comandi dell'utente | `config.toml` di Scrivistorie, sezione `[ai]` |
| Chiavi | portachiavi del sistema, variabile d'ambiente o comando |
| Istruzioni dello spazio | `space.json`, campo `ai.istruzioni` |
| Conversazioni | da decidere (punto 3) |
| Proposte aperte | da decidere (punto 4) |
| Registro delle chiamate (motore, modello, token, costo, durata; niente testi) | `<dati>/ai/registro.jsonl` |

## API

| Rotta | Che cosa fa |
| --- | --- |
| `GET /api/ai/motori` | motori configurati: fornitori API con i modelli, agenti trovati nel `PATH` con lo stato dell'accesso |
| `POST /api/ai/motori/prova` | prova un fornitore o un agente: risponde? è autenticato? |
| `PUT /api/ai/fornitori/{id}/chiave` | salva una chiave nel portachiavi |
| `GET /api/spaces/{space}/ai/dialoghi` | conversazioni dello spazio |
| `POST /api/spaces/{space}/ai/dialoghi` | conversazione nuova: motore, modello, contesto iniziale |
| `GET /api/spaces/{space}/ai/dialoghi/{id}` | messaggi e stato |
| `POST /api/spaces/{space}/ai/dialoghi/{id}/messaggi` | messaggio dell'utente con il contesto; la risposta arriva sul WebSocket |
| `POST /api/spaces/{space}/ai/dialoghi/{id}/ferma` | interrompe |
| `POST /api/spaces/{space}/ai/dialoghi/{id}/permessi/{req}` | risposta a una richiesta di permesso dell'agente |
| `GET /api/spaces/{space}/ai/proposte?oggetto=` | proposte aperte di un oggetto |
| `POST /api/spaces/{space}/ai/proposte/{id}/accetta` | accetta tutto o una parte (`blocchi`) |
| `POST /api/spaces/{space}/ai/proposte/{id}/rifiuta` | rifiuta tutto o una parte |
| `POST /api/spaces/{space}/ai/azioni/{comando}` | azione rapida su una selezione |
| `/mcp` | server MCP per gli agenti (token della conversazione) |

Eventi sul WebSocket:

- `ai_pezzo` (testo, ragionamento, strumento);
- `ai_permesso`;
- `ai_proposta`;
- `ai_fine`;
- `ai_errore`;
- `proposta_cambiata` (accettata, rifiutata, superata).

Permessi nuovi: `AiUse` (usare l'AI in uno spazio), `AiConfigure` (fornitori e chiavi).

## Codice

| Dove | Che cosa |
| --- | --- |
| `crates/cs-ai/src/lib.rs` | `Conversazione`, `Messaggio`, `Evento`, tratto `Motore`, gestore delle sessioni attive |
| `crates/cs-ai/src/config.rs` | fornitori, agenti, comandi; lettura delle chiavi |
| `crates/cs-ai/src/api/openai.rs`, `api/anthropic.rs` | motori API: richiesta, SSE, strumenti, uso e costo |
| `crates/cs-ai/src/agente.rs` | motore ACP: avvio del processo, `initialize`, `session/*`, permessi, chiusura |
| `crates/cs-ai/src/strumenti.rs` | gli strumenti di Scrivistorie, con lo schema JSON e l'esecuzione su `cs-core` |
| `crates/cs-ai/src/mcp.rs` | server MCP (HTTP e stdio) sopra gli strumenti |
| `crates/cs-ai/src/contesto.rs` | gettoni del contesto, Markdown con gli id dei blocchi, stima dei token |
| `crates/cs-ai/src/blocchi.rs` | dal Markdown dell'AI ai blocchi di Scrivistorie (riusa l'importazione Markdown) |
| `crates/cs-core/src/proposte.rs` | proposte: creazione, verifica delle impronte, accetta e rifiuta parziali |
| `crates/cs-web/src/ai.rs` | rotte, eventi, avvio dei motori |
| `web/src/dialogo.js` | scheda del dialogo: filo, gettoni, invio, permessi |
| `web/src/proposte.js` | differenze nell'editor (decorazioni Tiptap), Accetta e Rifiuta |
| `web/src/azioni.js` | menu ✨ AI sulla selezione |

Crate nuovi:

- `agent-client-protocol` (ACP);
- `rmcp` (MCP);
- `reqwest` con `stream`, `eventsource-stream` (SSE);
- `keyring`.

Tutti dietro una feature `ai`, attiva di predefinito, così si può compilare senza.

## Fasi di lavoro

| Fase | Contenuto | Prova |
| --- | --- | --- |
| **11.1** | `cs-ai` con conversazioni e motore API Chat Completions (OpenRouter, Ollama); configurazione e chiavi; scheda "Dialogo" con risposta a pezzi e contesto (oggetto aperto, selezione); conversazioni salvate | un dialogo con un modello locale e uno su OpenRouter; un server finto che risponde in SSE per le prove automatiche |
| **11.2** | Strumenti di sola lettura (leggi, albero, cerca, collegati, schema) nel motore API; righe "ha letto…" nel filo; gettoni dei collegati e dei figli | il modello legge da sé la scheda di un personaggio citato |
| **11.3** | Proposte: `proponi_modifica`, `proponi_campo`, `proponi_oggetto`, `commenta`; differenze nell'editor; Accetta e Rifiuta parziali; proposte superate | una proposta accettata in parte; un blocco cambiato a mano che rende superata la proposta |
| **11.4** | Agenti ACP: avvio, sessione, permessi, server MCP su HTTP; Claude Code (`claude-agent-acp`), Codex (`codex-acp`), Gemini CLI | un agente finto ACP per le prove automatiche; prova a mano con Claude Code e Codex |
| **11.5** | Azioni rapide e comandi dell'utente; istruzioni dello spazio; menu ✨ AI — **fatta** (vedi `ai-piano.md`) | Correggi su una selezione diventa una proposta nel testo |
| **11.6** | Registro e costi per spazio; limiti di spesa per dialogo e per giorno; ripresa delle sessioni ACP (`session/load`); «Applica subito» come destinazione di un'azione — **fatta**. Il formato Anthropic Messages è tolto (13 novembre): gli sviluppi restano neutrali rispetto ai fornitori (Chat Completions, ACP, MCP). Il server MCP su stdio per gli agenti fuori dall'app resta un'idea, fuori dal piano | registro, limiti e ripresa con il servizio finto e l'agente finto |

Fake per le prove: un server HTTP locale che imita Chat Completions in SSE, con strumenti, e un piccolo agente ACP scritto in Rust nei test. Così le prove automatiche non dipendono da chiavi o da rete.

## Rischi

- **ACP si muove ancora**. Il protocollo è alla versione 1, ma gli adattatori cambiano spesso. Ci si tiene alla parte stabile (`session/new`, `prompt`, `update`, `request_permission`, `cancel`) e si prova a ogni versione nuova degli agenti principali.
- **Gli agenti CLI fanno di più di quel che serve.** Shell, file, rete. Con l'opzione A i permessi si negano di predefinito. Va scritto chiaro nell'interfaccia che cosa si concede.
- **Testi lunghi.** Un romanzo non entra nel contesto di nessun modello. Il contesto parte piccolo (selezione, oggetto) e il modello legge il resto con gli strumenti. La stima dei token avvisa prima.
- **Modelli che sbagliano gli id dei blocchi.** Le proposte con id inesistenti o impronte sbagliate si rifiutano con un messaggio che torna al modello, così si corregge da solo.
- **Costi.** Limite facoltativo di spesa per conversazione e per giorno, con avviso.

## Da decidere

**Deciso** (29 novembre 2026): tutte queste domande hanno una risposta in `docs/ai-piano.md`,
§2 «Decisioni» (D1–D10), e la fase 11 è fatta con quelle. Le domande restano qui com'erano
poste, per memoria.

1. **Che cosa vede un agente CLI**: solo gli strumenti di Scrivistorie (A, proposta) o anche la cartella dello spazio (B)? Con A tutte le modifiche passano dalle proposte; con B l'agente può fare di più, ma sui file JSON.
2. **Modifiche dell'AI**: sempre proposte da accettare, con "applica subito" come scelta per conversazione (proposta)? Oppure applicate subito di predefinito, e annullabili?
3. **Dove si salvano le conversazioni**:
   - nella cartella dello spazio (`<spazio>/.scrivistorie/dialoghi/`), così viaggiano con i testi e con la sincronizzazione;
   - fuori, nella cartella dei dati di Scrivistorie, così restano private e non si mischiano ai testi.
4. **Dove stanno le proposte aperte**: in file accanto all'oggetto, così sopravvivono ai riavvii e alla sincronizzazione e la fase 9 le ritrova, oppure solo in memoria e nella cache?
5. **Agenti da sostenere subito**: Claude Code e Codex con ACP, più Gemini CLI? Serve anche il ripiego `claude -p` senza adattatore?
6. **Fornitori API da preparare già configurati**: OpenRouter e Ollama (proposta), più OpenAI, Anthropic, Mistral, LM Studio?
7. **Numero della fase**: la tengo come fase 11, dopo la sincronizzazione, ma si può fare prima delle fasi 7–10. Le serve solo il meccanismo delle proposte, che anticipa una parte della 9.

## Fonti

- Agent Client Protocol: https://agentclientprotocol.com/protocol/overview
- Comandi ACP degli agenti: https://codecompanion.olimorris.dev/configuration/adapters-acp
- Claude Code senza interfaccia (`claude -p`, `stream-json`, `--mcp-config`): https://code.claude.com/docs/en/headless
- OpenRouter, API: https://openrouter.ai/docs/api-reference/overview
- Crate `agent-client-protocol` e `rmcp`: https://docs.rs/crate/agent-client-protocol-rmcp/0.11.0/source/Cargo.toml

## Integrazione della verifica — 9 novembre 2026

**Esito: il documento è una buona base architetturale, ma non è ancora completo né direttamente attuabile.** Prima dell'implementazione servono un contratto lossless fra Markdown, id e hash, la state machine di proposte
e run, scelte di persistenza/recovery e i confini di autorizzazione; alcune affermazioni ACP/API richiedono inoltre correzioni. Questa appendice **integra e, dove indicato, corregge il testo precedente**, che resta
invariato; in caso di conflitto operativo vale quanto segue.

Le etichette distinguono **correzione fattuale** (fonte ufficiale), **vincolo emerso dal codice** (stato attuale del repository) e **decisione/aggiunta progettuale** (requisito da specificare). Le limitazioni del primo
incremento sono **raccomandazioni di perimetro**, non nuove funzionalità né presunte limitazioni dei protocolli.

### 1. Decisioni bloccanti e perimetro iniziale raccomandato

Le voci «Da decidere» 1–4 non possono restare aperte fino alle fasi che già promettono conversazioni salvate, proposte condivise con la fase 9 e agenti confinati. È opportuna una breve fase **11.0 di specifica e vertici
architetturali**, senza ampliare il prodotto.

| Decisione da chiudere | Perché è bloccante | Entro |
| --- | --- | --- |
| Codec AI e schema delle operazioni | il Markdown d'esportazione non conserva identità e precondizioni | 11.1 per il contesto; 11.3 per le scritture |
| Persistenza di conversazioni, run, eventi e proposte | 11.1 dice già «conversazioni salvate»; recovery e replay dipendono da questa scelta | prima di 11.1 |
| Profili provider, usage, timeout e cancellazione | determinano il contratto di `Motore`, non soltanto dettagli HTTP | prima di 11.1 |
| Precondizioni, accettazione parziale, provenienza e undo | determinano il formato della proposta e l'integrazione con `apply_ops` | prima di 11.3 |
| ACP v1, trasporto MCP e threat model degli agenti | capability, stdio/HTTP e isolamento cambiano l'architettura di 11.4 | prima di 11.4 |
| Configurazione, istruzioni dello spazio e nuovo tipo di scheda | i modelli attuali non le contengono e il `Pane` non è generico | prima di 11.1/11.5 |

**Raccomandazioni di perimetro per il primo incremento:**

- partire dai motori API e da **una proposta per singolo oggetto**, con revisione umana predefinita; rinviare «applica subito», senza introdurne una seconda semanticamente diversa;
- per gli agenti adottare **solo l'opzione A**, mai i JSON dello spazio; non pubblicizzare `fs.writeTextFile` finché non esiste un filesystem virtuale coerente, e non pubblicizzare affatto filesystem/terminale se gli strumenti
  MCP bastano;
- limitare inizialmente il codec a paragrafi, titoli, cambi di scena e mark coperti da test di equivalenza; **rifiutare** riferimenti, immagini, blocchi sconosciuti, tabelle e contenitori annidati non rappresentabili
  senza perdita, invece di convertirli in testo diverso;
- finché `session/load` non è implementato e verificato, la cronologia ACP riaperta è **sola lettura** e un nuovo invio crea una nuova sessione: non promettere la continuazione del contesto dell'agente;
- mantenere un solo run attivo per conversazione e un server autoritativo; sincronizzazione multi-writer di conversazioni/proposte e fallback Claude headless restano successivi.

### 2. Il round-trip Markdown non esiste ancora e le proposte richiedono dati strutturati

- **Vincolo del codice.** `cs_export::to_markdown` lavora su `ExportDoc`, non emette commenti `b:<id>` né hash; i riferimenti diventano la sola ancora e un blocco `Unknown` diventa un commento (`crates/cs-export/src/markdown.rs:19-47`, `:107-129`, `:391-410`).
  Non è quindi il formato di lettura AI descritto alla riga 196.
- **Vincolo del codice.** Il parser d'importazione crea nuovi `Block`/UUID e nuovi id delle voci, mentre i commenti HTML non vengono interpretati come identità (`crates/cs-import/src/markdown.rs:215-228`, `:318-332`, `:508-520`, `:603-615`,
  `:654-715`). «Riutilizzare l'importazione Markdown» senza un adapter perderebbe id e strutture e invaliderebbe gli hash.
- **Decisione progettuale.** Definire un codec AI versionato, distinto dall'export destinato alle persone: ogni lettura restituisce oggetto, id dei blocchi, `base` ottenuta dal server e payload; ogni scrittura usa un
  documento strutturato validato con JSON Schema, per esempio operazioni `update`, `insert`, `delete`, `set_field`, `new_object`, non un intero Markdown da riimportare. Lo stesso schema vale per tool API/MCP e per il
  formato fisso dei modelli senza tool.
- **Decisione progettuale.** Il server conserva la snapshot letta e ricava da essa id/hash autorizzati: un `base` dichiarato dal modello è un riferimento da verificare, non una prova. Gli id dei nuovi blocchi/oggetti
  vengono allocati dal server; il modello riceve riferimenti temporanei locali alla proposta se deve collegare più operazioni.
- **Vincolo del codice.** `ObjectView.hashes` e le operazioni sui blocchi riguardano il **primo livello**; l'hash comprende però i discendenti (`crates/cs-core/src/lib.rs:101-114`, `crates/cs-model/src/object.rs:200-203`, `crates/cs-model/src/block.rs:172-205`). Una modifica annidata va quindi compilata come
  sostituzione del blocco radice, oppure richiede nuove operazioni: non va accettato un id annidato come se fosse indirizzabile da `UpdateBlock`.
- **Vincolo del codice.** `UpdateBlock` e `DeleteBlock` hanno `base`, ma `InsertBlock.after`, `MoveBlock` e `SetField` non hanno una precondizione equivalente (`crates/cs-core/src/ops.rs:17-67`). La proposta deve registrare anche valore precedente del
  campo, ancora e ordine/revisione osservati; il server deve confrontarli nella stessa accettazione atomica, altrimenti accettazioni parziali e modifiche concorrenti possono perdere aggiornamenti senza produrre un conflitto.
- **Vincolo del codice.** `apply_ops` applica un lotto intero e verifica i conflitti prima della persistenza (`crates/cs-core/src/ops.rs:1-6`, `:90-187`; `crates/cs-core/src/lib.rs:691-748`). Non basta filtrare il vettore per «Accetta una parte»: servono dipendenze
  fra operazioni e una nuova validazione atomica del sottoinsieme. Nel primo incremento è raccomandato accettare parzialmente soltanto gruppi indipendenti.
- **Correzione operativa.** «Accetta lo stesso» una proposta superata non può significare chiamare `apply_ops` con il vecchio `base`: il server la respingerebbe. Dopo il confronto, l'utente deve creare un **rebase
  esplicito** sulla versione corrente e confermarne il nuovo diff; nessuna scrittura forzata implicita.
- **Decisione progettuale.** Persistire per ogni proposta versione/schema, spazio e oggetto, conversazione/run, operazioni canoniche e payload originale, precondizioni, stato e versione di ogni parte, esiti ed errori.
  Accetta/rifiuta devono essere idempotenti e rientrare in una state machine che distingua aperta, superata, parzialmente accettata e terminali.

### 3. Persistenza, WebSocket, concorrenza e annullamento vanno progettati insieme

- **Decisione preliminare obbligata.** Le proposte non possono restare solo in memoria/cache se devono sopravvivere a riavvio o alimentare la fase 9. Si raccomandano conversazioni AI private **fuori dalla cartella
  sincronizzata dello spazio** e proposte canonicali durevoli, con formato versionato; prima di 11.1 vanno fissati retention, backup/export, eliminazione e una eventuale futura sincronizzazione. Token, segreti, working
  directory e log di processo non si sincronizzano mai.
- **Vincolo del codice.** Il watcher riconosce soltanto `spaces/<space>/objects/<id>.json` (`crates/cs-store/src/watch.rs:26-66`) e `Object` rifiuta campi sconosciuti (`crates/cs-model/src/object.rs:46-76`). File «accanto all'oggetto» o nuove chiavi nell'oggetto non diventano automaticamente
  persistenti, indicizzati o sincronizzati: richiedono un formato e un percorso espliciti.
- **Decisione progettuale.** Salvare transazionalmente stato canonico di conversazione/run e record outbox/evento; al boot, run attivi diventano `interrupted`, senza ritentare automaticamente tool o addebiti. `session/load`
  ripristina al massimo il contesto ACP, non prova che una richiesta HTTP o un effetto locale interrotto sia completato.
- **Vincolo del codice.** Il WebSocket attuale è un `broadcast` di eventi con soli id, senza cursore/replay; in caso di ritardo emette un generico `resync` (`crates/cs-web/src/ws.rs:1-5`, `:37-60`; `crates/cs-core/src/event.rs:1-10`). Questo basta per
  ricaricare oggetti, non per ricostruire token e terminali di una risposta AI.
- **Decisione progettuale.** Ogni evento AI porta `schema_version`, `event_id`, spazio, conversazione, run, `seq` crescente per conversazione e payload; il client deduplica e rileva buchi. Alla riconnessione il server
  ritrasmette da un log durevole oppure richiede `resync` e il client ricarica lo stato canonico; definire heartbeat, backpressure, code e un solo evento terminale logico per run.
- **Decisione progettuale.** Serializzare i run con transizione atomica `queued/running/cancelling → completed/failed/cancelled/interrupted`; una seconda richiesta riceve 409 oppure viene accodata per scelta esplicita. Messaggi, azioni, stop, permessi e accetta/rifiuta hanno
  `client_request_id` persistente con fingerprint del payload; i tool di scrittura hanno una chiave di deduplicazione distinta dall'id JSON-RPC.
- **Decisione progettuale.** `ferma` indirizza un `run_id` e propaga un cancellation token a HTTP/SSE, parser, tool e processi, impedendo nuovi giri. Distinguere stop locale, cancellazione upstream confermata e
  uso/costo ignoti; non ripetere automaticamente una POST dopo byte ricevuti, errore ambiguo o effetto locale. Connect/idle/deadline, limiti di giri, token/costo, byte e tempo sono parte di 11.1.
- **Correzione fattuale sullo stato attuale.** `apply_ops` registra soltanto `Actor.user` in `updated_by`, senza nota o provenienza AI (`crates/cs-core/src/auth.rs:11-23`; `crates/cs-core/src/lib.rs:563-569`); anche il commento memorizza l'UUID dell'attore (`crates/cs-core/src/comment.rs:108-126`).
  Servono metadati server-side separati per utente che accetta, motore/modello, conversazione/run/proposta e istante: il modello non può autoattribuirseli.
- **Correzione fattuale sullo stato attuale.** L'undo esistente è la history locale Tiptap (`web/src/toolbar.js:33-35`, `:127-134`), non una cronologia server di `apply_ops`. Per rendere vera «si annulla come ogni altra modifica»,
  conservare prima/dopo e operazioni inverse con precondizioni; l'undo è una nuova operazione dell'utente, soggetta a conflitto se il testo è cambiato, non una sovrascrittura cieca.

### 4. ACP: correzioni di protocollo, capability e comandi

- **Correzione fattuale.** Il piano deve dichiarare **ACP v1 stabile** e negoziare `protocolVersion: 1`; la v2 è draft e non è un aggiornamento drop-in. In v1 contenuti, pensieri, tool e piano arrivano in `session/update`, ma l'esito
  finale arriva anche nella risposta RPC a `session/prompt` con `stopReason`. `session/cancel` è una notifica di annullamento del turno, non una risposta RPC né la terminazione del processo ([ACP v1 prompt turn](https://agentclientprotocol.com/protocol/v1/prompt-turn), [versioning](https://github.com/agentclientprotocol/agent-client-protocol#versioning)).
- **Precisazione fattuale.** Le capability `fs.readTextFile`/`fs.writeTextFile` abilitano le richieste Agent → Client `fs/read_text_file`/`fs/write_text_file`; se si dichiara scrittura, il contratto richiede stato osservabile coerente. Per questo il
  primo incremento A dovrebbe ometterla invece di rispondere «successo» senza read-after-write ([ACP v1 filesystem](https://agentclientprotocol.com/protocol/v1/file-system)).
- **Precisazione fattuale.** `session/load` richiede `agentCapabilities.loadSession` e replaya la history; `session/resume` è una capability e una semantica distinta, senza replay. Salvare un session id non garantisce che un'altra versione dell'agente
  lo riapra. MCP stdio è il minimo comune; HTTP richiede `mcpCapabilities.http`, quindi `/mcp` non può essere l'unico percorso ([ACP v1 session setup](https://agentclientprotocol.com/protocol/v1/session-setup), [initialization](https://agentclientprotocol.com/protocol/v1/initialization)).

| Agente | Verifica del comando al 9 novembre 2026 |
| --- | --- |
| Claude Code | `claude-agent-acp`, adapter separato per Claude Agent SDK nel progetto ACP; «adattatore di Zed» è incompleto ([fonte](https://github.com/agentclientprotocol/claude-agent-acp)) |
| Codex | `codex-acp`, adapter installato separatamente ([fonte](https://github.com/agentclientprotocol/codex-acp#installation)) |
| Gemini CLI | **correzione:** `gemini --acp`, non `--experimental-acp`; il vecchio alias non va promesso senza verifica ([fonte](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/acp-mode.md)) |
| GitHub Copilot CLI | `copilot --acp --stdio` confermato, ma ACP resta public preview ([fonte](https://docs.github.com/en/copilot/reference/acp-server)) |
| OpenCode / Goose | `opencode acp` e `goose acp` confermati ([OpenCode](https://opencode.ai/docs/acp/), [Goose](https://github.com/block/goose/blob/main/documentation/docs/gdk/acp/index.md)) |
| Altri agenti | comando, autenticazione, load/resume, MCP HTTP e restrizioni tool vanno riverificati sulla versione installata; non esiste una matrice ufficiale uniforme |

Il ripiego `claude -p … stream-json` resta opzionale e richiede un adapter separato; per delta fini serve `--include-partial-messages`. `--disallowedTools` è verificato per Claude CLI, **non** come argomento universale di `claude-agent-acp` o degli altri agenti
([CLI reference](https://code.claude.com/docs/en/cli-reference), [headless](https://code.claude.com/docs/en/headless)). Versioni degli eseguibili, capability e comandi effettivi vanno registrati a runtime e coperti da test, senza fissare nel piano gli snapshot correnti.

### 5. «Solo strumenti Scrivistorie» non è ancora un confine di sicurezza

- **Correzione fattuale.** Una cwd vuota, `terminal: false` e rifiuti dei permessi non costituiscono una sandbox: i tool nativi restano nel processo e le permission request ACP sono advisory. Per l'opzione A servono almeno
  ambiente/HOME/config minimi, argv senza shell, tool nativi realmente rimossi, process group e cleanup dei figli, limiti di risorse e rete/credenziali deliberate. Se si promette resistenza a prompt injection o agente
  compromesso, serve anche isolamento OS dell'intero processo; altrimenti l'UI deve chiamare A una limitazione cooperativa, non una sandbox ([ACP security](https://agentclientprotocol.com/protocol/v1/security), [Claude sandboxing](https://code.claude.com/docs/en/sandboxing)).
- **Decisione progettuale MCP.** Il bearer `/mcp` è un token applicativo casuale, distinto da token app, sessione ACP ed eventuale sessione MCP: solo in `Authorization: Bearer`, associato a utente/spazio/conversazione/client e
  scope minimi, con hash a riposo, TTL/rotazione/revoca. Ogni tool riverifica token, `AiUse`, appartenenza allo spazio, ACL sull'oggetto e capability; i parametri del modello non scelgono principal o spazio. Chiudere
  una scheda, archiviare una conversazione e riaprirla devono avere semantiche di revoca diverse e definite.
- **Vincolo del codice.** Oggi l'autenticazione accetta un token globale, anche in query per il WebSocket, e inserisce sempre `Actor::local()` (`crates/cs-web/src/auth.rs:39-72`, `:99-145`); l'`Authorizer` standalone concede tutto (`crates/cs-core/src/auth.rs:1-6`,
  `:40-52`). Il token scoped MCP e `AiUse`/`AiConfigure` richiedono quindi un principal reale e controlli dentro `cs-core`, non soltanto nuove rotte.
- **Decisione progettuale MCP.** Su HTTP usare loopback predefinito, validazione di `Origin` e `Host`, niente cookie impliciti o token in URL/log/argv; il bind locale non basta contro altri processi/DNS rebinding.
  Per stdio scegliere esplicitamente credenziale scoped oppure broker IPC autenticato oppure, solo nel caso standalone, same-OS-user trust: `--data`, `--space` e `--user` sono selettori, non autenticazione
  ([MCP authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization), [Streamable HTTP security](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http#security--endpoint)).
- **Precisazione fattuale.** `rmcp` è effettivamente l'SDK Rust ufficiale, ma il link finale del documento è il `Cargo.toml` di un adapter, non una fonte sufficiente. Fissare versione/feature dell'SDK e revisioni MCP
  supportate, con Streamable HTTP e test moderno/legacy per gli agenti reali; non confondere SSE MCP, SSE dei provider e WebSocket applicativo ([Rust SDK](https://github.com/modelcontextprotocol/rust-sdk), [trasporti MCP](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports)).
- **Decisione progettuale, prompt injection.** Testi, commenti, campi, risultati di ricerca/tool, errori remoti, history e richieste di permesso sono dati non fidati, mai istruzioni di sistema. La schermata di consenso
  deve coprire anche dati letti autonomamente e poi rinviati al provider: «ha letto Anna» a posteriori non soddisfa da solo «nessun dato fuori senza volerlo». Applicare grant per provider/risorse/strumenti,
  minimizzazione e revoca; niente fetch/upload generici o caricamento automatico di URL ([MCP tools security](https://modelcontextprotocol.io/specification/2026-07-28/server/tools#security-considerations), [OWASP LLM01](https://genai.owasp.org/llmrisk/llm01-prompt-injection/)).
- **Decisione progettuale, effetti e rendering.** `commenta` è una scrittura immediata e «applica subito» amplifica il rischio: richiedono grant e deduplicazione, non soltanto proposte ben formate. Validare ogni
  argomento lato server; sanificare Markdown/HTML/SVG, ANSI e caratteri invisibili/bidi, mostrare path/comandi/URL completi e non auto-aprire né auto-scaricare URI. Una difesa testuale dalla prompt injection non
  sostituisce ACL, conferme e isolamento.

### 6. Motori HTTP, configurazione, dipendenze e frontend: precisazioni necessarie

- **Correzione fattuale, usage/costi.** OpenAI richiede `stream_options: {"include_usage": true}` per l'usage in streaming; OpenRouter ora lo include automaticamente e depreca le opzioni di opt-in. Anthropic distribuisce usage fra `message_start` e
  `message_delta`. Il parser deve elaborare il frame finale prima di `Fine`, aggregare tutte le chiamate del giro tool e lasciare uso/costo opzionali dopo errori o stop ([OpenAI](https://platform.openai.com/docs/api-reference/chat/create#chat-create-stream_options), [OpenRouter usage](https://openrouter.ai/docs/use-cases/usage-accounting), [Anthropic streaming](https://platform.claude.com/docs/en/build-with-claude/streaming#event-types)).
- **Correzione fattuale, valuta e catalogo.** `usage.cost` OpenRouter è in USD; l'esempio in euro richiede conversione esplicita, altrimenti va mostrato USD. `costo` deve contenere valuta e stato parziale/ignoto, mai
  usare zero per «non disponibile». Prezzo, `context_length`, output massimo e capability di `/models` non sono universali e possono essere nulli; il costo consuntivo OpenRouter prevale sulla stima di listino ([OpenRouter models](https://openrouter.ai/docs/api/api-reference/models/get-models),
  [FAQ](https://openrouter.ai/docs/faq#credit-and-billing-systems)).
- **Precisazione fattuale, compatibilità.** «Una realizzazione» deve significare trasporto Chat Completions comune più **profili provider/modello**: parametri di output e ruoli, tool/tool_choice, reasoning e usage non
  sono uniformi. Accumulare tool call per indice/id, validare il JSON completo e gestire chiamate parallele; distinguere troncamento, rifiuto, errore HTTP, errore SSE dopo 200 e chiusura inattesa. Anthropic richiede un
  adapter che conservi anche blocchi thinking opachi necessari al round-trip, non soltanto `Pensiero(String)` ([Ollama compatibility](https://docs.ollama.com/openai), [Anthropic Messages](https://platform.claude.com/docs/en/api/messages)).
- **Decisione progettuale, privacy e budget.** Il contesto ricalcolato a ogni giro comprende tool, history e risultati, con spazio riservato a output/reasoning; prima della chiamata successiva verificare budget e
  consenso. Per routing OpenRouter rendere espliciti `require_parameters` e le opzioni di raccolta dati quando quei vincoli sono indispensabili; «locale» deriva dall'endpoint effettivo, non dal nome Ollama/LM Studio ([OpenRouter routing](https://openrouter.ai/docs/guides/routing/provider-selection)).
- **Correzione documentale minore.** La documentazione OpenRouter corrente usa `X-OpenRouter-Title`, non `X-Title`; `HTTP-Referer` resta opzionale. Il profilo Anthropic deve gestire versione/header di autenticazione senza assumere
  che ogni provider condivida soltanto Bearer. Errori del portachiavi e comando chiave richiedono timeout, output limitato e redazione ([OpenRouter authentication](https://openrouter.ai/docs/api_reference/authentication), [Anthropic authentication](https://platform.claude.com/docs/en/manage-claude/authentication#api-keys)).
- **Vincolo del codice, configurazione.** `Config` non contiene `[ai]` e la sua serializzazione riscrive soltanto i campi noti (`crates/cs-web/src/config.rs:38-56`, `:64-88`); `SpaceMeta` non contiene `ai.istruzioni` (`crates/cs-store/src/space.rs:11-30`, `:78-85`).
  Aggiungere queste chiavi a mano oggi non le rende operative e un successivo salvataggio può eliminarle: servono modelli versionati, default, round-trip TOML/JSON, API e permessi per modificare istruzioni che arrivano
  potenzialmente dalla sincronizzazione.
- **Vincolo del codice, frontend.** `Pane` distingue soltanto oggetto e grafo e monta sempre un `ObjectSession`/editor per il primo (`web/src/main.js:188-250`, `:311-389`); persistenza e dispatch WS hanno gli stessi tipi (`web/src/main.js:956-990`,
  `:1814-1870`). La scheda `dialogo` non è drop-in: richiede kind, routing, mount/unmount, restore e cleanup propri. Le decorazioni delle proposte devono inoltre coordinarsi con autosave, hash, stati `dirty/conflict/stale` e mirror
  di `ObjectSession` (`web/src/session.js:325-443`).
- **Vincolo del codice, MSRV/dipendenze.** Il workspace dichiara Rust **1.80** (`Cargo.toml:6-10`) e il lockfile non contiene ancora `reqwest`, `eventsource-stream`, `keyring`, `agent-client-protocol` o `rmcp`. Prima di scegliere versioni
  verificare MSRV e API delle dipendenze transitive con build su Rust 1.80, feature Tokio per processi/I/O, backend TLS/keyring sui tre OS e propagazione/opzionalità della feature `ai`; la versione del crate ACP
  non è la versione wire del protocollo.

### 7. Prove di accettazione minime e adeguamento delle fasi

La tabella delle fasi resta valida come sequenza di prodotto soltanto se **11.0** fissa i contratti sopra e se la persistenza dei run entra in 11.1, il codec e il modello canonico delle proposte precedono la UI di 11.3,
e MCP/sandbox/capability precedono l'abilitazione degli agenti di 11.4. Il supporto reale a load/resume, Anthropic e stdio esterno resta in 11.6 o successivo, senza presentarlo come già coperto dal fake.

- **Codec/proposte:** equivalenza semantica e hash invariato per blocchi non modificati; id/hash mancanti o estranei, costrutti non rappresentabili, inserimenti collegati, doppia accettazione, sottoinsiemi dipendenti,
  modifica concorrente e rebase confermato; undo dopo una successiva modifica deve dare conflitto.
- **Run/recovery/WS:** disconnessione dopo alcuni chunk con replay e resync, duplicati/buchi, crash dopo commit prima del publish, due POST identici, stessa chiave con payload diverso, race fra messaggi e fra stop/fine,
  riavvio con run `interrupted` e nessun tool ripetuto.
- **Provider:** chunk spezzati dentro UTF-8/JSON, più righe `data:`, tool call frammentate/parallele e JSON invalido, usage con/senza `choices`, errore dopo HTTP 200, chiusura senza `[DONE]`, stop con costo ignoto,
  timeout e divieto di retry ambiguo; contratti separati per profili OpenAI/OpenRouter/Anthropic.
- **ACP/processi:** handshake v1 e capability assenti, esito RPC dopo gli update, cancel ignorato, permesso tardivo, load con replay e resume senza, assenza MCP HTTP con stdio/fallimento esplicito, figli/background e
  cleanup allo shutdown; smoke test sulle build reali prima di dichiarare supportati i singoli comandi.
- **MCP/sicurezza:** token errato/scaduto/revocato, spazio o oggetto estraneo, downgrade ACL durante un tool, Origin/Host non validi, identità stdio, fake agent che ignora deny, path/symlink, lettura di HOME/env e prompt
  injection in documenti/tool/replay; il server deve negare gli effetti anche quando il modello viene ingannato.
- **Config/frontend/build:** round-trip di `[ai]` e `ai.istruzioni`, ACL sulle istruzioni, restore/chiusura della scheda dialogo, proposte durante editing e conflitto, redazione/rotazione dei log, build `ai` attiva
  e disattiva e verifica MSRV; test manuali dei portachiavi e delle CLI su Linux, macOS e Windows.

## Permessi degli agenti: solo i nomi esatti (20 dicembre 2026)

Quando un agente chiede il permesso per uno strumento, l'app lo dà da sola solo per quelli di
Scrivistorie. Bastava che il titolo **contenesse** «scrivistorie»: un comando di shell su un file
con quel nome passava. Ora il titolo dev'essere proprio uno strumento che esiste, in una delle
forme usate dagli agenti (`mcp__scrivistorie__commenta`, `scrivistorie/commenta`,
`commenta (scrivistorie MCP Server)`, `commenta`…); il resto si nega. Il titolo lo scrive
l'agente: resta un filtro, non un confine di sicurezza. Se un agente usa un'altra forma, i suoi
strumenti di Scrivistorie si negano: va aggiunta in `acp.rs`, `di_scrivistorie`.

Il `formato = "anthropic"` di un servizio non è realizzato: ora dà un errore di configurazione
invece di richieste nel formato sbagliato.
