# Collegamento predefinito: piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Obiettivo:** quando l'utente collega due elementi senza scegliere una relazione, il legame è un
«collegamento»: una relazione del nucleo, simmetrica, fra elementi di qualsiasi tipo. L'utente
può sempre scegliere un'altra relazione o un nome libero.

**Architettura:** una relazione nuova in `crates/cs-schema/nucleo.json` (chiave `collegamento`,
simmetrica, `from`/`to` vuoti, cardinalità `many` da tutte e due le parti), con le etichette nei
`.ftl` come le altre relazioni del nucleo. Il core (`link_ends`) usa questa chiave quando il nome
della relazione è vuoto, al posto dell'errore `core-manca-nome-relazione`. Il dialogo «Collega…»
e il modulo «Altra relazione» la propongono come prima scelta.

**Tecnologie:** Rust (cs-schema, cs-core, cs-web), askama, JavaScript, Fluent, Playwright.

**Spec:** conversazione del 14 dicembre 2026: termine «collegamento» (inglese «link»), opzione 1
(relazione dichiarata nello schema), simmetrica.

## Global Constraints

- Italiano per commenti, doc, nomi dei test, log e testi; ogni chiave Fluent nuova in
  `locales/it/` **e** `locales/en/`, unica fra i file.
- Niente commit, niente `git add`, niente `cargo fmt`/rustfmt (il progetto non è formattato con
  rustfmt): li fa l'utente o il controllore.
- Prima di consegnare: test dei crate toccati, `cargo clippy --workspace --tests` senza avvisi;
  se cambia JS/CSS/traduzioni del frontend `cd web && npm run build && npm test` (`web/dist/` sta
  nel repository).
- Documentazione aggiornata, sezione datata «(14 dicembre 2026)».
- Etichette: it «Collegamenti» (da tutte e due le parti), en «Links».
- Id della relazione nuova: `01a1b7c0-0000-7000-8000-00000000005f` (il primo libero del nucleo).

## Review Focus

1. **Uno spazio ha già una relazione dell'utente o del pacchetto standard con chiave
   `collegamento`**: il programma non si rompe; vale la regola esistente per una chiave che
   collide col nucleo, e un test la mostra. Task 1.
2. **Dati esistenti con legami liberi chiamati `collegamento`** (scritti prima, con una
   direzione): si vedono ora nella sezione «Collegamenti» del pannello, da tutte e due le parti,
   senza doppioni e senza perdite. Task 1.
3. **Nome vuoto o di soli spazi** nel modulo «Altra relazione» e nell'API `link`: diventa
   `collegamento`. Task 1.
4. **Collegamento fra segnalibri** (capi `da`/`a`) con la relazione predefinita: funziona come
   con le altre simmetriche. Task 2, e2e.
5. **Sola lettura**: chi legge soltanto vede la sezione «Collegamenti» piena ma non può
   aggiungere. Task 1.

---

### Task 1: relazione del nucleo, ripiego nel core e nel pannello

**Files:**
- Modify: `crates/cs-schema/nucleo.json` (relazione nuova; se il nucleo ha regole sulla
  `version` per le aggiunte, seguirle: vedi `docs/schema.md`)
- Modify: `crates/cs-schema/src/lib.rs` (costante esportata)
- Modify: `locales/it/schema.ftl`, `locales/en/schema.ftl` (`schema-rel-collegamento`,
  `schema-rel-collegamento-inverse`, sezione «Relazioni del nucleo»)
- Modify: `crates/cs-core/src/relations.rs` (`link_ends`: nome vuoto → `REL_COLLEGAMENTO`)
- Modify: `locales/{it,en}/server.ftl` (togliere `core-manca-nome-relazione` se non resta usata)
- Test: `crates/cs-schema/src/tests.rs`, `crates/cs-core/src/tests.rs`, `crates/cs-web/tests/ui.rs`

**Interfaces:**
- Produces: `pub const REL_COLLEGAMENTO: &str = "collegamento";` in `cs_schema`; `Core::link_ends`
  (e quindi `link`) con `rel` vuoto o di soli spazi usa `REL_COLLEGAMENTO`.

- [ ] **Passo 1: test**
  - `nucleo_ha_il_collegamento` (cs-schema): `Schema` del nucleo ha la relazione `collegamento`,
    `symmetric`, `from`/`to` vuoti, cardinalità `Many` da tutte e due le parti, `allows_from` /
    `allows_to` veri per `scena`, `personaggio`, `appunto`; etichetta it «Collegamenti».
  - `chiave_collegamento_dell_utente` (cs-schema): un file di relazione dell'utente con chiave
    `collegamento` segue la regola esistente delle collisioni col nucleo (scritta nel test,
    trovata nel codice di `load.rs`) e il caricamento non fallisce.
  - `collegare_senza_nome_crea_un_collegamento` (cs-core): `link(actor, space, b, "", a, None,
    false)` e `link(…, "  ", …)` creano `rel["collegamento"]` in B; `relation_view(A)` e
    `relation_view(B)` hanno una sezione `collegamento` con l'altro, lato `Sym`; ripetere non
    aggiunge doppioni.
  - `collegamenti_liberi_esistenti_diventano_dichiarati` (cs-core): un oggetto con
    `rel["collegamento"]` scritto direttamente (come un legame libero di prima) si vede nella
    sezione dichiarata da tutte e due le parti, una volta sola.
  - `collegamento_in_sola_lettura` (cs-web ui): pannello in sola lettura con un collegamento: la
    voce c'è, nessun modulo per aggiungere.
- [ ] **Passo 2:** `cargo test -p cs-schema -p cs-core` e `cargo test -p cs-web --test ui` → FAIL.
- [ ] **Passo 3:** implementare.
- [ ] **Passo 4:** stessi comandi → PASS; `cargo test --workspace` (altri test che contano le
  relazioni del nucleo o le sezioni del pannello possono cambiare: aggiornali dicendo perché nel
  rapporto); clippy.

### Task 2: dialogo, modulo e documentazione

**Files:**
- Modify: `crates/cs-web/templates/details.html` (modulo «Altra relazione»: il campo nome può
  restare vuoto; segnaposto che dice che vuoto vale «collegamento»)
- Modify: `web/src/segnalibri.js` (`linkBookmarkDialog`: la relazione `collegamento` è la prima
  e quella scelta all'apertura)
- Modify: `locales/{it,en}/interfaccia.ftl` (segnaposto/etichette nuove)
- Modify: `web/e2e/segnalibri.cjs` (un passo: «Collega…» confermato senza cambiare relazione →
  nel pannello di tutte e due i testi la sezione «Collegamenti» con l'altro e il suo §)
- Modify: `docs/schema.md` (sezione «Collegamento predefinito (14 dicembre 2026)»),
  `docs/segnalibri.md` (una riga), `README.md` («Stato»)
- `web/dist/` rigenerato

- [ ] **Passo 1:** passo e2e nuovo; `cargo build -p cs-desktop -p cs-server && NODE_PATH=/home/franz/.volta/tools/image/packages/playwright/lib/node_modules node web/e2e/segnalibri.cjs /tmp/cs-e2e target/debug/scrivistorie` → FAIL.
- [ ] **Passo 2:** implementare; `cd web && npm run build && npm test`; ricompilare.
- [ ] **Passo 3:** e2e `segnalibri.cjs` e `documenti.cjs` → «OK».
- [ ] **Passo 4:** documentazione; `cargo test --workspace`, clippy.
