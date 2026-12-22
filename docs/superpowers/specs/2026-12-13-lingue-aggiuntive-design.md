# Lingue aggiuntive senza ricompilare (design, 13 dicembre 2026)

## Perché

Oggi l'interfaccia ha due lingue, italiano e inglese, incorporate nel binario
(`crates/cs-i18n/src/lib.rs`, `SOURCES` e `UI_LANGS`) e nel pacchetto JavaScript
(`web/src/locales.js`), con le voci del menu scritte a mano (`crates/cs-web/templates/app.html`,
righe 75–76). Per aggiungere una lingua bisogna ricompilare.

Franz e la sua squadra (e, in futuro, altri) vogliono preparare traduzioni in altre lingue e
distribuirle come **pacchetti da scaricare da un catalogo**: installato il pacchetto, la lingua
compare da sola nel menu, senza ricompilare né aggiornare l'app. I pacchetti ufficiali sono
**firmati**; quelli di terzi si possono installare, ma l'app li riconosce come non ufficiali.

Anche il **server per più persone** può avere lingue aggiuntive, installate dall'amministratore.

## Obiettivi

- Pacchetto di lingua: un file che porta i quattro `.ftl` (`interfaccia`, `web`, `server`,
  `schema`) di una lingua, con descrizione e firma.
- Catalogo: un indice firmato, pubblicato in rete, da cui l'app e il server scaricano i pacchetti.
- Nell'app: dialogo **Vista → Lingue…** (installare dal catalogo o da file, aggiornare, togliere);
  la lingua installata compare subito nel menu **Vista → Lingua dell'interfaccia**, senza riavvio.
- Nel server: la stessa cosa per l'amministratore, nell'amministrazione del browser e dalla riga
  di comando.
