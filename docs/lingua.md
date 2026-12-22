# Lingue

Due cose diverse:

- **la lingua dei testi**: il campo `lingua` degli elementi, che vale per l'elemento e per tutto
  ciò che contiene finché un discendente non ne indica un'altra (un libro in italiano con un
  capitolo in inglese);
- **la lingua dell'interfaccia**: menu, pannelli, messaggi, tradotti con Fluent nei file
  `locales/*.ftl`.

Un'interfaccia in inglese può servire a scrivere un romanzo in italiano, e viceversa.

## La lingua dei testi

### Il campo

`lingua` è un campo che ogni elemento può avere anche se il suo tipo non lo dichiara, come
«Quando» (`cs_core::lingua`, `OBJECT_LANG_FIELD`). Il valore è un'etichetta di lingua
[BCP 47](https://www.rfc-editor.org/info/bcp47):

```json
"fields": { "titolo": "Snow", "lingua": "en-GB" }
```

Scrivendo il campo (dai dettagli, dall'API, da una proposta in modalità revisione, alla
creazione) il valore si normalizza:

- i nomi delle lingue diventano l'etichetta: «inglese», «English», «français» → `en`, `fr`;
- le etichette si scrivono in forma canonica: `en_gb` → `en-GB`, `sr-latn-rs` → `sr-Latn-RS`;
- un valore che non è una lingua si rifiuta;
- vuoto toglie il campo, e l'elemento torna a ereditare.

Un tipo dello schema può dichiarare un suo campo `lingua`: allora vale la sua definizione, e la
normalizzazione non si applica.

### L'eredità

La lingua di un elemento (`Core::language_of`) è la sua, se ce l'ha, altrimenti quella del primo
antenato che ne indica una; nessuna, se nessuno la indica. Spostare un elemento sotto un altro
genitore gli fa ereditare la lingua del genitore nuovo. Il calcolo segue l'albero a ogni
richiesta: non c'è niente da aggiornare quando un antenato cambia lingua.

Quando il campo `lingua` di un elemento cambia, il nucleo manda anche l'evento `lang_changed`
(`{space, id}`, oltre a `object_changed`). Il browser, a quell'evento e a `tree_changed` (uno
spostamento), rilegge la lingua di tutti i testi aperti dello spazio (`Session.refreshLang`, con
una sola lettura per più eventi di seguito): un capitolo aperto in un altro pannello segue il
libro senza riaprirlo.

### Nei dettagli

La riga **Lingua** sta dopo i campi del tipo (e dopo «Quando»), per tutti i tipi tranne
calendari e commenti. È un elenco delle lingue più comuni (`cs_core::LANGUAGES`, una trentina,
compresi ladino, friulano e sardo); la prima voce, senza valore, dice che cosa si eredita:
«Eredita: Inglese — English (da «Snow»)», oppure «Non indicata (italiano)». Una lingua scritta a
mano fuori elenco (`en-AU`) compare come voce in più.

Nelle tabelle per tipo la colonna «Lingua» mostra i nomi (`cs_core::language_name`): in
italiano con l'interfaccia in italiano, nella lingua stessa con le altre («English (UK)»).

### Nell'editor

`GET /api/spaces/{s}/objects/{id}` restituisce anche `lang` (la lingua effettiva, o `null`) e
`lang_from` (l'id dell'elemento da cui viene). L'editor mette `lang` sull'area di scrittura
(l'italiano se non c'è): il controllo ortografico (`docs/ortografia.md`) usa quella lingua. Se la lingua cambia dai dettagli, l'editor si aggiorna subito.

### Nelle esportazioni

`ExportDoc.lang` è la lingua del documento: quella della radice, altrimenti quella ereditata
dagli antenati (`ExportDoc::with_lang`), altrimenti l'italiano. Ogni sezione ha la sua lingua
(`ExportDoc::section_langs`): la propria, o quella della sezione che la contiene.

| Formato | Lingua del documento | Sezioni in un'altra lingua |
|---|---|---|
| HTML | `<html lang="…">` | `<div lang="…">` intorno alla sezione |
| EPUB | `xml:lang` delle pagine, `dc:language` | — |
| DOCX | lingua degli stili e delle proprietà (`it-IT`, `en-US`…) | — |
| ODT | lingua degli stili (`fo:language`, `fo:country` in `styles.xml`) e dei metadati (`dc:language` in `meta.xml`) | — |
| Typst / PDF | `#set text(lang: …, region: …)` dopo il modello (sillabazione, virgolette); `lingua` tra i metadati del modello | `#set text(lang: …)` dove cambia |
| LaTeX | `\usepackage[…]{babel}` (`italian`, `british`, `ngerman`…) | — |
| Markdown | — (metadati Pandoc: il campo `lingua` se scelto) | — |

