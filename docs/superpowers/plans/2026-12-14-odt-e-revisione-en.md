# Esportazione ODT e punti rimasti della revisione EN: piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Obiettivo:** (A) esportare in ODT (OpenDocument Text) con le stesse capacità del DOCX;
(B) chiudere i punti «Resta» di `reports/Correzioni revisione sicurezza EN.md`: 1.1, F7, 1.6,
1.10, F8, F9, F10, F11.

**Architettura:** (A) un modulo `crates/cs-export/src/odt.rs` accanto a `docx.rs`, che scrive lo zip
OpenDocument (`mimetype` primo e non compresso, `META-INF/manifest.xml`, `content.xml`,
`styles.xml`, `meta.xml`, `Pictures/`) con gli stessi stili con nome del DOCX; `Format::Odt` nel
percorso comune (`ExportDoc` → byte). (B) correzioni puntuali, ognuna con la prova del caso, come
chiede `CLAUDE.md` per le funzioni di sicurezza.

**Tecnologie:** Rust (cs-export, cs-web, cs-core, cs-store, cs-users, cs-server), zip con
`flate2`/`crc32fast` come `docx.rs`, LibreOffice (`soffice`) per la prova di apertura.

**Spec:** richiesta dell'utente del 14 dicembre 2026; `docs/esportazione.md` («Formati non ancora
fatti»: ODT con gli stessi stili con nome del DOCX); `reports/Revisione sicurezza e miglioramenti
EN.md` (§1.1, §1.6, §1.10, F7–F11) e `reports/Correzioni revisione sicurezza EN.md` («Resta»).

## Global Constraints

- Italiano per commenti, doc, nomi dei test, log e testi; chiavi Fluent nuove in `locales/it/` e
  `locales/en/`, uniche fra i file; errori del server in `server.ftl`.
- Niente commit, niente `git add`, niente `cargo fmt`/rustfmt (il progetto non è formattato con
  rustfmt).
- Una funzione di sicurezza non si cambia senza un test che mostri il caso (`CLAUDE.md`).
- Prima di consegnare: test dei crate toccati, `cargo clippy --workspace --tests` senza avvisi;
  se cambiano JS, CSS o traduzioni del frontend `cd web && npm run build && npm test` (`web/dist/`
  sta nel repository).
- Documentazione aggiornata con una sezione datata «(14 dicembre 2026)»; README «Stato»/«Da fare».
- Nessuna dipendenza nuova in cs-export: lo zip si scrive come in `docx.rs`/`zip.rs`.

## Review Focus

1. **ODT valido per LibreOffice**: si apre senza «file danneggiato» con testo, titoli, indice,
   tabelle, immagini, note e caratteri speciali (`&`, `<`, emoji, RTL). Prova: conversione con
   `soffice --headless --convert-to pdf` in un test che si salta se `soffice` manca. Task 1.
2. **Limiti delle richieste (1.1)**: un'importazione o un pacchetto legittimo e grande passa
   ancora; molte richieste contemporanee aspettano invece di consumare memoria. Task 3.
3. **Errori generici (1.6)**: l'utente vede ancora un messaggio utile per gli errori che dipendono
   da lui (validazione, permessi, non trovato); solo gli errori interni diventano generici, con il
   dettaglio nel log. Task 4.
4. **`--no-token` (F7)**: l'app locale aperta dal suo indirizzo (`127.0.0.1`, `localhost`, la
   porta scelta) funziona come prima. Task 4.
5. **Sostituzione di uno spazio (F9)**: se la copia fallisce a metà, lo spazio vecchio resta
   intatto. Task 6.

---

### Task 1: ODT nel crate di esportazione

**Files:**
- Create: `crates/cs-export/src/odt.rs`
- Modify: `crates/cs-export/src/lib.rs` (`Format::Odt`, estensione `odt`, mime
  `application/vnd.oasis.opendocument.text`, chiamata come `Format::Docx`)
- Test: `crates/cs-export/src/tests.rs`

**Interfaces:**
- Produces: `pub(crate) fn to_odt(doc: &ExportDoc, options: &Options) -> Vec<u8>`; `Format::Odt`
  serializzato `"odt"`.

Contenuti: tutto ciò che `to_docx` sa fare, con gli stessi nomi di stile (titoli per livello,
paragrafo, citazione, elenchi puntati e numerati annidati, codice, cambio di scena, didascalia,
tabella con intestazione, note a piè di pagina se il DOCX le ha, collegamenti, grassetto, corsivo,
sottolineato, barrato, evidenziato, apice, pedice), indice come `text:table-of-content` già
compilato con le voci, metadati in `meta.xml` (titolo, autore, lingua), immagini in `Pictures/` con
dimensione come nel DOCX (WebP e SVG convertiti in PNG con la stessa funzione del DOCX, dietro la
feature `pdf` come lì). `mimetype` è la prima voce dello zip, salvata senza compressione.

