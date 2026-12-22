# Pacchetto base per tradurre: piano di lavoro

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Obiettivo:** scaricare dal dialogo Lingue… uno `.zip` con l'inglese da tradurre, e
reinstallarlo (o firmarlo con la riga di comando) una volta tradotto.

**Architettura:** `cs-i18n::pacchetto` impara a costruire il pacchetto base e a leggere uno `.zip`
compilato in un `Contenuto`; l'API e la riga di comando usano queste due funzioni; il dialogo
aggiunge la voce di download e accetta `.zip`.

**Tecnologie:** Rust (crate `zip` solo deflate, `toml` 1, serde), axum, JavaScript.

**Spec:** `docs/superpowers/specs/2026-12-13-pacchetto-base-design.md` (e, per il contesto dei
pacchetti, `docs/superpowers/specs/2026-12-13-lingue-aggiuntive-design.md`).

## Vincoli generali

- Testi dell'interfaccia: ogni chiave Fluent nuova in `locales/it/` **e** `locales/en/`.
- Commenti, documentazione, nomi delle prove in italiano. **Nessun commit né push.**
- Prima di chiudere un compito: `cargo test` sui crate toccati, `cargo clippy --workspace --tests`
  senza avvisi; se cambiano JS/CSS/testi del frontend: `cd web && npm run build && npm test`.
- Limiti dello `.zip`: **4 MB** compresso (`DIMENSIONE_MASSIMA`), **4 MB** decompresso in totale
  contato durante la lettura, **16** voci al massimo; nomi ammessi esattamente
  `interfaccia.ftl`, `web.ftl`, `server.ftl`, `schema.ftl`, `lingua.toml`, `LEGGIMI.txt`
  (ignorato), anche dentro **una** cartella di primo livello; altro → errore; mai estrarre su disco.
- `lingua.toml`: `lingua` e `nome` obbligatori non vuoti, `versione` ≥ 1, `direzione` `ltr`/`rtl`
  (predefinita `ltr`), `riferimento` facoltativo; chiavi sconosciute → errore.
- Base = inglese **incorporato** (`cs_i18n::SOURCES`), mai un pacchetto `en` installato.
- Formato riconosciuto dai primi byte: `PK\x03\x04` → `.zip`, altrimenti `.lingua.json`.

## Da tenere d'occhio nella revisione

1. **Zip bomb**: un file piccolo che si espande oltre 4 MB → errore senza allocare tutto (prova nel compito 1).
2. **Percorsi**: `../interfaccia.ftl`, `/etc/x`, `a/b/web.ftl`, `C:\x` → errore (prova nel compito 1).
3. **Zip fatto da Windows o macOS**: cartella di primo livello, voci di cartella, `__MACOSX/…` e
   `.DS_Store` → le voci di cartella e quelle di `__MACOSX/` e `.DS_Store` si ignorano, il resto
   come sopra (prova nel compito 1).
4. **Pacchetto base riletto**: base scaricato + `lingua.toml` compilato → si installa e dà 100 % di
   completezza (prova nel compito 1, e e2e nel compito 3).
5. **Messaggio d'errore utile**: ogni rifiuto dice quale file o campo (prove nel compito 1).

---

### Task 1 (Compito 1): `cs-i18n`, pacchetto base e lettura dello `.zip`

**File:**
- Modifica: `crates/cs-i18n/src/pacchetto.rs` (o nuovo `crates/cs-i18n/src/zip.rs` se
  `pacchetto.rs` diventa troppo lungo), `crates/cs-i18n/Cargo.toml` (`zip` con
  `default-features = false` e solo la funzione deflate; `toml = "1"`)
- Modifica: `locales/{it,en}/server.ftl` (errori `lang-pack-err-zip-*`, `lang-base-leggimi`)
- Prova: `crates/cs-i18n/tests/pacchetti.rs`

**Interfacce:**
- Produce:
  - `pub fn pacchetto_base(leggimi: &str) -> Vec<u8>`: lo `.zip` con i quattro `.ftl` inglesi
    incorporati, `lingua.toml` (`lingua = ""`, `nome = ""`, `versione = 1`, `direzione = "ltr"`,
    `riferimento = "<CARGO_PKG_VERSION>"`, con commenti in inglese e italiano che spiegano i
    campi) e `LEGGIMI.txt` = `leggimi`.
  - `pub fn da_zip(bytes: &[u8]) -> Result<Contenuto, ErrorePacchetto>`: legge lo `.zip`
    compilato; `formato = 1`, `riferimento` da `lingua.toml` o vuoto.
  - `pub fn e_zip(bytes: &[u8]) -> bool` (primi byte).
  - `pub struct LinguaToml { lingua, nome, versione, direzione, riferimento }` (serde,
    `deny_unknown_fields`) e `pub fn leggi_lingua_toml(testo: &str) -> Result<LinguaToml, ErrorePacchetto>`
    (usata anche dalla riga di comando per una cartella).
  - Nuove varianti di `ErrorePacchetto` (es. `Zip(String)`, `ZipTroppoGrande`, `ZipVoce(String)`,
    `LinguaToml(String)`), con messaggi tradotti che nominano il file o il campo.