- Distinzione visibile tra pacchetti **ufficiali** (firmati con la chiave del progetto) e **non
  ufficiali** (firma assente o di un'altra chiave).
- Strumento per firmare un pacchetto e il catalogo.
- I testi tradotti non possono più portare HTML arbitrario nella pagina (vedi «Sicurezza dei
  testi»): vale per i pacchetti e per `it`/`en`.

## Non obiettivi

- Tradurre la riga di comando o le istruzioni mandate ai modelli AI (restano in italiano, come
  oggi, `docs/lingua.md`).
- Aggiornamento automatico in sottofondo dei pacchetti: l'app guarda il catalogo solo quando si
  apre il dialogo (nessuna chiamata di rete senza un gesto dell'utente).
- Impaginazione da destra a sinistra completa: il pacchetto dichiara la direzione e la pagina
  riceve `dir="rtl"`, ma adattare `app.css` alle lingue RTL è un lavoro a parte.
- Uno strumento per tradurre (editor dei `.ftl`, memoria di traduzione): si traduce con i file
  in `locales/` o con strumenti esterni per Fluent.

## Da evitare (sarebbe un fallimento anche se funziona)

- Un pacchetto, anche di terzi o manomesso, che esegue script nell'app o nelle pagine del server:
  l'app ha i documenti decifrati in memoria.
- Un pacchetto non ufficiale presentato come ufficiale, o un catalogo manomesso che fa installare
  un pacchetto diverso da quello firmato.
- Un pacchetto rimasto indietro rispetto all'app che rompe l'interfaccia: i testi mancanti
  devono comparire in un'altra lingua, mai vuoti né come errore.
- Una lingua tolta che lascia l'app senza testi (cookie `cs_lang` di una lingua che non c'è più).

## Approcci considerati

**Dove stanno italiano e inglese**

| | Come | Scelta |
| --- | --- | --- |
| A | `it` ed `en` restano incorporati; le altre lingue sono pacchetti caricati a runtime, e un pacchetto `it`/`en` può aggiornare i testi incorporati | **scelto**: l'app è sempre completa, anche senza rete né catalogo |
| B | Tutte le lingue, anche `it`/`en`, sono pacchetti | scartato: un'app senza pacchetti non avrebbe testi; ogni installazione dipende dal catalogo |

**Formato del pacchetto e della firma**

| | Come | Scelta |
| --- | --- | --- |
| A | Un file JSON per lingua, firma Ed25519 (`ed25519-dalek`, già nel workspace), chiave pubblica ufficiale nel binario, comando nostro per firmare | **scelto**: un file solo, facile da passare a mano; la verifica usa codice che c'è già |
| B | Firma in formato minisign (`minisign-verify`), si firma con lo strumento `minisign` | scartato: una dipendenza e un formato di firma in più accanto a `cs-crypto` |

Scartata anche la traduzione solo nel browser (testi scaricati e tenuti in `localStorage`): non
copre i messaggi del server, il menu né le pagine del server.

## Come è fatto

### Il pacchetto

Un file `<tag>.lingua.json` (nome indicativo), una busta con il contenuto come testo esatto e la
firma su quei byte (così non serve una forma canonica del JSON):

```json
{
  "contenuto": "{\"formato\":1,\"lingua\":\"de\",…}",
  "firma": { "chiave": "<id della chiave>", "ed25519": "<base64>" }
}
```

`firma` può mancare (pacchetto non firmato). Il `contenuto`, una volta letto:

```json
{
  "formato": 1,
  "lingua": "de",
  "nome": "Deutsch",
  "direzione": "ltr",
  "versione": 3,
  "riferimento": "0.14.0",
  "file": {
    "interfaccia.ftl": "…",
    "web.ftl": "…",
    "server.ftl": "…",
    "schema.ftl": "…"
  }
}
```

- `lingua`: tag BCP 47, solo lingua (eventualmente con regione o scrittura: `pt-BR`,
  `sr-Latn`). Può essere anche `it` o `en`: vedi «Aggiornare italiano e inglese».
- `nome`: il nome nella lingua stessa, per il menu.
- `direzione`: `ltr` o `rtl`.
- `versione`: intero crescente, per riconoscere gli aggiornamenti.
- `riferimento`: la versione di Scrivistorie su cui è stata fatta la traduzione (solo
  informativo: la completezza si calcola rispetto all'italiano dell'app che lo carica).
- `file`: i quattro `.ftl`; uno può mancare (i suoi testi cadono sull'inglese).

**Ufficiale** = firma valida di una delle chiavi pubbliche ufficiali incorporate nel binario
(un elenco, per poter cambiare chiave in futuro). Firma presente ma non valida → pacchetto
**rifiutato** (manomesso). Firma assente o di una chiave sconosciuta → **non ufficiale**.

### Controlli al caricamento

Un pacchetto si carica solo se:

- non supera una dimensione massima (es. 4 MB);
- `formato` è conosciuto e `lingua` è un tag valido;
- ogni `.ftl` si legge senza errori di sintassi Fluent;
- gli argomenti di ogni messaggio sono tra quelli del messaggio italiano (lo stesso controllo
  che oggi fanno le prove di `cs-i18n`, portato a runtime).

L'HTML nei testi dà solo avvisi (vedi «Sicurezza dei testi», punto 4).

I messaggi che l'italiano non ha si ignorano (pacchetto più nuovo dell'app). Il caricamento
calcola la **completezza** (percentuale dei messaggi italiani tradotti), mostrata nel dialogo.

Un pacchetto rifiutato non si installa; uno già nella cartella che non supera i controlli
(per esempio dopo un aggiornamento dell'app) si salta, con un avviso nel log e nel dialogo.

### Sicurezza dei testi

Fluent non esegue codice: il rischio è dove un testo tradotto arriva alla pagina senza escape.
Oggi succede in circa 20 messaggi con HTML voluto:

- template con `|t|safe` (`app.html`, `setup.html`, `collega.html`, `account.html`,
  `schema.html`, anche dentro un attributo `placeholder`);
- `web/src/main.js:1592` e seguenti: `innerHTML = tr('w-div-class-empty-state-…')`, messaggi che
  contengono un `<div class="empty-state">`;
- `crates/cs-web/src/auth.rs:110`: la pagina 401 intera è un messaggio
  (`web-doctype-html-html-lang-it`).

La regola:

1. **La struttura esce dai testi**: `<div class="empty-state">`, la pagina 401 e simili vanno
   nei template o nel JavaScript; i messaggi restano testo.
2. **Formattazione in linea ammessa solo così**: i tag `kbd`, `strong`, `em`, `code`, senza
   attributi, aperti e chiusi in modo corretto. Niente entità diverse da `&amp;`, `&lt;`,
   `&gt;`, `&quot;`, `&#39;`.
3. **Al momento di mostrarli**, i messaggi con formattazione passano per un filtro (`|t_html`
   nei template, `tHtml()` nel frontend) che applica l'escape a tutto e poi ripristina solo i tag
   ammessi. `|safe` sui testi tradotti sparisce; `innerHTML` con un testo tradotto sparisce.
4. **Al caricamento** non si rifiuta niente per l'HTML: un testo normale può contenere segni
   come `<cartella>` (oggi `server.ftl` ne ha), e tutti i testi mostrati con `|t` o `t()`
   passano comunque per l'escape. Il caricamento e `lingua controlla` danno però un **avviso**
   per i messaggi mostrati con `t_html`/`tHtml` che contengono tag fuori dall'insieme ammesso
   («si vedranno come testo»), così chi traduce lo sa subito. L'elenco di quei messaggi lo
   ricava una prova dai template e dal frontend e sta in `cs-i18n` (una costante).
5. **Una prova** applica la regola 2 ai messaggi di quell'elenco in `it` ed `en`, e un'altra
   cerca `|t|safe` nei template e `innerHTML` con `t(`/`tr(` nel frontend. I testi delle mail
   (testo semplice) e degli errori non passano per il filtro.

Restano possibili, e accettati, i testi ingannevoli («inserisci qui la password…») di un
pacchetto non ufficiale: per questo l'installazione di un pacchetto non ufficiale chiede
conferma con un avviso.

### Il catalogo

Un file `catalogo.json` pubblicato in rete, con la stessa busta del pacchetto (`contenuto` +
`firma`), firmato con la chiave ufficiale. Il contenuto elenca, per ogni lingua: tag, nome,
versione, indirizzo del pacchetto, SHA-256 del file, completezza dichiarata.

- L'app e il server scaricano il catalogo solo da HTTPS, verificano la firma (un catalogo non
  firmato o con firma non valida non si usa), scaricano il pacchetto, controllano lo SHA-256
  contro quello dell'indice, poi applicano i controlli del pacchetto.
- L'indirizzo del catalogo è una costante nel binario, cambiabile in configurazione
  (`[lingue] catalogo = "https://…"`, nell'app in `config.toml`, nel server in
  `scrivistorie-server-config.toml`). Il repository che lo ospita va creato e deve essere
  pubblico (oggi il codice è in un remoto privato).
- Il catalogo elenca pacchetti ufficiali. Un pacchetto di terzi si installa **da file**.

### Dove stanno i pacchetti

- App: `lingue/` nella cartella della configurazione, accanto a `dizionari/`
  (`~/.config/scrivistorie/lingue`, o quella di `--config-dir`).
- Server: `lingue/` nella cartella dei dati (`--data`).

Un file per tag; installare una versione nuova sostituisce il file (scrittura atomica). Un
pacchetto non ufficiale può sostituire uno ufficiale con lo stesso tag (dopo l'avviso), e
viceversa.

**Cartella osservata.** L'app e il server osservano `lingue/` (`notify`, già una dipendenza) e
ricaricano il registro quando cambia. Così l'installazione dal dialogo, dall'amministrazione e
dalla riga di comando (`scrivistorie-server lingua installa`, un processo a parte, anche con il
server acceso, come `utenti …`) seguono una sola strada: scrivere o togliere un file. Niente
riavvio.

**Tag con regione.** La chiave del registro è il tag intero: `pt-BR` e `pt-PT` (o `pt` e
`pt-BR`) possono stare insieme. La scelta cerca prima il tag esatto, poi la stessa lingua base
(preferendo il pacchetto senza regione, poi il primo in ordine alfabetico). Un browser che
chiede `pt-PT` con solo `pt-BR` installato riceve `pt-BR`; il ripiego inglese del server vale
solo se nessun pacchetto ha la stessa lingua base.

### `cs-i18n` dinamico

- `UI_LANGS` e `SOURCES` restano per `it`/`en`; si aggiunge un **registro** delle lingue caricate
  (dietro un `RwLock`), che `known`, `choose`, `current`, `lookup` e `set_process_lang`
  consultano insieme alle due incorporate.
- Oggi la lingua corrente è un `&'static str` (task-local, thread-local, `with_lang`). Per le
  lingue caricate si può tenere così facendo durare per sempre il tag (`Box::leak`, un pugno di
  byte per lingua installata) oppure passare a un tipo proprio; scelta di chi costruisce.
- **Catena dei testi mancanti**: lingua aggiuntiva → inglese → italiano → identificativo. Per
  `it` ed `en` resta com'è oggi.
- `load_dir(path)` all'avvio; `install(bytes)` e `remove(tag)` a caldo, senza riavvio.
- La verifica della firma (Ed25519, solo verifica) sta in `cs-i18n` o in un modulo vicino; la
  firma (chiave privata) solo nello strumento a riga di comando.

### Aggiornare italiano e inglese (chiesto da Franz)

Anche `it` ed `en` si possono aggiornare senza ricompilare, con un pacchetto dello stesso
formato (tag `it` o `en`). Il pacchetto **si sovrappone** ai testi incorporati, non li sostituisce:

- un messaggio del pacchetto vince su quello incorporato; uno che il pacchetto non ha resta
  quello incorporato. La catena diventa: pacchetto `it` → `it` incorporato (e per `en`:
  pacchetto `en` → `en` incorporato → `it`);
- i controlli degli argomenti si fanno sempre contro l'italiano **incorporato** (il riferimento
  non si sposta con un pacchetto);
- i messaggi che l'italiano incorporato non ha si ignorano anche qui (un pacchetto `it` non può
  aggiungere chiavi che il codice non usa);
