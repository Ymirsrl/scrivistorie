# Lingue aggiuntive senza ricompilare: piano di lavoro

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Obiettivo:** pacchetti di lingua (anche per aggiornare `it`/`en`) installabili a caldo nell'app
e nel server, con firma Ed25519, catalogo firmato (spento nella prima versione) e testi tradotti
che non possono più portare HTML arbitrario nella pagina.

**Architettura:** `cs-i18n` passa da due lingue fisse a un registro: le lingue incorporate più
i pacchetti caricati dalla cartella `lingue/` (osservata con `notify`). Un modulo `pacchetto`
legge la busta firmata, verifica e controlla; `cs-web` espone le API, mette i testi della
lingua nella pagina, osserva la cartella e scarica dal catalogo; `cs-server` ha i comandi
`lingua …`. I testi con formattazione passano per un filtro che lascia solo
`kbd`/`strong`/`em`/`code`.

**Tecnologie:** Rust (fluent-bundle 0.16, ed25519-dalek 3, sha2 0.11, base64 0.23, notify 9,
reqwest 0.12, axum, askama), JavaScript (`@fluent/bundle`, esbuild), Playwright per l'e2e.

**Spec:** `docs/superpowers/specs/2026-12-13-lingue-aggiuntive-design.md`

## Vincoli generali

- Testi dell'interfaccia: ogni chiave Fluent nuova in `locales/it/` **e** `locales/en/`, chiavi
  uniche tra i file (`web.ftl`/`interfaccia.ftl` per frontend e template, `server.ftl` per i
  messaggi del server).
- Commenti, documentazione, nomi dei test e log in italiano.
- **Nessun commit né push**: li fa Franz. Al posto del commit, ogni compito finisce con le
  verifiche.
- Prima di chiudere un compito: `cargo test -p <crate toccati>`, `cargo clippy --workspace --tests`
  senza avvisi; se cambiano JS, CSS o testi del frontend: `cd web && npm run build && npm test`
  (i file di `web/dist/` stanno nel repository).
- Funzione di sicurezza (firma, controlli, filtro HTML) solo con una prova che mostri il caso.
- Prima versione: **elenco delle chiavi ufficiali vuoto** e **indirizzo del catalogo vuoto**
  (costanti), tutto il codice provato con chiavi e catalogo di prova.
- Pacchetto: dimensione massima **4 MB**; `formato` = **1**; tag ammessi in linea: **`kbd`,
  `strong`, `em`, `code`**, senza attributi; entità ammesse: `&amp;` `&lt;` `&gt;` `&quot;` `&#39;`.
- Catena dei testi: lingua aggiunta → `en` → `it`; pacchetto `it` → `it` incorporato;
  pacchetto `en` → `en` incorporato → `it` incorporato. Controlli degli argomenti sempre contro
  l'italiano **incorporato**.
- Server: lingua chiesta e assente (nemmeno la stessa lingua base) → **inglese**; nessuna lingua
  chiesta → come oggi.
- Cartelle: app `config_dir()/lingue`, server `<data>/lingue`; un file `<tag>.lingua.json` per tag.
- Nessuna chiamata di rete senza un gesto dell'utente (il catalogo si scarica solo dal dialogo o
  da `lingua installa <tag>`).

## Da tenere d'occhio nella revisione

1. **Cookie `cs_lang` di una lingua tolta** (anche mentre la pagina è aperta): l'app deve tornare
   alla scelta automatica, mai pagina senza testi → prova nel compito 5.
2. **Pacchetto rimasto indietro** dopo un aggiornamento dell'app (chiavi mancanti, argomenti
   cambiati): si carica, i messaggi con argomenti non più validi si scartano uno per uno (non
   tutto il pacchetto) e cadono sull'inglese → prova nel compito 3.
3. **Due scritture concorrenti nella cartella** (dialogo e riga di comando insieme, o un file
   scritto a metà quando il watcher scatta): si legge solo un file completo (scrittura atomica
   con rinomina, i `.tmp` ignorati) → prova nel compito 5.
4. **Testo con `<` che non è HTML** (`<cartella>`) in un messaggio mostrato con `t_html`: si vede
   come testo, nessun errore → prova nel compito 1.
5. **Tag con maiuscole o trattino basso** (`pt_BR`, `PT-br` dal browser o dal nome file): si
   normalizza a `pt-BR`; il nome file non decide il tag (vale `lingua` del contenuto) → prova nel
   compito 2.

