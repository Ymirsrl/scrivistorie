# Utenti, accesso e permessi (fase 8)

Stato: **fatta**. Questo documento raccoglie le decisioni, com'è fatta e cosa resta.

## Decisioni

- **Due modalità** (dalla fase 10.0 due eseguibili: `scrivistorie` per l'app,
  `scrivistorie-server` per il server; vedi `docs/fase10-piano.md`).
  - *Locale* (l'app sul computer): nessun accesso, un solo utente implicito (`Actor::local()`,
    uuid nil) con tutti i permessi, protetto dal token di avvio e dal controllo dell'`Origin` come
    prima. Non cambia niente.
  - *Server* (`scrivistorie-server --data <cartella>`): più persone, si entra con un account. L'app sul
    computer si autenticherà solo per sincronizzare con un server (fase 10), con una chiave API o
    nome e password.
- **Account creati dall'amministratore.** Niente registrazione libera: un account nasce da un
  invito (link valido 7 giorni). Il primo amministratore nasce dall'invito stampato all'avvio
  quando non c'è nessun account. Niente accesso esterno (OAuth, LDAP).
- **Password Argon2id** (parametri predefiniti della crate `argon2`) con **sessione del browser**
  (cookie `cs_session`, 30 giorni, `HttpOnly`, `SameSite=Lax`, `Secure` dietro un proxy HTTPS che
  manda `X-Forwarded-Proto: https`).
- **Chiavi API** per la sincronizzazione: `Authorization: Bearer csk_…`. Dal 27 novembre
  2026 non si creano più a mano dal profilo (con i contenuti cifrati e l'editor spento sul
  server non servivano a niente); quelle create prima restano nell'elenco e si revocano. Dalla fase 10.7 le chiavi dei
  computer con l'app collegata (`docs/sincronizzazione.md`) nascono dal collegamento con il
  codice (`/collega`), sono segnate «dispositivo» (`api_keys.device`, `system.db` v4) e nel
  profilo si «scollegano».
- **Ruoli per spazio e per documento**: proprietario, editor, commentatore, lettore. Un ruolo
  si dà a tutto lo spazio (membri) o a un documento; quello dato a un documento vale per lui e
  per tutti i suoi discendenti nell'albero, anche quelli aggiunti dopo. (Cambia la decisione
  iniziale del formato, che metteva i permessi solo sugli spazi.)
- **I ruoli si sommano**: su un documento vale il più forte tra il ruolo nello spazio e quelli
  dati al documento o ai suoi antenati. Un ruolo su un documento aggiunge, non toglie: per
  dare a qualcuno solo una parte, non lo si mette tra i membri dello spazio.
- **Gli amministratori non vedono gli spazi degli altri**: gestiscono account, inviti e pacchetto
  standard, non i contenuti.
- **Uno schema per utente**: ogni spazio usa lo schema (tipi, campi, relazioni) del suo
  proprietario, anche per chi ci lavora da membro.
- **Un cestino per utente**: ciò che si elimina da uno spazio va nel cestino del proprietario,
  anche quando lo elimina un editor; solo il proprietario ripristina o elimina per sempre.

## Ruoli e permessi

| Permesso | Lettore | Commentatore | Editor | Proprietario |
|---|:-:|:-:|:-:|:-:|
| leggere lo spazio (`SpaceRead`) | ✓ | ✓ | ✓ | ✓ |
| commentare, rispondere, risolvere (`Comment`) | | ✓ | ✓ | ✓ |
| eliminare i propri commenti | | ✓ | ✓ | ✓ |
| eliminare i commenti degli altri | | | | ✓ |
| proporre modifiche al testo (suggerimenti) e ritirare le proprie | | ✓ | ✓ | ✓ |
| creare documenti, modificare campi e relazioni, spostare (`ObjectCreate/Edit`) | | | ✓ | ✓ |
| cambiare il testo, accettare o rifiutare i suggerimenti, ripristinare una revisione (`TextEdit`) | | | nei documenti che ha creato | ✓ |
| eliminare documenti, cioè spostarli nel cestino (`ObjectDelete`) | | | | ✓ |
| rinominare, eliminare, condividere lo spazio (`SpaceManage`) | | | | ✓ |

Il testo è dell'autore (decisioni del 10 novembre 2026): il proprietario, e per un
documento anche chi lo ha creato (`created_by`). Un editor scrive quindi nei documenti che
crea; negli altri cambia il testo solo con proposte, perché l'editor dell'app è sempre in
modalità revisione per lui. Un editor non elimina documenti interi, nemmeno i suoi.

Sui documenti valgono le stesse righe, con il ruolo calcolato per quel documento. Chi ha solo
ruoli su documenti (nessun ruolo nello spazio):
- vede lo spazio nell'elenco ("di Anna · solo alcuni documenti");
- nell'albero ha come primo livello i documenti condivisi con lui (i più alti, se uno sta
  sotto un altro), e sotto di loro tutto;
- ricerca, elenco per tipo, grafo, collegamenti, menzioni ed eventi gli mostrano solo quei
  documenti; un riferimento verso un documento che non legge non porta da nessuna parte;
- crea elementi solo dentro i documenti che modifica, non al primo livello; sposta un
  elemento solo dove può creare;
- aggiunge immagini allo spazio se è editor di almeno un documento.