- togliere il pacchetto torna ai testi incorporati; la lingua resta nel menu in ogni caso, con
  accanto la versione del pacchetto se c'è (nel dialogo: «Italiano — testi incorporati +
  pacchetto versione 5»);
- per il frontend, i messaggi del pacchetto `it`/`en` arrivano nella pagina come quelli delle
  lingue aggiunte (`ui-texts`) e `setLocales` li sovrappone a quelli incorporati;
- un pacchetto `it` o `en` non ufficiale chiede la stessa conferma degli altri.

Utile per correggere un errore o un testo poco chiaro tra una versione e l'altra. Una chiave
**nuova** richiede comunque una versione nuova dell'app, perché è il codice a usarla.

### La scelta della lingua

- App: come oggi (cookie `cs_lang`, poi `Accept-Language`, poi italiano), con le lingue
  installate in più. Un cookie di una lingua tolta vale come assente.
- **Server**: se la richiesta chiede una lingua (cookie o `Accept-Language`) e il server non ce
  l'ha, risponde in **inglese**. Senza nessuna lingua indicata, come oggi. Le richieste dell'app
  al server di sincronizzazione mandano già `Accept-Language`: un'app in tedesco riceve gli
  errori del server in tedesco se il server ha il pacchetto, altrimenti in inglese.