Anche le parole che l'esportazione aggiunge seguono la lingua: il titolo dell'indice
(«Indice», «Contents», «Table des matières»…), «Indice dei file:» nell'indice delle parti,
«Senza titolo». Esportando un elemento in parti, ogni parte ha la lingua del suo figlio.

## La lingua dell'interfaccia

### Fluent

I testi stanno in `locales/<lingua>/`, quattro file per lingua: `interfaccia.ftl` (modelli HTML e
testi comuni), `web.ftl` (il frontend), `server.ftl` (i messaggi del server, per crate: `core-`,
`schema-`, `users-`, `web-`, `sync-`, `store-`, `ai-`…, e `err-` per gli errori del nucleo) e
`schema.ftl` (i nomi dello schema standard). Il formato è
[Fluent](https://projectfluent.org): un identificativo per messaggio, argomenti `{ $nome }`,
plurali e varianti con i selettori:

```ftl
det-download-images = { $n ->
        [one] Scarica l'immagine esterna
       *[other] Scarica le { $n } immagini esterne
    }
```

L'italiano è il riferimento. Un messaggio che una lingua non ha si mostra in italiano; uno che
non c'è affatto, con il suo identificativo. Per aggiungere una lingua **senza ricompilare** basta
un pacchetto di lingua (vedi «Pacchetti di lingua (13 dicembre 2026)», sotto): è la strada per
chi traduce e per chi vuole una lingua sua. Si aggiunge ancora a `locales/` (lingua
*incorporata*) quando la lingua deve stare nel binario, per esempio per averla anche senza
cartelle di configurazione: la cartella `locales/<lingua>/` con gli stessi identificativi, le
righe in `SOURCES` e `UI_LANGS` (`crates/cs-i18n`), gli import in `web/src/locales.js` e la voce
nel menu Vista (`app.html`).

Le prove (`cargo test -p cs-i18n`, `cargo test -p cs-web i18n`) controllano che ogni lingua abbia
esattamente i messaggi dell'italiano, che nessun identificativo stia in due file, che gli
argomenti di ogni traduzione siano tra quelli dell'italiano, che i file non abbiano errori, e che
ogni identificativo usato nei modelli HTML (`"id"|t`), nel codice Rust (`tr!("id")`) e nel
frontend (`t('id')`, `tr('id')`) esista.

### Lato server

Il crate `cs-i18n` incorpora i file nel binario (`fluent-bundle`, versione concorrente) ed è usato
da tutti i crate che producono messaggi per l'utente. La lingua del lavoro in corso
(`cs_i18n::current()`) è, nell'ordine:

1. quella del task (`task_local` di Tokio): il middleware di `cs-web` (`crates/cs-web/src/i18n.rs`)
   la fissa per ogni richiesta;
2. quella del thread: `cs_i18n::spawn_blocking` la porta nei thread del nucleo, `cs_i18n::spawn`
   nei task lanciati da una richiesta (l'assistente);
3. quella del processo: nell'app per una persona sola (senza account) è l'ultima scelta dal menu
   Vista, per il lavoro in sottofondo (la sincronizzazione);
4. l'italiano.

Le richieste dell'app al server di sincronizzazione mandano `Accept-Language` con la lingua
dell'interfaccia: i rifiuti e gli errori del server arrivano già tradotti. Gli errori del nucleo
(`CoreError`, e quelli degli altri crate) sono tradotti quando si scrivono (`Display`), quindi
nella lingua di chi li riceve.

Lo schema standard ha i nomi tradotti in `schema.ftl` (`schema-type-<tipo>`, `-plural`,
`schema-field-<campo>`, `schema-option-<campo>-<voce>`, `schema-rel-<relazione>`, `-inverse`):
`Schema::localized(lang)` li applica ai tipi del pacchetto standard il cui nome è ancora quello
italiano (un tipo rinominato dall'utente resta com'è), e `Core::schema_of` dà lo schema nella
lingua della richiesta.

I modelli Askama usano la lingua con i filtri:

- `{{ "menu-file"|t }}`;
- `{{ "det-modified"|t1("when", u) }}`, `{{ "det-adopt-title"|t2("field", f.0, "type", type_label) }}`
  (un numero resta un numero, per i plurali);
- `{{ ""|ui_lang }}` per `<html lang>`.

Nel codice Rust, `tr!("field-lang")` o `tr!("field-lang-inherit", lang = l)`.

### Lato browser

`web/src/i18n.js` con `@fluent/bundle`: gli stessi file, incorporati nel pacchetto da esbuild
(`web/src/locales.js`, caricatore `text`). La lingua è quella della pagina (`<html lang>`), scelta
dal server. `t('tb-bold', { key: 'Ctrl+B' })`; in `main.js`, dove `t` è spesso il bersaglio di un
evento, `tr(…)`.

### Come si sceglie

1. La scelta dal menu **Vista → Lingua dell'interfaccia** (cookie `cs_lang`, un anno; la pagina
   si ricarica).
2. Altrimenti la prima lingua del browser che l'interfaccia ha (`Accept-Language`, che nell'app
   è quella del sistema).