Permessi di sistema: creare spazi (`SpaceCreate`) e cambiare il proprio schema (`SchemaEdit`)
li ha ogni utente; sostituire il pacchetto standard (`SchemaAdmin`) solo un amministratore.
Un commentatore modifica il testo dei propri commenti (`apply_ops` lo ammette per un commento
di cui è l'autore).

## Com'è fatto

### `cs-users`

Dalla fase 10.1 (14 novembre 2026) account, sessioni, chiavi, inviti e registro stanno in
**`<cartella dati>/system.db`** (SQLite, WAL, permessi `0600`; versione dello schema in
`PRAGMA user_version`, un passo per versione in `cs-users/src/db.rs`):

```text
users      id, username, email, email_confirmed, name, password (PHC Argon2id),
           admin, disabled, created, last_login
sessions   hash del token → utente, creata, scadenza
api_keys   id, utente, nome, hash, creata, ultimo uso
tokens     hash, genere (invito | password), utente, admin, chi l'ha creato, scadenza
audit      quando, utente, chi, azione, dettagli (resta anche senza l'account)
```

- **Migrazione**: alla prima apertura, se il database non ha account e c'è la cartella
  `users/` della fase 8, account (con gli hash di password e chiavi), sessioni e inviti ancora
  validi passano nel database; `users/` diventa `users.bak/`. Le password di prima restano
  valide anche se oggi sarebbero troppo corte.
- I token (sessioni, chiavi, inviti) sono 256 bit casuali; si salva solo il loro hash BLAKE3.
  Nessuna cache in memoria: ogni richiesta legge il database, così la riga di comando
  (`utenti invito`, da un altro processo) e il server vedono gli stessi dati.
- **Mail**: facoltativa per gli account nati da un invito (campo nel modulo dell'invito e in
  *Il mio account…*), in minuscolo, unica tra gli account; una mail nuova è «non confermata»
  (la conferma via mail arriva con la fase 10.2). **Si entra con il nome utente o con la
  mail.**
- **Password nuove** (decisione A7 di `docs/fase10-piano.md`): almeno 12 caratteri, nessuna
  regola di composizione; rifiutate quelle comuni (elenco di 1257 password di almeno 12
  caratteri da SecLists, licenza MIT, in `cs-users/data/password-comuni.txt`), quelle con meno
  di 5 caratteri diversi e quelle che contengono nome utente, nome o mail.
- Regole di prima: nome utente 2–32 caratteri `[a-z0-9._-]` (minuscolo), l'ultimo
  amministratore attivo non si toglie né si disattiva, un account disattivato non entra e le
  sue chiavi non valgono, cambiare la password chiude le altre sessioni. Chi prova un account
  inesistente aspetta quanto gli altri (verifica su un hash finto). Freno ai tentativi: per
  indirizzo e nome utente insieme, e una verifica automatica più lunga per un account sotto
  attacco (sotto, «Captcha», 23 novembre 2026; prima, dopo 10 errori per lo stesso nome si
  aspettava un quarto d'ora da qualunque indirizzo, e chiunque poteva chiudere fuori un altro).
- **Registro** (`audit`): account creato, password cambiata o nuova da un link, mail cambiata,
  amministratore sì/no, disattivato/riattivato, migrazione.
- **Copia**: `scrivistorie-server --data <cartella> utenti copia <file>` (`VACUUM INTO`),
  coerente anche a server acceso. `system.db` è l'unico file dei dati che non si ricostruisce
  dagli spazi: va nei backup.

### `cs-store` / `cs-core`

- `space.json` ha `members: [{user, role}]` accanto a `owner` (che c'era già; in locale è nil)
  e `grants: [{object, user, role}]`, i ruoli dati ai documenti. `Role` (`proprietario`,
  `editor`, `commentatore`, `lettore`) e `SpaceMeta::role_of`. I ruoli sui documenti stanno
  in `space.json` e non nei file dei documenti: i permessi sono dello spazio, non del
  contenuto.
- `Authorizer::allows(actor, space, role, permission)`: il servizio calcola il ruolo e lo passa.
  `AllowAll` (locale) non usa i ruoli; `Roles` (server) applica la tabella sopra.
  `Actor` ha `admin`.
- Modulo `access.rs`. Il servizio ricorda proprietario, membri e ruoli sui documenti di ogni
  spazio in memoria (anche dopo l'eliminazione, perché gli ultimi eventi arrivino a chi lo
  usava).
  - `Core::role` (spazio) e `Core::role_on` (documento: risale l'albero con `parent_of`);
  - `Core::allows` / `allows_on`; `can_read` (lo spazio intero o una parte);
  - `readable_set`: per chi vede una parte, i documenti leggibili (filtra ricerca, elenco,
    grafo, collegamenti);
  - `event_visible`: il filtro degli eventi dei WebSocket;
  - `set_members`, `set_object_members`, `object_access` (chi ha accesso a un documento e da
    dove). Le modifiche emettono `SpaceMembersChanged` con gli utenti di prima e di adesso.
- Schemi per utente: `Core::schema_of(user)`, `Core::schema_for(space)` (del proprietario);
  modificare tipi e campi scrive nella cartella dell'utente che agisce
  (`schema/users/<uuid>/`). I conteggi d'uso dell'editor dello schema contano gli spazi
  dell'utente. Sostituire il pacchetto standard prova a secco i file di ogni utente.
- Cestino per proprietario: `ensure_trash(owner)`, `trash(actor)` è il proprio; in locale c'è
  un cestino solo come prima.
- ~~`Core::adopt_local(actor)`~~: tolto il 3 dicembre 2026 (il server non ha più spazi: vedi
  «Nel browser solo l'account»).

### `cs-server`

- Middleware: in modalità server l'utente viene dalla chiave API (`Authorization: Bearer`) o dal
  cookie della sessione; senza, le pagine portano a `/login?next=…` e le API rispondono 401.
  Pubbliche: `/login`, `/invito/…`, `/static/…`, `/api/version`. Il controllo dell'`Origin`
  resta. Su un server non ci sono il percorso dei file (`…/path`, `…/reveal`), il gestore dei
  file né la scelta delle cartelle (404 `local_only`); solo un amministratore spegne il server.
- Pagine: `/login` (accesso), `/logout` (POST), `/invito/<token>` (account nuovo o password
  nuova; il primo account amministratore riceve gli spazi locali).
- API (in locale rispondono 409 `local_mode`):

| Metodo e percorso | Cosa fa |
|---|---|
| `GET /api/account` | il proprio account (con mail, conferma, ultimo accesso), le chiavi (senza segreti), `min_password` |
| `POST /api/account/name` `{name}` | cambia il nome mostrato |
| `POST /api/account/email` `{email}` | cambia la mail (vuota: la toglie); diventa non confermata |
| `POST /api/account/password` `{old, new}` | cambia la password, chiude le altre sessioni |
| `DELETE /api/account/keys/{id}` | revoca una chiave (o scollega un computer); dal 27 novembre non se ne creano più a mano |
| `GET /api/people` | gli account attivi (id, nome utente, nome): per condividere e per i nomi degli autori |
| `GET /api/users` | (amministratori) tutti gli account, con mail e ultimo accesso, e gli inviti ancora validi |
| `POST /api/users/invites` `{admin}` | (amministratori) un invito: `{path, expires_days}` |
| `POST /api/users/{id}` `{admin?, disabled?}` | (amministratori) amministratore sì/no, disattiva o riattiva |
| `POST /api/users/{id}/reset` | (amministratori) un link per una password nuova |
| `GET /api/spaces/{space}/members` | proprietario, membri, il proprio ruolo e se si può cambiare |
| `PUT /api/spaces/{space}/members` `[{username, role}]` | (proprietario) sostituisce i membri |
| `GET /api/spaces/{space}/objects/{id}/members` | chi ha accesso al documento: proprietario, membri dello spazio, ruoli ereditati dagli antenati (con il titolo, se lo si legge), ruoli dati al documento |
| `PUT /api/spaces/{space}/objects/{id}/members` `[{username, role}]` | (proprietario dello spazio) sostituisce i ruoli dati al documento |
| `GET /api/schema?space=` | lo schema dello spazio (del proprietario); senza, il proprio |

- `/api/me` dice `mode: "server"` e `admin`. `GET …/objects/{id}` aggiunge `role`, il ruolo
  sul documento: l'editor sa se si modifica o si legge.

### Interfaccia

- Pagina di accesso e pagina dell'invito.
- Menu dell'utente in alto a destra: *Il mio account…* (nome, password, chiavi API), *Utenti…*
  (amministratori: inviti, amministratore sì/no, disattiva, link per una password nuova), *Esci*.
  Sulla pagina iniziale gli stessi comandi; niente cartella di lavoro.
- Menu ⋮ di un documento: *Condividi…* (proprietario dello spazio) con chi ha già accesso e da
  dove (proprietario, "da tutto lo spazio", "da «Parte prima»") e i ruoli dati al documento.
- Menu File → *Condividi lo spazio…*.
- Menu ⋮ di uno spazio: *Condividi…* per il proprietario (membri, ruoli, aggiungi per nome
  utente con suggerimenti), *Persone…* per gli altri (solo vista). Rinomina ed elimina solo per
  il proprietario; Rinomina e Sposta nel cestino degli elementi solo per chi modifica.
- Spazi condivisi: 👥 nella colonna sinistra, "di Anna · lettore" nella pagina iniziale.
- Ogni riga dell'albero porta il ruolo (`data-role`): "+" e frecce solo dove si modifica.
- Lettore: testo e dettagli in sola lettura, con una nota. Commentatore: testo in sola lettura
  con il solo pulsante 💬 nella barra, commenti con Risolvi / Rispondi / Elimina (i propri).
  Nei commenti compare l'autore.

### Iscrizione (fase 10.2, 14 novembre 2026)

Tre modalità, scelte dall'amministratore in *Utenti…* → «Iscrizioni» (o fissate nel file del
server, `[iscrizioni] modalita`, e allora bloccate nell'interfaccia):

| Modalità | Come si entra |
|---|---|
| `invito` (predefinita) | solo con un invito; anche per mail, se il server spedisce mail |
| `libera` | dalla pagina d'accesso → «Iscriviti»: mail, nome utente, nome, password, consensi; poi il link della mail e si entra |
| `approvazione` | come `libera`, ma dopo la conferma della mail l'account aspetta: gli amministratori con una mail ricevono un avviso, in *Utenti…* → «Iscrizioni in attesa» lo approvano o lo rifiutano; l'utente riceve una mail quando è attivo |

- Ci si iscrive solo se il server spedisce mail (`[mail]` nel file). Senza, le modalità
  aperte sono spente e la pagina `/iscrizione` dice che si entra su invito.
- **Stati** (`users.status`): `in_attesa` (mail da confermare: non entra; dopo 7 giorni
  l'account si elimina), `da_approvare`, `attivo`. Chi ha la password giusta ma un account non
  attivo lo vede scritto nella pagina d'accesso; chi sbaglia la password no.
- **Nessun indizio su chi è iscritto**: con una mail già usata la pagina risponde come
  sempre e alla mail arriva «hai già un account»; «password dimenticata» risponde sempre allo
  stesso modo.
- **Consensi**, quattro caselle sempre presenti, con il testo di subtracker:
  1. «Ho letto, comprendo e accetto integralmente i Termini e Condizioni d'Uso e la Privacy
     Policy.» (obbligatorio);
  2. «Ai sensi e per gli effetti degli artt. 1341 e 1342 c.c., approvo specificamente le
     clausole relative a: Modifica unilaterale del servizio, Limitazione di responsabilità,
     Sospensione account, Deroga al foro competente.» (obbligatorio; l'elenco si cambia con
     `[iscrizioni] clausole`);
  3. «Acconsento alla ricezione di comunicazioni tecniche sul servizio» (obbligatorio);
  4. «Acconsento alla ricezione di comunicazioni commerciali» (facoltativo; si dà e si
     revoca da «Il mio account»).

  **I testi**: se il file indica `[iscrizioni] termini` / `privacy` i link vanno lì; se no il
  server li pubblica da sé in `/pagina/termini` e `/pagina/privacy`, dai file Markdown
  `<data>/pagine/termini.md` e `privacy.md` (senza file la pagina dice «non ancora
  pubblicato», e all'avvio il server avvisa).

  Ogni consenso è una riga in `consents` (tipo `termini`, `privacy`, `clausole`,
  `mail_servizio`, `mail_commerciali`) con data, indirizzo IP e versione del testo:
  l'indirizzo esterno, oppure `/pagina/termini?v=<impronta>` (BLAKE3 del file, cambia se
  cambia il testo); il testo delle clausole; «sì»/«no» per le commerciali. I cambi si
  aggiungono, non sostituiscono. «Il mio account» li elenca. `[iscrizioni] domini` limita le
  mail ammesse.
- **Mail della mail**: chi cambia mail (o la dà con un invito) riceve un link di conferma al
  nuovo indirizzo; finché non conferma la mail resta «non confermata».
- **Password dimenticata** (`/password-dimenticata`): nome utente o mail; un link valido
  un'ora alla mail dell'account (la stessa pagina degli inviti, `/invito/<token>`).
- **Benvenuto** (19 novembre): quando un account è pronto (invito accettato, iscrizione
  confermata) parte «Benvenuto su Scrivistorie: come cominciare», con i primi passi: l'app
  sul computer (il token `?token=…` è dell'app di ogni computer, non arriva per mail: dove
  trovarlo), «Sincronizzazione…» con l'indirizzo del server, il codice da confermare. Gli
  stessi passi sono nella mail «approvato» e, con l'indirizzo del server, nella pagina
  iniziale del server dopo l'accesso. Un link per una password nuova (che passa dalla stessa
  pagina degli inviti) non lo manda. La pagina «Accesso non autorizzato» dell'app distingue
  l'app sul computer dall'account sul server.

Pagine pubbliche: `/iscrizione`, `/conferma/<token>` (GET: il pulsante; POST: la conferma),
`/conferma-di-nuovo` (POST), `/password-dimenticata`. API per gli amministratori:

| Metodo e percorso | Cosa fa |
|---|---|
| `GET /api/server/iscrizioni` | modalità scelta ed effettiva, bloccata, mail, termini, privacy, clausole, domini, quante in attesa |
| `PUT /api/server/iscrizioni` `{modalita}` | cambia la modalità (409 `locked` se è nel file, 409 `no_mail` senza mail) |
| `POST /api/users/{id}/approva` · `…/rifiuta` | approva un'iscrizione (mail all'utente) · la toglie (mail e nome tornano liberi) |
| `GET /api/server/mail` | le ultime 30 mail: destinatario, oggetto, spedita, tentativi, errore (senza testo) |
| `POST /api/users/invites` `{admin, email?}` | con `email` l'invito parte per mail (`sent_to` nella risposta) |

`GET /api/users` dà anche lo stato di ogni account. Per sé: `GET /api/account` dà anche
`mail_commerciali` e `consensi` (tipo, versione, quando); `POST /api/account/consensi`
`{mail_commerciali}` dà o revoca le comunicazioni commerciali.

Il file del server, con le mail:

```toml
[iscrizioni]
# modalita = "approvazione"          # se c'è, l'interfaccia non la cambia
# termini = "https://storie.esempio.it/termini"   # senza: <data>/pagine/termini.md
# privacy = "https://storie.esempio.it/privacy"   # senza: <data>/pagine/privacy.md
# clausole = ["Modifica unilaterale del servizio", "…"]   # senza: le quattro predefinite
# domini = ["scuola.it"]

[mail]
mittente = "Scrivistorie <noreply@esempio.it>"
smtp = "smtp.esempio.it"             # anche "smtp.esempio.it:2525" o "smtps://smtp.esempio.it"
sicurezza = "starttls"               # starttls (587) | tls (465) | nessuna (25, relay locale)
utente = "noreply@esempio.it"
password_file = "/etc/scrivistorie/smtp-password"   # oppure SCRIVISTORIE_SMTP_PASSWORD
# cartella = "/tmp/posta"            # al posto di smtp: le mail diventano file (prove)

[sincronizzazione]                   # docs/sincronizzazione.md
# quota_mb = 1024                    # per persona; 0 = senza limite
# max_file_mb = 50
# tombstone_giorni = 180
```

All'avvio il server stampa server e porta SMTP e controlla che il nome si trovi (DNS): se no
lo dice subito, invece di scoprirlo alla prima mail. Gli spazi attorno al nome si tolgono.
Il file di configurazione e quello della password non vanno nel repository (`.gitignore`).

### Captcha (23 novembre 2026)

I moduli pubblici del server (**accesso**, **iscrizione**, **password dimenticata**,
**rimanda la mail di conferma**) hanno una verifica automatica contro i programmi
(`crates/cs-web/src/captcha.rs`, `web/src/captcha.js`).

**Prova di lavoro, sempre accesa** (si spegne solo con `[captcha] attivo = false`). Nessun
servizio esterno, nessun cookie, nessun dato a terzi; nessun puzzle da risolvere.

- La pagina riceve una **sfida firmata** dal server (sul modello del protocollo ALTCHA): un
  sale con il modulo e l'ora (`<casuale>?m=accesso&c=<creata>&e=<scade>`), l'impronta
  SHA-256 di sale + un numero segreto tra 0 e `maxnumber`, e la firma del server (BLAKE3 con
  una chiave nuova a ogni avvio) su impronta e difficoltà.
- Uno script (`/static/captcha.js`, uno SHA-256 in JavaScript in un worker) prova i numeri
  mentre si compila il modulo: in media `maxnumber / 2` impronte, circa 0,3 s su un computer
  con la difficoltà predefinita (100 000), uno o due secondi su un telefono. Sotto il modulo:
  «✓ Verifica automatica fatta». Se si preme il pulsante prima, il modulo aspetta e parte da
  solo. Senza JavaScript non si passa.
- Il server controlla: firma, modulo giusto (una sfida dell'accesso non vale per
  l'iscrizione), scadenza (10 minuti), soluzione, **una volta sola**, difficoltà minima.
  L'**iscrizione** spedita in meno di 2 secondi dalla pagina finge di riuscire e non crea
  niente (l'ora è nella sfida firmata: prima era un campo del modulo, falsificabile); resta
  anche il campo trappola invisibile.
- **Più fatica a chi chiede tanto**: oltre 20 sfide in 10 minuti dallo stesso indirizzo la
  difficoltà è ×4, oltre 60 ×16.

**Accesso**:

| Freno | Quando | Cosa succede |
|---|---|---|
| per indirizzo | più di 10 richieste di fila (poi una ogni 10 s) | «Troppi tentativi da questo indirizzo» (429) |
| indirizzo + account | 5 password sbagliate in un quarto d'ora | da quell'indirizzo, per quell'account, si aspetta un quarto d'ora (anche con la password giusta) |
| account, da ovunque | 10 password sbagliate in un quarto d'ora | l'account è «sotto attacco»: la verifica automatica è ×16 (qualche secondo); chi entra con una sfida normale riceve la pagina con quella lunga e ripreme «Entra» |

L'account non si blocca mai per tutti: chi sbaglia apposta la password di un altro ferma solo
sé stesso. Ogni accesso sbagliato va nel log con l'indirizzo (`accesso non riuscito ip=…
utente=…`), come le verifiche respinte (`verifica automatica non riuscita ip=… modulo=…
motivo=…`): adatti a fail2ban. Gli indirizzi sono quelli della connessione, o
`X-Forwarded-For` se la connessione viene dal proxy sulla stessa macchina.

**Servizio esterno, facoltativo**: Cloudflare Turnstile o hCaptcha, in più della prova di
lavoro, per gli attacchi mirati (un programma paziente risolve la prova di lavoro come un
browser). Il modulo mostra il riquadro del servizio e il server ne verifica la risposta.
Comporta un account presso il servizio e dati a un terzo (da dire nella Privacy Policy). Se
il servizio non risponde, l'**accesso** passa con la sola prova di lavoro (per non chiudere
fuori nessuno, amministratori compresi); iscrizione e recupero no.

```toml
[captcha]                             # tutta facoltativa
# attivo = true                       # la prova di lavoro (predefinito: accesa)
# difficolta = 100000                 # da 1000 a 100000000
# servizio = "turnstile"              # o "hcaptcha"
# chiave_sito = "0x4AAAA…"            # la chiave pubblica del sito, dal pannello del servizio
# chiave_segreta_file = "/etc/scrivistorie/captcha-segreta"   # o SCRIVISTORIE_CAPTCHA_SEGRETA
```

All'avvio il server stampa la verifica in uso. La chiave segreta, come la password SMTP, non
sta nel file di configurazione. Nell'app sul computer non c'è verifica (non ci sono moduli
pubblici). Restano fuori, perché vogliono già un link segreto: la pagina dell'invito e quella
della password nuova.

### Profilo ed eliminazione (fase 10.3, 14 novembre 2026)

La pagina `/profilo` (menu «Account»): nome, mail, password, consensi, sessioni aperte,
chiavi API, «Scarica i miei dati», «Elimina l'account». Dettagli e motivi in
`docs/fase10-piano.md` §5.1.

| Metodo e percorso | Cosa fa |
|---|---|
| `GET /profilo` | la pagina |
| `GET /api/account/sessioni` | sessioni aperte: id (inizio dell'impronta), creata, ultimo uso, scade, programma, indirizzo, `current` |
| `DELETE /api/account/sessioni/{id}` | chiude una sessione propria |
| `POST /api/account/sessioni/altre` | chiude tutte le altre |
| `GET /api/account/dati` | zip: `LEGGIMI.txt`, `account.json` (con gli spazi propri sul server di sincronizzazione: identificatore e persone) |
| `GET /api/account/eliminazione` | riepilogo: `spazi` (propri, sul server di sincronizzazione), `persone` che perdono l'accesso, `giorni`, `ultimo_admin` |
| `POST /api/account/elimina` `{password, username}` | chiede l'eliminazione: stato `in_eliminazione`, sessioni e chiavi revocate, mail con il link per annullare; toglie il cookie |
| `GET`/`POST /annulla-eliminazione/{token}` | pagina con il pulsante · annulla ed entra (pubblici) |
| `POST /api/users/{id}/elimina-subito` | (amministratori) elimina ora un account già in eliminazione |
| `POST /api/users/{id}/elimina` | (amministratori) elimina subito un account in qualunque stato, con tutti i suoi dati: `{spazi}` |

Stati dell'account: `attivo`, `in_attesa`, `da_approvare`, `in_eliminazione` (con
`delete_at`). Allo scadere si tolgono i suoi spazi dal server di sincronizzazione
(`SyncStore::elimina_utente`) e l'account (`Users::purge_user`). (Fino al 3 dicembre 2026 i
suoi spazi nel server erano anche nascosti durante i 30 giorni: `Core::set_suspended`, tolto con
l'editor nel browser.) «Rifiuta» vale solo per le iscrizioni in attesa.

**Eliminare un account dall'amministrazione** (28 novembre 2026). In «Utenti…», accanto a
«Disattiva», **Elimina…** (dopo una conferma) toglie subito l'account, attivo o disattivato,
senza i 30 giorni: i suoi spazi (anche sul server di sincronizzazione: spazi, appartenenze,
portachiavi, chiavi pubbliche), sessioni, chiavi e computer collegati, link, consensi,
collegamenti in corso e le mail in coda per il suo indirizzo. Nel registro resta solo «account
eliminato» con il nome utente. Nome utente e mail tornano liberi: la persona può iscriversi (o
essere invitata) da capo. Alla persona parte la mail «account eliminato». Il proprio account
non si elimina da qui (dal profilo, con i 30 giorni), l'ultimo amministratore nemmeno; la
risposta di `GET /api/users` dice chi chiede (`me`) e il pulsante non compare sulla propria
riga. Prove: `tests/server_mode.rs` (`l_amministratore_elimina_un_account`) ed e2e
`web/e2e/iscrizione.cjs` (Carla eliminata si iscrive di nuovo con la stessa mail).

### Solo l'account nel browser (15 novembre 2026)

Da quando sul server tutto sarà cifrato (`docs/fase10-piano.md` §6.11–6.12), in
`scrivistorie-server` gli spazi e l'editor nel browser sono **spenti**. Dopo l'accesso c'è
solo la pagina iniziale, che rimanda all'app, insieme a profilo, utenti e iscrizioni.

### Nel browser solo l'account: l'editor tolto dal server (3 dicembre 2026)

Il codice spento il 15 novembre è **tolto**. `scrivistorie-server` non apre più un `Core`
(nessuna cartella `spaces/`, nessun indice, niente schema, cestino, WebSocket, AI, dizionari):
tiene solo gli account e la sincronizzazione, che vede solo buste cifrate.

- `cs_web::router` sceglie il router: con gli account (`AppState::users`) `server_router`
  (`accounts`, `iscrizione`, `profilo`, `sync`, `collega`, e da `routes::server_router` la
  pagina iniziale, `/api/me`, `/api/version`, `/api/shutdown` per gli amministratori,
  `/static/…`); senza, `app_router`, quello dell'app (dove non ci sono più le route degli
  account). Le altre richieste rispondono 404.
- La pagina iniziale è `templates/account.html` (`accounts::server_home`): chi è entrato, il
  suo account, «Utenti…» e lo spegnimento per gli amministratori, e i passi per collegare
  l'app con l'indirizzo del server.
- Tolti: `ServerOptions::solo_account` e `chiavi_pacchetto`, `account_only`/`account_path`,
  `auth::local_only` e le sue chiamate, l'opzione `--contenuti-web` e la sezione
  `[sperimentale]` del file, la firma del pacchetto standard (`firma_pacchetto.rs`, comando
  `scrivistorie-server pacchetto`, sezione `[pacchetto_standard]`: serviva solo all'editor del
  server), `/api/people` e i membri di spazi e documenti (`/api/spaces/…/members`, il dialogo
  «Condividi» della fase 8 in `people.js`), e in `cs-core` `adopt_local`, `set_suspended`,
  `owned_spaces`, `purge_owner`.
- Il profilo legge gli spazi dal server di sincronizzazione (`profilo::owned_synced`: quelli di
  cui l'account è proprietario, interi, con quante persone li ricevono): il riepilogo
  dell'eliminazione dice quanti spazi e quante persone; «Scarica i miei dati» ha
  `account.json` (con l'elenco di quegli spazi, solo identificatori: i nomi sono cifrati) e
  `LEGGIMI.txt`. Il contenuto degli spazi sta nell'app.
- Un file di configurazione con `[sperimentale]` o `[pacchetto_standard]` ora è rifiutato
  all'avvio (`deny_unknown_fields`): vanno tolte le due sezioni.
- La cartella `spaces/` (e `schema/`, `cache.db`) di un server vecchio resta sul disco, non
  più letta: si può togliere a mano.
- Resta in `cs-core` il modello dei ruoli per gli spazi (`Roles`, membri e ruoli sui
  documenti di `space.json`): oggi lo usano solo i test di `cs-core`; l'app usa i ruoli che le
  dà il server di sincronizzazione (`local_cap`). Toglierlo è un lavoro a parte.
- Prove: `tests/server_mode.rs` (`nel_browser_solo_l_account`,
  `chiavi_amministrazione_e_disattivazione`, `l_amministratore_elimina_un_account` con uno
  spazio sul server di sincronizzazione); i server delle suite con più app (`documenti`,
  `condivisione`, `sincro`, `sync`, `collegamento`) girano senza `Core`, come quello vero; e2e
  `utenti.cjs` e `iscrizione.cjs` senza opzioni nascoste.

### Il server compilato senza l'app (23 dicembre 2026)

Dal 3 dicembre il server non serviva più l'editor, ma il suo eseguibile ne conteneva ancora tutto
il codice (il router si sceglie all'avvio) e le pagine dell'account caricavano il JavaScript
dell'app. Ora:

- `cs-web` ha la funzionalità **`app`** (predefinita, e compresa in `ai`): spazi, editor,
  esportazione, importazione, cifratura, dizionari e sincronizzazione dalla parte di chi scrive.
  `cs-server` si compila senza: niente Typst, AI, importazione e dizionari tra le dipendenze.
  Vale compilandolo da solo (`cargo build -p cs-server`); con tutto il workspace Cargo unisce le
  funzionalità e il codice dell'app entra, ma le sue route no.
- Le pagine dell'account hanno il loro pacchetto, `web/src/account-pagina.js` →
  `dist/account.js`, senza editor né htmx. Sul server `/static/app.js` e `/static/htmx.min.js`
  rispondono 404.
- `accounts`, `iscrizione`, `profilo`, `sync`, `collega`, `lingue`, `comuni` (chi è entrato,
  versione, spegnimento) e `pagine` (dal modello alla risposta) sono i moduli che restano nel
  server; lo stato si crea con `AppState::server`.
- `cs-core` resta tra le dipendenze del server: ne usa chi fa la richiesta (`Actor`), gli errori
  e le date.
- Prova: `il_server_non_ha_l_editor` (`tests/server_mode.rs`).

### Quota di sincronizzazione per persona (3 dicembre 2026)

- La quota del server (`[sincronizzazione] quota_mb`) vale per chi non ne ha una sua.
  L'amministratore la cambia per una persona dal dialogo «Utenti…»: accanto a ogni account
  attivo c'è lo spazio usato («120 MB di 1.0 GB») e un campo in MB. Vuoto: quella del server
  (scritta in grigio nel campo); 0: senza limite.
- Si conserva in `sync/sync.db` (tabella `quote`), accanto ai file che conta: il controllo
  sta in `cs-sync` (`SyncStore::quota_di`, usato scrivendo e accettando la cessione di uno
  spazio) e un account eliminato la perde (`elimina_utente`).
- Abbassarla non tocca i file: chi è oltre non scrive più file nuovi né più grandi, ma può
  rimpicciolire ed eliminare (come con la quota del server). L'app la vede in
  `/api/sync/stato` (`quota`).
- API: `GET /api/users` dà per ogni account `quota: {quota, personale, usato}` (byte) e
  `quota_server`; `POST /api/users/{id}/quota` con `{"mb": n}` o `{"mb": null}`, solo per gli
  amministratori (al più 2³⁰ MB), scritto nel log del server.
- Prove: `cs-sync` `quota_scelta_per_una_persona`; `tests/server_mode.rs`
  `quota_per_persona_dall_amministratore`; e2e `utenti.cjs` (5 MB a Bruno dal dialogo).

### Riga di comando

```text
scrivistorie-server --data /srv/scrivistorie --bind 0.0.0.0:4321 --url https://storie.esempio.it
scrivistorie-server --config /etc/scrivistorie/server.toml      # data, bind e url nel file
scrivistorie-server --data /srv/scrivistorie utenti elenco
scrivistorie-server --data /srv/scrivistorie utenti invito [--admin]
scrivistorie-server --data /srv/scrivistorie utenti reimposta <nome-utente>
scrivistorie-server --data /srv/scrivistorie utenti copia /backup/system.db
```

In modalità server la porta predefinita è 4321 su `127.0.0.1`. In rete va messo davanti un
proxy HTTPS (le password viaggiano nel modulo di accesso); `--url` serve a stampare link
completi.

`--config`, `--data`, `--bind` e `--url` si leggono anche da `SCRIVISTORIE_CONFIG`,
`SCRIVISTORIE_DATA`, `SCRIVISTORIE_BIND` e `SCRIVISTORIE_URL` (2 dicembre 2026). Vale la
riga di comando, poi la variabile, poi il file. Prova: `opzioni_dall_ambiente`
(`crates/cs-server/src/main.rs`).

### In un container (2 dicembre 2026)

`Dockerfile` alla radice: solo `scrivistorie-server`, su `distroless/cc-debian13:nonroot`
(uid 65532, niente shell). L'immagine fissa `SCRIVISTORIE_DATA=/data` (un volume: account,
spazi, buste) e `SCRIVISTORIE_BIND=0.0.0.0:4321`; l'indirizzo pubblico (`SCRIVISTORIE_URL`)
lo dà il compose, il file di configurazione si monta in `/etc/scrivistorie/server.toml`, i
segreti (`SCRIVISTORIE_SMTP_PASSWORD`, `SCRIVISTORIE_CAPTCHA_SEGRETA`) arrivano
dall'ambiente. `.dockerignore` è un elenco di ciò che entra: `token`, `users/`, la password
SMTP e la configurazione locale non arrivano mai nel contesto di costruzione. Le dipendenze
si compilano da uno stadio con i soli manifest, così un cambiamento nel codice non ricompila
typst (funziona anche con il costruttore classico di Docker, senza BuildKit).

Pubblicazione come per contastorie e subtracker: `.gitlab-ci.yml` (runner `shell` con tag
`swarm` sul nodo; `cargo test` in un container, poi `ci/deploy.sh` dal ramo principale).
`ci/deploy.sh` costruisce l'immagine solo se cambiano i file che ci entrano (il tag è
un'impronta dei loro identificatori git), la sostituisce nel servizio con `docker service
update` e tiene le cinque più recenti. Non tocca il compose, che sta sul server; si ferma se
il servizio non esiste o non ha un volume su `/data` (aggiornare cancellerebbe tutto). Il
compose per swarm è `docker-compose.yml` nella radice, da copiare in
`/docker/scrivistorie/` accanto a `server.toml` e `produzione.env` (una replica, volume `dati` su `/data`,
`server.toml` montato in sola lettura; rete ed etichette di Traefik da aggiungere nei punti
segnati); gli altri modelli sono in `deploy/` (`server.toml.example`,
`produzione.env.example`).

**Il primo amministratore.** Come fuori dal container: al primo avvio, senza account, il
server scrive il link d'invito nei log.

```text
docker service logs scrivistorie_scrivistorie 2>&1 | grep /invito/
```

Se il link è scaduto o perso, se ne crea un altro nel container in esecuzione (distroless
non ha una shell, ma il binario si esegue lo stesso; `--data` e `--url` vengono
dall'ambiente):

```text
docker exec $(docker ps -q -f name=scrivistorie_scrivistorie) /app/scrivistorie-server utenti invito --admin
```

Non c'è un invito o una password dell'amministratore da dare per variabile d'ambiente, di
proposito: il link nei log vale una volta sola (usato, si cancella) e scade dopo
`INVITE_DAYS` (7 giorni); nel database ne sta solo l'impronta. Una variabile resterebbe per
sempre nel compose, nel file dei segreti e in `docker inspect`, con il potere di creare un
amministratore. Chi legge i log del nodo prima di chi amministra potrebbe usare il link,
quindi lo si usa subito dopo il primo avvio. **Limite**: ogni riavvio senza account stampa
un invito nuovo, e quelli di prima restano validi fino alla scadenza anche dopo che
l'amministratore è stato creato.

### Dietro un proxy: l'indirizzo vero (3 dicembre 2026)

I limiti sui moduli pubblici e sull'accesso contano per indirizzo, e i consensi
dell'iscrizione lo registrano. Dietro un proxy l'indirizzo della connessione è quello del
proxy; quello vero sta in `X-Forwarded-For`, ma quell'intestazione la può scrivere chiunque.

Prima il server la leggeva solo da una connessione di loopback, e ne prendeva il primo
indirizzo. In un container il proxy (Traefik) arriva dalla rete di Docker (nei log
`ip=10.0.1.176` per tutti): i limiti per indirizzo diventavano limiti per tutti insieme, e i
consensi avevano l'indirizzo di Traefik. E il primo indirizzo lo sceglie il browser: con un
valore diverso a ogni richiesta i limiti si aggiravano (anche con un proxy su loopback).

Ora (`cs_web::indirizzo`): i proxy fidati sono loopback più le reti indicate in
`[rete] proxy_fidati` o in `SCRIVISTORIE_PROXY_FIDATI` (separate da virgole; la variabile
vale più del file). Da un proxy fidato l'intestazione si legge **da destra**, perché ogni
proxy aggiunge in fondo chi gli ha parlato, e ci si ferma al primo indirizzo che non è un
proxy fidato; da chiunque altro l'intestazione non conta. Una rete scritta male ferma
l'avvio. All'avvio il server scrive quali proxy considera fidati, o avvisa se non ce n'è
nessuno e non ascolta su loopback.

Con Traefik in swarm si indica la sottorete della rete `proxy`:

```text
docker network inspect proxy --format '{{range .IPAM.Config}}{{.Subnet}}{{end}}'
```

Meglio quella che tutto `10.0.0.0/8`: con la porta pubblicata in modalità `ingress`, le
connessioni da fuori arrivano dalla rete `ingress` di Docker, anch'essa in `10.0.0.0/8`, e
potrebbero scrivere l'intestazione che vogliono.

Prove: `indirizzo::tests` (proxy fidato, voci inventate a sinistra, più proxy di fila,
connessione diretta, IPv6), `tests/server_mode.rs` `indirizzo_vero_dietro_un_proxy_fidato`
(il limite di «password dimenticata» dietro un Traefik simulato: conta per persona, non si
aggira con un indirizzo inventato, e senza proxy fidati l'intestazione non conta; fallisce
con il codice di prima), `config::tests::proxy_fidati_nel_file`.

## Test

- `cs-core`: tabella dei ruoli (`auth.rs`), ruoli negli spazi (lettore, commentatore, editor,
  cestino del proprietario), ruoli sui documenti ereditati (albero parziale, elenco, creazione
  e spostamento, ruolo più forte, eventi), schema del proprietario e spazi locali al primo amministratore.
- `cs-users`: invito, accesso, chiavi, cambio password, disattivazione, password nuova, niente
  segreti nei file.
- `cs-web/tests/server_mode.rs`: login e pagine pubbliche, `next` sicuro, ruoli via API
  (spazio e documento),
  chiavi, amministratori, percorsi solo locali, account disattivato.
- `cs-web/tests/server_mode.rs` (`captcha_sui_moduli_pubblici`): accesso senza verifica e con
  una già usata respinto, cinque errori che fermano l'indirizzo ma non l'account, account
  sotto attacco con la verifica lunga, iscrizione troppo veloce che finge di riuscire,
  rimanda la mail, password dimenticata, sfida di un altro modulo; `captcha::tests` (firma,
  difficoltà, soluzioni alterate, sfide di un altro server); `web/test/captcha.test.js`
  (SHA-256 del browser uguale a quello del server); `cs-server` (`[captcha]` nel file).
- e2e `web/e2e/iscrizione.cjs` (mail in una cartella): verifica automatica fatta nel browser,
  modalità scelta dall'amministratore,
  iscrizione con approvazione (conferma, avviso agli amministratori, Approva, accesso),
  password dimenticata, iscrizione libera, mail già usata, invito per mail.
- e2e `web/e2e/utenti.cjs`: primo amministratore dall'invito stampato, spazio locale adottato,
  invito dal dialogo Utenti, condivisione da lettore e commentatore, editor di un solo
  documento, chiave API, uscita e
  rientro.

## Conferma rimandata e approvazione (20 dicembre 2026)

Con l'iscrizione **con approvazione**, chi chiedeva di nuovo il link di conferma dopo che il
primo era scaduto (e tolto dal database) ne riceveva uno da iscrizione libera: confermando
entrava senza che l'amministratore approvasse. Ora, se il link di prima non c'è più, il nuovo
salta l'approvazione solo quando in quel momento l'iscrizione è libera, contando anche il modo
fissato nel file del server. Prova: `conferma_rimandata_non_salta_l_approvazione` (`cs-users`).

## Resta da fare (dopo)

- ~~Passaggio di proprietà di uno spazio a un altro utente~~: fatto il 29 novembre 2026 per gli
  spazi sincronizzati, dall'app (si cede uno spazio intero o un solo documento:
  `docs/condivisione.md`, «Cedere uno spazio» e «Cedere un documento»).
- Dal 15 novembre nel browser il server mostra solo l'account, e la condivisione passa
  dall'app (fase 10.8): i ruoli della fase 8 usati nel browser non si sviluppano più. Le
  voci che c'erano qui (ruoli globali, ruoli che tolgono, ruoli su documenti eliminati rimasti
  in `space.json`, `space.json` cambiato a mano sul server) non servono più.

### Correzioni dopo la verifica generale (30 novembre 2026)

Dalla verifica generale:

- **Link nelle mail.** Senza `--url` (o `url` nel file) i link delle mail (password nuova,
  conferme, inviti, annullamento dell'eliminazione) prendevano l'indirizzo dall'header `Host`
  della richiesta: chi chiedeva «password dimenticata» per un altro con `Host: sito-suo` faceva
  arrivare il link di reset a quel sito. Ora `Host` vale solo se è un'origine ammessa (gli
  indirizzi locali, `--allow-origin`); altrimenti si usa il primo indirizzo ammesso, con un
  avviso nel log. All'avvio, con le mail e senza `--url`, il server lo dice. **Con le mail,
  `--url` va impostato.**
- **`/api/collega/inizia`** (pubblico): al più 5 codici di fila per indirizzo, poi uno al minuto
  (429): prima chiunque riempiva i 500 collegamenti in attesa.
- **Permessi**: `system.db` 0600 a ogni apertura (prima solo alla creazione), con i suoi `-wal`
  e `-shm`; `sync.db` 0600 e la cartella `sync/` 0700; `cache.db` 0600; un `token` già
  esistente torna 0600.
- **`next` dopo l'accesso**: niente barre rovesciate né caratteri di controllo (un tab, tolto
  dal browser, faceva di `/<tab>/altro.sito` un `//altro.sito`).

Prove: `mail::tests`, `accounts::tests`, `tests/collegamento.rs`
(`troppi_collegamenti_dallo_stesso_indirizzo`), `cs-users` `permessi_del_database`, `cs-sync`
`permessi_dell_archivio`.

Ancora dalla verifica generale (30 novembre 2026, seconda parte):

- **Richieste da altri siti**: una richiesta che cambia qualcosa (POST, PUT, DELETE) che il
  browser dichiara partita da un altro sito (`Sec-Fetch-Site: cross-site`) si rifiuta (403),
  anche senza `Origin`. Si aggiunge a `SameSite=Lax` e al controllo dell'`Origin`. Le app e i
  programmi non mandano quell'header e passano.
- **Cookie `Secure`**: sempre, se il server ha un `--url` in `https`; prima solo se il proxy
  mandava `X-Forwarded-Proto: https`.
- **Cambiare la mail vuole la password** dell'account (`POST /api/account/email`
  `{email, password}`; nel profilo un campo in più): la mail serve a recuperare la password,
  e chi ha rubato una sessione non deve poterla cambiare.

Prove: `tests/server_mode.rs` (`richieste_da_altri_siti_e_cookie_sicuro`,
`cambiare_la_mail_vuole_la_password`), e2e `utenti.cjs`.

### Correzioni dopo la revisione EN (3 dicembre 2026)

Dalla revisione EN:

- **Link per una password nuova**: cambiando la password (a mano, con un link o dalla riga di
  comando) i link `password` mandati prima non valgono più. Prima un link ancora valido (7
  giorni) poteva cambiare di nuovo una password appena scelta.
- **IPv6**: i limiti per indirizzo (moduli pubblici, accesso, fatica della verifica automatica)
  contano per rete /64 (`indirizzo::chiave_limite`): chi ha una /64 non cambia più indirizzo a
  ogni richiesta per aggirarli. I consensi e la verifica esterna (Turnstile, hCaptcha) tengono
  l'indirizzo intero.
- **Registro**: «amministratore», «non più amministratore», «disattivato», «riattivato»
  dicono quale amministratore l'ha deciso.
- **Commenti**: con `/ops` nessuno cambia tipo, autore, documento, thread, stato, proposta o
  decisione di un commento; chi può solo commentare cambia solo il testo dei suoi (prima poteva
  attribuirli a un altro, segnarli accettati o farne un oggetto qualunque).

### Lingue (13 dicembre 2026)

Nella pagina dell'account (`/`) l'amministratore ha una sezione **Lingue**: l'elenco delle lingue
dell'interfaccia disponibili sul server (quelle incorporate e i pacchetti installati) e il
pulsante **Gestisci le lingue…**, che apre lo stesso dialogo del menu Vista dell'app. Da lì
installa un pacchetto da file, lo toglie, vede completezza, versione, avvisi e file che non si
caricano e, se `[lingue] catalogo` è configurato, scarica dal catalogo firmato. Un pacchetto non
ufficiale chiede una conferma prima di essere installato. Gli altri utenti non vedono la
sezione e installare o togliere una lingua (`POST` e `DELETE` su `/api/lingue`) è rifiutato con 403.

I pacchetti stanno in `<data>/lingue` e si gestiscono anche dalla riga di comando
(`scrivistorie-server --data … lingua installa|togli|elenco`); le modifiche arrivano al server
acceso senza riavviarlo. A chi chiede una lingua che il server non ha, le pagine e i messaggi
rispondono in inglese; senza nessuna lingua chiesta restano in italiano, come prima
(`docs/lingua.md`, «Pacchetti di lingua»).

### Richieste grandi (14 dicembre 2026)

Revisione EN, punto 1.1: le route che leggono in memoria corpi di decine o centinaia di MB
passano **poche alla volta**. Un semaforo nello stato (`grandi::RichiesteGrandi`, condiviso fra
tutte le richieste) dà al più `RICHIESTE_GRANDI` = 4 posti; una richiesta grande che non trova
posto aspetta fino a 20 secondi (`grandi::ATTESA`) e poi riceve 503 `busy` con
`Retry-After: 20` e il messaggio tradotto `web-troppe-richieste-grandi`. L'attesa sta sotto il
timeout complessivo del client di sincronizzazione dell'app (30 s, `collegamento::Remote`):
con un'attesa uguale l'app scadeva da sola e mostrava «server irraggiungibile» invece del 503. Il posto si prende nel middleware `grandi::limita`,
**prima** che il gestore legga il corpo (dentro l'autenticazione: chi non è entrato non occupa
posti), e si lascia quando il gestore ha risposto.

- **Quali route.** Sul server tutto `/api/sync/…` (i lotti di `invia` e i file di `PUT …/file`
  arrivano a 64 MB, più base64 e JSON). Nell'app `POST /api/import` e
  `/api/spaces/{space}/pacchetto` (512 MB), `/api/import/uploads/{id}` (64 MB),
  `/api/export/caratteri` (41 MB), `/api/spaces/{space}/media` e `/api/import/{id}/images`
  (`MEDIA_MAX_BYTES`).
- **Cosa conta come grande.** Un corpo senza lunghezza dichiarata (`chunked`) o più lungo di 1 MB
  (`grandi::SOGLIA`). Un corpo di lunghezza nota sotto la soglia passa senza posto (la lunghezza
  dichiarata la fa rispettare hyper): i giri piccoli della sincronizzazione, una richiesta `GET`
  o un'immagine leggera non fanno la coda dietro a un'importazione.
- **In tutte e due le modalità.** Nell'app il semaforo non cambia niente nell'uso normale (una
  persona, raramente più di quattro caricamenti grandi insieme, e il quinto aspetta invece di
  fallire); protegge l'app avviata con `--bind` su un indirizzo non locale. Sul server è il
  freno vero: tante richieste insieme non esauriscono più la memoria del processo.
- **I limiti non scendono.** Il rilievo chiedeva limiti più bassi per importazioni e pacchetti
  sul server, ma dal 3 dicembre quelle route sul server non ci sono (solo l'account e la
  sincronizzazione: le richieste rispondono 404, prova `corpo_oltre_il_limite_rifiutato_sul_server`).
  Il limite di `/api/sync` è legato a `MAX_LOTTO` (64 MB), la dimensione dei lotti che l'app
  manda: abbassarlo romperebbe la sincronizzazione di file grandi. Nell'app i limiti restano
  quelli di prima. `POST /api/lingue` (4 MB, solo l'amministratore) e il salvataggio della
  finestra nativa (`/api/app/salva`, solo nell'app) restano fuori dal semaforo.
- **Prove**: `richieste_grandi_in_coda` (`tests/sync.rs`: con un posto, la seconda richiesta
  grande aspetta la prima e poi passa, con l'attesa scaduta riceve 503, una piccola passa subito),
  `corpo_oltre_il_limite_rifiutato_sul_server` (413 oltre il limite del lotto) e
  `richieste_grandi_nell_app` (`tests/api.rs`: ogni route grande dell'app passa dal semaforo).
  Posti e attesa si scelgono con `AppState::with_richieste_grandi`.
- **Limite accettato: il posto si tiene per tutta la lettura del corpo.** Chi è autenticato e
  manda un corpo lento (o `chunked` a goccia) occupa un posto finché il corpo non finisce, e non
  c'è un timeout sulla lettura del corpo: quattro upload lenti dello stesso utente fanno
  aspettare (e poi 503) le richieste grandi degli altri. Serve un account o una chiave valida, e
  la memoria resta comunque limitata; un timeout di lettura o posti per persona sono un lavoro a
  parte.
- **Resta**: le risposte grandi (`POST …/scarica` manda fino a 64 MB per volta) non passano dal
  semaforo; i corpi si leggono ancora tutti in memoria (niente streaming delle importazioni).

### Errori interni, `--no-token`, durata degli account (14 dicembre 2026)

Revisione EN, punti 1.6, F7 e 1.10.

- **Errori interni generici sul server (1.6).** Sul server per più persone ogni errore interno
  (HTTP 500 di un `ApiError`: store, indice, database degli account, I/O, un compito che non
  finisce) arriva al client solo come `{"error": "internal", "message": "errore interno del
  server: …"}` (chiave `web-errore-interno`, `server.ftl`); il messaggio vero, con i percorsi
  dei file o il testo di SQLite, va nel registro del server (`tracing::error!`, con il percorso
  della richiesta). Lo fa un middleware solo del server, `error::nascondi_interni`, messo in
  `server_router` dentro la lingua e fuori dall'autenticazione: `ApiError::into_response` lascia
  il dettaglio di un 500 in un'estensione della risposta (`Interno`, mai serializzata), il
  middleware la trova e manda il corpo generico. Così vale per tutte le 500 del server, non solo
  per `CoreError::Store`/`Index` e `UsersError::Io`/`Db`, senza toccare i singoli gestori. Gli
  errori che dipendono da chi chiede (400, 401, 403, 404, 409…) restano come prima. Le pagine
  HTML che mostrano un errore (conferma del collegamento di un'app, link della mail, accesso)
  vi mettono solo gli errori di chi chiede (`UsersError::Invalid`, `NotFound`, `NotActive`…);
  un guasto del database o del disco diventa un 500 (in `collega::confirm` prima finiva nella
  pagina, 400, con il testo di SQLite). L'elenco dei pacchetti di lingua guasti
  (`GET /api/lingue`, `guasti`) mostra il motivo e il nome del file, ma solo all'amministratore,
  che gestisce il server. **Nell'app
  locale** il messaggio resta quello dettagliato: chi lo legge è chi usa l'app.
- **La pagina legale non dice più il percorso (1.6).** `/pagina/termini` e `/pagina/privacy`,
  pubbliche, per un testo non ancora pubblicato mostravano il percorso assoluto del file sul
  server; ora solo `pagine/<nome>.md` (il campo `file` di `LegalPage` è diventato `nome`).
- **`--no-token` solo per gli indirizzi locali (F7).** Senza token il controllo dell'`Origin`
  ammetteva un `Origin` uguale all'`Host`: una pagina di un altro sito che il suo DNS fa puntare
  a `127.0.0.1` (DNS rebinding) mandava il suo nome in tutti e due e aveva l'app intera. Ora,
  nell'app locale avviata senza token, una richiesta passa solo se l'`Host` è `127.0.0.1`,
  `localhost` (maiuscole e minuscole indifferenti) o `[::1]`, con o senza porta (qualsiasi
  porta); altrimenti 403 `forbidden_host` (`web-host-non-locale`). Un `Host` mancante non passa.
  Un nome che comincia come un indirizzo locale (`127.0.0.1.evil.example`) non passa. Con il
  token (il caso normale) e sul server non cambia niente.
- **`system.db` con `synchronous = FULL` (1.10).** Con WAL e `NORMAL` le ultime scritture
  confermate (un cambio di password, una sessione chiusa, una chiave revocata) si potevano perdere
  se mancava la corrente subito dopo; ora `FULL`. Le scritture del database degli account sono
  poche, il costo trascurabile. Le cache (`cs-index`) e l'archivio della sincronizzazione restano
  `NORMAL`: si ricostruiscono, o li riporta indietro il registro.
- **Timeout delle intestazioni HTTP/1 (1.10): non fatto.** hyper ha già un timeout di lettura
  delle intestazioni di 30 s, ma funziona solo con un timer, e `axum::serve` (axum 0.8) non ne
  imposta e non lascia configurare il costruttore della connessione. Per averlo bisognerebbe
  scrivere il ciclo di accettazione con `hyper`/`hyper-util` usati direttamente (dipendenze
  dirette nuove, e da rifare a mano lo spegnimento ordinato e l'indirizzo di chi si collega). Per
  ora il server va messo dietro un proxy (nginx, Caddy, Traefik), che ha i suoi timeout sulle
  intestazioni; un client che manda le intestazioni a goccia tiene aperta solo la sua connessione.
- **Prove**: `errore_interno_generico_sul_server` (`tests/server_mode.rs`: un guasto del database
  degli account con un percorso nel messaggio dà 500 con il messaggio generico e niente percorso
  nel corpo; anche in `error.rs`, con un errore dello store), `collega_guasto_del_database_generico`
  (`tests/server_mode.rs`: lo stesso guasto mentre si conferma un collegamento; il codice già
  usato resta nella pagina, 400), `errore_interno_dettagliato_in_locale`
  (`error.rs`: senza il middleware il percorso resta), `pagina_legale_senza_percorso`
  (`tests/server_mode.rs`), `senza_token_solo_host_locale` (`tests/api.rs`: `Host` ed `Origin`
  `evil.example` → 403, `127.0.0.1:porta`, `localhost:porta`, `[::1]:porta` → 200) con
  `host_locale_solo_loopback` (`auth.rs`), `system_db_synchronous_full` (`cs-users/src/db.rs`).