### Frontend

- `web/src/locales.js` continua a incorporare `it`/`en`.
- Per una lingua aggiuntiva il server mette nella pagina i testi `interfaccia` + `web` di quella
  lingua in un `<script type="application/json" id="ui-texts">` (con `<` scritto come
  `<`, come già `schema_info`); `setLocales` li aggiunge.
- `t()` segue la stessa catena (lingua → `en` → `it`); `UI_LANGS` di `i18n.js` arriva dal server
  insieme ai testi invece di essere fisso.
- `<html lang="…" dir="…">` dal server.

### Interfaccia

**App, menu Vista**

```
Lingua dell'interfaccia ▸  ● Italiano
                           ○ English
                           ○ Deutsch
                           ○ Esperanto (non ufficiale)
Lingue…
```

**Dialogo Lingue…** (sul modello di Vista → Dizionari…):

```
Installate
  Deutsch      versione 3   ufficiale       98 %    [Togli]
  Esperanto    versione 1   non ufficiale   61 %    [Togli]
Dal catalogo                                [Aggiorna l'elenco]
  Français     versione 2   ufficiale       100 %   [Installa]
  Deutsch      versione 4   (aggiornamento)         [Aggiorna]
[Installa da file…]
```

- Dopo un'installazione il menu si aggiorna senza riavvio (basta ricaricare la pagina, come già
  fa il cambio di lingua); togliere la lingua in uso torna alla scelta automatica.