3. Altrimenti l'italiano.

### Che cosa è tradotto

Tutto ciò che l'utente legge: pagine e dialoghi, albero e viste, i dialoghi in JavaScript, le
pagine di accesso e iscrizione, i messaggi d'errore del server e del nucleo, i rifiuti della
sincronizzazione, i nomi dello schema standard, le azioni delle proposte («propone di
modificare…» / «proposes to change…»), i messaggi dell'assistente (strumenti usati, errori di
rete), le date e i nomi dei mesi.

Restano in italiano, di proposito:

- i messaggi della riga di comando (`scrivistorie`, `scrivistorie-server`);
- le istruzioni e le descrizioni degli strumenti mandate al modello dell'assistente (il modello
  risponde nella lingua dell'utente);
- le parole che le esportazioni aggiungono seguono la lingua del documento, non quella
  dell'interfaccia (vedi sopra);
- il testo d'esempio dei modelli, le voci del registro degli account (sono dati: si vedono solo
  nell'esportazione dell'account) e le stringhe di `git` riconosciute nei suoi messaggi.

## Pacchetti di lingua (13 dicembre 2026)

Una lingua dell'interfaccia si aggiunge da un file, senza ricompilare. Il codice sta in
`cs-i18n` (`pacchetto.rs`: formato, firma, cartella; `registro.rs`: le lingue disponibili e la
catena dei testi; `html.rs`: il filtro del markup), in `cs-web` (`lingue.rs`: la cartella e
l'API; `lingue/catalogo.rs`: il catalogo), in `cs-server` (`lingua.rs`: i comandi) e nel
frontend (`web/src/lingue.js`, `web/src/i18n.js`). Il disegno è in
`docs/superpowers/specs/2026-12-13-lingue-aggiuntive-design.md`.

### Il formato

Un pacchetto è un file `<etichetta>.lingua.json` (al massimo 4 MiB), una *busta*:

```json
{
  "contenuto": "{\"formato\":1,\"lingua\":\"fr\",\"nome\":\"Français\",\"direzione\":\"ltr\",\"versione\":3,\"riferimento\":\"2026-12-13\",\"file\":{\"web.ftl\":\"…\"}}",
  "firma": { "chiave": "scrivistorie", "ed25519": "<base64>" }
}
```

`contenuto` è un testo JSON, perché la firma è sui suoi byte UTF-8 e deve restare quelli.
Dentro: `formato` (1), `lingua` (etichetta BCP 47, normalizzata: `pt_br` → `pt-BR`; vale quella
scritta qui, mai il nome del file), `nome` (scritto nella lingua stessa), `direzione` (`ltr` o
`rtl`), `versione` (un numero intero che cresce), `riferimento` (da quale versione dell'italiano
si è tradotto, testo libero) e `file`: nome del file → testo Fluent, solo `interfaccia.ftl`,
`web.ftl`, `server.ftl`, `schema.ftl` (uno degli altri nomi rifiuta il pacchetto, e così un
Fluent con errori). `firma` si può omettere.

### Cartelle e osservazione

- **App** (una persona sola): `lingue/` accanto a `dizionari/`, nella cartella della
  configurazione (o di `--config-dir`).
- **Server**: `<data>/lingue`.

La cartella si crea se manca, si carica all'avvio e si **osserva** (`lingue::avvia`, come i
dizionari: i cambiamenti si raggruppano per 300 ms). Un file messo o tolto a mano, dal dialogo
**Vista → Lingue…**, dalla pagina dell'amministratore o dalla riga di comando
(`scrivistorie-server lingua …`, anche da un altro processo) arriva senza riavviare. I file che
non si caricano si mostrano come «guasti» a chi gestisce le lingue, con il motivo. Il menu
**Vista → Lingua dell'interfaccia** elenca `it`, `en` e i pacchetti caricati.

