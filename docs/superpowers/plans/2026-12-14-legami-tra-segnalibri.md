# Legami tra segnalibri: piano di realizzazione

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Obiettivo:** un legame tipizzato può partire da un segnalibro del testo che lo tiene e/o arrivare
a un segnalibro del testo collegato (es. § del paragrafo 4 di B → § del paragrafo 6 di A).

**Architettura:** il segnalibro resta un mark/segmento nel testo (nessun oggetto nuovo). Un
legame in `rel` acquista due capi facoltativi, `da` (id di un segnalibro nel testo del
proprietario) e `a` (id di un segnalibro nel testo del target). L'identità di un legame diventa
(target, `da`, `a`): più legami fra gli stessi due oggetti con capi diversi sono legami distinti e
contano ciascuno per le cardinalità. I file con almeno un capo si scrivono in formato 3, gli altri
restano al 2.

**Tecnologie:** Rust (cs-model, cs-core, cs-index, cs-web), askama, htmx, JavaScript (Tiptap),
Fluent, Playwright.

**Spec:** la conversazione del 14 dicembre 2026 (riassunta qui sotto in «Decisioni»).

## Decisioni (spec)

- Forma su disco: `{"id": "<uuid-target>", "da": "<id segnalibro>", "a": "<id segnalibro>", "attrs": {…}}`;
  `da`, `a`, `attrs` facoltativi; un legame senza capi né attributi resta la stringa `"<uuid>"`.