- Installare un pacchetto non ufficiale chiede conferma: «Questo pacchetto non è firmato dal
  progetto Scrivistorie: i suoi testi potrebbero essere sbagliati o ingannevoli.»
- Gli errori (firma non valida, HTML non ammesso, SHA-256 diverso, rete) si mostrano nel dialogo
  con il motivo.

**Server**: nell'amministrazione del browser (pagina account dell'amministratore) una sezione
**Lingue** con gli stessi comandi. Riga di comando:

```sh
scrivistorie-server --data /srv/scrivistorie lingua elenco
scrivistorie-server --data /srv/scrivistorie lingua installa de          # dal catalogo
scrivistorie-server --data /srv/scrivistorie lingua installa ./de.lingua.json
scrivistorie-server --data /srv/scrivistorie lingua togli de
```

### Strumenti per chi traduce e firma

```sh
scrivistorie-server lingua chiave-nuova --out ~/segreti/lingue.key      # una volta
scrivistorie-server lingua pacchetto locales/de --nome Deutsch --versione 3 \
    [--firma ~/segreti/lingue.key] --out de.lingua.json
scrivistorie-server lingua catalogo pacchetti/ --base https://… \
    --firma ~/segreti/lingue.key --out catalogo.json
scrivistorie-server lingua controlla de.lingua.json                      # i controlli dell'app
```

La chiave privata non entra mai nel repository; la pubblica (o le pubbliche) si scrive nel
codice. `lingua pacchetto` applica gli stessi controlli del caricamento prima di scrivere.

### Nomi delle lingue in giro per il codice

- `crates/cs-store/src/sigillo.rs:62` riconosce il nome «spazio bloccato» in tutte le lingue:
  con il registro, anche nelle lingue installate. Se una lingua si toglie, uno spazio che aveva
  quel nome tradotto lo mostra com'è: accettato.
- `Schema::localized(lang)` funziona anche per le lingue installate (testi da `schema.ftl` del
  pacchetto, mancanti in inglese).

## Prove

- `cs-i18n`: caricamento valido; rifiuto per firma non valida, `formato` sconosciuto, tag
  Fluent rotto, argomenti non ammessi, HTML non ammesso, dimensione; ufficiale / non
  ufficiale; catena lingua → en → it; installazione e rimozione a caldo; completezza.
- La regola HTML su `it` ed `en`; nessun `|t|safe` nei template; nessun `innerHTML` con testi
  tradotti; filtro `t_html` / `tHtml` (un `<img onerror>` esce come testo, `<kbd>` resta).