---

### Task 1 (Compito 1): testi tradotti senza HTML arbitrario

**File:**
- Crea: `crates/cs-i18n/src/html.rs`
- Modifica: `crates/cs-i18n/src/lib.rs` (`pub mod html;`, costante `HTML_MESSAGES`)
- Modifica: `crates/cs-web/src/i18n.rs` (filtro `t_html`), `crates/cs-web/src/auth.rs:109-111`
- Modifica: `crates/cs-web/templates/{app,setup,schema,collega,account}.html` (ogni `|t|safe`)
- Modifica: `web/src/i18n.js` (`tHtml`), `web/src/main.js:1590-1605`
- Modifica: `locales/{it,en}/web.ftl` (i 5 `w-div-class-empty-state-*` senza `<div>`),
  `locales/{it,en}/server.ftl` (`web-doctype-html-html-lang-it` → solo testo)
- Prova: `crates/cs-i18n/src/html.rs` (mod tests), `crates/cs-web/src/i18n.rs` (mod tests),
  `web/test/i18n.test.js`

**Interfacce:**
- Produce: `cs_i18n::html::sanitize(text: &str) -> String` (escape di tutto, poi ripristino dei
  soli tag ammessi ben annidati); `cs_i18n::html::disallowed_tags(text: &str) -> Vec<String>`
  (i tag fuori dall'insieme, per gli avvisi); `cs_i18n::HTML_MESSAGES: &[&str]` (gli id mostrati
  con `t_html`/`tHtml`); filtro askama `t_html`; `tHtml(id, args)` in `i18n.js`.

- [ ] **Passo 1: prove che falliscono**

