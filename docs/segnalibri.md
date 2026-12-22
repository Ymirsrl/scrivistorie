# Segnalibri

Un segnalibro segna un punto di un documento da ritrovare: una parola (o un pezzo di testo)
oppure la posizione del cursore. Può avere un titolo e ha uno di sei colori.

## Nell'editor

**🔖** nella barra degli strumenti:

- con del testo selezionato (per esempio una parola, con un doppio clic) il segnalibro è su
  quel testo, che si evidenzia nel colore del segnalibro;
- senza selezione è un punto: un piccolo **⚑** colorato dove sta il cursore;
- con il cursore dentro un testo già segnato si apre quel segnalibro.

Il dialogo chiede il titolo (facoltativo) e il colore: giallo, verde, azzurro, viola, rosa,
arancio. Per un segnalibro nuovo è proposto il colore meno usato nel documento, così
segnalibri diversi hanno colori diversi.

Chi legge soltanto vede i segnalibri ma non li aggiunge; in modalità revisione non si
aggiungono (si esce prima dalla revisione).

## Nella colonna di destra

La sezione **Segnalibri** (dopo le proprietà) li elenca nell'ordine del testo, ognuno con il
suo colore: il titolo, sotto il testo segnato (o, per un punto, le parole prima e dopo il ⚑).

- un clic porta al segnalibro (seleziona il testo segnato, o mette il cursore sul punto) e lo
  fa lampeggiare;
- **✎** cambia titolo e colore (nel dialogo anche **Togli il segnalibro**);
- **×** toglie il segnalibro: il testo resta, il ⚑ di un punto sparisce.

## Nel file

I segnalibri stanno nel testo, così seguono le modifiche, la copia e la sincronizzazione:

- su un testo, un mark: `{"type": "segnalibro", "id": "…", "colore": "rosa", "titolo": "La frana"}`;
- su un punto, un segmento con la stessa forma: `{"type": "segnalibro", "id": "…", "colore": "giallo"}`.

`titolo` c'è solo se non è vuoto. Per il resto del programma sono un mark e un segmento
sconosciuti: le esportazioni, la ricerca e i conteggi li ignorano, e il segmento di un punto
vale 1 negli offset dei commenti come ogni segmento non di testo. L'assistente non riscrive i
paragrafi che li contengono (non perde nulla di quello che non conosce). Un testo incollato da
fuori non porta segnalibri; copiato dentro l'editor sì (con lo stesso id: nell'elenco compare
una volta, al primo punto).

Codice: `cs_model::Object::bookmarks` (l'elenco per la colonna di destra, `details.html`),
`web/src/segnalibri.js` (il mark `bookmark`, il nodo `bookmarkPoint`, il dialogo), le
conversioni in `web/src/model.js`. Prove: `cargo test -p cs-model segnalibri`,
`web/test/model.test.js`, `web/e2e/segnalibri.cjs`.

## Legami tra segnalibri (14 dicembre 2026)

Un legame tra due oggetti può partire da un segnalibro e arrivare a un segnalibro dell'altro
documento: «questa frase richiama quella scena».

### Come si usa

- Sotto ogni segnalibro della colonna di destra c'è **Collega…** (non c'è a chi legge soltanto).
  Il dialogo chiede la relazione (quelle dichiarate che si possono aggiungere da quel lato, più
  la relazione libera), il documento (con ricerca) e il suo segnalibro, oppure «tutto il testo».
  Prima di aprire il dialogo si salva il testo in sospeso.
- Sotto il segnalibro compaiono i suoi legami, con il **§ titolo** dell'altro segnalibro: un clic
  apre l'altro documento e salta al segnalibro. Lo stesso **§ titolo** compare nelle voci del
  pannello delle relazioni.
- Un legame con capi si toglie, si riordina e porta i suoi attributi come gli altri, ma ogni
  legame è a sé: due legami fra gli stessi due documenti con segnalibri diversi sono due legami.