- [ ] **Passo 1: prove che falliscono**

```rust
#[test] fn il_pacchetto_base_contiene_l_inglese_e_lingua_toml()   // 6 voci; interfaccia.ftl == SOURCES en; lingua.toml con lingua = ""
#[test] fn base_compilato_si_rilegge_e_si_installa()               // base → lingua.toml compilato (lingua "qzb", nome "Prova") → da_zip → serializza → leggi: completezza 100, non ufficiale
#[test] fn zip_dentro_una_cartella_e_voci_di_sistema()             // "traduzione/web.ftl", voci di cartella, __MACOSX/…, .DS_Store → accettato
#[test] fn zip_rifiuti()                                           // > 4 MB; decompresso > 4 MB; 17 voci; "altro.txt"; "../web.ftl"; "/web.ftl"; "a/b/web.ftl"; lingua.toml mancante; nome vuoto; chiave sconosciuta; .ftl non UTF-8
#[test] fn riconosce_zip_dai_primi_byte()
```

- [ ] **Passo 2:** `cargo test -p cs-i18n --test pacchetti` → FAIL.
- [ ] **Passo 3:** implementare; per la lettura decompressa leggere ogni voce con `take(resto + 1)`
  e fermarsi al limite. Per scrivere il base usare lo stesso crate `zip` (non `cs-export`, che
  dipende da `cs-i18n`).
- [ ] **Passo 4:** `cargo test -p cs-i18n` → PASS; clippy.

---

### Task 2 (Compito 2): riga di comando

**File:** `crates/cs-server/src/lingua.rs`, `crates/cs-server/tests/lingua.rs`

**Interfacce:**
- Consuma: `pacchetto_base`, `da_zip`, `e_zip`, `leggi_lingua_toml` (compito 1).
- Produce:
  - `lingua pacchetto <cartella | file.zip>`: `--lingua`, `--nome`, `--versione` diventano
    facoltativi; i valori mancanti vengono da `lingua.toml` (nello `.zip`, o nella cartella se
    c'è); un valore dato sulla riga di comando vince; se manca da tutte e due le parti → errore
    chiaro. Il resto (firma, controllo prima di scrivere) invariato.
  - `lingua base --out <file.zip>`: scrive `pacchetto_base` con il LEGGIMI in italiano; non
    sovrascrive un file esistente.

- [ ] **Passo 1:** prove `pacchetto_da_zip_compilato`, `pacchetto_da_zip_la_riga_di_comando_vince`,
  `pacchetto_senza_nome_da_nessuna_parte`, `base_scrive_lo_zip` → FAIL.
- [ ] **Passo 2:** implementare. **Passo 3:** `cargo test -p cs-server` → PASS; clippy.

---

### Task 3 (Compito 3): API, dialogo, e2e e documentazione

**File:**
- Modifica: `crates/cs-web/src/lingue.rs` (route `GET /api/lingue/base.zip`; `POST /api/lingue`
  accetta anche uno `.zip`), `crates/cs-web/tests/lingue.rs`
- Modifica: `web/src/lingue.js` (voce «Scarica il pacchetto base…» con `saveFile` di
  `web/src/nativa.js`; campo file `accept=".json,.zip,application/json,application/zip"`),
  `locales/{it,en}/web.ftl`, `web/e2e/lingue.cjs`
- Modifica: `docs/lingua.md` (sezione «Pacchetto base per tradurre (13 dicembre 2026)»), `README.md`
  se serve

**Interfacce:**
- Consuma: compito 1.
- Produce: `GET /api/lingue/base.zip` → `application/zip`, `Content-Disposition: attachment;
  filename="scrivistorie-lingua-base-<versione>.zip"`, LEGGIMI nella lingua della richiesta
  (`lang-base-leggimi`); aperto a chiunque possa aprire il dialogo (anche chi non gestisce).
  `POST /api/lingue` con uno `.zip`: `da_zip` → `Busta { contenuto: serde_json::to_string(&contenuto), firma: None }`
  → stessa strada di un `.lingua.json` non firmato (409 senza `conferma`, poi installazione;
  422 con il messaggio di `da_zip`).

- [ ] **Passo 1: prove che falliscono**: `il_pacchetto_base_si_scarica` (stato, tipo, nome file,
  contenuto rilegibile), `installare_uno_zip_compilato` (409, poi 200 con `conferma=1`, la lingua
  compare), `uno_zip_sbagliato_dice_perche` (422 con il nome del campo); in `lingue.cjs`:
  scaricare il base dal dialogo, compilarne `lingua.toml` e cambiare un testo nella prova
  (Node: leggere/scrivere lo zip con il comando `zip`/`unzip` di sistema o con una piccola
  funzione nella prova), reinstallarlo da «Installa da file…», confermare, scegliere la lingua,
  vedere il testo cambiato.
- [ ] **Passo 2:** FAIL. **Passo 3:** implementare; documentazione.
- [ ] **Passo 4:** `cargo test -p cs-web`, `cd web && npm run build && npm test`,
  `cargo build -p cs-desktop -p cs-server`, e2e `lingue.cjs` → «OK»; `cargo test` (tutto) e
  clippy puliti.