```rust
#[test]
fn sanitize_lascia_solo_i_tag_ammessi() {
    assert_eq!(sanitize("Scrivi <kbd>[[</kbd>"), "Scrivi <kbd>[[</kbd>");
    assert_eq!(sanitize("<img src=x onerror=alert(1)>"), "&lt;img src=x onerror=alert(1)&gt;");
    assert_eq!(sanitize("<strong class=\"x\">a</strong>"), "&lt;strong class=&quot;x&quot;&gt;a&lt;/strong&gt;");
    assert_eq!(sanitize("--config-dir <cartella>"), "--config-dir &lt;cartella&gt;");
    assert_eq!(sanitize("<em>non chiuso"), "&lt;em&gt;non chiuso");
    assert_eq!(sanitize("a &amp; b &copy;"), "a &amp; b &amp;copy;");
}
#[test]
fn i_messaggi_html_di_it_ed_en_usano_solo_tag_ammessi() // per ogni id in HTML_MESSAGES, in it ed en: disallowed_tags vuoto
#[test]
fn html_messages_coincide_con_i_template_e_il_frontend() // cerca `|t_html` nei template e `tHtml('…')` in web/src: stesso insieme di HTML_MESSAGES
#[test]
fn nessun_testo_tradotto_senza_escape() // nessun `|t|safe` / `|t1(..)|safe` nei template; nessuna riga in web/src con `innerHTML` e `t(`/`tr(`
```

`web/test/i18n.test.js`: `tHtml` con un messaggio `<img src=x onerror=…>` restituisce il testo
con `&lt;img`; con `<kbd>[[</kbd>` lo lascia.

- [ ] **Passo 2:** `cargo test -p cs-i18n html` e `cargo test -p cs-web i18n` → FAIL (modulo e
  filtro mancanti); `cd web && npm test` → FAIL.
- [ ] **Passo 3:** implementare `html.rs` (scansione a mano, senza dipendenze: ripristina un tag
  solo se è `<kbd>`…`</kbd>` ecc. esatto, senza attributi, chiuso nell'ordine giusto), il filtro
  `t_html` (come `t`, poi `sanitize`, restituito come già sicuro), `tHtml` in JS (stessa regola,
  porting della funzione). Sostituire ogni `|t|safe` con `|t_html` (dentro l'attributo
  `placeholder` di `schema.html` basta `|t`, che fa l'escape). In `main.js` gli stati vuoti
  diventano `<div class="empty-state">` creato con `textContent = tr(…)`. La pagina 401: il
  messaggio resta solo testo, l'HTML intorno in `unauthorized_page()` con il testo passato per
  escape.
- [ ] **Passo 4:** le stesse prove → PASS; `cd web && npm run build && npm test`;
  `cargo clippy --workspace --tests`; e2e `lingua.cjs` (lo stato vuoto si vede ancora).

---

### Task 2 (Compito 2): registro delle lingue in `cs-i18n`

**File:**
- Crea: `crates/cs-i18n/src/registro.rs`
- Modifica: `crates/cs-i18n/src/lib.rs` (`known`, `choose`, `current`, `lookup`,
  `set_process_lang`, `all_month_names` passano dal registro)
- Modifica: `crates/cs-store/src/sigillo.rs:62` (`UI_LANGS` → `cs_i18n::lingue()`)
- Prova: `crates/cs-i18n/src/registro.rs` (mod tests)

**Interfacce:**
- Produce:
  - `pub struct Lingua { pub tag: &'static str, pub nome: String, pub direzione: Direzione, pub incorporata: bool, pub pacchetto: Option<InfoPacchetto> }`
  - `pub enum Direzione { Ltr, Rtl }` (serde `"ltr"`/`"rtl"`)
  - `pub struct InfoPacchetto { pub versione: u64, pub ufficiale: bool, pub completezza: u8, pub avvisi: Vec<String> }`
  - `pub fn lingue() -> Vec<Lingua>` (prima `it`, `en`, poi le altre per tag)
  - `pub fn registra(tag: &str, nome: &str, direzione: Direzione, info: InfoPacchetto, file: &[(String, String)]) -> Result<(), String>` (sostituisce quello con lo stesso tag)
  - `pub fn togli(tag: &str)`
  - `pub fn normalizza_tag(tag: &str) -> Option<String>` (`pt_br` → `pt-BR`, `sr-latn` → `sr-Latn`)
  - `pub fn choose_server(cookie: Option<&str>, accept_language: Option<&str>) -> &'static str` (come `choose`, ma lingua chiesta e assente → `"en"`)
  - `pub fn testi_frontend(tag: &str) -> Option<String>` (`interfaccia.ftl` + `web.ftl` del pacchetto, per la pagina)
- Consuma: nulla dei compiti successivi (prende i `.ftl` già letti).

- [ ] **Passo 1: prove che falliscono**

```rust
#[test] fn lingua_registrata_compare_e_si_sceglie()      // registra "de"; known("de-AT") == Some("de"); lingue() contiene "Deutsch"
#[test] fn ripiego_lingua_poi_inglese_poi_italiano()      // "de" con solo msg A; B esiste solo in en → testo en; C solo in it → testo it
#[test] fn pacchetto_it_si_sovrappone()                   // registra "it" con msg A diverso: A nuovo, B incorporato; togli("it") → A incorporato
#[test] fn togliere_una_lingua_non_lascia_senza_testi()   // registra "de", togli("de"); tr_in("de", A) == testo it; known("de") == None
#[test] fn regione_e_lingua_base()                        // "pt-BR" registrato: known("pt-PT") == Some("pt-BR"); con "pt" e "pt-BR": known("pt-PT") == Some("pt")
#[test] fn tag_normalizzati()                             // normalizza_tag("PT_br") == Some("pt-BR"); normalizza_tag("x y") == None
#[test] fn il_server_risponde_in_inglese()                // choose_server(None, Some("ja")) == "en"; choose_server(None, None) == choose(None, None); con "de" registrato: Some("de")
#[test] fn argomenti_non_validi_si_scartano_uno_per_uno()  // un msg con $nuovo che l'italiano non ha: scartato (cade su en), gli altri restano; avviso in InfoPacchetto
```

- [ ] **Passo 2:** `cargo test -p cs-i18n registro` → FAIL.
- [ ] **Passo 3:** registro in un `RwLock<Vec<Voce>>` statico; i bundle restano
  `FluentBundle` concorrenti; il tag `'static` con `Box::leak` una volta per tag (riusato se il
  tag torna). Il controllo argomenti contro l'italiano incorporato e le chiavi sconosciute
  ignorate stanno qui (le prove di oggi `gli_argomenti_coincidono` danno l'algoritmo).
  `UI_LANGS`/`SOURCES` restano per gli incorporati.
- [ ] **Passo 4:** `cargo test -p cs-i18n` (tutte, anche le vecchie) → PASS; clippy.

---

### Task 3 (Compito 3): formato del pacchetto, firma e controlli

**File:**
- Crea: `crates/cs-i18n/src/pacchetto.rs`
- Modifica: `crates/cs-i18n/Cargo.toml` (`serde`, `serde_json`, `base64 = "0.23"`,
  `ed25519-dalek = { version = "3.0.0", default-features = false, features = ["alloc"] }`,
  `sha2 = "0.11"`)
- Prova: `crates/cs-i18n/src/pacchetto.rs` (mod tests), `crates/cs-i18n/tests/pacchetti.rs`

**Interfacce:**
- Consuma: `registro::{registra, togli, normalizza_tag, Direzione, InfoPacchetto}`.
- Produce:
  - `pub const CHIAVI_UFFICIALI: &[(&str, [u8; 32])] = &[];` (id, chiave pubblica)
  - `pub const DIMENSIONE_MASSIMA: usize = 4 * 1024 * 1024;`
  - `pub struct Busta { pub contenuto: String, pub firma: Option<Firma> }`, `pub struct Firma { pub chiave: String, pub ed25519: String }` (serde)
  - `pub struct Contenuto { formato: u32, lingua: String, nome: String, direzione: Direzione, versione: u64, riferimento: String, file: BTreeMap<String, String> }` (serde, campi `pub`)
  - `pub enum Provenienza { Ufficiale(String), NonUfficiale }`
  - `pub struct Letto { pub contenuto: Contenuto, pub provenienza: Provenienza, pub info: InfoPacchetto }`
  - `pub fn leggi(bytes: &[u8]) -> Result<Letto, ErrorePacchetto>` (usa `CHIAVI_UFFICIALI`)
  - `pub fn leggi_con(bytes: &[u8], chiavi: &[(&str, [u8; 32])]) -> Result<Letto, ErrorePacchetto>` (per le prove)
  - `pub fn firma(contenuto: &str, id: &str, chiave_privata: &[u8; 32]) -> Busta`
  - `pub fn installa(dir: &Path, bytes: &[u8]) -> Result<Letto, ErrorePacchetto>` (controlla, scrive `<tag>.lingua.json` con `.tmp` + rinomina, registra)
  - `pub fn togli_file(dir: &Path, tag: &str) -> std::io::Result<()>`
  - `pub fn carica_cartella(dir: &Path) -> Vec<(PathBuf, Result<String, ErrorePacchetto>)>` (registra ogni pacchetto valido, toglie dal registro i tag non più presenti, ignora `*.tmp`)
  - `pub enum ErrorePacchetto { TroppoGrande, Json(String), Formato(u32), Tag(String), FirmaNonValida, Fluent { file: String, errori: usize }, FileSconosciuto(String), Io(String) }` con `Display` tradotto (`tr!`, chiavi `lang-pack-err-*` in `server.ftl`)

- [ ] **Passo 1: prove che falliscono** (`tests/pacchetti.rs`, con una chiave di prova generata
  da byte fissi)

```rust
#[test] fn pacchetto_firmato_con_chiave_nota_e_ufficiale()
#[test] fn pacchetto_senza_firma_e_non_ufficiale()
#[test] fn firma_di_chiave_sconosciuta_e_non_ufficiale()
#[test] fn contenuto_cambiato_dopo_la_firma_si_rifiuta()      // Err(FirmaNonValida)
#[test] fn rifiuti()                                           // > 4 MB, formato 2, tag "x y", .ftl rotto, file "altro.ftl"
#[test] fn completezza_rispetto_all_italiano()                 // metà dei messaggi → 50
#[test] fn avvisi_per_html_nei_messaggi_html()                 // un id di HTML_MESSAGES con <img> → avviso, pacchetto accettato
#[test] fn installa_scrive_e_registra_e_togli_cancella()        // tempdir; dopo togli_file + carica_cartella la lingua non c'è più
#[test] fn carica_cartella_ignora_tmp_e_segnala_i_guasti()     // un .tmp e un file rotto: registrato solo quello buono
#[test] fn il_nome_del_file_non_decide_il_tag()                // file "fr.lingua.json" con lingua "de" → registrato "de"
```

- [ ] **Passo 2:** `cargo test -p cs-i18n --test pacchetti` → FAIL.
- [ ] **Passo 3:** implementare. Firma = Ed25519 sui byte UTF-8 di `contenuto`, `ed25519` in
  base64 standard. Firma presente con `chiave` nota e verifica fallita → `FirmaNonValida`;
  `chiave` sconosciuta → `NonUfficiale`. Chiavi Fluent nuove in `it`/`en`.
- [ ] **Passo 4:** `cargo test -p cs-i18n` → PASS; clippy.

---

### Task 4 (Compito 4): comandi `lingua` del server

**File:**
- Crea: `crates/cs-server/src/lingua.rs`
- Modifica: `crates/cs-server/src/main.rs` (variante `Command::Lingua { action: LinguaCmd }`),
  `crates/cs-server/Cargo.toml` (`ed25519-dalek`, `getrandom = "0.4"`, `base64`)
- Prova: `crates/cs-server/tests/lingua.rs` (lancia il binario con `env!("CARGO_BIN_EXE_scrivistorie-server")`)

**Interfacce:**
- Consuma: `cs_i18n::pacchetto::{leggi, firma, installa, togli_file, carica_cartella, Contenuto}`, `cs_i18n::lingue()`.
- Produce: sottocomandi

```
lingua chiave-nuova --out <file>                       # 32 byte casuali, base64; file 0600, rifiuta se esiste; stampa id e chiave pubblica (base64)
lingua pacchetto <cartella-ftl> --lingua <tag> --nome <nome> --versione <n> [--direzione rtl] [--firma <file chiave>] [--id-chiave <id>] --out <file>
lingua catalogo <cartella-pacchetti> --base <url> --firma <file chiave> --id-chiave <id> --out <file>
lingua controlla <file>                                # esito, provenienza, completezza, avvisi
lingua elenco                                          # nella cartella <data>/lingue
lingua installa <file | tag>                           # tag: dal catalogo (compito 7)
lingua togli <tag>
```

  I messaggi della riga di comando restano in italiano (come `utenti …`). `riferimento` =
  `env!("CARGO_PKG_VERSION")`.

- [ ] **Passo 1: prove che falliscono**: `chiave_pacchetto_controlla` (chiave nuova → pacchetto
  firmato da `locales/en` con `--lingua en-GB` → `controlla` esce con 0 e stampa «non ufficiale»
  perché la chiave non è in `CHIAVI_UFFICIALI`); `installa_elenco_togli` con `--data <tempdir>`;
  `chiave_nuova_non_sovrascrive`.
- [ ] **Passo 2:** `cargo test -p cs-server --test lingua` → FAIL.
- [ ] **Passo 3:** implementare; `lingua pacchetto` legge i quattro `.ftl` presenti nella
  cartella, costruisce `Contenuto`, lo serializza, firma se chiesto, poi passa il risultato per
  `leggi_con` (con la chiave appena usata) prima di scrivere: un pacchetto che l'app rifiuterebbe
  non si scrive.
- [ ] **Passo 4:** PASS; clippy.

---

### Task 5 (Compito 5): `cs-web`, cartella, watcher, API e pagina

**File:**
- Crea: `crates/cs-web/src/lingue.rs`
- Modifica: `crates/cs-web/src/lib.rs` (campo `pub lingue_dir: PathBuf` in `AppState`, default
  `config::config_dir().join(LINGUE_DIR)`, costruttore `with_lingue_dir`; `pub const LINGUE_DIR: &str = "lingue";`),
  `crates/cs-web/src/routes.rs` (`.merge(crate::lingue::router())`),
  `crates/cs-web/src/i18n.rs` (middleware: `choose_server` se `st.users.is_some()`),
  `crates/cs-web/src/ui.rs` (`AppPage`: `lingue: Vec<cs_i18n::Lingua>`, `ui_texts: String`, `ui_dir: &'static str`),
  `crates/cs-web/templates/app.html` (menu generato, `<html lang dir>`, `<script type="application/json" id="ui-texts">`),
  `crates/cs-server/src/main.rs` (`with_lingue_dir(data.join("lingue"))`), avvio dell'app in `crates/cs-desktop`
- Prova: `crates/cs-web/tests/lingue.rs`

**Interfacce:**
- Consuma: `cs_i18n::pacchetto::{installa, togli_file, carica_cartella}`, `cs_i18n::{lingue, testi_frontend, choose_server}`.
- Produce:
  - `pub fn avvia(dir: PathBuf) -> notify::RecommendedWatcher` (carica la cartella, poi la ricarica a ogni cambiamento, con un breve ritardo per raggruppare gli eventi; da tenere vivo in `AppState`)
  - `GET /api/lingue` → `{ "lingue": [Lingua…], "guasti": [{ "file", "errore" }], "catalogo": bool }`
  - `POST /api/lingue` (corpo: il file del pacchetto; `?conferma=1` obbligatorio se non ufficiale, altrimenti 409 `{ "non_ufficiale": true, …anteprima }`) → la `Lingua` installata
  - `DELETE /api/lingue/{tag}`
  - Permessi come i dizionari: nell'app per una persona sola sempre; nel server solo amministratore (`require_admin`).
  - `ui_texts`: JSON `{ "tag": "de", "fonti": { "de": "<ftl>", "en": "…se pacchetto en…" } }` con `<` scritto come `<` (come `schema_info`, `ui.rs:121-130`).

- [ ] **Passo 1: prove che falliscono** (schema di `tests/api.rs`)

```rust
#[tokio::test] async fn installare_mostra_la_lingua_nel_menu()       // POST pacchetto "de" non firmato senza conferma → 409; con conferma → 200; GET / contiene data-ui-lang="de" e "Deutsch"
#[tokio::test] async fn la_pagina_ha_testi_lang_e_dir()               // cookie cs_lang=de → <html lang="de" dir="ltr">, #ui-texts con i testi; pacchetto rtl → dir="rtl"
#[tokio::test] async fn cookie_di_lingua_tolta()                       // DELETE de; cookie cs_lang=de → <html lang="it">, nessun errore
#[tokio::test] async fn server_lingua_assente_risponde_in_inglese()   // modalità server, Accept-Language: ja → pagina di accesso in inglese
#[tokio::test] async fn solo_l_amministratore_installa_sul_server()   // utente normale → 403
#[tokio::test] async fn la_cartella_osservata_segue_i_file()           // scrivere il file a mano nella cartella → entro 2 s GET /api/lingue lo elenca; un .tmp no
```

- [ ] **Passo 2:** `cargo test -p cs-web --test lingue` → FAIL.
- [ ] **Passo 3:** implementare. Il watcher chiama `carica_cartella`; l'installazione da API
  scrive soltanto il file (poi registra subito, senza aspettare il watcher, per rispondere con la
  lingua). Chiavi Fluent nuove in `it`/`en`.
- [ ] **Passo 4:** `cargo test -p cs-web` → PASS; clippy.

---

### Task 6 (Compito 6): frontend e dialogo Lingue…

**File:**
- Crea: `web/src/lingue.js` (dialogo), `web/e2e/lingue.cjs`
- Modifica: `web/src/i18n.js` (`UI_LANGS` dal server; `setLocales` con sovrapposizione; catena
  di `t`), `web/src/locales.js` (legge `#ui-texts`), `web/src/main.js` (voce Vista → Lingue…),
  `crates/cs-web/templates/app.html` (voce di menu, struttura del dialogo), `web/src/app.css`,
  `locales/{it,en}/web.ftl`
- Prova: `web/test/i18n.test.js`, `web/e2e/lingue.cjs`

**Interfacce:**
- Consuma: le API del compito 5; `#ui-texts`.
- Produce: `setLocales(sources, lang, extra)` dove `extra = { tag, fonti }`; `t()` con catena
  lingua → `en` → `it` per le lingue aggiunte e pacchetto → incorporato per `it`/`en`;
  `uiLangs()` (l'elenco per il menu).

- [ ] **Passo 1: prove che falliscono**: in `i18n.test.js` `catena_lingua_en_it` e
  `pacchetto_it_sovrapposto`; in `lingue.cjs` (schema di `lingua.cjs`): crea un pacchetto con
  `scrivistorie-server lingua pacchetto` da `locales/en` con `--lingua de --nome Deutsch` e un
  messaggio cambiato, lo installa da **Vista → Lingue… → Installa da file…**, conferma l'avviso
  «non ufficiale», sceglie Deutsch nel menu, vede il messaggio cambiato e un messaggio caduto
  sull'inglese, poi toglie la lingua e torna all'italiano. Alla fine stampa «OK».
- [ ] **Passo 2:** `cd web && npm test` → FAIL; e2e → FAIL.
- [ ] **Passo 3:** implementare il dialogo sul modello di quello dei dizionari
  (`web/src/correttore.js`): installate (nome, versione, ufficiale/non ufficiale, completezza,
  avvisi, Togli), guasti, «Dal catalogo» (nascosta se `catalogo: false`, compito 7), «Installa da
  file…». Dopo installazione o rimozione della lingua in uso, `location.reload()`.
- [ ] **Passo 4:** `cd web && npm run build && npm test`; `cargo build -p cs-desktop -p cs-server`;
  `NODE_PATH=~/.volta/tools/image/packages/playwright/lib/node_modules node web/e2e/lingue.cjs /tmp/cs-e2e target/debug/scrivistorie`
  → «OK»; anche `lingua.cjs` → «OK».

---

### Task 7 (Compito 7): catalogo

**File:**
- Crea: `crates/cs-web/src/lingue/catalogo.rs` (o `crates/cs-web/src/lingue_catalogo.rs`)
- Modifica: `crates/cs-i18n/src/pacchetto.rs` (`pub const CATALOGO: &str = "";`, tipo
  `Catalogo { formato: u32, lingue: Vec<VoceCatalogo> }`, `VoceCatalogo { lingua, nome, versione, url, sha256, completezza }`,
  `pub fn leggi_catalogo(bytes: &[u8], chiavi: &[(&str, [u8; 32])]) -> Result<Catalogo, ErrorePacchetto>` — solo firmato da chiave nota),
  `crates/cs-web/src/config.rs` (`[lingue] catalogo`), `crates/cs-server/src/config.rs` (idem),
  `crates/cs-web/src/lingue.rs` (API), `crates/cs-server/src/lingua.rs` (`installa <tag>`, `catalogo`)
- Prova: `crates/cs-web/tests/lingue.rs` (server HTTP finto, come le prove dei dizionari in `tests/api.rs`)

**Interfacce:**
- Produce: `GET /api/lingue/catalogo` → `{ "lingue": [VoceCatalogo + "installata": Option<u64>] }`
  (503 con messaggio tradotto se nessun indirizzo); `POST /api/lingue/catalogo/{tag}` scarica,
  confronta SHA-256, chiama `installa`. Solo `https://`, tranne `http://127.0.0.1` nelle prove.
  Non installa una versione più vecchia di quella presente.

- [ ] **Passo 1: prove che falliscono**: `catalogo_firmato_installa`, `catalogo_non_firmato_si_rifiuta`,
  `sha256_diverso_si_rifiuta`, `catalogo_non_configurato` (503), `non_torna_a_una_versione_vecchia`.
- [ ] **Passo 2:** FAIL. **Passo 3:** implementare (chiavi di prova passate con una funzione
  interna `con_chiavi` usata solo dalle prove; in produzione `CHIAVI_UFFICIALI`). **Passo 4:**
  PASS; `cargo test -p cs-server --test lingua`; clippy.

---

### Task 8 (Compito 8): amministrazione del server

**File:**
- Modifica: `crates/cs-web/templates/account.html` (sezione **Lingue** per l'amministratore),
  `crates/cs-web/src/accounts.rs` (dati per la sezione), JavaScript della pagina account (riuso
  di `web/src/lingue.js` dove possibile), `locales/{it,en}/interfaccia.ftl`
- Prova: `crates/cs-web/tests/server_mode.rs`; e2e opzionale in `web/e2e/iscrizione.cjs` non
  necessario

- [ ] **Passo 1:** prova `l_amministratore_vede_le_lingue` (pagina account dell'amministratore
  contiene la sezione e le lingue installate; utente normale no) → FAIL.
- [ ] **Passo 2:** implementare con le API del compito 5 e 7. **Passo 3:** PASS; build del web;
  clippy.

---

### Task 9 (Compito 9): documentazione

**File:** `docs/lingua.md` (sezione «Pacchetti di lingua (13 dicembre 2026)»: formato, cartelle,
catena dei testi, aggiornare `it`/`en`, firma e catalogo spenti nella prima versione, come si
prepara e si firma una lingua con `scrivistorie-server lingua …`, regola dell'HTML; aggiornare
«Per aggiungere una lingua»), `docs/utenti.md` (Lingue nell'amministrazione), `README.md`
(«Stato»), `CLAUDE.md` non si tocca.

- [ ] **Passo 1:** scrivere. **Passo 2:** `cargo test` (tutto il workspace) e
  `cargo clippy --workspace --tests` puliti; e2e `lingue`, `lingua`, `iscrizione` → «OK».
