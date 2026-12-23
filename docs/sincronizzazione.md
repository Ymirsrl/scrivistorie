# Sincronizzazione

Fase 10.6 (lato server), 16 novembre 2026. La parte nell'app è la fase 10.7, la condivisione
la 10.8 (vedi `docs/fase10-piano.md` §6.11–6.12 e §7).

## Idea

Il server di sincronizzazione **non legge niente**: tiene file cifrati dall'app, con un numero
di versione, e dice a ogni dispositivo cosa è cambiato da quando ha guardato l'ultima volta.
Tutto ciò che richiede di leggere i contenuti (unire due modifiche, controllare che una busta
si apra) lo fa l'app.

- Un **file** sul server è uno dei file di uno spazio, nella forma cifrata che `cs-store`
  scrive per gli spazi cifrati (`docs/cifratura.md`): `space.json`, `objects/<id>.json`,
  `media/<nome>`. Anche gli spazi in chiaro sul computer viaggiano cifrati: l'app li mette
  nelle buste quando li manda (fase 10.7).
- Il server **rifiuta tutto ciò che non è una busta** (§Controlli): un'app difettosa non
  può mandare testo in chiaro, nemmeno per sbaglio.
- Il **cestino** resta su ogni computer; un oggetto eliminato arriva agli altri come
  eliminazione. La **cronologia** viaggia con lo spazio dalla fase 10.9 (sotto,
  «Cronologia sincronizzata»).

## Versioni e cursore

- Ogni scrittura (creare, cambiare, eliminare un file) prende il numero successivo di **un
  contatore unico** del server (`seq`). Il file ricorda il numero della sua ultima scrittura:
  è la sua **versione** (`rev`).
- **Cursore**: un dispositivo chiede le modifiche di uno spazio con `da = <l'ultimo seq
  visto>`; riceve i file con `rev > da`, in ordine, ciascuno una volta sola con il suo stato
  attuale (più scritture dello stesso file si riassumono nell'ultima). Il nuovo cursore è il
  `seq` della risposta.
- Il contatore è unico per tutto il server: con un solo numero (`dopo`) un dispositivo sa se
  è cambiato qualcosa in uno qualsiasi dei suoi spazi.
- **Attesa lunga**: `attesa=25` tiene aperta la richiesta fino a 25 secondi (al massimo 60) se
  non c'è niente di nuovo, e risponde appena qualcosa cambia. Niente WebSocket: passa da ogni
  proxy.

## Scrivere: concorrenza ottimistica

Ogni scrittura dice su quale versione si basa (`base`: `0` per un file nuovo).

- `base` uguale alla versione attuale → accettata, nuova versione.
- Diversa → **conflitto** (`409`, con la versione attuale): l'app scarica la versione del
  server, unisce blocco per blocco (ogni blocco ha la sua busta, quindi si vede quali sono
  cambiati) e riprova con la nuova base.
- Lo stesso contenuto di quello attuale (stessa impronta) non crea una versione nuova.

## Eliminazioni (tombstone)

Eliminare un file lascia una **tombstone** (`eliminato: true`, con la sua versione), così i
dispositivi che si collegano dopo sanno che va tolto. Le tombstone più vecchie di
`tombstone_giorni` (180 di default) si cancellano; lo spazio ricorda fin dove (`orizzonte`).
Un dispositivo con un cursore più vecchio dell'orizzonte riceve `ricomincia: true` con
l'elenco completo dei file: toglie ciò che non c'è più.

Ricreare un file eliminato: `base` = la versione della tombstone.

## Spazi e ruoli

Gli spazi sul server hanno un **proprietario** (chi li crea) e **membri** con un ruolo. I ruoli
sono metadati in chiaro: il server li applica a ciò che riceve, senza leggerlo.

| Ruolo | Legge | Scrive |
|---|---|---|
| proprietario | tutto | tutto; solo lui `space.json` (slot delle chiavi), membri, eliminare lo spazio |
| editor | tutto | oggetti e immagini |
| commentatore | tutto | oggetti nuovi (commenti e proposte sono oggetti) e quelli scritti da lui |
| lettore | tutto | niente |

Ogni file ricorda chi l'ha scritto per ultimo e chi l'ha creato. Chi ha solo dei documenti
condivisi (fase 10.8b) è in una tabella a parte (`condivisi`, con i file che vede in
`visibili`), che il server ricava dai file di condivisione: vedi `docs/condivisione.md`,
«Condividere un documento». Solo il proprietario scrive i file di condivisione.

## Controlli («solo buste»)

| File | Cosa deve essere |
|---|---|
| `space.json` | JSON con solo `format`, `id` (= lo spazio), `name` (vuoto), `owner`, `root_order`, `cifratura` (con `formato`, `alg`, `slot`, `nome` e facoltativo `ai` in buste). Niente membri né cestino: i membri sul server sono quelli del server |
| `objects/<id>.json` | JSON con solo `cifrato` (`spazio` = lo spazio, `generazione`, facoltativo `condivisione`), `format`, `id` (= il nome del file), `meta` con le buste `campi`, `relazioni`, `figli`, `body` con solo `{id, n, c}` |
| `media/<nome>` | `SCM1` + id dello spazio (16 byte) + blob `SCB1` |
| `condivisioni/<persona>.json` | il file di una condivisione di documenti (fase 10.8b): `formato`, `condivisione`, `utente` (= il nome del file), `ruolo` (non `proprietario`), `modo`, `radici`, `chiave` (`kem` e busta), `nome` (busta), `oggetti` (`{g, c?, k}` per id), `immagini` (busta per nome sul server) |

Una busta è `{"n": <24 byte in base64>, "c": <base64, almeno 16 byte>}` e nient'altro. Nomi:
`<uuid>.json` per gli oggetti, `[0-9a-z._-]` (al più 100 caratteri) per le immagini.

## Limiti

- `max_file_mb` (50 di default) per file; un lotto al più 64 MB.
- `quota_mb` per persona (1024 di default; 0 = senza limite): la somma delle dimensioni dei
  file degli spazi di cui è proprietaria. L'amministratore la cambia per una persona dal
  dialogo «Utenti…» (3 dicembre 2026; `docs/utenti.md`, «Quota di sincronizzazione per
  persona»), conservata in `sync.db` (tabella `quote`).
- I file si conservano per impronta BLAKE3 (`sync/blob/ab/<impronta>`): due file uguali
  occupano posto una volta sola; un contenuto che nessuno usa più si cancella.

## Portachiavi e chiavi pubbliche sul server

- **Portachiavi**: il file del portachiavi (chiave principale cifrata con la password e con
  la chiave di recupero, coppia X-Wing cifrata con la chiave principale) si conserva sul
  server, con una versione, perché un secondo computer possa aprire gli spazi. Il server non
  può aprirlo; chi lo ruba può solo tentare password (Argon2id con 64 MiB rende ogni
  tentativo costoso). Una password lunga resta la difesa.
- **Chiave pubblica** di ogni persona (X-Wing, 1216 byte; l'impronta la calcola l'app): la pubblica
  l'app (fase 10.7), la leggono gli altri per condividere (fase 10.8, verifica al primo
  uso).

## API

Tutte sotto `/api/sync`, solo su `scrivistorie-server`, con la chiave API del dispositivo
(`Authorization: Bearer csk_…`) o la sessione. Errori come il resto delle API
(`{"error", "message"}`).

| | |
|---|---|
| `GET /api/sync/stato?dopo=<seq>&attesa=<s>` | `{seq, quota, usato, spazi: [{id, ruolo, seq, proprietario}]}`; con `dopo`, aspetta che `seq` lo superi |
| `POST /api/sync/spazi` `{id}` | crea uno spazio (proprietario chi chiama) |
| `DELETE /api/sync/spazi/{id}` | elimina lo spazio e i suoi file (solo il proprietario) |
| `GET /api/sync/spazi/{id}/modifiche?da=<seq>&attesa=<s>&max=<n>` | `{seq, orizzonte, ricomincia, altre, voci: [{chiave, rev, impronta, dimensione, eliminato, autore, quando}]}` (`altre: true` se ce ne sono oltre `max`, 1000 di default) |
| `GET /api/sync/spazi/{id}/file?chiave=…` | il contenuto; `ETag` = versione |
| `PUT /api/sync/spazi/{id}/file?chiave=…&base=<rev>` | scrive; `{rev, seq}`, o `409` `conflict` con `details: [rev attuale]` |
| `DELETE /api/sync/spazi/{id}/file?chiave=…&base=<rev>` | tombstone |
| `POST /api/sync/spazi/{id}/invia` | lotto: `{voci: [{chiave, base, dati (base64) \| eliminato: true}]}` → `{seq, esiti: [{chiave, esito: ok\|conflitto\|rifiutato, rev, messaggio}]}`, ogni voce per conto suo |
| `POST /api/sync/spazi/{id}/scarica` | `{chiavi: […]}` → `{voci: [{chiave, rev, dati}], altre}` (al più 64 MB; quelli che non entrano si richiedono) |
| `GET /api/sync/spazi/{id}/membri`, `PUT …/membri/{utente}` `{ruolo}`, `DELETE …/membri/{utente}` | membri (scrive solo il proprietario) |
| `GET /api/sync/portachiavi`, `PUT /api/sync/portachiavi?base=<rev>` | il portachiavi (corpo: il JSON del portachiavi) |
| `PUT /api/sync/chiave-pubblica` `{alg, chiave}`, `GET /api/sync/chiavi/{utente}` | chiavi pubbliche |

