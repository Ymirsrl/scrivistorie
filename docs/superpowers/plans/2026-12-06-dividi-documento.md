# Dividere un documento in figli — piano di lavoro

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** comando «Dividi…» (menu ⋮ dell'oggetto) e opzione d'importazione che spezzano il
testo di un documento in figli a ogni titolo di un livello scelto o a ogni cambio di scena;
nell'app il testo copiato resta nel padre con una proposta di eliminazione per figlio.

**Architecture:** una funzione pura `cs_model::split_body` decide i pezzi. `cs-core` crea i
figli e le proposte (`Core::split_object`) e accetta l'eliminazione di un intervallo
(`ProposalKind::Eliminazione` con `blocchi`). `cs-web` espone
`POST /api/spaces/{space}/objects/{id}/dividi` e applica `split_body` nell'importazione; il
frontend ha il dialogo, la voce di menu e il riquadro della proposta a margine.

**Tech Stack:** Rust (cs-model, cs-core, cs-import, cs-web, axum), JavaScript (Tiptap/ProseMirror,
esbuild in `web/`), Fluent (`locales/{it,en}`), Playwright per l'e2e.

**Spec:** `docs/superpowers/specs/2026-12-06-dividi-documento-design.md`

## Global Constraints

- Si parla e si scrive in italiano: commenti, nomi dei test, log, testi dell'interfaccia.
- **Commit e push li fa l'utente**: nessun passo di commit in questo piano; a fine task si
  lasciano le modifiche nell'albero di lavoro.
- Ogni chiave Fluent nuova in `locales/it/*.ftl` **e** `locales/en/*.ftl`, unica tra i file
  (`web.ftl` per il frontend, `server.ftl` per gli errori del server; in `cs-core` si usano
  le chiavi `core-…` che stanno in `server.ftl`).
- Se cambiano JS, traduzioni del frontend o CSS: `cd web && npm run build` (i file di
  `web/dist/` stanno nel repository).
- Prima di consegnare: `cargo test` dei crate toccati, `cargo clippy --workspace --tests` senza
  avvisi, e l'e2e nuovo. `export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` se il
  disco è stretto.
- Documentazione: sezione datata «(6 dicembre 2026)» nel documento del tema e, se cambia lo
  stato, `README.md`.
- Il campo `prima` di una proposta d'intervallo resta **vuoto** (sicurezza per le app vecchie).

## Review Focus

- **Documento cambiato tra anteprima e «Dividi»** (l'autore scrive in un altro pannello):
  la divisione lavora sul testo attuale al momento della richiesta, mai su quello
  dell'anteprima. Prova nel Task 3 (`dividere_usa_il_testo_attuale`).
- **Proposta d'intervallo vista da un'app vecchia**: senza `prima`, il ramo del blocco
  singolo deve fallire e non eliminare niente. Prova nel Task 2 (`intervallo_senza_prima`).
- **Accettare due volte o dopo aver già cancellato a mano metà capitolo**: i blocchi
  mancanti si saltano; se non ne resta nessuno, la proposta si chiude come accettata senza
  errore. Prova nel Task 2 (`intervallo_con_blocchi_gia_tolti`).
- **Lettore o commentatore che chiama l'API**: 403, niente figli creati. Prova nel Task 4.
- **Divisione che fallisce**: nessun figlio resta fuori dal cestino e nessuna proposta.
  Prova nel Task 3 (`divisione_fallita_non_lascia_niente`, errore prima di creare); il caso
  a metà si guarda in revisione.

---

### Task 1: `split_body` in `cs-model`

**Files:**
- Create: `crates/cs-model/src/split.rs`
- Modify: `crates/cs-model/src/lib.rs` (`mod split; pub use split::{split_body, Marker, Piece, Split};`)
- Test: in fondo a `crates/cs-model/src/split.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq)]
  pub enum Marker { Heading(u8), Scene }
  impl Marker {
      /// "titolo:2" → Heading(2) (1..=6), "scena" → Scene; altrimenti None.
      pub fn parse(s: &str) -> Option<Marker>;
      /// Inverso di parse.
      pub fn as_str(&self) -> String;
      /// I marcatori presenti nel testo, con quanti stacchi: titoli dal livello 1 al 6, poi la scena.
      pub fn found(body: &[Block]) -> Vec<(Marker, usize)>;
  }
  pub struct Piece { pub title: Option<String>, pub marker: Block, pub blocks: Vec<Block> }
  pub struct Split { pub before: Vec<Block>, pub pieces: Vec<Piece> }
  /// None se nel testo non c'è nessuno stacco di quel tipo.
  pub fn split_body(body: &[Block], marker: Marker) -> Option<Split>;
  ```
  `Piece::title`: `Some(testo semplice del titolo, trim)` per `Heading`; `None` per `Scene`
  (la numerazione «Scena N» la fa chi crea, con la traduzione). `Piece::marker` è il blocco
  dello stacco (fa parte dell'intervallo da eliminare, non del testo del figlio).

- [ ] **Step 1: test che falliscono** (`mod tests` in `split.rs`):
  - `divide_ai_titoli_di_livello_due`: `[p"intro", h1"Parte", h2"Uno", p"a", h3"sotto", h2"Due", p"b"]`
    con `Heading(2)` → `before` = `[p"intro", h1"Parte"]`; due pezzi, titoli `"Uno"`, `"Due"`;
    blocchi del primo `[p"a", h3"sotto"]`, del secondo `[p"b"]`.
  - `due_titoli_di_fila_danno_un_pezzo_vuoto`: `[h2"A", h2"B", p"x"]` → pezzi `A` (vuoto), `B` (`[p"x"]`); `before` vuoto.
  - `nessuno_stacco`: `[p"x"]` con `Heading(1)` → `None`.
  - `cambio_di_scena`: `[p"a", scene, p"b", scene, p"c"]` con `Scene` → `before` `[p"a"]`, due pezzi con `title == None`.
  - `marcatori_presenti`: `Marker::found` sul primo testo → `[(Heading(1),1), (Heading(2),2), (Heading(3),1)]`.
  - `parse_e_as_str`: `"titolo:2"`, `"scena"` vanno e tornano; `"titolo:7"`, `"x"` → `None`.
  Costruire i blocchi con `Block::paragraph`, `Block::heading`, `Block::new(BlockKind::SceneBreak)`;
  il testo semplice con `crate::plain_text`.
- [ ] **Step 2:** `cargo test -p cs-model split` → FAIL (modulo inesistente).
- [ ] **Step 3:** implementare in `split.rs`. Solo blocchi di primo livello; un titolo di un
  altro livello non è uno stacco.
- [ ] **Step 4:** `cargo test -p cs-model split` → PASS.

### Task 2: proposta di eliminazione di un intervallo (`cs-core`)

**Files:**
- Modify: `crates/cs-core/src/suggestion.rs` (`Proposal`, `NewProposal`, `check_proposal`, `accept_suggestion`)
- Test: `crates/cs-core/src/tests.rs` (vicino a quelli delle proposte, riga ~1478)

**Interfaces:**
- Produces, in `Proposal` (serde con `default` e `skip_serializing_if` come i vicini):
  ```rust
  pub prime: Vec<Block>,          // i blocchi dell'intervallo com'erano
  pub copiati_in: Option<Uuid>,   // il figlio con la copia
  ```
  (`blocchi: Vec<Uuid>` esiste già.) Gli stessi due campi in `NewProposal`.
- Regola: `Eliminazione` con `blocchi` non vuoto è un **intervallo**; con `blocchi` vuoto è il
  caso di oggi (un blocco, `blocco` + `prima`).

- [ ] **Step 1: test che falliscono** (`crates/cs-core/src/tests.rs`):
  - `eliminare_un_intervallo`: testo `[p1..p5]`; `suggest` di `Eliminazione { blocchi: [p2,p3,p4] }`
    → la proposta è ancorata a `p2`, `prima` è `None`, `prime` ha 3 blocchi;
    `accept_suggestion(.., None, None, false)` → il testo è `[p1, p5]`; la proposta è accettata.
  - `intervallo_cambiato_chiede_conferma`: come sopra, poi si modifica `p3`; accettare con
    `forza=false` → `Err(CoreError::Changed(_))` e il testo è intatto; con `forza=true` → `[p1, p5]`.
  - `intervallo_con_blocchi_gia_tolti`: si elimina a mano `p3`, poi accettare → `[p1, p5]`;
    con tutti e tre già tolti → `Ok`, proposta accettata, testo invariato.
  - `intervallo_non_consecutivo_rifiutato`: `blocchi: [p2, p4]` → `Err(CoreError::Invalid(_))`.
  - `intervallo_senza_prima`: il JSON della proposta salvata (campo `proposta` del commento)
    non ha la chiave `"prima"` né `"prima_hash"`: un'app vecchia, che elimina dal campo
    `prima`, si ferma con «proposta senza base» invece di eliminare un solo blocco.
- [ ] **Step 2:** `cargo test -p cs-core intervallo eliminare_un_intervallo` → FAIL.
- [ ] **Step 3:** in `check_proposal`, ramo `Eliminazione` con `blocchi` non vuoto: tutti
  presenti, nessuno ripetuto, consecutivi nel testo e in ordine; ancora = primo; `prime` =
  copie normalizzate; `prima` e `prima_hash` `None`. La chiave per aggiornare una proposta
  esistente (`key` in `suggest_via`) per l'intervallo è `(azione, primo blocco)`.
- [ ] **Step 4:** in `accept_suggestion`, ramo `Eliminazione` con `p.blocchi` non vuoto:
  blocchi ancora presenti; se `!forza` e uno ha `hash()` diverso dal suo in `prime` →
  `CoreError::Changed(tr!("core-intervallo-cambiato", n = quanti))`; altrimenti un
  `Op::DeleteBlock { id, base: hash attuale }` per blocco, un solo `apply_ops`. Nessun
  blocco rimasto → niente `apply_ops`, la proposta si segna accettata. Chiave
  `core-intervallo-cambiato` in `locales/{it,en}/server.ftl`:
  it «{ $n } blocchi sono cambiati dopo la divisione: eliminarli comunque?»,
  en «{ $n } blocks changed after the split: delete them anyway?».
- [ ] **Step 5:** `cargo test -p cs-core` → PASS (anche i test delle proposte di prima).

### Task 3: `Core::split_object`

**Files:**
- Create: `crates/cs-core/src/dividi.rs` (un `impl Core` come `copia.rs`)
- Modify: `crates/cs-core/src/lib.rs` (`mod dividi; pub use dividi::{SplitOutcome, SplitPreview};`)
- Test: `crates/cs-core/src/tests.rs`

**Interfaces:**
- Consumes: Task 1 (`split_body`, `Marker`), Task 2 (`NewProposal` con `blocchi`, `prime`, `copiati_in`).
- Produces:
  ```rust
  #[derive(Debug, Clone, Serialize)]
  pub struct SplitPreview {
      pub marcatori: Vec<(String, usize)>,   // Marker::as_str, quanti
      pub prima: usize,                      // blocchi che restano nel padre
      pub pezzi: Vec<(String, usize)>,       // titolo (già «Scena N»), parole
      pub tipi: Vec<String>,                 // tipi proposti per i figli, il predefinito per primo
  }
  #[derive(Debug, Clone, Serialize)]
  pub struct SplitOutcome { pub figli: Vec<Uuid>, pub proposte: Vec<Uuid> }
  impl Core {
      pub fn split_preview(&self, actor: &Actor, space: Uuid, id: Uuid, marker: Option<Marker>) -> Result<SplitPreview>;
      pub fn split_object(&self, actor: &Actor, space: Uuid, id: Uuid, marker: Marker, type_key: &str) -> Result<SplitOutcome>;
  }
  ```
  `split_preview` con `marker = None` usa il titolo di livello più alto presente, altrimenti
  la scena. `tipi`: `schema.children_of(tipo del padre)` filtrati ai tipi con testo; se vuoto,
  `schema.creatable()` con testo. Titolo «Scena N»: chiave `core-scena-n` in `server.ftl`
  (it «Scena { $n }», en «Scene { $n }»). Nessuno stacco → `CoreError::Invalid(tr!("core-nessuno-stacco"))`
  (it «nessuno stacco di questo tipo nel testo», en «no break of this kind in the text»).

- [ ] **Step 1: test che falliscono:**
  - `dividere_crea_figli_e_proposte`: oggetto `romanzo` con `[p"intro", h2"Uno", p"a", h2"Due", p"b"]`;
    `split_object(Heading(2), "capitolo")` → 2 figli, nell'ordine, dopo i figli che c'erano;
    titoli `"Uno"`, `"Due"` nel campo titolo dello schema; testo del primo `[p"a"]`;
    2 proposte nel padre, la prima con `blocchi == [h2"Uno".id, p"a".id]` e `copiati_in == figlio 1`;
    il testo del padre è ancora intero.
  - `dividere_usa_il_testo_attuale`: anteprima con 2 pezzi, poi si aggiunge un `h2"Tre"` →
    `split_object` crea 3 figli.
  - `scene_numerate`: `[p"a", scene, p"b", scene, p"c"]` con `Scene` → titoli «Scena 1», «Scena 2».
  - `divisione_fallita_non_lascia_niente`: tipo dei figli inesistente, o senza testo →
    `Err(Invalid)` e nessun figlio, nessuna proposta (il controllo viene prima di creare).
    La pulizia dopo un errore a metà (passo 3) non ha un modo semplice di essere provocata
    in un test: va guardata in revisione.
  - `anteprima`: `split_preview(None)` sul primo testo → `marcatori == [("titolo:2", 2)]`,
    `prima == 1`, `pezzi == [("Uno", 1), ("Due", 1)]`.
- [ ] **Step 2:** `cargo test -p cs-core dividere scene anteprima divisione` → FAIL.
- [ ] **Step 3:** implementare. Controlli prima di scrivere: permesso di modificare il testo
  del padre (`authorize_text`), tipo valido con testo. Poi `create_object` per figlio
  (`parent: Some(id)`, `position: None`, `fields: {title_field: titolo}`, `body: Some(blocchi)`),
  poi **una** chiamata a `suggest` con tutte le proposte. Se una creazione o `suggest` falliscono:
  i figli creati vanno nel cestino (stessa funzione del menu «Sposta nel cestino») e si
  restituisce l'errore.
- [ ] **Step 4:** `cargo test -p cs-core` → PASS.

### Task 4: API `dividi`

**Files:**
- Modify: `crates/cs-web/src/routes.rs` (vicino a `/objects/{id}/move`, riga ~61)
- Create o Modify: l'handler accanto a `move_object` (stesso file del vicino)
- Test: `crates/cs-web/tests/api.rs`

**Interfaces:**
- Consumes: Task 3.
- Produces: `POST /api/spaces/{space}/objects/{id}/dividi`, corpo
  `{ "marcatore": "titolo:2" | "scena" | null, "tipo": "capitolo" | null, "anteprima": bool }`.
  `anteprima: true` → `200 SplitPreview` (JSON con i nomi dei campi di Task 3);
  altrimenti `marcatore` e `tipo` obbligatori → `200 SplitOutcome`. Marcatore non valido →
  400 con `web-marcatore-non-valido` (it «stacco non valido», en «invalid break»).

- [ ] **Step 1: test che falliscono** (`tests/api.rs`): `dividere_dall_api` (anteprima poi
  divisione, poi `GET` dei figli del padre: 2), `dividere_marcatore_non_valido` (400),
  `dividere_da_lettore_no` (in uno spazio ricevuto in lettura, o con il ruolo locale
  `Reader` impostato con `core.set_remote_role`: 403 e nessun figlio).
- [ ] **Step 2:** `cargo test -p cs-web --test api dividere` → FAIL.
- [ ] **Step 3:** handler con `blocking(...)` come i vicini; errori da `CoreError` con la
  conversione esistente (`Changed` → 409 `changed`).
- [ ] **Step 4:** `cargo test -p cs-web --test api` → PASS.

### Task 5: interfaccia: menu, dialogo, riquadro a margine

**Files:**
- Create: `web/src/dividi.js` (il dialogo)
- Modify: `web/src/rowmenu.js:216` (voce dopo «Duplica», con `canEdit`)
- Modify: `web/src/suggestions.js` (`buildSuggestionMarks`, `widget`)
- Modify: `web/src/main.js` (azione «apri il figlio» dal riquadro; conferma per `changed` già esistente, riga ~1025)
- Modify: `locales/{it,en}/web.ftl`, `web/src/*.css` se serve una classe
- Test: `web/e2e/dividi.cjs` (nuovo)

**Interfaces:**
- Consumes: API del Task 4; campi `blocchi`, `copiati_in` della proposta (Task 2).
- Produces: `export async function splitDialog(app, { space, id, title })` in `dividi.js`.

- [ ] **Step 1: e2e che fallisce** (`web/e2e/dividi.cjs`, copiare l'avvio da `documenti.cjs`):
  crea un documento con `## Uno`, testo, `## Due`, testo (via API `/ops`); menu ⋮ → «Dividi…»;
  il dialogo mostra «Titolo 2 (2)» e i due titoli in anteprima; «Dividi» → l'albero ha i due
  figli sotto il documento; nel documento i blocchi di «Uno» sono evidenziati come eliminazione
  con un riquadro «…copiati in «Uno»»; «Accetta» → quei blocchi spariscono, quelli di «Due» restano.
  Scrive «OK» alla fine.
- [ ] **Step 2:** `cargo build -p cs-desktop -p cs-server && NODE_PATH=/home/franz/.volta/tools/image/packages/playwright/lib/node_modules node web/e2e/dividi.cjs /tmp/cs-e2e target/debug/scrivistorie` → FAIL (voce assente).
- [ ] **Step 3:** dialogo come nello schizzo dello spec: radio dei marcatori da `marcatori`
  (etichette «Titolo N», «Cambio scena»), select dei `tipi`, anteprima ricaricata a ogni
  cambio (`anteprima: true`), nota sul testo che resta, pulsanti Annulla / Dividi. Dopo
  «Dividi»: `cs:reload-nav`, toast con quanti figli.
- [ ] **Step 4:** riquadro: in `buildSuggestionMarks`, `eliminazione` con `blocchi` non vuoto
  → come lo spostamento: tutti i blocchi presenti con `cs-suggested cs-suggested-delete`, un
  widget dopo l'ultimo. In `widget`: testo «Proposta di eliminare N blocchi, copiati in
  «Titolo»» (titolo del figlio dal `this.app` o dall'albero; se non c'è, solo «N blocchi») e
  pulsante «Apri «Titolo»» (`opts.onAction('open-copy', c.id)` → apre `copiati_in` in un
  pannello accanto). Il ramo `eliminazione` del blocco singolo resta com'è.
- [ ] **Step 5:** chiavi in `web.ftl` (it/en): `split-menu` «Dividi…»/«Split…»,
  `split-title` «Dividi «{ $title }»», `split-break` «Stacco», `split-heading` «Titolo { $n }»/«Heading { $n }»,
  `split-scene` «Cambio scena»/«Scene break», `split-type` «Tipo dei figli»/«Children type»,
  `split-stays` «(resta qui: { $n } blocchi)», `split-note` (il testo della nota nello spec),
  `split-do` «Dividi»/«Split», `split-done` «{ $n } figli creati», `sugg-range-copied`
  «Proposta di eliminare { $n } blocchi, copiati in «{ $title }»», `sugg-open-copy` «Apri «{ $title }»».
- [ ] **Step 6:** `cd web && npm run build && npm test`; ricompilare; e2e del passo 2 → «OK».

### Task 6: dividere nell'importazione

**Files:**
- Modify: `crates/cs-import/src/lib.rs` (`Node`: campo `type_key: Option<String>`; tutti i letterali `Node { … }` del crate e di `cs-web/src/import.rs` con `type_key: None`)
- Modify: `crates/cs-web/src/import.rs` (`Commit`: `dividi: Option<String>`, `tipo_pezzi: Option<String>`; `to_import` usa `node.type_key` se presente)
- Modify: `web/src/importer.js` (la scelta nel dialogo), `locales/{it,en}/web.ftl`
- Test: `crates/cs-import/src/tests.rs`, `crates/cs-web/tests/api.rs` (o il file dei test d'importazione esistente)

**Interfaces:**
- Consumes: Task 1.
- Produces: `impl Node { pub fn split(&mut self, marker: Marker, piece_type: &str, scene_title: impl Fn(usize) -> String) }`
  in `cs-import`: ricorsiva sui figli; un nodo con testo tiene `before` e riceve i pezzi come
  figli nuovi (in testa ai figli che aveva), `key` = `"{key}#{n}"`, `id` nuovo,
  `type_key: Some(piece_type)`, `is_folder: false`.

- [ ] **Step 1: test che falliscono:** in `cs-import`, `dividere_un_nodo` (nodo `[h1"Titolo", p"i", h2"A", p"a", h2"B"]`
  con `Heading(2)` → testo `[h1"Titolo", p"i"]`, figli `A` e `B` con `type_key == Some("capitolo")`);
  in `cs-web`, `importare_e_dividere` (un file Markdown con due `##`, `dividi: "titolo:2"` →
  l'oggetto importato ha due figli di tipo `capitolo`, nessuna proposta nei commenti).
- [ ] **Step 2:** i due test → FAIL.
- [ ] **Step 3:** implementare `Node::split`; in `commit` chiamarla sulla radice dopo `prune`
  e `drop_fields` se `dividi` è presente (marcatore non valido → 400 come nel Task 4;
  `tipo_pezzi` predefinito: primo figlio previsto dallo schema per `file_type`, altrimenti
  `file_type`). Il caso del primo `#` usato come titolo del file e uguale al primo stacco
  (spec, «Lasciato a chi costruisce»): scegliere, scriverlo in un commento e in `docs/importazione*.md`.
- [ ] **Step 4:** nel dialogo dell'importazione: select «Dividi ogni file» (no / Titolo 1…6 /
  Cambio scena) e il tipo dei pezzi; inviati in `commit` come `dividi`, `tipo_pezzi`.
  Chiavi: `import-split` «Dividi ogni file», `import-split-no` «No», `import-split-type`
  «Tipo dei pezzi» (it/en).
- [ ] **Step 5:** `cargo test -p cs-import -p cs-web`, `cd web && npm run build` → PASS.

### Task 7: documentazione e verifica finale

**Files:**
- Modify: `docs/` del tema delle proposte/editor (cercare dove sono descritte le proposte:
  `rtk grep -rln "Spostamento\|spostamento" docs/`), `docs/sincronizzazione.md` («Note di
  aggiornamento»: la proposta d'intervallo e le app vecchie), il documento dell'importazione
  in `docs/`, `README.md` («Stato»).

- [ ] **Step 1:** sezioni datate «(6 dicembre 2026)»: «Dividere un documento» (comando, regole,
  proposta d'intervallo, prove) e la nota per le app vecchie.
- [ ] **Step 2:** `cargo test`, `cargo clippy --workspace --tests` (zero avvisi), e2e
  `dividi`, `documenti`, `condivisione` (le proposte passano anche da lì) → tutto «OK».