- `da` si riferisce sempre al testo del **file che tiene il legame**, `a` al testo del **target**,
  anche per le relazioni simmetriche (viste dall'altro capo si mostrano scambiati).
- Formato: 3 solo nei file con almeno un legame con capi; senza, 2. Le app vecchie rifiutano
  (`FormatTooNew`) solo i file di formato 3. `CURRENT_FORMAT` resta 2 (lo usa anche `space.json`).
- Cardinalità: ogni legame (target, da, a) conta uno.
- Un segnalibro tolto dal testo non toglie il legame: resta, ricade sull'oggetto, con l'avviso
  «segnalibro mancante».

## Global Constraints

- Italiano per commenti, doc, nomi dei test, log e testi; ogni chiave Fluent nuova in
  `locales/it/` **e** `locales/en/`, unica fra i file; errori del core in `server.ftl`.
- Niente commit né push: li fa l'utente.
- Prima di consegnare: `cargo test` dei crate toccati, `cargo clippy --workspace --tests` senza
  avvisi, `cd web && npm run build && npm test`, e2e `segnalibri.cjs` e `documenti.cjs`;
  aggiornare `web/dist/` (sta nel repository).
- Doc aggiornati nella stessa consegna, con sezione datata «(14 dicembre 2026)».
- `CURRENT_FORMAT` non cambia valore.

## Review Focus

1. **Segnalibro appena creato, testo non ancora salvato**: «Collega…» deve funzionare lo stesso
   (il JS chiama `session.flush()` prima di inviare). Prova: e2e, Task 6, passo 4.
2. **Condivisione di singoli documenti**: chi non legge il documento collegato non deve vedere il
   titolo né il testo dei suoi segnalibri. Prova: `capi_non_rivelano_segnalibri_illeggibili`, Task 4.
3. **Segnalibro tolto dopo il legame**: il legame resta, si vede «segnalibro mancante», si toglie
   ancora con ×. Prova: `segnalibro_tolto_lascia_il_legame`, Task 4.
4. **Due legami fra gli stessi oggetti, capi diversi**: togliere, riordinare o cambiare un
   attributo tocca solo quello giusto. Prova: `legami_con_capi_diversi_sono_distinti`, Task 4.
5. **Ultimo legame con capi tolto**: il file torna al formato 2 (leggibile dalle app vecchie).
   Prova: `formato_torna_a_due_senza_capi`, Task 1.

---

### Task 1: modello — capi del legame e formato 3

**Files:**
- Modify: `crates/cs-model/src/object.rs` (`RelTarget`, `RelWithAttrs`, `Object::prepare`)
- Modify: `crates/cs-model/src/migrate.rs`
- Modify: `crates/cs-model/src/lib.rs` (export)
- Test: `crates/cs-model/src/object.rs` (mod tests) e `migrate.rs`

**Interfaces:**
- Produces:
  - `pub struct Anchors { pub da: Option<String>, pub a: Option<String> }` (`Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize`), con `fn is_empty(&self) -> bool` e `fn swapped(&self) -> Anchors`.
  - `RelWithAttrs { id, da: Option<String>, a: Option<String>, attrs: BTreeMap<..> }`: `da`/`a` con `#[serde(default, skip_serializing_if = "Option::is_none")]`, `attrs` con `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`; resta `deny_unknown_fields`.
  - `RelTarget::anchors(&self) -> Anchors`, `RelTarget::is(&self, id: Uuid, ends: &Anchors) -> bool`, `RelTarget::build(id: Uuid, ends: Anchors, attrs: BTreeMap<String, Value>) -> RelTarget` (restituisce `Id` se capi e attributi sono vuoti).
  - `pub const FORMAT_ANCORE: u64 = 3;` `pub const MAX_FORMAT: u64 = 3;` esportati da `cs_model`.
  - `Object::needed_format(&self) -> u64`: `FORMAT_ANCORE` se un target in `rel` ha capi, altrimenti `CURRENT_FORMAT`.

- [ ] **Passo 1: test che falliscono**

```rust
#[test]
fn legame_con_capi_va_e_torna() {
    let t = Uuid::new_v4();
    let v = json!({"id": t, "da": "bm1", "a": "bm2"});
    let r: RelTarget = serde_json::from_value(v.clone()).unwrap();
    assert_eq!(r.anchors(), Anchors { da: Some("bm1".into()), a: Some("bm2".into()) });
    assert_eq!(serde_json::to_value(&r).unwrap(), v); // niente "attrs": {}
    assert_eq!(RelTarget::build(t, Anchors::default(), BTreeMap::new()), RelTarget::Id(t));
}

#[test]
fn formato_tre_solo_con_capi() {
    let mut o = Object::with_body("testo");
    o.prepare().unwrap();
    assert_eq!(o.format, 2);
    o.rel.insert("cita".into(), vec![RelTarget::build(Uuid::new_v4(), Anchors { da: Some("bm1".into()), a: None }, BTreeMap::new())]);
    o.prepare().unwrap();
    assert_eq!(o.format, 3);
}

#[test]
fn formato_torna_a_due_senza_capi() { /* come sopra, poi o.rel.clear(); prepare → format == 2 */ }
```

In `migrate.rs`: `formato_tre_si_legge_invariato` (`{"format":3,…}` → stesso valore, `from == 3`)
e il test esistente del formato troppo nuovo con `found: 4` → `FormatTooNew { supported: 3, .. }`.

- [ ] **Passo 2:** `cargo test -p cs-model` → FAIL (tipi mancanti).
- [ ] **Passo 3: implementare.** In `migrate`: rifiuta `found > MAX_FORMAT`; le migrazioni
  (`MIGRATIONS`) restano fino a `CURRENT_FORMAT` (il 3 è il 2 più i capi: nessuna migrazione,
  il loop non tocca i file 2 e 3); aggiornare l'assert e il commento del modulo. `prepare`
  usa `needed_format()`. `normalize` applica NFC anche a `da`/`a`; `validate` rifiuta `da`/`a`
  vuoti (`Some("")`).
- [ ] **Passo 4:** `cargo test -p cs-model` → PASS; `cargo test -p cs-store` → PASS.

### Task 2: operazioni sui legami con capi

**Files:**
- Modify: `crates/cs-core/src/ops.rs:69-90` (varianti) e `:197-233` (applicazione)
- Test: `crates/cs-core/src/tests.rs`

**Interfaces:**
- Consumes: `Anchors`, `RelTarget::is`, `RelTarget::build` (Task 1).
- Produces: `Op::AddRelation { rel, target, da: Option<String>, a: Option<String> }` e
  `Op::RemoveRelation { rel, target, da, a }`, campi nuovi con
  `#[serde(default, skip_serializing_if = "Option::is_none")]`.
  Semantica: `AddRelation` non aggiunge se esiste già un target `is(target, &ends)`, altrimenti
  accoda `RelTarget::build(target, ends, {})`; se `da` è dato e non è fra gli id di
  `object.bookmarks()` → errore `core-segnalibro-non-trovato`. `RemoveRelation` toglie **solo**
  i target con `is(target, &ends)` (senza capi: solo il legame semplice).

- [ ] **Passo 1: test** `aggiungere_legame_con_capi` (due `AddRelation` verso lo stesso target
  con `da` diversi → due voci; ripetere la stessa → nessun doppione; `da` inesistente → errore) e
  `togliere_legame_con_capi_tocca_solo_quello` (tre voci: semplice, da=bm1, da=bm2; togliere
  da=bm1 → restano la semplice e bm2).
- [ ] **Passo 2:** `cargo test -p cs-core legame_con_capi` → FAIL.
- [ ] **Passo 3:** implementare; aggiungere `core-segnalibro-non-trovato` (it/en, `server.ftl`,
  argomento `$id`). Aggiornare le costruzioni esistenti di queste varianti (compilatore guida,
  `da: None, a: None`).
- [ ] **Passo 4:** `cargo test -p cs-core` → PASS.

### Task 3: indice — capi nella tabella dei legami

**Files:**
- Modify: `crates/cs-index/src/lib.rs` (`CACHE_VERSION` 7 → 8; `CREATE TABLE relations` con
  `da TEXT, a TEXT`; insert a `:1424`; nuova lettura)
- Test: `crates/cs-index/src/tests.rs`

**Interfaces:**
- Consumes: `RelTarget::anchors` (Task 1).
- Produces: `Index::incoming(&self, dst: Uuid, rel: &str) -> Result<Vec<(Uuid, Anchors)>>`: un
  elemento per legame (proprietario, capi come stanno nel suo file), ordinato per `src, pos`.
  Va esposto come gli altri metodi (`owners_of`, `:824`).

- [ ] **Passo 1: test** `legami_entranti_con_capi`: A tiene due legami `cita` verso B (da=bm1,
  da=bm2) e uno semplice → `incoming(B, "cita")` dà tre voci con i capi giusti, in ordine.
- [ ] **Passo 2:** `cargo test -p cs-index legami_entranti` → FAIL.
- [ ] **Passo 3:** implementare.
- [ ] **Passo 4:** `cargo test -p cs-index` → PASS.

### Task 4: core — collegare, togliere, pannello delle relazioni

**Files:**
- Modify: `crates/cs-core/src/relations.rs` (`RelItem`, `Removal`, `plan_link :634`, `link :829`,
  `unlink :910`, `set_relation_attr :940`, `reorder_relation :998`, `relation_view :227`)
- Test: `crates/cs-core/src/tests.rs`; `crates/cs-web/tests/documenti.rs` per la prova 2 del
  Review Focus

**Interfaces:**
- Consumes: Task 1–3.
- Produces (le funzioni esistenti restano e delegano con `&Anchors::default()`):
  - `link_ends(&self, actor, space, owner, rel, target, ends: &Anchors, view: Option<Uuid>, replace: bool) -> Result<()>`
  - `unlink_ends(&self, actor, space, a, rel, b, ends: &Anchors) -> Result<()>` (`ends` relativi al
    file di `a`; per le simmetriche, nel file di `b` cerca `ends.swapped()`)
  - `set_relation_attr_ends(&self, actor, space, owner, rel, target, ends: &Anchors, attr, value)`
  - `reorder_relation_ends(&self, actor, space, owner, rel, target, ends: &Anchors, delta)`
  - `pub struct BookmarkRef { pub id: String, pub title: Option<String>, pub color: String }`
    (`title`: titolo del segnalibro, o il suo testo se il titolo è vuoto; `None` = mancante;
    `color`: `color_key()`; mancante → `""`)
  - `RelItem` acquista `qui: Option<BookmarkRef>` (segnalibro nel testo dell'elemento aperto) e
    `altro: Option<BookmarkRef>` (nel testo dell'altro), `skip_serializing_if = "Option::is_none"`,
    e i metodi `RelItem::da(&self) -> &str` / `RelItem::a(&self) -> &str` (capi relativi al
    file che tiene il legame: se `owner == id` cioè lo tiene l'altro, `da` = `altro`, `a` = `qui`;
    altrimenti il contrario; `""` se assente).
  - `Removal` acquista `ends: Anchors` (relativi a `holder`).
  - Errore `core-segnalibro-non-trovato` se `ends.da` non è nel testo di `owner` o `ends.a` non è
    nel testo di `target` (in `link_ends`); errore `core-capi-nell-albero` per capi su relazioni
    `structural`.

- [ ] **Passo 1: test in `tests.rs`** (schema con una relazione dichiarata `cita` testo→testo
  cardinalità libera, una `simmetrica` e una con `cardinality: one`):
  - `collegare_segnalibro_a_segnalibro`: B(bm-b) → A(bm-a); `relation_view(B)` ha un item con
    `qui.title == Some("…di B")` e `altro.title == Some("…di A")`; `relation_view(A)` (lato In)
    ha l'item con `qui` = bm-a e `altro` = bm-b.
  - `legami_con_capi_diversi_sono_distinti`: tre legami B→A (semplice, da=bm1, da=bm2);
    `unlink_ends` di da=bm1 lascia gli altri due; `reorder_relation_ends` e
    `set_relation_attr_ends` toccano solo il legame indicato; collegare di nuovo da=bm2 non
    aggiunge niente.
  - `cardinalita_conta_i_legami`: con `cardinality: one`, il secondo legame B→A (da=bm2) toglie il
    primo (da=bm1) senza conferma (`Removal` con `ends` giusti).
  - `simmetrica_vista_dall_altro_capo`: legame simmetrico tenuto da B con da=bm-b, a=bm-a; dal
    pannello di A: `qui` = bm-a, `altro` = bm-b; `unlink_ends(A, rel, B, {da: bm-a, a: bm-b})` lo toglie.
  - `segnalibro_tolto_lascia_il_legame`: tolto bm-a dal testo di A, il pannello di B mostra
    `altro.title == None`, e `unlink_ends` lo toglie.
  - `segnalibro_inesistente_non_si_collega`: `a = "nessuno"` → `CoreError::Invalid`.
- [ ] **Passo 2: test in `tests/documenti.rs`** `capi_non_rivelano_segnalibri_illeggibili`: il
  proprietario lega B(bm) → A(bm-segreto), condivide solo B con un'altra persona; nel suo
  `relation_view(B)` (dopo `sync`) non compare nessun item verso A e il titolo «segreto» non è in
  nessun campo serializzato della vista. Copiare lo schema di un test vicino (`server()`, `app()`,
  `link()`, `doc()`).
- [ ] **Passo 3:** `cargo test -p cs-core` e `cargo test -p cs-web --test documenti capi_` → FAIL.
- [ ] **Passo 4: implementare.** `plan_link`: `already` se `owner` ha `is(target, ends)` o (simmetrica)
  `target` ha `is(owner, ends.swapped())`; l'elenco dei legami per la cardinalità è uno per voce
  (con i capi); le rimozioni portano i loro `ends` e si eseguono con `RemoveRelation { da, a }`.
  `relation_view`: lati In/Sym da `index.incoming`; i `BookmarkRef` si risolvono **dopo** il
  filtro `readable` (spostare il filtro prima della risoluzione), caricando l'altro oggetto solo
  se l'item ha un capo da quella parte. Chiave i18n `core-capi-nell-albero` (it/en).
- [ ] **Passo 5:** stessi comandi → PASS; `cargo test -p cs-core -p cs-index -p cs-model` → PASS.

### Task 5: web — moduli, API e pannello

**Files:**
- Modify: `crates/cs-web/src/ui.rs` (`LinkForm :1795`, `ConfirmUi :1151`, `link`, `unlink`,
  `set_rel_attr`, `reorder`, dati della colonna di destra `:1384`)
- Modify: `crates/cs-web/src/routes.rs` (`LinkBody`, `UnlinkBody`: campi `da`, `a`
  facoltativi; route nuova)
- Modify: `crates/cs-web/templates/details.html` (righe 163-284: voci delle relazioni, conferma,
  sezione segnalibri `:180-195`)
- Modify: `locales/{it,en}/interfaccia.ftl` (o il file delle chiavi `det-*`)
- Test: `crates/cs-web/tests/ui.rs` (o `api.rs`, seguendo i vicini)

**Interfaces:**
- Consumes: Task 4.
- Produces:
  - `LinkForm` con `qui: String`, `altro: String` (`#[serde(default)]`, vuoto = nessuno) e
    `fn ends(&self) -> Anchors`: lati `out`/`sym` → `{da: qui, a: altro}`, `in` → `{da: altro, a: qui}`;
    `children`/`parent` con un capo → bad request.
  - `ConfirmUi` con `qui`, `altro` (rimandati come campi nascosti nella conferma).
  - Moduli `unlink`, `reorder`, `rel-attr` nel template con campi nascosti `qui`/`altro` (per
    `unlink`/`reorder`) e `da`/`a` (per `rel-attr`, da `it.da()`/`it.a()`).
  - `GET /api/spaces/{space}/objects/{id}/bookmarks` → `Json<Vec<cs_model::Bookmark>>`, via
    `Core::bookmarks_of(&self, actor, space, id) -> Result<Vec<Bookmark>>` (stessi controlli di
    lettura di `relation_view`, documenti non leggibili compresi).
  - Nella voce di relazione: dopo il titolo, se `altro`: `<a href="#" data-open=… data-space=…
    data-bookmark="{{ altro.id }}">§ titolo</a>` (o `<span class="rel-note">segnalibro mancante</span>`);
    se `qui`: prima del titolo `<a href="#" data-bookmark-go="{{ qui.id }}">§ titolo</a> →`.
  - Nella sezione Segnalibri, sotto ogni segnalibro, i legami con `qui.id == b.id` (etichetta,
    titolo dell'altro, § dell'altro), e il pulsante `data-bookmark-link="{{ b.id }}"` (non in sola
    lettura). Dati: `Vec<(Bookmark, Vec<BookmarkLink>)>` con
    `struct BookmarkLink { label: String, other: Uuid, other_title: String, altro: Option<BookmarkRef> }`.
  - Chiavi nuove (it/en): `det-bookmark-missing` («segnalibro mancante»), `det-bookmark-link`
    («Collega…»), più quelle del dialogo del Task 6.

- [ ] **Passo 1: test** `collegare_segnalibri_dal_pannello`: POST `/ui/spaces/{s}/objects/{B}/link`
  con `rel=cita, side=out, target=A, qui=bm-b, altro=bm-a` → 200, l'HTML contiene
  `data-bookmark="bm-a"`; POST `unlink` con gli stessi campi → il legame non c'è più; GET
  `/api/…/{A}/bookmarks` → elenco con `bm-a`.
- [ ] **Passo 2:** `cargo test -p cs-web --test ui collegare_segnalibri` → FAIL.
- [ ] **Passo 3:** implementare.
- [ ] **Passo 4:** `cargo test -p cs-web` → PASS; `cargo clippy --workspace --tests` senza avvisi.

### Task 6: frontend — dialogo «Collega…» e salto al segnalibro

**Files:**
- Modify: `web/src/segnalibri.js` (nuovo `linkBookmarkDialog`)
- Modify: `web/src/main.js` (gestore dei clic `:3333-3368`, `openObject :1428`)
- Modify: `web/src/session.js` (`goToBookmark`)
- Modify: `web/src/app.css`, `locales/{it,en}/web.ftl`
- Modify: `web/e2e/segnalibri.cjs`; `web/dist/` rigenerato

**Interfaces:**
- Consumes: route e moduli del Task 5.
- Produces:
  - `linkBookmarkDialog({ space, id, bookmark }) -> Promise<{ rel, side, target, altro } | null>`:
    1. relazione: le sezioni di `GET …/relation-view` con `can_add` e lato `out`/`sym`/`in`
       (etichetta di lato), più «altra relazione» a nome libero;
    2. elemento: la stessa ricerca usata da `.rel-search` (riusare la funzione esistente in
       `main.js`);
    3. segnalibro di arrivo: `GET …/{target}/bookmarks`, prima voce «tutto il testo» (nessun capo).
  - In `main.js`: clic su `[data-bookmark-link]` → `await session.flush()`, dialogo, poi POST del
    modulo a `/ui/spaces/{space}/objects/{id}/link` con `qui = bookmark` e sostituzione di
    `#details` con la risposta (come fanno gli altri moduli htmx: `htmx.ajax` con `target: '#details'`).
  - `openObject(space, id, { …, bookmark = null })`: a sessione pronta `session.goToBookmark(bookmark)`;
    il gestore `[data-open]` passa `bookmark: open.dataset.bookmark || null`.
  - `Session.goToBookmark(id) -> boolean`: `goToBookmark(this.editor, id)` di `segnalibri.js`.

- [ ] **Passo 1: e2e** in `segnalibri.cjs` (dopo i casi esistenti): crea i testi A e B; in A un
  segnalibro «Frana» su una parola; in B un segnalibro su una parola e **subito** (senza
  attendere il salvataggio) «Collega…» → relazione libera «cita», elemento A, segnalibro «Frana»;
  verifica nel pannello di B «§ Frana»; clic → si apre A con il testo di «Frana» selezionato; nel
  pannello di A, lato entrante, la voce di B con il suo §; togli «Frana» da A → in B
  «segnalibro mancante»; × toglie il legame.
- [ ] **Passo 2:** `cargo build -p cs-desktop -p cs-server && NODE_PATH=~/.volta/tools/image/packages/playwright/lib/node_modules node web/e2e/segnalibri.cjs /tmp/cs-e2e target/debug/scrivistorie` → FAIL.
- [ ] **Passo 3:** implementare; `cd web && npm run build && npm test`; ricompilare.
- [ ] **Passo 4:** stesso e2e → «OK»; anche `documenti.cjs` → «OK» (al primo giro può fallire
  perché l'app non è in ascolto: rilanciare).

### Task 7: documentazione

**Files:**
- Modify: `docs/segnalibri.md` (sezione «Legami tra segnalibri (14 dicembre 2026)»: uso, forma su
  disco, segnalibro mancante, codice e prove)
- Modify: `docs/schema.md` (relazioni: capi `da`/`a`, identità del legame, cardinalità per legame)
- Modify: `docs/scrivistorie-formato.md` (formato 3: quando si scrive, compatibilità con le app
  vecchie)
- Modify: `README.md` («Stato»)

- [ ] **Passo 1:** scrivere le sezioni.
- [ ] **Passo 2:** `cargo test` del workspace e `cargo clippy --workspace --tests` → tutto verde.