- Le relazioni dell'albero (`children`, `parent`) non hanno capi: chiederli è un errore.
- Se il segnalibro viene tolto dal testo il legame resta e si mostra «segnalibro mancante». Si
  può togliere il legame o rifare il segnalibro.

### Nel file

Un legame con capi è un oggetto invece della stringa:
`{"id": "<uuid del target>", "da": "<segnalibro>", "a": "<segnalibro>", "attrs": {…}}`.
`da`, `a` e `attrs` sono facoltativi; senza capi né attributi il legame resta la stringa
`"<uuid>"`, come prima.

- `da` è un segnalibro nel testo del file che tiene il legame; `a` è un segnalibro nel testo del
  target. Vale anche per le relazioni simmetriche: dall'altro capo i due si mostrano scambiati.
- Identità del legame: (target, `da`, `a`). Per le cardinalità ogni legame conta uno.
- **Formato 3** solo nei file con almeno un legame con capi; gli altri restano al 2.
  `CURRENT_FORMAT` resta 2 (vale anche per `space.json`), `FORMAT_ANCORE = MAX_FORMAT = 3`. Un'app
  più vecchia rifiuta (`FormatTooNew`) solo i file di formato 3. Tolto l'ultimo legame con
  capi, il file torna al 2.

### Permessi e condivisione

- Chi non legge il documento collegato non vede titolo né testo dei suoi segnalibri: il legame
  non compare nel pannello. L'elenco dei segnalibri di un documento
  (`GET /api/spaces/{space}/objects/{id}/bookmarks`) lo dà solo a chi lo legge.
- Nella condivisione di singoli documenti, chi ha ricevuto B ma non A vede il legame come
  riferimento rotto, e il segnalibro di A risulta mancante.
- Per `da` serve il segnalibro nel testo di chi tiene il legame; per `a` il permesso di lettura
  sul target. Altrimenti l'errore è `core-segnalibro-non-trovato`.

### Codice e prove

- `cs-model`: `Anchors`, `RelWithAttrs` con `da`/`a`, `RelTarget::{anchors, is, build}`,
  `Object::needed_format`, `EmptyAnchor`.
- `cs-core`: `Op::AddRelation` e `Op::RemoveRelation` con `da`/`a`; `link_ends`, `unlink_ends`,
  `set_relation_attr_ends`, `reorder_relation_ends` (le funzioni vecchie `link`, `unlink`,
  `set_relation_attr`, `reorder_relation` agiscono solo sul legame senza capi); `BookmarkRef`,
  i campi `qui` e `altro` di `RelItem`, `Core::bookmarks_of`.
- `cs-index`: `CACHE_VERSION` 8, colonne `da` e `a` in `relations`, `Index::incoming`; la cache
  si ricostruisce da sola.
- `cs-web`: API JSON `LinkBody` con `da`/`a`, `UnlinkBody` con `capo_da`/`capo_a`; le route
  `/ui/spaces/{s}/objects/{id}/link` e le altre del pannello prendono `qui`/`altro`.
- Frontend: `linkBookmarkDialog` in `web/src/segnalibri.js`, `Session.goToBookmark`.
- Prove: `cargo test -p cs-core -- collegare_segnalibro_a_segnalibro
  legami_con_capi_diversi_sono_distinti cardinalita_conta_i_legami
  segnalibro_tolto_lascia_il_legame capi_verso_documenti_illeggibili_non_si_vedono
  segnalibri_di_un_documento_solo_a_chi_lo_legge` (6 test), `cargo test -p cs-index legami_entranti`,
  `cargo test -p cs-store oggetto_cifrato_con_capi`,
  `cargo test -p cs-web --test documenti capi_non_rivelano_segnalibri_illeggibili`,
  `cargo test -p cs-web --test ui collegare_segnalibri`, `web/e2e/segnalibri.cjs`.

**Collegamento predefinito (14 dicembre 2026)**: «Collega…» propone per prima la relazione `collegamento` (simmetrica, fra elementi di qualsiasi tipo; `docs/schema.md`, «Collegamento predefinito»); nel modulo «Altra relazione» il nome vuoto vale `collegamento`.
