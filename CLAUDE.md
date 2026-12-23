# Scrivistorie: note per Claude Code

App di scrittura in Rust: oggetti JSON su disco come fonte di verità, cache SQLite
ricostruibili, interfaccia web (Tiptap + htmx) servita da un server Axum locale, finestra
nativa con Tauri, server per più persone, cifratura end to end, sincronizzazione e
condivisione. Fino al 14 novembre 2026 si chiamava Contastorie.

Il quadro completo è nel `README.md` (funzioni, versioni, avvio, API, struttura dei crate) e in
`docs/`. Questo file dice **come si lavora** sul progetto; **dove si era arrivati** è in
`CLAUDE.local.md`, se c'è.

## Regole

- **Si parla in italiano** con l'utente. Commenti nel codice, documentazione, nomi
  dei test, messaggi di log e testi dell'interfaccia sono in italiano; i nomi di funzioni e
  tipi sono misti (italiano e inglese), seguire quelli vicini.
- **Commit e push li fa l'utente.** Non fare commit, non fare push, salvo richiesta esplicita.
- **Mai** toccare `scrivistorie-server-config.toml` dell'utente, né mettere nel repository
  la password SMTP o altri segreti, né l'indirizzo mail personale dell'utente.
- Prima di consegnare: `cargo test` (o almeno i crate toccati), `cargo clippy --workspace --tests`
  senza avvisi, e gli e2e che toccano la parte cambiata (sotto). Se cambia il JavaScript, le
  traduzioni usate dal frontend o il CSS: `cd web && npm run build` e ricompilare (i file di
  `web/dist/` sono incorporati nel binario e **stanno nel repository**: vanno aggiornati).
- La documentazione si aggiorna con il codice: il documento del tema in `docs/` (una sezione
  datata, «(30 novembre 2026)», come le altre) e, se cambia ciò che l'app o il server
  sanno fare, il `README.md`, che descrive lo **stato attuale**, senza date né storia, ed è
  **in inglese** (il repository è pubblico); i documenti in `docs/` restano in italiano.
- Una funzione di sicurezza (cifratura, registro, firme, permessi del server) non si cambia
  senza un test che mostri il caso; meglio dire che manca la prova che tirare a indovinare.

## Comandi

```sh
cargo test                                  # tutto il workspace (cs-app escluso: è fuori dai default-members)
cargo test -p cs-web --test documenti       # una suite (tests: ai, api, cifratura, collegamento, condivisione, documenti, server_mode, sincro, sync, ui)
cargo clippy --workspace --tests            # lint (anche cs-app)
cargo check -p cs-app                       # l'app Tauri (vuole WebKitGTK)
cd web && npm run build && npm test         # frontend
```

Se il disco è stretto: `export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`.

**E2E** (Playwright con Chromium, installato globalmente): ogni file di `web/e2e/*.cjs` si
lancia allo stesso modo, dopo `cargo build -p cs-desktop -p cs-server` (alcuni usano
`scrivistorie-server` accanto all'app):

```sh
NODE_PATH=$(npm root -g) node web/e2e/documenti.cjs /tmp/cs-e2e target/debug/scrivistorie
```

Scrivono «OK» alla fine; in caso d'errore salvano le schermate in `/tmp/cs-e2e/<nome>-shots/`.
Quelli della condivisione e della sincronizzazione: `condivisione`, `documenti`, `sincro`,
`due-istanze`, `portachiavi-diverso`, `collega`, `iscrizione`, `cifratura`.

## Come è fatto (in breve)

- `cs-model` ← `cs-store` ← `cs-index` ← `cs-core` ← `cs-web` ← `cs-desktop` (← `cs-app`) e
  `cs-server`. `cs-crypto` (cifratura), `cs-sync` (archivio del server di sincronizzazione),
  `cs-users` (account), `cs-ai`, `cs-export`, `cs-import`, `cs-i18n`, `cs-spell`, `cs-schema`.
- **Testi dell'interfaccia**: Fluent, in `locales/it/*.ftl` e `locales/en/*.ftl`; ogni chiave
  nuova va **in tutte e due le lingue**. `web.ftl`/`interfaccia.ftl` per il frontend e i
  template, `server.ftl` per i messaggi d'errore del server (non esiste `core.ftl`). Le chiavi
  devono essere uniche tra i file.
- **Template** askama in `crates/cs-web/templates/`; JavaScript in `web/src/` (i dialoghi della
  sincronizzazione e della condivisione in `sincronizzazione.js`, il menu ⋮ in `rowmenu.js`).
- **Sincronizzazione** (`docs/sincronizzazione.md`): l'app parla con il server di
  sincronizzazione (`cs-sync`, API `/api/sync/…`); il server vede solo buste cifrate
  («solo buste», `cs-sync/src/controlli.rs`). Il giro dell'app è in
  `crates/cs-web/src/sincro.rs` (pull, registro, push); il **registro** firmato dello spazio
  scopre file tolti o vecchi rimandati dal server (allarmi «Controllo di sicurezza»).
- **Condivisione** (`docs/condivisione.md`): spazi interi (slot X-Wing per persona, chiave
  nuova togliendo) e singoli documenti (`crates/cs-web/src/documenti.rs`: file
  `condivisioni/<persona>.json` con le chiavi degli oggetti; `documenti/richieste.rs` per
  «può condividere»; `documenti/cessione.rs` per cedere un documento). Ruoli: editor,
  commentatore, lettore; permessi `esporta` e `condivide`.
- **Test con più persone**: `crates/cs-web/tests/documenti.rs` e `condivisione.rs` hanno un
  server vero e più app (`server()`, `app()`, `link()`, `doc()`, `child()`, `space_of()`,
  `App::sync`, `App::texts`, `App::edit`): copiare lo schema di un test vicino.

## Note private

Lo stato del lavoro e i punti aperti sono in `CLAUDE.local.md`; i rapporti delle revisioni di
sicurezza in `reports/`; vecchi dati di prova in `privato/`. Sono **fuori da git** (`.gitignore`)
e possono mancare: non vanno mai aggiunti al repository, né citati con i loro dettagli nei file
tracciati.