- [ ] **Passo 1: test**
  - `odt_struttura_dello_zip`: prima voce `mimetype` con metodo «stored» e contenuto esatto
    `application/vnd.oasis.opendocument.text`; ci sono `META-INF/manifest.xml`, `content.xml`,
    `styles.xml`, `meta.xml`; il manifest elenca ogni file e ogni immagine.
  - `odt_testo_e_stili`: un documento con titoli su tre livelli, paragrafi con tutti i segni,
    elenco annidato, citazione, tabella, cambio di scena e un collegamento → `content.xml` ha i
    `text:h` con `text:outline-level` giusti, gli stili con nome usati, il testo con `&amp;`/`&lt;`
    escapati; `content.xml` e `styles.xml` sono XML ben formato (controllo con un parser minimo nei
    test o con `pulldown-cmark`? no: scrivi un controllo di bilanciamento dei tag nei test).
  - `odt_indice_e_metadati`, `odt_immagini` (come i test DOCX vicini).
  - `odt_si_apre_con_libreoffice`: se `soffice` è nel `PATH`, converte l'ODT di un documento
    completo in PDF (`soffice --headless --convert-to pdf --outdir <tmp>`) e controlla che il PDF
    esista e non sia vuoto; altrimenti stampa che è saltato ed esce.
- [ ] **Passo 2:** `cargo test -p cs-export --features pdf odt` → FAIL.
- [ ] **Passo 3:** implementare.
- [ ] **Passo 4:** stesso comando → PASS; `cargo test -p cs-export --features pdf`; clippy.

### Task 2: ODT nell'interfaccia e nella documentazione

**Files:**
- Modify: `crates/cs-web/templates/app.html` (opzione `odt` accanto a `docx`, ~riga 211) e ogni
  altro elenco di formati dell'interfaccia (cerca `export-fmt-docx` e `"docx"` in `web/src`)
- Modify: `locales/{it,en}/*.ftl` (`export-fmt-odt`: «OpenDocument (ODT)» / «OpenDocument (ODT)»)
- Modify: `web/e2e/esporta.cjs` (un passo: esporta in ODT, file scaricato con nome `.odt` e prima
  voce `mimetype`)
- Modify: `docs/esportazione.md` (togli ODT da «Formati non ancora fatti»; sezione «ODT (14
  dicembre 2026)»; righe ODT nelle tabelle di indice/immagini), `README.md`

- [ ] **Passo 1:** passo e2e nuovo → FAIL.
- [ ] **Passo 2:** implementare; `cd web && npm run build && npm test`; `cargo build -p cs-desktop -p cs-server`.
- [ ] **Passo 3:** e2e `esporta.cjs` → «OK»; documentazione.

### Task 3: limiti delle richieste grandi (1.1)

**Files:** `crates/cs-web/src/routes.rs` (le route con `DefaultBodyLimit` grandi: `POST /api/import`,
`/api/spaces/{space}/pacchetto`, `/api/export/caratteri`, `/api/import/uploads/{id}`, media), e
il punto dove si monta il router del server (`crates/cs-server`); test in `crates/cs-web/tests/`.

**Decisioni:** un limite di concorrenza globale per le richieste con corpo grande: un
`tokio::sync::Semaphore` condiviso nello stato, con N permessi (costante `RICHIESTE_GRANDI = 4`),
preso prima di leggere il corpo (middleware sulle sole route grandi); oltre, la richiesta aspetta
fino a 30 s e poi risponde 503 con un messaggio tradotto (`web-troppe-richieste-grandi`). In modalità
server i limiti scendono: import e pacchetto 256 MB, caratteri 41 MB invariato, upload 64 MB
invariato, media invariato. In modalità locale (app) i limiti restano quelli di oggi.

- [ ] Test: `richieste_grandi_in_coda` (con il semaforo a 1: due richieste contemporanee, la seconda
  aspetta che la prima finisca; con attesa scaduta → 503) e `corpo_oltre_il_limite_rifiutato_sul_server`
  (413 in modalità server oltre 256 MB, simulato con un limite più piccolo iniettato nei test se
  serve una costante configurabile).
- [ ] RED → implementare → GREEN; clippy.

### Task 4: errori interni generici (1.6), `--no-token` (F7), durata e timeout (1.10)