- `cs-web`: `choose` sul server con lingua mancante → inglese; pagina con `ui-texts`, `lang`,
  `dir`; il menu elenca le lingue installate; API di installazione e rimozione.
- Catalogo: firma, SHA-256 diverso rifiutato (server HTTP finto nelle prove, come per i
  dizionari).
- e2e: installare da file un pacchetto di prova, sceglierlo nel menu, vedere un testo tradotto e
  uno caduto sull'inglese; toglierlo.

## Documentazione

- `docs/lingua.md`: sezione datata sui pacchetti (formato, catalogo, firma, come si traduce e
  si pubblica una lingua).
- `README.md`: «Stato».
- `docs/utenti.md`: le lingue nell'amministrazione del server.

## Ordine suggerito

1. Togliere l'HTML dai testi e introdurre `t_html`/`tHtml` (utile da solo, prepara il resto).
2. Registro dinamico in `cs-i18n` con caricamento da cartella e catena dei testi mancanti.
3. Formato, firma e controlli; comandi `lingua` a riga di comando.
4. Frontend e menu generato; dialogo Lingue… nell'app.
5. Catalogo (download, verifica).
6. Server: scelta con ripiego inglese, sezione Lingue dell'amministrazione.

## Prima versione: senza chiave né catalogo (deciso da Franz)

La prima versione esce **senza chiave ufficiale e senza indirizzo del catalogo**:

- l'elenco delle chiavi pubbliche ufficiali nel codice è vuoto, quindi ogni pacchetto è «non
  ufficiale» e si installa solo **da file** (dialogo, amministrazione, riga di comando);
- la costante dell'indirizzo del catalogo è vuota: la parte «Dal catalogo» del dialogo e
  `lingua installa <tag>` dicono che il catalogo non è configurato (si può comunque indicare un
  indirizzo in configurazione);
- il codice del catalogo e della firma si costruisce e si prova tutto, con una chiave e un
  catalogo di prova generati nelle prove (server HTTP finto);
- i comandi `lingua chiave-nuova`, `lingua pacchetto --firma`, `lingua catalogo` esistono già.

Quando il codice andrà su GitHub, Franz genera la chiave, la pubblica entra nell'elenco, si
crea il repository pubblico del catalogo e se ne scrive l'indirizzo nella costante: due righe
di codice, nessun cambiamento al formato.

## Lasciato a chi costruisce

- Come rendere `'static` i tag delle lingue caricate (o cambiare tipo).
- Nomi esatti di endpoint, funzioni e chiavi Fluent nuove (in tutte e due le lingue).
- Limite di dimensione preciso, struttura interna del registro.
- Se i comandi `lingua` stanno in `scrivistorie-server` o in un piccolo binario a parte.

## Decisioni prese da Claude (da controllare)

- `it`/`en` aggiornabili con un pacchetto che si sovrappone ai testi incorporati (chiesto da
  Franz; i dettagli sono scelte di Claude).
- Catalogo solo di pacchetti ufficiali; quelli di terzi da file.
- Nessun controllo automatico degli aggiornamenti: solo all'apertura del dialogo.
- Catena dei testi mancanti lingua → inglese → italiano.
- Nel server, ripiego inglese solo se la richiesta chiede una lingua che il server non ha.
- RTL: solo `dir`, il CSS dopo.
- I testi del frontend per le lingue aggiuntive incorporati nella pagina, non scaricati a parte.
- Cartella `lingue/` osservata: dialogo, amministrazione e riga di comando valgono subito, anche
  con il server acceso.
- HTML nei testi: nessun rifiuto al caricamento, solo avvisi; la difesa è l'escape al momento
  di mostrarli.
- Tag con regione: chiave = tag intero, ripiego sulla stessa lingua base.
- Un pacchetto non ufficiale può sostituirne uno ufficiale con lo stesso tag, dopo l'avviso.