## Dove sta

- `crates/cs-sync`: controlli dei file e archivio (`sync/sync.db` nella cartella dei dati del
  server, SQLite; contenuti in `sync/blob/`).
- `crates/cs-web/src/sync.rs`: le API.
- Eliminando un account si eliminano i suoi spazi sul server, le sue appartenenze, il
  portachiavi e la chiave pubblica.

## Configurazione

```toml
[sincronizzazione]
quota_mb = 1024
max_file_mb = 50
tombstone_giorni = 180
```

## Collegare l'app al server (fase 10.7, primo passo)

Lo schema «device authorization» di OAuth, fatto in casa (§7 del piano).

1. Nell'app, menu «Scrivistorie» → **Sincronizzazione…**: indirizzo del server (senza
   `https://` lo si aggiunge; `http://` va scritto per esteso) e nome del computer (proposto:
   «Scrivistorie su <nome del computer>»).
2. L'app chiede un codice al server (`POST /api/collega/inizia`, senza accesso): riceve il
   **codice** da mostrare (`ABCD-1234`, otto lettere e cifre che non si confondono, vale
   dieci minuti) e un **segreto** che tiene per sé (del segreto il server conserva solo
   l'impronta). Apre nel browser `https://server/collega?codice=…`.
3. Sul server la persona **entra con la password, ogni volta**: una sessione già aperta nel
   browser non basta (si chiude, sotto). L'accesso lega la sessione nuova al codice; da lì,
   e solo da lì, si vede «Collegare *Portatile di Anna* al tuo account *anna*?» con il codice
   da confrontare, e si conferma (o rifiuta).
4. L'app, ogni due secondi, chiede con il segreto (`POST /api/collega/attendi`): a conferma
   avvenuta riceve **una volta** la chiave API (segnata «dispositivo») e chi l'ha confermata.
5. La chiave va nel **portachiavi del sistema** (Secret Service, Keychain, Credential
   Manager); se non c'è, in `<configurazione>/sincronizzazione.chiave`, leggibile solo
   dall'utente. Il collegamento (server, persona, dispositivo, id della chiave) in
   `<configurazione>/sincronizzazione.json`.
6. Collegata, l'app **allinea il portachiavi** degli spazi cifrati con quello sul server e
   pubblica la chiave pubblica:

   | Qui | Sul server | Cosa succede |
   |---|---|---|
   | — | — | niente («nascerà con il primo spazio cifrato») |
   | sì | — | si carica |
   | — | sì | si scarica: si apre con la stessa password (secondo computer) |
   | uguale | uguale | niente |
   | cambiato qui | come all'ultimo allineamento | si carica |
   | — | cambiato altrove (password nuova da un altro computer) | si scarica |
   | un altro portachiavi | | non si tocca niente: lo si dice e si offre di passare a quello del server (sotto) |

   Si riallinea da solo quando il portachiavi cambia (creato, password nuova, recupero).

   **Dal 30 novembre 2026** (revisione di sicurezza, N1) «cambiato altrove» non basta più per
   sostituire il portachiavi di qui: quello del server si installa solo se il suo `mac` torna
   con la chiave principale (`docs/cifratura.md`), cioè se l'ha scritto chi ha la MK. Prima il
   server poteva mandarne uno con lo stesso id e buste illeggibili, e l'app lo installava senza
   copia: password e chiave di recupero non aprivano più niente.

   | Portachiavi di qui | Quello del server | Cosa succede |
   |---|---|---|
   | aperto | autenticato | si installa (`scaricato`) |
   | aperto | non autenticato | non si prende, e sul server torna il nostro (`rifiutato`) |
   | chiuso | qualunque | si mette da parte (`portachiavi.server.json`, `in_attesa`) e si decide all'apertura: se si apre quello di qui, quello del server vale solo se autenticato (altrimenti si scarta e si riallinea); se non si apre quello di qui ma quello del server sì (password cambiata altrove), vale quello del server, purché autenticato e con la stessa chiave principale |

   Ogni portachiavi sostituito resta in `portachiavi.precedenti/` (gli ultimi cinque, 0600).
   **Da sapere**: un cambio di password fatto su un computer con una versione dell'app di prima
   (senza `mac`) non arriva più agli altri, che rimettono il loro sul server: tutti i computer
   vanno aggiornati. Gli allineamenti del portachiavi passano uno alla volta (all'apertura e dal
   dialogo partivano insieme, e il secondo trovava un conflitto). Prova: `tests/collegamento.rs`,
   `server_ostile_non_sostituisce_il_portachiavi`.

**Due portachiavi diversi.** Lo stesso account ha un portachiavi sul server e un altro su
questo computer, nati per conto loro. Succede quando:
- si sono creati spazi cifrati su due computer prima di collegarli (il primo collegato porta
  il suo portachiavi sul server, il secondo ne ha un altro): il caso più comune;
- su un computer si è creato un portachiavi nuovo invece di usare la chiave di recupero
  (configurazione persa, sistema reinstallato);
- un computer collegato prima a un account passa a un altro che ha già il suo portachiavi
  (se l'altro non ne ha, il server rifiuta quello del primo: «un portachiavi, un account»,
  sotto);
- un account eliminato e rifatto, con il primo computer ricollegato che porta un portachiavi
  nuovo.

Non succede cambiando la password: è lo stesso portachiavi, e gli altri computer lo scaricano.

Nella finestra della sincronizzazione l'app lo dice e offre **Usa il portachiavi del
server** (`POST /api/collegamento/portachiavi/adotta`), con il portachiavi di qui aperto:
- con la **password** del portachiavi del server (`{password}`);
- oppure, se non la si ricorda, con la sua **chiave di recupero** e una **password nuova**
  (`{chiave_recupero, nuova_password, nuova_password2}`, 22 novembre 2026): il portachiavi
  del server prende la password nuova e torna sul server, e gli altri computer lo ricevono al
  prossimo allineamento (si aprono con la password nuova).

Agli spazi cifrati di qui si aggiunge lo slot del portachiavi del server (restano apribili; se
uno non lo riceve, la risposta lo conta e si riprova dopo averlo aperto), alle chiavi di
sincronizzazione degli spazi in chiaro pure. Il portachiavi di prima resta in
`portachiavi.precedente.json`. Con il portachiavi cambiano anche la chiave di firma e la
coppia per la condivisione: chi aveva già verificato la chiave di firma di prima vede l'avviso
«chiave di firma cambiata». Tenere quello di qui e sostituire quello del server non si offre:
gli altri computer collegati non aprirebbero più gli spazi. Prove: `tests/collegamento.rs`
(`due_portachiavi_diversi_si_passa_a_quello_del_server`,
`due_portachiavi_diversi_con_la_chiave_di_recupero`) ed e2e `web/e2e/portachiavi-diverso.cjs`.

**Accesso nuovo per ogni collegamento** (28 novembre). Prima la pagina del codice si apriva
con la sessione che il browser aveva già: su un computer usato da due persone (due istanze,
due account) l'app della seconda poteva finire, con un clic distratto, sull'account della
prima. Ora `GET /collega?codice=…` e `POST /collega` chiedono la sessione **legata a quel
codice**: chi arriva con un'altra esce (la sessione si cancella sul server, il cookie si
svuota) e va a `/login?next=/collega?codice=…`, dove una nota spiega perché si entra di
nuovo. Il `POST /login` con quel `next`, a password giusta, lega la sessione appena aperta al
codice (`device_links.session`, l'impronta BLAKE3; passo 5 di `system.db`). Ogni codice vuole
il suo accesso: un secondo collegamento dalla stessa sessione chiede di nuovo la password.
Resta «Entra con un altro account» (esce e torna alla stessa pagina, con un accesso nuovo).
Prove: `tests/collegamento.rs` (sessione vecchia rimandata all'accesso e chiusa, conferma
rifiutata da una sessione vecchia, accesso che lega) ed e2e `web/e2e/due-istanze.cjs`.

**Due istanze sullo stesso computer** (19 novembre): `scrivistorie --config-dir <cartella>`
tiene collegamento, chiave del dispositivo (nel portachiavi del sistema con il percorso della
cartella nel nome), portachiavi degli spazi cifrati, persone e chiavi di sincronizzazione in
quella cartella. Senza, tutte le istanze dell'utente del sistema condividono la cartella di
configurazione: anche con `--data` diversi avrebbero lo stesso collegamento. Prova:
`web/e2e/due-istanze.cjs` (due istanze, Anna e Bruno sullo stesso server; per collegare la
seconda il browser, ancora dentro come Anna, chiede di entrare di nuovo, e si entra come Bruno).

**Un portachiavi, un account** (19 novembre). Il server rifiuta un portachiavi (stesso id o
stessa chiave pubblica) o una chiave pubblica che sono già di un altro account: succede con
un'app che usa la configurazione di un'altra persona (due istanze senza `--config-dir`), e
senza questo controllo la seconda persona avrebbe sul server il portachiavi e la chiave
pubblica della prima. Il dialogo «Apri il portachiavi» dice di chi è (l'account collegato e
il server, o «di questa app») e in quale file sta.

Nel profilo sul server i computer collegati compaiono con 💻 in «Chiavi API e dispositivi»;
«Scollega» lì revoca la chiave (l'app se ne accorge: «collegamento tolto dal profilo?»).
(1 dicembre 2026) L'app dà alla finestra questo rifiuto come **502** (`link_revoked`), non 401:
per la finestra un 401 vuol dire che la sessione dell'app stessa non vale più, e mostrava
l'avviso fisso «apri di nuovo l'indirizzo con ?token=…», che nell'app Tauri non si può seguire.
«Scollega» nell'app revoca la chiave sul server e la dimentica.

| API dell'app (solo sul computer) | |
|---|---|
| `GET /api/collegamento` | `{collegato, collegamento, in_corso: {server, dispositivo, codice, url, scade, stato, errore}, portachiavi, dispositivo_proposto}` |
| `POST /api/collegamento` `{server, dispositivo}` | chiede il codice e comincia ad aspettare |
| `DELETE /api/collegamento/in-corso` | annulla |
| `POST /api/collegamento/prova` | `{quota, usato, spazi}` dal server |
| `POST /api/collegamento/portachiavi` | riallinea: `{esito}` |
| `DELETE /api/collegamento` | scollega: `{revocata}` |

Per le prove, `SCRIVISTORIE_SENZA_PORTACHIAVI=1` tiene la chiave in un file (non tocca il
portachiavi del sistema). Prove: `crates/cs-web/tests/collegamento.rs` (un server vero su una
porta, due computer, il portachiavi che viaggia, password cambiata su uno, scollegamento) e
`web/e2e/collega.cjs` (dal dialogo dell'app alla conferma nel browser sul server).

## Sincronizzare gli spazi (fase 10.7, secondo passo)

Nel dialogo **Sincronizzazione**, con l'app collegata, l'elenco degli spazi:

- gli spazi di questo computer, con **Sincronizza** (o **Non sincronizzare**: solo qui, o
  anche dal server) e lo stato: sincronizzato (e quando), in corso, server non raggiungibile,
  cifrato e chiuso, serve il portachiavi, conflitti;
- gli spazi sul server che qui non ci sono (☁, da un altro computer), con **Scarica**. Il loro
  nome è cifrato anche lui: si vede con il portachiavi aperto.

Sincronizzare uno spazio o scaricarlo chiede il portachiavi (lo crea se non c'è).

### Come viaggia uno spazio

Sul server va **tutto cifrato** (§Controlli), sempre nella forma degli spazi cifrati.

| Qui | Chiave | Quando si sincronizza |
|---|---|---|
| spazio **cifrato** | la sua; i file su disco sono già quelli del server | mentre è aperto (chiuso: «si sincronizza quando lo apri») |
| spazio **in chiaro** | una **chiave di sincronizzazione** sua, con uno slot nel portachiavi (nel `space.json` del server) e una copia in `<configurazione>/sincronizzazione/<spazio>.chiave` (lo spazio qui è in chiaro: la sua chiave accanto non toglie niente) | sempre; il portachiavi serve solo la prima volta |

`space.json` sul server porta `"modo": "chiaro" \| "cifrato"`: chi scarica lo spazio lo tiene
nello stesso modo. Il nome e le istruzioni dell'AI vanno in buste; membri, ruoli e cestino
non vanno (sono di questo computer).

### Il giro

Un giro per spazio: prima **ricevere**, poi **inviare**; se il server aveva cose più nuove,
un altro giro (al più quattro).

- **Ricevere**: `modifiche` dopo il cursore. Un file non cambiato qui si sostituisce; un
  oggetto cambiato anche qui si **unisce** (sotto); un file eliminato là va nel **cestino**
  qui (se qui non è cambiato; se è cambiato resta e si rimanda). Le schede aperte si
  aggiornano da sole (come per una modifica fatta fuori dall'app: nella cronologia compare
  così).
- **Inviare**: i file cambiati qui dall'ultimo giro (data e dimensione, poi impronta), cifrati,
  con la versione su cui si basano; le eliminazioni come tombstone. Solo il proprietario
  manda `space.json`.
- Lo stato per spazio sta nella cartella di lavoro, in `sync/<spazio>.json` (cursore,
  versione e impronta di ogni file all'ultimo giro); le versioni comuni degli oggetti, per
  l'unione, in `sync/<spazio>/base/` (cifrate, come sul server).
- **Senza rete** non si perde niente: i file cambiati restano «da inviare» finché il server
  non li riceve; il giro riprova con pause crescenti (10, 20, 40, 80 secondi, poi ogni due
  minuti), anche quando il server era spento all'avvio dell'app: lo ritrova da sola, senza
  cambiare spazio. Nel menu Scrivistorie, **Cerca il server** lo prova subito
  (`POST /api/sincro/cerca`: `{server, raggiungibile, messaggio, riprova_ogni}`) e, se
  risponde, fa partire il giro. Prova: `web/e2e/sincro.cjs` (A riparte con il server spento;
  appena torna, A lo ritrova e riceve ciò che B ha scritto nel frattempo).
- Il giro parte all'avvio, due secondi dopo una modifica qui, appena il server avvisa di una
  modifica da un altro computer (attesa lunga su `/api/sync/stato`) e comunque ogni cinque
  minuti; «Sincronizza ora» lo fa subito.

### Unione dei conflitti

`cs_core::unione::merge3(base, qui, arrivato)`, parte per parte (le stesse parti che hanno
una busta: ogni campo, le categorie, ogni relazione, ogni blocco di primo livello):

- cambiata da una sola parte: vale quella modifica; da tutte e due nello stesso modo: va bene;
- un **campo** cambiato in modi diversi: vale quello di questo computer;
- un **blocco** cambiato in modi diversi: restano **tutti e due**, uno dopo l'altro, con in
  mezzo un paragrafo «⚠ Conflitto di sincronizzazione…». Nessun testo si perde: chi scrive
  tiene quello giusto e cancella il resto;
- relazioni e figli cambiati da tutte e due le parti: si uniscono come insiemi (un capitolo
  aggiunto su un computer e uno sull'altro ci sono tutti e due); un legame vale per target e
  capi (`da`, `a`), quindi due legami verso lo stesso oggetto da segnalibri diversi sono due
  elementi dell'insieme (14 dicembre 2026);
- un blocco tolto da una parte e cambiato dall'altra resta.

Nell'editor (`web/src/conflitti.js`) la nota si riconosce dal suo testo, in una qualunque
lingua dell'interfaccia (`sync-conflict-mark` in `locales/*/interfaccia.ftl`, lo stesso
messaggio che scrive l'unione). Il blocco prima ha una linea blu a sinistra, uno sfondo
azzurro e l'etichetta «Questo computer»; quello dopo una linea arancione, uno sfondo
arancio chiaro e l'etichetta «Arrivato da un altro computer». Sulla nota tre pulsanti:
**Tieni quella di questo computer**, **Tieni quella arrivata** (tolgono la nota e l'altra
versione) e **Tieni tutte e due** (toglie solo la nota). Lo stato del conflitto è la nota
stessa: tolta o cambiata (anche a mano), i paragrafi tornano normali, e nel file non resta
niente da ripulire. Chi legge soltanto vede i colori, non i pulsanti.

### API dell'app

| | |
|---|---|
| `GET /api/sincro` | `{collegato, spazi: [{id, nome, qui, sincronizzato, modo, stato, ultimo}], errore}` (con gli spazi solo sul server) |
| `POST /api/sincro/ora` | un giro adesso; come `GET` |
| `POST /api/sincro/spazi/{id}` | comincia a sincronizzare (423 `keyring_locked` o `locked` se serve aprire qualcosa) |
| `DELETE /api/sincro/spazi/{id}` `{anche_dal_server}` | smette |
| `POST /api/sincro/scarica/{id}` | scarica uno spazio dal server |

Prove: `cs_core::unione` (6), `crates/cs-web/tests/sincro.rs` (due computer su un server
vero: spazio in chiaro e cifrato, unione, conflitto, cestino, nome, niente in chiaro sul
server) e `web/e2e/sincro.cjs` (dal dialogo: sincronizza, scarica, una frase scritta su B
che compare da sola nell'editor aperto su A).

## Stato (16 novembre 2026)

Fatto il lato server: `cs-sync` (controlli e archivio, 5 prove) e le API (3 prove HTTP in
`crates/cs-web/tests/sync.rs`, tra cui i file veri di uno spazio cifrato scritto da
`cs-core`, accettati e senza testo in chiaro sul server, l'attesa lunga e l'eliminazione di
un account).

Per la fase 10.7 (l'app):

- ~~il collegamento (§7 del piano) crea la chiave API del dispositivo~~ fatto (sopra);
- ~~prima di mandare `space.json` l'app toglie membri, ruoli e cestino e, per uno spazio
  in chiaro sul computer, lo mette nelle buste con una chiave sua~~ fatto (sopra);
- ~~i nomi delle immagini sono ancora l'impronta del contenuto in chiaro: vanno resi
  impronte con chiave prima di mandarle~~ fatto (sotto);
- ~~l'unione blocco per blocco nei conflitti~~ fatta (sopra).

## Chiusura della 10.7 (17 novembre 2026)

- **Nomi delle immagini con chiave.** Sul server un'immagine si chiama
  `media/<BLAKE3 con la chiave «nomi» dello spazio del suo nome sul computer>` (64 cifre
  esadecimali): il nome sul computer (l'impronta del contenuto in chiaro) non arriva al
  server, che quindi non può riconoscere un'immagine nota né la stessa immagine in spazi
  diversi. Il contenuto viaggia come `SCN1` + lunghezza (4 byte) + busta del nome sul
  computer (chiave «nomi», `aad(spazio, None, "immagine/nome")`) + l'immagine cifrata
  (`SCM1`); chi riceve apre la busta e la rimette sotto il suo nome. Il server rifiuta le
  immagini senza la busta e i nomi che non sono un'impronta di 64 cifre. Sul computer i nomi
  restano quelli di prima (anche negli spazi cifrati: chi legge il disco vede solo che
  un'immagine c'è).
- **Slot che viaggiano.** L'impronta di `space.json` comprende gli slot: una password dello
  spazio messa (o tolta) su un computer arriva agli altri, che la usano per aprirlo. Gli slot
  arrivati si accettano solo se aprono **la stessa chiave** con il portachiavi di qui: chi
  manomettesse `space.json` sul server non può chiudere fuori un computer. *(Non bastava: il
  server poteva fargli adottare una chiave **nuova** sua. Dal 30 novembre gli slot valgono
  solo se `space.json` è firmato dal proprietario: «Chiavi firmate dal proprietario», sotto.)*
- **Segno nel pannello.** Accanto al nome degli spazi sincronizzati: ☁ (sincronizzato con
  `<server>`, nel suggerimento) o ⚠ (errore, server non raggiungibile, serve il portachiavi,
  conflitti da guardare). Si aggiorna da solo (evento `sync_status`).
- **Due portachiavi diversi** sullo stesso account (creati su due computer prima di
  collegarli): nel dialogo «Usa il portachiavi del server», con la sua password. Agli spazi
  cifrati di qui (anche chiusi: la chiave si apre con il portachiavi di qui) e alle chiavi di
  sincronizzazione degli spazi in chiaro si aggiunge lo slot del portachiavi del server; il
  portachiavi di qui si mette da parte in `portachiavi.precedente.json` e si usa quello del
  server (`POST /api/collegamento/portachiavi/adotta`). Da lì in poi la password è quella del
  portachiavi del server. Dal 22 novembre anche con la sua chiave di recupero e una password
  nuova (vedi «Due portachiavi diversi», sopra).

Prove nuove: in `crates/cs-web/tests/sincro.rs` il nome dell'immagine sul server e la
password dello spazio che arriva sull'altro computer; in `crates/cs-web/tests/collegamento.rs`
il passaggio al portachiavi del server; in `web/e2e/sincro.cjs` il segno nel pannello.

Restano per dopo: cronologia sincronizzata (fase 10.9, dopo la 10.8: oggi ogni computer ha le versioni che ha visto lui, quelle arrivate a ogni giro comprese), condivisione di singoli documenti (ruoli per
oggetto, fase 10.8b), registro firmato (§6.8 del piano). *(La 10.9 è stata fatta il 17 novembre, il registro il 19, la 10.8b il 27: vedi sotto e `docs/condivisione.md`.)*

**Il server cambia indirizzo** (28 novembre 2026: un'altra porta, un nome al posto di
`localhost`). Ricollegata l'app al nuovo indirizzo con lo stesso account, gli spazi già
sincronizzati restano collegati: lo stato di uno spazio vale per l'account (il suo id), e
prende da solo l'indirizzo nuovo (`sincro::linked_state`). Prima sembravano mai
sincronizzati, e per uno spazio ricevuto da un'altra persona «Sincronizza» finiva in «lo
spazio esiste già ed è di un'altra persona».

**Una copia non collegata.** Se qui c'è uno spazio con lo stesso id di uno che sul server è
di un'altra persona (tipicamente due istanze con la stessa cartella di lavoro, o una cartella
copiata), il dialogo lo dice («sul server è di anna, che lo condivide con te, ma questa copia
non è collegata») e non offre «Sincronizza»; se non è condiviso con noi, «Sincronizza»
risponde che è di un altro account e che ogni account vuole cartelle sue (`--data`,
`--config-dir`).

## Condivisione (fase 10.8a, 17 novembre 2026)

La condivisione di spazi interi con altre persone è in `docs/condivisione.md`. Per la
sincronizzazione cambia questo:

- La chiave di uno spazio si apre dagli slot **con il portachiavi o con lo slot «utente»**
  della persona (spazi condivisi con noi): per scaricare, per il nome degli spazi sul server,
  per aprire uno spazio cifrato ricevuto.
- Se gli slot arrivati aprono una **chiave diversa** (qualcuno è stato tolto), la si adotta:
  chiave di sincronizzazione nuova, o spazio cifrato ricifrato qui; nomi delle immagini sul
  server ricalcolati; i file non cambiati qui restano allineati. `space.json` si riceve e si
  manda sempre per primo.
- Un file che non si apre (chiave che qui non c'è, file manomesso) si salta e si segnala
  nello stato dello spazio, invece di fermare tutto il giro.
- Uno spazio che sul server non c'è più per noi (eliminato, o non più condiviso) smette di
  sincronizzarsi: stato `tolto`, la copia qui resta.
- Da lettore non si manda niente; da commentatore solo i commenti (in `docs/condivisione.md`).

## Cronologia sincronizzata (fase 10.9, 17 novembre 2026)

La cronologia (revisioni e versioni con nome, `docs/revisione.md`) viaggia con lo spazio.

**Sul server** ogni revisione è un file suo, `history/<oggetto>/<revisione>.json`:

```text
{"spazio", "oggetto", "rev", "busta"}
busta (chiave dell'oggetto, HKDF(DEK, oggetto, generazione 0); dati associati
       spazio, oggetto, "storia/<rev>"):
  {"revisione": {…come in revisions.jsonl…}, "blocchi": [blocchi nuovi]}
```

- I **blocchi** sono quelli che la revisione usa e che la revisione precedente non usava
  (contando solo le revisioni che non si eliminano: le versioni con nome si possono
  eliminare, e un'altra revisione non deve dipendere da loro). Chi riceve unisce i blocchi
  di tutte: una revisione si legge quando sono arrivate anche quelle prima.
- Il server controlla la forma come per gli altri file: solo quei quattro campi (più
  `generazione` e `condivisione`, sotto), gli id uguali a quelli del nome del file, una
  busta. Lo scrive chi può modificare lo spazio.
- **Chi riceve dei documenti** (29 novembre 2026): la busta è chiusa con la chiave dell'oggetto
  della generazione in cui è nata la revisione, e del documento condiviso da cui viene
  (`"generazione"`, `"condivisione"` nel file, se non sono 0 e lo spazio). Chi ha ricevuto il
  documento da editor ne trova le chiavi nel suo file di condivisione (`"h"` di ogni oggetto)
  e il server gli lascia leggere la cronologia degli oggetti che vede
  (`docs/condivisione.md`).

**Nessun conflitto.** Le revisioni di più computer si sommano (`Store::merge_revisions`):
una revisione nuova si aggiunge, una cambiata altrove (versione rinominata) sostituisce
quella con lo stesso id, una eliminata altrove si toglie. L'elenco resta in ordine di data;
se la revisione arrivata è la più recente, si aggiunge in fondo ai file senza riscriverli.

**Cosa si manda.** L'app tiene, per ogni oggetto, le revisioni viste l'ultima volta (id e
impronta della riga) con data e dimensione di `revisions.jsonl`: rilegge solo i file
cambiati. Una revisione nuova o cambiata parte; una che qui non c'è più si elimina sul server.
La cronologia parte dopo gli oggetti e si riceve dopo di loro. Un computer che scarica uno
spazio riceve anche tutte le versioni di prima.

**Da dove arriva.** Le revisioni nuove portano il nome del computer (`da`, quello dato
collegandolo al server). Nella «Cronologia e versioni…» una revisione nata su un altro
computer dice «da Computer di Anna» al posto delle persone. Ciò che arriva dal server non
lascia più una revisione «Modifica esterna»: la cronologia di quel cambiamento arriva
dall'altro computer. I blocchi cambiati perdono l'autore di qui, come per le modifiche
esterne.

Prove: `crates/cs-web/tests/sincro.rs` (`la_cronologia_viaggia_con_lo_spazio`): versioni
salvate prima di sincronizzare che arrivano sul secondo computer (con il testo di allora e
«da Computer A»), niente «modifica esterna», una versione salvata sull'altro computer,
rinominare ed eliminare una versione (la versione dopo si legge ancora), un giro in più che
non manda niente, uno spazio cifrato con la cronologia cifrata sul disco e sul server;
`crates/cs-sync/src/tests.rs` per la forma del file.

### Eliminare la cronologia: qui, dal server, ovunque (5 dicembre 2026)

Dal menu ⋮ di un elemento, **«Elimina la cronologia…»** (di chi gestisce lo spazio, come
eliminare una versione; non in uno spazio cifrato bloccato). Serve soprattutto a liberare la
quota sul server. Il dialogo chiede:

- **di quali elementi**, se l'elemento ne contiene altri con un testo: solo quello, o anche
  tutto ciò che contiene (i commenti non hanno cronologia);
- **dove**: *dal server* (scelta di partenza in uno spazio sincronizzato), *da questo
  computer*, *da tutti e due*. In uno spazio che non si sincronizza, solo da qui.

Mostra quante revisioni ci sono qui (e quanto occupano) e sul server.

**Cosa resta.** Il testo e i suoi autori (`state.json` resta: si tolgono solo
`revisions.jsonl` e `blocks.jsonl`, `Core::clear_history`). Dalla modifica dopo la
cronologia riparte.

**Come lo segue la sincronizzazione.** Due insiemi nello stato dello spazio
(`sync/<spazio>.json`):

- `storia_solo_qui`: revisioni tenute solo su questo computer (eliminate *dal server*). Per il
  giro non esistono: non partono, e quelle che il server aveva si eliminano (come una revisione
  tolta qui). Quello che il server elenca per loro si ignora. Una revisione nuova dopo
  manda tutti i suoi blocchi, senza contare quelli di revisioni tenute solo qui, che il server
  non ha (`history_bundle`); senza, sugli altri computer arrivava senza testo.
- `storia_solo_server`: revisioni eliminate *da questo computer* che il server tiene. La loro
  eliminazione non parte e non si riscaricano, nemmeno quando il cursore riparte da zero.
  Eliminate poi sul server (da un altro computer), escono dall'insieme.

*Da tutti e due* toglie le revisioni qui e le elimina sul server, anche quelle tenute prima
solo là. Le eliminazioni partono con il giro dopo, svegliato subito; il dialogo lo fa con il
giro fermo (`running`), così stato e file cambiano insieme. Sul server una revisione eliminata
resta solo come tombstone, e la quota si libera subito.

**Gli altri computer.** Una revisione eliminata dal server sparisce anche dagli altri
computer collegati (se lì non è cambiata), come ogni eliminazione: per tenerla su un altro
computer, prima va eliminata *da questo computer* lì.

API: `GET …/objects/{id}/history/uso?figli=` (`oggetti`, `revisioni`, `byte`, `contenuti`,
`sincronizzato`, `revisioni_server`), `POST …/objects/{id}/history/elimina` con
`{"dove": "qui" | "server" | "ovunque", "figli": bool}`.

Prove: `cs-core` `cronologia_eliminata_di_un_elemento_o_dell_albero`; `tests/sincro.rs`
`eliminare_la_cronologia_qui_dal_server_o_ovunque` (solo qui e il server la tiene senza
rimandarla; dal server con i figli, qui resta, la quota scende, l'altro computer la perde, una
versione nuova arriva intera — fallisce senza la correzione di `history_bundle`; ovunque; uno
spazio non sincronizzato); e2e `sincro.cjs` (il dialogo dal menu ⋮, dal server).

## Chi ha cambiato che cosa (20 novembre 2026)

- **Firma.** Nell'app collegata a un server, le modifiche le firma l'account del collegamento
  (`Actor::author`): `created_by` e `updated_by` nei file, `by` delle revisioni, autori dei
  blocchi, autore dei commenti e `deciso_da` dei suggerimenti. L'utente dell'app resta quello
  implicito della modalità locale (schema, tag, cestino non cambiano). Senza collegamento non
  si firma niente. Un oggetto arrivato dalla sincronizzazione attribuisce i blocchi cambiati a
  chi l'ha firmato (`updated_by`, all'ora di `updated`).
- **Nomi.** `GET /api/sync/stato` manda anche `persone`: `{id: {username, nome}}` dei
  proprietari e dei membri degli spazi dell'account. A ogni giro l'app li tiene in `nomi.json`
  nella cartella di configurazione (si aggiungono, non si tolgono: la cronologia vecchia ha
  ancora i nomi). Nella cronologia, negli autori dei blocchi e nei commenti l'app mostra «Tu»
  per sé e il nome per gli altri («un'altra persona» se non lo sa); nei dettagli «Modificato
  … da Bruno» quando l'ultima modifica è di un altro.
- Prove: `cs-core` `le_modifiche_le_firma_l_account_del_collegamento`, `cs-web/tests/condivisione.rs`
  (Bruno scrive e commenta, Anna vede «Bruno»; Anna risponde, Bruno vede «Anna»).

## Registro dello spazio (19 novembre 2026)

Le buste proteggono ogni file da solo: il server non ne cambia il testo e non lo sposta in un
altro posto. Non impediscono però di **togliere** un file, di rimandarne una **versione
vecchia** o di inventare un'**eliminazione**. Il registro (§6.8 del piano) chiude questo
buco.

**Cos'è.** Un file `registro.json` nello spazio sul server: `{"formato": 1, "busta": …}`. La
busta, con una chiave derivata da quella dello spazio (`HKDF(DEK, id dello spazio,
"scrivistorie 1 registro")`, dati associati `aad(spazio, None, "registro")`), contiene:

```json
{ "versione": 7, "file": { "space.json": {"rev": 12, "impronta": "…"},
                           "objects/<id>.json": {"rev": 40, "impronta": "…"},
                           "objects/<id2>.json": {"rev": 41} } }
```

Per ogni file dello spazio la versione sul server e l'impronta (BLAKE3 dei byte sul server);
senza impronta, il file è eliminato. La cronologia (`history/…`) non c'è: le revisioni si
sommano e ognuna ha la sua busta. Il server controlla solo la forma; lo scrivono proprietario,
editor e commentatori (non i lettori), lo elimina solo il proprietario.

**Chi scrive.** Dopo aver mandato dei file, l'app scrive il registro con quei file (versione
data dal server e impronta di ciò che ha mandato), sopra quello che conosce (`base`): una
voce si sostituisce solo con una versione più nuova, la versione del registro cresce di uno.
Se un altro computer l'ha appena scritto, si prende il suo e si riprova al giro dopo. Uno
spazio che non ha ancora un registro lo riceve dal primo computer che scrive (con i file che
il server ha in quel momento: fiducia al primo uso).

**Chi riceve** (`crates/cs-web/src/registro.rs`, `sincro::pull`): `space.json` per primo (può
portare una chiave nuova), poi il registro, poi il resto. Per ogni modifica:

| La modifica rispetto al registro | Cosa succede |
|---|---|
| stessa versione, stessa impronta (anche dei byte scaricati) | si applica |
| più nuova del registro | **aspetta**: non si applica finché il registro non la conferma (di solito arriva nello stesso giro) |
| più vecchia di quella registrata | non si applica; si chiede quella registrata |
| stessa versione, contenuto o stato diverso | **allarme**, non si applica |

Dopo la ricezione, ciò che il registro dà più nuovo di quello che si ha (modifiche in attesa
ora confermate, o che il server non aveva mandato) si chiede e si applica se torna; se il
server manda una versione più vecchia, un contenuto diverso o niente, **allarme**. Una
modifica in attesa da più di un giorno diventa un allarme (qui il file resta com'era). Un
**registro più vecchio** di quello già visto, due registri diversi con la stessa versione,
o un registro che non si apre: allarme, e si tiene quello già visto (chi scrive lo
sostituisce con quello giusto).

**Chiavi vecchie.** L'app ricorda un'impronta di ogni chiave che lo spazio ha avuto. Un
`space.json` che apre una chiave vecchia (il server rimanda quello di prima che qualcuno fosse
tolto, con la chiave che quella persona ha ancora) non si adotta: allarme, e il proprietario
rimanda il suo.

**Allarmi.** Nel pannello lo spazio ha ⚠ con il motivo; in «Sincronizzazione…» c'è l'elenco,
con «Ho visto» (`DELETE /api/sincro/spazi/{id}/allarmi`). `GET /api/sincro` dà per ogni spazio
`allarmi` e `in_attesa` (quante modifiche aspettano il registro).

**Cosa non scopre.** Un server che da un certo momento mostra a tutti una copia ferma dello
spazio, senza le modifiche di nessuno: ognuno vede un registro coerente con i file che ha. E
da solo non dice *chi* ha scritto cosa: lo dicono le firme (sotto).

**Da sapere.** Tutti i computer che scrivono in uno spazio devono avere questa versione
dell'app: le modifiche di un'app più vecchia (che non scrive il registro) restano in attesa
sugli altri computer. Un server che rimanda come nuova una versione vecchia di un file blocca
anche gli invii di quel file (conflitto finché il registro non la conferma): si vede con
l'allarme dopo un giorno.

Prove: `registro.rs` (decisioni, busta, unione, versioni), `cs-sync` (forma e permessi del
file), `crates/cs-web/tests/sincro.rs` (`il_registro_scopre_un_server_che_bara`: versione
vecchia rimandata come nuova, eliminazione inventata, registro vecchio, registro manomesso;
il lavoro vero continua), `crates/cs-web/tests/condivisione.rs` (`space.json` di prima di una
chiave nuova rimandato dal server).

## Firme (21 novembre 2026)

Il registro protegge dal server, ma chi ha la chiave dello spazio (ogni editor) può scrivere
in un file `updated_by` = Anna anche se l'ha scritto Bruno. Le firme dicono chi ha davvero
mandato ogni versione. Il JSON degli oggetti non cambia: le firme stanno accanto alle versioni.

- **La chiave.** Ognuno ha una chiave di firma ibrida, ML-DSA-65 + Ed25519, ricavata dal suo
  portachiavi (`docs/cifratura.md`, «Firme»): uguale su tutti i suoi computer. L'app la
  conserva come la chiave del collegamento (portachiavi del sistema, o `firma.chiave` leggibile
  solo dall'utente) per firmare anche con il portachiavi degli spazi chiuso; senza (portachiavi
  mai aperto su quel computer) manda senza firma. La chiave pubblica si pubblica a ogni avvio
  della sincronizzazione (`PUT /api/sync/chiave-firma {alg, chiave}`; una per persona, non quella
  di un altro account); `GET /api/sync/chiavi/{utente}/firma` la dà.
- **Cosa si firma.** Ogni voce mandata (`invia`: oggetti, immagini, `space.json`, cronologia,
  registro, anche le eliminazioni) porta `firma`: la firma, contesto `versione`, di
  `id dello spazio ‖ chiave del file ‖ 0 ‖ impronta` (BLAKE3 dei byte sul server; vuota per
  un'eliminazione). Il server la conserva con la versione, a nome di chi l'ha mandata
  (colonne `firma`, `firmatario` di `sync.db`, aggiunte da sole agli archivi di prima), e la
  ridà con `scarica` (`firma`, `firmatario`). Non la controlla: lo fanno le app.
- **Il registro** dice, per ogni file che chi scrive ha firmato, chi l'ha firmato (`da`). Così
  il server non può togliere una firma senza che si veda.
- **Chi riceve** controlla la firma con la chiave di quella persona: vista la prima volta sul
  server e poi ricordata (`firme.json` nella cartella di configurazione, come le chiavi X-Wing
  in `persone.json`).

  | La versione arrivata | Cosa succede |
  |---|---|
  | firma valida, con la chiave ricordata | si applica; la versione è **firmata da** lei |
  | senza firma (app di prima, o senza chiave di firma) | si applica, **non verificata** |
  | firma valida con una chiave **nuova** di quella persona | si applica, non verificata, finché non si accetta la chiave nuova |
  | firma che non torna (file cambiato, o il server dice che l'ha mandata un altro) | **allarme**, non si applica |
  | il registro dice che l'ha firmata X, ma la firma manca o è di un altro | **allarme**, non si applica |

- **Chiave cambiata.** Se il server dà per una persona una chiave diversa da quella ricordata
  (ha rifatto il portachiavi, o il server bara), «Sincronizzazione…» lo dice con le due
  impronte e **Accetta la chiave nuova** (`POST /api/sincro/firme/{utente}/accetta`), da
  premere dopo averle confrontate a voce. La propria chiave vale sempre.
- **Chi ha scritto cosa.** I blocchi cambiati in una versione arrivata sono di chi l'ha firmata
  («Mostra gli autori»), non di chi dice il file; senza firma verificata, come prima, di
  `updated_by`. Nei dettagli «Modificato … da Bruno ✓» (firma verificata) o «(firma non
  verificata)»: conta chi ha firmato l'ultima versione arrivata, se il file qui non è cambiato
  dopo. Nella «Cronologia e versioni…», le revisioni arrivate da un altro computer dicono
  «firmata da Anna ✓» o «⚠ firma non verificata» (una revisione nata su un'app non ancora
  collegata è di chi poi l'ha mandata e firmata).
- **Cosa non fa.** Prova chi ha mandato una versione, non chi ha battuto ogni carattere; chi ha
  la chiave dello spazio può ancora scrivere, ma non a nome di un altro. Le versioni mandate
  prima delle firme, o da app senza chiave di firma, restano non verificate.
- Prove: `cs-crypto` (`firme_ibride`), `cs-sync` (`firme_conservate_con_le_versioni`, anche un
  archivio di prima), `crates/cs-web/tests/condivisione.rs` (Bruno scrive e Anna vede «Bruno ✓»;
  l'app di Bruno scrive nel file che è stata Anna e i blocchi restano di Bruno; il server dice
  che una versione di Bruno l'ha mandata Anna: allarme; il server toglie la firma: allarme;
  chiave nuova da accettare), `crates/cs-web/tests/sincro.rs` (cronologia firmata).

## Note di aggiornamento (29 novembre 2026)

- Il **registro** non dà più un falso allarme («il server non manda un file che il registro
  dà presente») quando il proprietario elimina un file di condivisione: un file scritto o
  eliminato da qui, che il registro non ha ancora, aspetta il registro di questo giro
  (`da_registrare`), sia nell'elenco delle modifiche sia nella verifica del registro.
- File che non entrano nel registro: oltre a `registro.json` e alla cronologia, le richieste
  di condivisione `richieste/<persona>.json` (le scrive chi ha dei documenti, le applica e le
  elimina il proprietario, firmate: `docs/condivisione.md`).
- `GET /api/sync/stato` dice per ogni spazio anche `esporta`, `condivide`, `cessione` e
  `cessioni_documenti` (`docs/condivisione.md`, «Permessi, ricondivisione e cessioni»).

## Chiavi firmate dal proprietario (30 novembre 2026)

Dalla revisione di sicurezza del 30 novembre (A1). Prima un server ostile poteva far
adottare all'app una **chiave dello spazio scelta da lui**:

- uno slot «utente» lo può fabbricare chiunque conosca la chiave pubblica della persona
  (X-Wing non dice chi ha chiuso la busta), e la chiave pubblica la pubblica l'app;
- `open_slots` provava lo slot del portachiavi e, se non si apriva (il server ne guastava la
  busta), lo slot «utente», anche negli spazi propri;
- la firma di `space.json` dava al più un allarme: il file si applicava comunque, e una chiave
  diversa si adottava (`adopt_new_key`), con lo spazio ricifrato e rimandato con quella;
- al primo download (`download_space`, e il nome degli spazi sul server) la firma non si
  guardava affatto.

Ora:

| | Cosa vale |
|---|---|
| **Spazio nostro** | solo lo slot del nostro portachiavi (`open_slots` con `own`), che scrive solo chi ha la chiave principale; mai uno slot «utente» |
| **Spazio ricevuto** | lo slot «utente», ma una chiave **nuova** solo se `space.json` è firmato dal proprietario (`Verificata`), con la sua chiave di firma ricordata |
| **Firma che non torna** | `space.json` non si applica (prima: allarme e applicato) |
| **`space.json` non firmato da chi lo scrive, stessa chiave** | nome e ordine sì (il nome è in una busta con la chiave che si ha), gli slot no; nel nostro spazio si rimanda il nostro sopra la versione del server |
| **Chiave nuova non firmata** | allarme («chiave nuova non firmata dal proprietario»), la chiave resta quella di prima; nel nostro spazio si rimanda il nostro |
| **Primo download di uno spazio ricevuto** | `space.json` dev'essere firmato dal proprietario, altrimenti 409 `unsigned_space` («si potrà scaricare quando il proprietario avrà sincronizzato con una versione aggiornata») |

Tenere la chiave di prima è sicuro: ciò che si manda resta cifrato con una chiave che il
server non ha. La chiave di firma del proprietario si impara la prima volta dal server (come
le altre, `firme.json`): dal 30 novembre il dialogo «Sincronizzazione» ne mostra l'impronta da
confrontare (`docs/condivisione.md`, «L'impronta della firma del proprietario»).

In `cs-crypto` (`slot.rs`): `SpaceSlots::check` rifiuta gli slot doppi (due per lo stesso
portachiavi o persona, due password); `open_with_keyring`, `open_as_user` e
`open_with_password` provano tutti gli slot che corrispondono, non solo il primo.

**Spazi condivisi prima delle firme.** Il proprietario, se il suo `space.json` sul server
risulta mandato senza firma (prima del 21 novembre, o da un computer senza chiave di firma), lo
rimanda firmato al primo giro: così chi lo riceve può scaricarlo.

**Da sapere.** Un `space.json` cambiato da un nostro computer che non ha mai aperto il
portachiavi (quindi senza chiave di firma) e con slot diversi da quelli di qui viene
sovrascritto con il nostro: per cambiare gli slot (password dello spazio, persone) serve
comunque il portachiavi, che porta con sé la chiave di firma.

Prove: `crates/cs-web/tests/condivisione.rs`
(`server_ostile_non_cambia_la_chiave_dello_spazio`: spazio proprio con lo slot del
portachiavi guastato e uno slot «utente» falso, spazio ricevuto con lo slot di Bruno
sostituito, una chiave nuova vera firmata da Anna che vale ancora, primo download rifiutato e
poi riuscito); `crates/cs-crypto/src/tests.rs` (`slot_doppi_e_slot_guasti`).

## Server spento: il pannello resta calmo (6 dicembre 2026)

Con il server di sincronizzazione spento, la colonna di sinistra si ricaricava a ogni
tentativo del giro (ogni 10, 20, 40… secondi). Quando il server tornava, il segno ⚠ restava
accanto agli spazi finché non si faceva «Cerca il server» o «Sincronizza ora». C'erano due cause.

- **Il segno nel pannello** (`SyncEngine::set`): ogni giro mette lo spazio `in_corso`, che
  contava come segno «calmo», poi `offline`. Quindi a ogni tentativo il segno cambiava e partiva
  `sync_status` (che ricarica il pannello). Al ritorno del server invece il passaggio
  `offline` → `in_corso` era silenzioso e `in_corso` → `ok` non cambiava segno: il pannello non
  si ridisegnava più. Ora `in_corso` è di passaggio e non cambia il segno; il confronto si fa
  con l'ultimo segno mostrato (`shown`). Prima del primo avviso il pannello mostra il segno
  calmo, quindi solo un avviso fa ridisegnare.
- **Il ruolo senza server** (`sync_all`): se `GET /api/sync/stato` non rispondeva, il ruolo di
  ripiego era «proprietario». Uno spazio ricevuto in lettura diventava così modificabile qui (e
  `sync/<spazio>.json` lo salvava) finché il server non tornava. Ogni cambio, all'andata e al
  ritorno, ricaricava il pannello. Ora vale il ruolo salvato; «proprietario» solo per gli stati
  senza ruolo (salvati prima che i ruoli esistessero).

Al ritorno del server il segno torna ☁ al primo giro riuscito: al più dopo due minuti, o subito
con «Cerca il server». Prova: `crates/cs-web/tests/condivisione.rs`
(`server_spento_e_riacceso_il_pannello_resta_calmo`: server spento e riacceso sulla stessa
porta; tre tentativi falliti danno un solo avviso, Bruno resta lettore, il primo giro riuscito
toglie l'avviso).

## Proposte d'intervallo e app vecchie (6 dicembre 2026)

«Dividi…» (`docs/revisione.md`) crea proposte di eliminazione di più blocchi insieme
(`Eliminazione` con `blocchi`, `prime`, `copiati_in`), che viaggiano come gli altri commenti.
Un'app di prima del 6 dicembre che ne riceve una la mostra ancorata al primo blocco e, se si
prova ad accettarla, si ferma con «proposta senza base» (il campo `prima` è vuoto apposta):
niente viene eliminato. Va aggiornata per accettarle.

## Corse tra controlli e blocco di scrittura (14 dicembre 2026)

Dalla revisione EN (F10):

- `apply_ops`, `move_object` e `trash_object` controllano il permesso con il blocco dello
  scrittore già preso. Prima lo controllavano fuori: un ruolo tolto (lettore, commentatore)
  mentre il lotto aspettava il blocco, per esempio dietro un giro della sincronizzazione, non lo
  fermava. `trash_object` fa anche un primo controllo prima di creare il cestino.
- `apply_synced_deletion` (un oggetto eliminato su un altro computer) non toglie e rimette più
  i limiti di lettore e commentatore dello spazio ricevuto: l'eliminazione semplicemente non li
  guarda (`trash_object_with`). Prima, nel frattempo, una modifica fatta qui passava, e un ruolo
  cambiato da un altro giro tornava quello di prima.
- `create_synced_space` guarda se lo spazio c'è già con il blocco preso: due giri non lo creano
  due volte, e la chiave non si apre per uno spazio che c'è già.
- `import_space_dir` (archivio git) ricontrolla il permesso sullo spazio con il blocco preso.
- Il segno «arrivato dalla sincronizzazione» (`synced_writes`) si toglie a ogni esito di
  `handle_file_change`, anche con il file invariato: prima restava, e la modifica successiva
  fatta fuori dall'app passava per una arrivata dalla sincronizzazione. E si mette solo quando la
  scrittura dell'oggetto arrivato è riuscita (con il blocco ancora preso): prima si metteva prima
  di scrivere, e una scrittura fallita lo lasciava.

Cambi di ruolo e lotti: `set_remote_role` e `set_remote_object_roles` non prendono il blocco
dello scrittore, e non serve. Un lotto controlla il permesso e scrive tenendo il blocco: un cambio
di ruolo arrivato mentre il lotto lo tiene vale come avvenuto dopo il lotto, e il lotto seguente
vede il ruolo nuovo. Con il blocco anche nei setter il risultato sarebbe lo stesso.

Prove (`cs-core`): `permesso_tolto_durante_il_lotto` (la corsa non si riproduce senza
affidarsi ai tempi: il test prova, con un autorizzatore che guarda il blocco, che il permesso
che decide si controlla sotto il blocco, e che con il ruolo di lettore il lotto si rifiuta),
`eliminazione_sincronizzata_non_toglie_la_sola_lettura`, `synced_writes_pulito_se_invariato`,
`synced_writes_pulito_se_la_scrittura_fallisce`, `spazio_sincronizzato_creato_due_volte` (il test
tiene il blocco, fa partire la creazione e intanto scrive lo spazio: la creazione deve dire «c'è
già»), `importazione_della_cartella_autorizzata_sotto_il_blocco`.

## Spazi senza ruolo e risposte a pezzi (20 dicembre 2026)

- Uno spazio **nostro** il cui stato è di prima dei ruoli (`ruolo` vuoto), sparito dal server, si
  prendeva per uno spazio ricevuto a cui era stato tolto l'accesso: la copia si eliminava senza
  cestino. Ora resta (`sincro::is_own`). Prova: `tests/sincro.rs`
  `uno_spazio_nostro_senza_ruolo_non_si_elimina`.
- `/scarica` manda al più 64 MB per risposta e con `altre: true` dice che il resto va richiesto:
  l'app non lo faceva, e i file rimasti fuori (immagini grandi) sembravano assenti. Ora
  `sincro::download` va avanti finché ce ne sono. Prova:
  `scarica_anche_i_file_che_non_entrano_nella_risposta`.

## Uno spazio che sta arrivando (21 dicembre 2026)

Uno spazio appena scaricato ha il nome provvisorio («Spazio sincronizzato») finché il primo giro
non porta il suo `space.json`; nell'elenco degli spazi non si capiva che stava arrivando.

- `ui::sync_badge` dà il segno `in_corso` a uno spazio collegato il cui stato non ha ancora un
  `ultimo` (il primo giro non è finito), se non c'è un errore da mostrare. Il pannello mette
  l'icona di attesa al posto di ☁ e la riga «Sincronizzazione in corso…»; la pagina iniziale la
  mette sotto il nome. Finché c'è quella riga, l'elenco si rilegge ogni 2,5 secondi
  (`watchSyncing` in `main.js`). Prova: `lo_spazio_al_primo_giro_si_vede_in_corso`
  (`tests/sincro.rs`).
- Nel dialogo «Sincronizzazione» lo stato `in_corso` è un'etichetta con l'icona di attesa, non più
  un «in corso…» grigio in mezzo alla nota; «Scarica» e «Sincronizza ora» mostrano l'attesa nel
  pulsante («Scaricamento in corso…»). Le parole «sincronizzato» ed «errore» del dialogo erano
  scritte in italiano nel codice: ora sono tradotte.

## Risposte interrotte e rilettura (21 dicembre 2026)

Sul telefono, con il server vero, gli spazi grandi arrivavano a metà: «sincronizzato», ma con il
nome provvisorio e un file solo; quelli piccoli arrivavano interi. Riprodotto con una rete lenta
(0,8 MB/s): il giro finiva `ok` con 1 file ricevuto su 24 e 20 allarmi «il server non manda un
file che il registro dà presente».

- **La causa.** `Remote::json` leggeva il corpo della risposta con `unwrap_or(Null)`: una
  risposta interrotta a metà (il tempo massimo di 30 secondi per richiesta, o la rete che cade)
  diventava una risposta vuota. `download` la prendeva per «il server non ha questi file», il
  giro finiva `ok`, il cursore andava oltre e il registro dava l'allarme.
- **Ora** un corpo interrotto è un errore di rete (`server_unreachable`), e `download` rifiuta
  una risposta senza `voci`: il giro non finisce `ok` e il cursore resta dov'era. Le richieste
  che portano file (`scarica`, `invia`) hanno 10 minuti invece di 30 secondi
  (`TRANSFER_TIMEOUT`): una risposta arriva fino a 64 MB. Prova:
  `una_risposta_interrotta_non_finisce_ok` (`tests/sincro.rs`, con una rete che taglia le
  risposte lunghe); senza la correzione fallisce.
- **Le copie già rovinate.** Il registro fa richiedere i documenti e le immagini che mancano, ma
  non `space.json` (il nome) né la cronologia. `SpaceState::riletto`: il primo giro dopo
  l'aggiornamento rilegge l'elenco del server dall'inizio, una volta (`RILETTURA`), e scarica
  ciò che manca o è diverso. Stessa prova, seconda parte; anche i documenti ricevuti rileggono.
  Gli allarmi dati per errore restano finché non si preme «Ho visto».

## Chiave nuova, sigillatore vecchio (21 dicembre 2026)

Sul telefono, nello spazio più grande, 1164 documenti su 1291 davano «campi non si apre (chiave
sbagliata o file manomesso)» e lo spazio aveva il nome provvisorio. La chiave di sincronizzazione
era la stessa sul computer e sul telefono; le copie sul server di quei documenti non si aprivano
con quella chiave nemmeno sul computer. Erano tutti i documenti non più toccati dal 2 dicembre,
la sera in cui lo spazio era stato sincronizzato di nuovo, con un altro server, senza riavviare
l'app: chiave nuova alle 23:52:25, tutti i file rimandati nel minuto dopo.

- **La causa.** `Sealer::unlocked` (`cs-store/src/sigillo.rs`) apriva lo spazio con la chiave
  data solo la prima volta; dopo usava quella in memoria e ignorava la chiave passata.
  `start_space` e `download_space` salvano una chiave nuova senza `sealer.forget`: fino al
  riavvio dell'app oggetti, nome dello spazio in `space.json` e nomi delle immagini sul server si
  sigillavano con la chiave vecchia. Il computer non se ne accorge (ha i file in chiaro); gli
  altri dispositivi, con la chiave degli slot, non li aprono.
- **Ora** `Sealer::unlocked` confronta la chiave: se è un'altra, chiude lo spazio (chiavi e buste
  in memoria) e lo riapre con quella. Prove: `con_una_chiave_nuova_si_sigilla_con_quella`
  (`cs-store`) e `con_un_server_nuovo_si_sigilla_con_la_chiave_nuova` (`tests/sincro.rs`: un
  server, poi un altro senza riavviare, un secondo dispositivo scarica; senza la correzione vede
  «Spazio sincronizzato»).
- **Le copie già sul server.** `reseal_old_key`, una volta (`SpaceState::sigilli`), negli spazi
  nostri in chiaro: gli oggetti la cui base (la copia del server) non si apre con la chiave di
  adesso, e `space.json` e le revisioni (che non hanno una base da controllare), si rimandano.
  Stessa prova, seconda parte. Le immagini no: il loro nome sul server dipende dalla chiave, e
  rimandarle è un lavoro a parte (nessun errore sulle immagini nel registro del telefono).
- **Risposte più piccole.** `scarica` teneva in memoria fino a 64 MB di file in base64, due
  volte, sul server e sul telefono. Ora il server si ferma a 16 MB (`MAX_RISPOSTA`, un file più
  grande va da solo) e l'app chiede 25 file per volta (`DOWNLOAD_CHUNK`). Nel registro del
  telefono, dopo una `scarica` caduta a 49 secondi, ogni richiesta è fallita subito per 4 minuti:
  se il server si è riavviato per la memoria lo dice il suo registro (non verificato).
- `remote_err` scrive la catena intera delle cause: «error sending request» da solo non diceva
  se la connessione era stata chiusa, rifiutata, o se il TLS non era andato.

## La conferma si apre all'indirizzo scritto (23 dicembre 2026)

Il server manda all'app l'indirizzo completo della pagina di conferma, composto con il suo
indirizzo pubblico (`--url`, `SCRIVISTORIE_URL`). Un server che ha cambiato nome, ma ha ancora
configurato il vecchio, mandava il browser al sito vecchio. Ora l'app apre `/collega` all'indirizzo
scritto dalla persona (`confirm_url` in `collegamento.rs`). Resta quello del server solo se si è
scritto `http://` e il server ha `https://`. L'indirizzo configurato va comunque corretto: serve
per i link delle mail e degli inviti. Prova: `la_conferma_si_apre_all_indirizzo_scritto`.