**Files:** `crates/cs-web/src/error.rs`, `crates/cs-users/src/lib.rs` (`UsersError::Io`),
`crates/cs-web/src/iscrizione.rs` (`LegalPage.file`), `crates/cs-web/src/auth.rs:79-86`,
l'apertura di `system.db` (cerca `synchronous` in `crates/cs-users`), il server HTTP in
`crates/cs-server` / `crates/cs-web` (timeout di lettura delle intestazioni).

**Decisioni:**
- 1.6: `CoreError::Store`/`Index` e gli errori I/O degli utenti diventano «errore interno» tradotto
  (`web-errore-interno`) verso il client **solo in modalità server**; il dettaglio va nel log
  (`tracing::error!`). In modalità locale resta il messaggio di oggi (è l'utente stesso). La pagina
  pubblica `/pagina/{nome}` non manda più `file`.
- F7: con `token == None` la richiesta passa solo se `Host` è un indirizzo di loopback (`127.0.0.1`,
  `[::1]`, `localhost`, con qualsiasi porta); altrimenti 403.
- 1.10: `system.db` con `synchronous = FULL`; timeout di lettura delle intestazioni HTTP/1 di 30 s
  sul server, se hyper/axum lo permettono senza dipendenze nuove (altrimenti scrivilo nel rapporto).

- [ ] Test: `errore_interno_generico_sul_server` (un errore di store in modalità server → 500 con il
  messaggio generico, nessun percorso nel corpo), `errore_interno_dettagliato_in_locale`,
  `pagina_legale_senza_percorso`, `senza_token_solo_host_locale` (Host `evil.example` con
  `Origin` uguale → 403; `127.0.0.1:porta` e `localhost:porta` → 200), `system_db_synchronous_full`.
- [ ] RED → implementare → GREEN; clippy.

### Task 5: aritmetica, cicli e ricorsione (F8)

**Files:** `crates/cs-core/src/comment.rs` (`da`/`a`), `crates/cs-core/src/calendario.rs`,
`crates/cs-core/src/categories.rs:338-344`, la costruzione e il controllo dei pacchetti
(`crates/cs-core/src/pacchetto.rs`), `ImportNode::count` (`crates/cs-import`).

**Decisioni:** aritmetica `checked`/`saturating` con errore di validazione dove l'input è
dell'utente; insieme dei visitati nel controllo dei cicli delle categorie (un `categorie.json` con
un ciclo non blocca: errore o ciclo spezzato, mai un ciclo infinito); profondità massima 64 per le
ricorsioni su pacchetti e importazioni (oltre: errore tradotto).

- [ ] Test, uno per caso: `commento_con_offset_enorme_rifiutato`, `calendario_numeri_fuori_scala`,
  `categorie_con_ciclo_non_bloccano`, `pacchetto_troppo_profondo`, `importazione_troppo_profonda`.
- [ ] RED → implementare → GREEN; clippy.

### Task 6: scritture sicure (F9, F11) e corse (F10)

**Files:** `import_space_dir` (cerca in `crates/cs-core`/`cs-store`), `write_schema_file`
(`crates/cs-core/src/schema_edit.rs`), `apply_ops`/`move_object`/`trash_object`,
`create_synced_space`, `apply_synced_deletion`, `synced_writes` (cs-core).

**Decisioni:**
- F9: copia in una cartella temporanea accanto, fsync, poi scambio con `rename` e rimozione della
  vecchia; se la copia fallisce, la vecchia resta.
- F11: `cs_store::atomic_write` per i file dello schema; se il ripristino fallisce, l'errore lo
  dice (non `let _ =`); un file che non passa la validazione non resta su disco.
- F10: prendere il lock dello scrittore prima dell'autorizzazione (o ricontrollarla dentro);
  `create_synced_space` controlla l'esistenza dentro il lock; `apply_synced_deletion` cambia i
  permessi di sola lettura col lock; `synced_writes` si pulisce a ogni esito, anche `Unchanged`.

- [ ] Test: `sostituzione_spazio_fallita_lascia_il_vecchio` (copia che fallisce, per esempio una
  sorgente con un file illeggibile), `schema_non_valido_non_resta_su_disco`,
  `permesso_tolto_durante_il_lotto` (o, se una corsa non si riproduce in un test, la prova che
  l'autorizzazione avviene sotto il lock: dillo nel rapporto), `synced_writes_pulito_se_invariato`.
- [ ] RED → implementare → GREEN; `cargo test --workspace`; clippy.
- [ ] Aggiorna `reports/Correzioni revisione sicurezza EN.md` («Resta» → fatti, con le prove) e
  `README.md` («Da fare»).