### La catena dei testi

Un messaggio si cerca nella lingua aggiunta, poi in inglese (`en`, con il suo pacchetto se c'è),
poi in italiano, poi si mostra l'identificativo. I pacchetti con l'etichetta `it` o `en`
**sovrappongono** i testi incorporati (vince il messaggio del pacchetto, altrimenti resta
l'incorporato); togliendo il pacchetto torna l'incorporata. Di un pacchetto si tengono solo i
messaggi che l'italiano incorporato ha e che usano argomenti presenti anche nel messaggio
italiano (gli argomenti si controllano sempre contro l'italiano incorporato, anche per `en`): gli altri si
scartano **uno per uno**, con un avviso, e il pacchetto resta valido.

La **completezza** è la percentuale dei messaggi italiani che il pacchetto traduce; si vede nel
dialogo, nell'anteprima prima di installare e nel catalogo.

### Ufficiale e non ufficiale

Un pacchetto è **ufficiale** solo se ha una firma Ed25519 con l'id di una chiave tra
`CHIAVI_UFFICIALI` (`cs-i18n/src/pacchetto.rs`) e la verifica riesce. Senza firma, o con un id
che non si conosce, è **non ufficiale**: si installa, ma l'interfaccia lo dice («non ufficiale»
nel menu e nel dialogo) e chiede una conferma esplicita prima (`POST /api/lingue` risponde 409
con l'anteprima; con `?conferma=1` scrive). Con un id noto e una firma che non torna il
pacchetto si rifiuta.

### Il catalogo

Il catalogo è l'elenco dei pacchetti scaricabili: una busta come quella dei pacchetti, ma
**obbligatoriamente firmata** con una chiave ufficiale (altrimenti non si usa), il cui
`contenuto` è `{"formato":1,"lingue":[{lingua, nome, versione, url, sha256, completezza}]}`.
Dal catalogo si scarica solo per un gesto della persona (dialogo, pagina dell'amministratore,
`scrivistorie-server lingua installa <etichetta>`), mai da soli. Garanzie:

- gli indirizzi sono `https://`; `http://` è accettato solo quando il catalogo stesso sta su
  questo computer (`127.0.0.1`, `localhost`, `::1`), pensato per le prove: l'integrità resta
  garantita dalla firma del catalogo e dall'impronta SHA-256 di ogni pacchetto (controllata sui
  byte scaricati); niente rinvii; tetto di dimensione mentre arriva;
- l'etichetta e la versione del pacchetto devono essere quelle della voce;
- mai una versione più bassa o uguale a quella installata (errore «già installata» / «più
  vecchia»).

**Nella prima versione** `CHIAVI_UFFICIALI` e `CATALOGO` sono vuote: non c'è una chiave
ufficiale né un indirizzo del catalogo, quindi *ogni pacchetto è «non ufficiale»* e si installa
da file. Per puntare a un catalogo proprio: `[lingue] catalogo = "https://…/catalogo.json"` nel
file di configurazione (dell'app o del server). Un catalogo firmato con una chiave che il
programma non conosce non si accetta: finché non c'è una chiave ufficiale incorporata (o la si
aggiunge compilando) il catalogo non è utilizzabile. Quando il progetto avrà una chiave e un
indirizzo, basterà riempire le due costanti.

### Preparare, firmare e pubblicare una lingua

Con `scrivistorie-server lingua …` (i comandi che toccano la cartella installata vogliono
`--data` o `data` nel file di configurazione):

```sh
# 1. una volta: la chiave di firma (privata, permessi 0600; non va mai nel repository)
scrivistorie-server lingua chiave-nuova --out ~/chiavi/scrivistorie-lingue.key
#    stampa la chiave pubblica: per renderla ufficiale va in CHIAVI_UFFICIALI

# 2. il pacchetto, da una cartella con i .ftl tradotti (anche solo alcuni)
scrivistorie-server lingua pacchetto lingue/fr --lingua fr --nome "Français" --versione 3 \
    --firma ~/chiavi/scrivistorie-lingue.key --out pubblica/fr.lingua.json
#    --direzione rtl per l'arabo e l'ebraico; --id-chiave se non è «scrivistorie»;
#    senza --firma il pacchetto è non ufficiale

# 3. controllo: esito, provenienza, completezza, avvisi
scrivistorie-server lingua controlla pubblica/fr.lingua.json

# 4. il catalogo dei *.lingua.json di una cartella (la chiave è obbligatoria)
scrivistorie-server lingua catalogo pubblica --base https://esempio.it/lingue/ \
    --firma ~/chiavi/scrivistorie-lingue.key --out pubblica/catalogo.json

# 5. chi usa il server: installare, elencare, togliere
scrivistorie-server --data /var/lib/scrivistorie lingua installa fr.lingua.json   # o: installa fr (dal catalogo)
scrivistorie-server --data /var/lib/scrivistorie lingua elenco
scrivistorie-server --data /var/lib/scrivistorie lingua togli fr
```

Si pubblica caricando in `--base` i pacchetti e il `catalogo.json`; si cambia versione a ogni
rilascio (senza, l'installazione di chi ha già la lingua non cambia niente).

### Le regole dell'HTML

Le traduzioni sono **testo**: niente markup. L'eccezione sono i messaggi elencati in
`HTML_MESSAGES` (`cs-i18n/src/lib.rs`), che nell'italiano portano `<kbd>`, `<strong>`, `<em>` o
`<code>`. Questi si mostrano con il filtro `t_html` nei modelli e `tHtml` nel frontend, che
tengono solo quei quattro tag, **senza attributi**; ogni altro `<…>` si mostra come testo, mai
come markup. Tutti gli altri messaggi sono sempre testo (`t`, `t('id')`). Un pacchetto con tag
non ammessi in quei messaggi non si rifiuta: l'installazione dà un **avviso** («il messaggio …
ha tag non ammessi, che verranno tolti»). Una prova controlla che l'elenco `HTML_MESSAGES` e gli
usi di `t_html`/`tHtml` coincidano.

### Quale lingua si sceglie

Come prima (cookie `cs_lang`, poi `Accept-Language`, poi l'italiano), con le lingue dei pacchetti
tra quelle ammesse e queste regole:

- **sul server** (modalità con account), se una lingua è stata chiesta (cookie o
  `Accept-Language`) e nessuna è disponibile, si mostra l'**inglese**; se non si chiede niente,
  come prima (italiano);
- un cookie `cs_lang` che indica una lingua tolta (pacchetto rimosso) si ignora, come se non ci
  fosse;
- **nell'app per una persona sola** la lingua del processo (quella del lavoro in sottofondo, la
  sincronizzazione) si fissa solo da un cookie valido, non dall'`Accept-Language`.

### Correzioni dopo la revisione (13 dicembre 2026)

- **HTML costruito nel frontend.** Ogni testo tradotto che entra in una stringa HTML passa da
  `escapeHtml` (`web/src/i18n.js`), come la pagina di stampa della chiave di recupero
  (`cifratura.js`, `printHtml`). La prova `nessun_testo_tradotto_senza_escape`
  (`cs-i18n/src/html.rs`) guarda tutto `web/src`: un `${t(…)}`/`${tr(…)}` in un template con `<`,
  o un `t(`/`tr(` nell'argomento di `innerHTML`, `outerHTML`, `srcdoc`, `insertAdjacentHTML`,
  `document.write` o `printHtml`, deve stare dentro `escapeHtml(`, `esc(` o `sanitizeHtml(`.
- **`#ui-texts` in tutte le pagine** che caricano `app.js` o `captcha.js` (`base.html` e
  `plain.html`, filtro `ui_texts`): anche nell'accesso, nell'iscrizione e nella pagina
  dell'account il frontend ha i testi della lingua scelta. Senza testi per la lingua della
  pagina il frontend ripiega sull'inglese, come il server.
- **Installazioni insieme**: il file temporaneo ha un nome suo (processo, contatore, istante),
  così il dialogo e la riga di comando che installano la stessa lingua non si mescolano i file.
- **Dal catalogo solo pacchetti ufficiali**: un pacchetto senza firma ufficiale si rifiuta
  (`lang-cat-non-ufficiale`), anche se l'impronta torna.
- **Schema e pacchetti `it`**: i nomi dello schema si confrontano con l'italiano incorporato
  (`cs_i18n::lookup_incorporato`), non con quello di un pacchetto `it`; le copie tradotte dello
  schema in `cs-core` si rifanno quando il registro delle lingue cambia
  (`cs_i18n::generazione`). Un pacchetto `it` non cambia i nomi dello schema in italiano.
- **`[lingue]` nella configurazione dell'app** tiene le voci sconosciute come il resto del file;
  il server invece le rifiuta, come nelle sue altre sezioni.

## Pacchetto base per tradurre (13 dicembre 2026)

Chi vuole tradurre Scrivistorie non deve conoscere il formato `.lingua.json`: scarica uno
`.zip` con i testi inglesi, lo compila e lo reinstalla.

- **Che cosa c'è dentro**: `LEGGIMI.txt` (le istruzioni, nella lingua di chi lo scarica: chiave
  Fluent `lang-base-leggimi`), `README.txt` (le stesse istruzioni, sempre in inglese, per chi
  non legge la lingua dell'interfaccia; aggiunto il 13 dicembre 2026), `lingua.toml` da compilare (`lingua`, `nome`, `versione`,
  `direzione`; `riferimento` è la versione di Scrivistorie da cui si traduce e si lascia com'è) e
  i quattro file inglesi `interfaccia.ftl`, `web.ftl`, `server.ftl`, `schema.ftl`.
- **Dove si scarica**: **Vista → Lingue… → «Scarica il pacchetto base…»** (`GET
  /api/lingue/base.zip`, `application/zip`, file `scrivistorie-lingua-base-<versione>.zip`). Lo
  vede chiunque apra il dialogo, anche sul server a chi non può installare; nella finestra
  dell'app si sceglie dove salvarlo. Dalla riga di comando: `scrivistorie-server lingua base
  --out <file.zip>`.
- **Compilare**: si traducono i testi a destra del «=» e non gli identificatori né gli argomenti
  tra graffe; `lingua.toml` si riempie. Poi si rimette tutto nello stesso `.zip`.
- **Installare**: **Installa da file…** accetta anche lo `.zip` (`POST /api/lingue`: se il corpo
  comincia come uno zip si legge con `pacchetto::da_zip` e prosegue come un `.lingua.json` non
  firmato: avviso «non ufficiale» e 409 senza `?conferma=1`). Un `.zip` sbagliato dà 422 con il
  motivo (per esempio il campo di `lingua.toml` che manca).
  Dalla riga di comando del server: `scrivistorie-server lingua installa tradotto.zip` fa lo
  stesso (pacchetto non firmato, senza chiedere conferma: chi lancia il comando è l'amministratore;
  aggiunto il 13 dicembre 2026). Per una versione ufficiale si passa invece da `lingua pacchetto
  tradotto.zip --firma …` e si installa il `.lingua.json` firmato.
- **Limiti dello `.zip`** (viene da fuori): al massimo 16 file e 64 voci in tutto (le cartelle e
  le voci di sistema di macOS, `__MACOSX/…` e `.DS_Store`, si ignorano e non contano tra i 16),
  nomi ammessi soltanto (i quattro `.ftl`, `lingua.toml`, `LEGGIMI.txt`, `README.txt`, senza nomi ripetuti),
  dimensione decompressa entro il tetto dei pacchetti (cumulativa), solo compressione
  «stored»/«deflate», niente voci cifrate.
- **BOM**: un BOM UTF-8 all'inizio di un `.ftl` o di `lingua.toml` (lo scrive per esempio il Blocco
  note) si toglie; vale anche per la cartella della riga di comando.
- **Limite noto**: con uno `.zip` costruito apposta la lettura può costare alcuni secondi di CPU
  (la ricerca della directory centrale della libreria `zip` è quadratica); la memoria resta
  limitata e sul server l'installazione è riservata all'amministratore.
- **Per renderlo ufficiale**: chi gestisce il progetto firma lo `.zip` compilato con
  `scrivistorie-server lingua pacchetto <cartella|file.zip> --firma <chiave> …`, che dà un
  `.lingua.json` firmato (`--lingua`, `--nome`, `--versione`, `--direzione` vincono su
  `lingua.toml`).
- Prove: `crates/cs-web/tests/lingue.rs` (`il_pacchetto_base_si_scarica`,
  `installare_uno_zip_compilato`, `uno_zip_sbagliato_dice_perche`) e `web/e2e/lingue.cjs`.
