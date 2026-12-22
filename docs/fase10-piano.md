# Fase 10 — Account, cifratura e sincronizzazione: piano

Bozza del 14 novembre 2026. Prima della sincronizzazione si sistemano gli account della
versione server (iscrizione, conferma via mail, cancellazione) e si approfondisce la
cifratura degli spazi. Le decisioni segnate ❓ aspettano conferma; le altre sono prese.

Punto di partenza:

- `docs/utenti.md` (fase 8): account nati da inviti, Argon2id, sessioni, chiavi API, ruoli per
  spazio e per documento, account in `users/*.json`.
- Documento di sviluppo, «Sincronizzazione» e «Cifratura degli spazi»: cursore e tombstone,
  ciclo pull/push, spazi cifrati end-to-end solo dall'app desktop, portachiavi con una
  password separata da quella di accesso, chiave di recupero, blocco automatico.
- Il form di iscrizione e il profilo di subtracker (`/register`, `/user/profile`).

## 1. Decisioni

| # | Domanda | Decisione |
|---|---|---|
| A1 | AI nella versione server | **No** (14 novembre): l'AI c'è solo nella versione desktop; chi la vuole scarica l'app. La fase 11.7 è tolta. |
| A2 | Due eseguibili? | **Sì** (confermato il 14 novembre): `scrivistorie` (desktop) e `scrivistorie-server`, con il codice comune in una libreria. Vedi §2. |
| A3 | Dove stanno gli account | **SQLite incorporato** (confermato il 14 novembre) (`system.db` nella cartella dei dati), non un database esterno. Vedi §3. |
| A4 | Come nasce un account | Il server si avvia con una **modalità di iscrizione**: `invito` (solo l'amministratore invita, come oggi), `libera` (form pubblico con conferma via mail) o `approvazione` (come `libera`, ma l'account si attiva quando un amministratore lo approva; costa poco e serve a un server aperto solo a un gruppo). Tutte e tre confermate il 14 novembre. |
| A5 | Mail | Obbligatoria per ogni account del server: conferma dell'iscrizione, password dimenticata, avvisi. Invio SMTP configurato dall'amministratore; senza SMTP solo la modalità `invito`. |
| A6 | Cancellazione dell'account | Dal profilo, con la password; **30 giorni per annullare** (deciso il 14 novembre), poi tutto si elimina (vedi §5). |
| A7 | Regole della password | **Almeno 12 caratteri, senza regole di composizione, controllata contro un elenco di password comuni** (confermato il 14 novembre). |
| A8 | Protezione dei form pubblici | Niente servizi esterni (Turnstile, reCAPTCHA): limite di richieste per indirizzo, campo trappola, tempo minimo di compilazione. ❓ In più, facoltativo, ALTCHA (prova di lavoro calcolata dal browser, libreria MIT, nessun servizio esterno). |
| A9 | Cache degli spazi cifrati | **In memoria, con un'istantanea cifrata** salvata al blocco e ricaricata allo sblocco (strada B, confermata il 14 novembre); senza istantanea si ricostruisce dai file. Sei alternative confrontate in §6.6. |
| A10 | Chiave principale del portachiavi | Una **chiave principale casuale** cifrata con la password e con la chiave di recupero; le chiavi degli spazi sono cifrate con lei. Cambiare password tocca solo il portachiavi. Vedi §6.3. |

## 2. Due eseguibili

Oggi un solo binario, `scrivistorie-server`, fa da app desktop e, con `--server`, da server
per più persone. Le due versioni stanno diventando prodotti diversi:

| | Desktop (`scrivistorie`) | Server (`scrivistorie-server`) |
|---|---|---|
| Utenti | uno, implicito (`Actor::local()`), token di avvio | account, iscrizione, sessioni, chiavi API |
| AI (agenti, servizi, portachiavi del sistema) | sì | no |
| Cartelle di lavoro, «Mostra nella cartella», scelta della cartella | sì | no |
| Mail (SMTP), limiti per indirizzo, pagine pubbliche | no | sì |
| Spazi cifrati | li apre (ha le chiavi) | li conserva senza leggerli |
| Sincronizzazione | client | server |
| Avvio | doppio clic, apre il browser (poi Tauri) | servizio di sistema o contenitore, file di configurazione |

**Proposta:**

- `crates/cs-web` (libreria): l'attuale `cs-server` senza `main.rs`. Rotte, pagine,
  WebSocket, file statici, API comuni. Funzionalità di Cargo `desktop` e `server` per le parti
  di una sola versione (AI e cartelle; account, mail e iscrizione).
- `crates/cs-desktop` → binario `scrivistorie`: configurazione dell'utente, cartelle di
  lavoro, browser, AI, poi la sincronizzazione e Tauri.
- `crates/cs-server` → binario `scrivistorie-server`: `/etc/scrivistorie/server.toml` (o
  `--config`), SMTP, modalità di iscrizione, comandi `utenti …`.

Perché ne vale la pena:

- **Superficie d'attacco**: il server non contiene il codice che lancia processi
  (agenti ACP), legge il portachiavi del sistema o mostra file del disco. Oggi è spento da
  controlli a runtime; con due binari non c'è proprio.
- **Dipendenze**: la mail (`lettre`) e l'iscrizione non finiscono nell'app; l'AI
  (`agent-client-protocol`, `rmcp`, `keyring`) non finisce nel server.
- **Configurazione chiara**: niente `--server` da ricordare; il server ha il suo file e le sue
  opzioni.

Costo: una giornata di spostamenti (main, configurazione, test divisi per versione). La
cartella dei dati resta la stessa: una cartella usata dall'app si può ancora servire con il
server (adozione degli spazi locali da parte del primo amministratore, come oggi).

### 2.1 Com'è fatta (fase 10.0, 14 novembre 2026)

- **`crates/cs-web`** (libreria, l'ex `cs-server` senza `main.rs`): rotte, pagine,
  WebSocket, file statici. Funzionalità `ai` (predefinita nella crate, spenta nella
  dipendenza del workspace). Nuovo modulo `run`: `spawn_maintenance` (cestino e immagini
  scadute, ogni ora) e `serve` (spegnimento ordinato con Ctrl+C, SIGTERM o il menu).
- **`crates/cs-desktop`** → `scrivistorie`: quello che faceva `scrivistorie-server` senza
  `--server`: configurazione e cartelle di lavoro, token di avvio, browser, sostituzione di
  una versione già in esecuzione, AI e ponte MCP (`scrivistorie mcp-ponte`). Niente più
  `--server`, `--url` né comandi `utenti`.
- **`crates/cs-server`** → `scrivistorie-server`: sempre per più persone. Opzioni `--data`,
  `--bind` (predefinito `127.0.0.1:4321`), `--url`, `--allow-origin`, `--config`; file
  `/etc/scrivistorie/server.toml` (se c'è) con `data`, `bind`, `url`, chiavi sconosciute
  rifiutate, cartella relativa al file. L'origine di `--url` è ammessa. Comandi `utenti
  elenco|invito|reimposta`. Dipende da `cs-web` senza `ai`: compilato da solo
  (`cargo build -p cs-server`) non contiene il codice dell'AI. Compilato con tutto il
  workspace, Cargo unisce le funzionalità e l'AI c'è ma resta spenta: i pacchetti del
  server si fanno con `-p cs-server`.
- Gli account restano compilati anche nell'app (`cs-users` è piccola e l'app non la usa):
  separarli del tutto con una funzionalità `server` ha senso con la 10.2, quando arrivano
  mail e limiti per indirizzo.
- Prove: `cs-server` (file di configurazione: valori, riga di comando che vince, chiavi
  sconosciute), la prova dell'agente ACP usa il ponte dell'app (`scrivistorie`), e2e con
  `target/debug/scrivistorie` e `utenti.cjs` con `scrivistorie-server` accanto.

## 3. Dove stanno gli account

| | File JSON (oggi) | SQLite incorporato (`system.db`) | Database esterno (PostgreSQL…) |
|---|---|---|---|
| Installazione | niente | niente: SQLite è già nel progetto (`rusqlite` con `bundled`) | un servizio in più da installare, aggiornare, salvare |
| Unicità di mail e nome utente, token con scadenza, contatori | a mano, con un lucchetto | vincoli e transazioni | vincoli e transazioni |
| Migliaia di account, ricerca per mail | lento (tutto in memoria) | sì | sì |
| Backup | copia della cartella | copia della cartella (`VACUUM INTO` a caldo) | backup separato, da coordinare con i file |
| Più istanze del server dietro un bilanciatore | no | no | sì, ma i contenuti sono file su un disco solo: non servirebbe |

**Proposta: SQLite**, nella cartella dei dati (`system.db`, modalità WAL), come prevedeva già
il documento di sviluppo. Un database esterno ha senso solo con più server che condividono
gli stessi dati; qui i contenuti sono file su un disco e il server è uno. SQLite resta l'unico
posto con dati che non si ricostruiscono dai file (account, sessioni, consensi), quindi va
salvato insieme alla cartella.

Tabelle:

```text
users        id, username, email, email_confermata, nome, password (PHC Argon2id),
             stato (in_attesa | attivo | disattivato | in_eliminazione), admin,
             creato, ultimo_accesso, eliminazione_il
tokens       hash BLAKE3, genere (conferma | password | invito | mail_nuova | collega),
             utente, dati, scadenza, usato_il
sessions     hash, utente, creata, scadenza, ultimo_uso, agente (browser), indirizzo
api_keys     id, utente, nome, hash, creata, ultimo_uso
consents     utente, genere (termini | privacy | mail_tecniche | mail_promozionali),
             versione, il, indirizzo
audit        il, utente, chi, azione, dettagli            -- accessi, cambi di ruolo, cancellazioni
outbox       id, a, oggetto, corpo, tentativi, prossimo, errore   -- mail da spedire
```

Con la 10.1 ci sono `users`, `sessions`, `api_keys`, `tokens` e `audit`; `consents` e `outbox`
arrivano con la 10.2, lo stato `in_eliminazione` con la 10.3.

All'avvio, se c'è `users/` e non `system.db`, si migra: account, chiavi, sessioni e inviti
ancora validi; i file vecchi restano in `users.bak/`. `cs-users` mantiene la sua API (gli
spazi usano solo gli id), cambia l'archivio sotto.

## 4. Iscrizione, conferma, accesso

### 4.1 Modalità

Nel file del server (e da riga di comando, che vince sul file):

```toml
[iscrizioni]
modalita = "invito"          # "invito" | "libera" (| "approvazione")
dominio_mail = []            # facoltativo: solo questi domini (es. ["scuola.it"])
termini = "https://…/termini"   # facoltativi: se ci sono, il form chiede di accettarli
privacy = "https://…/privacy"

[mail]
mittente = "Scrivistorie <noreply@esempio.it>"
smtp = "smtp.esempio.it:587"   # STARTTLS; 465 per TLS diretto
utente = "noreply@esempio.it"
# password: SCRIVISTORIE_SMTP_PASSWORD, mai nel file del codice
```

L'amministratore vede la modalità in *Utenti…* e la può cambiare (si salva nel file del
server). In `invito` la pagina `/iscrizione` non esiste e il link «Iscriviti» non compare.

### 4.2 Form di iscrizione (`/iscrizione`)

Come quello di subtracker, adattato:

- **Mail**, **password** e **conferma** (con l'occhio per mostrarle), **nome utente**
  (2–32 caratteri `[a-z0-9._-]`, come oggi), **nome** mostrato (facoltativo).
- **Consensi**: termini e privacy se l'amministratore ha messo i link (obbligatori),
  comunicazioni sul servizio (obbligatorio, sono le mail di conferma e sicurezza).
  Ogni consenso si registra con data e versione del testo.
- Messaggi d'errore accanto ai campi, i valori restano.
- Protezione: limite per indirizzo (3 tentativi, poi uno ogni 30 secondi), campo trappola,
  tempo minimo; ❓ ALTCHA.
- **Nessun indizio sugli account esistenti**: se la mail è già registrata la pagina risponde
  come sempre («ti abbiamo scritto»), e la mail dice «hai già un account: ecco come
  recuperare la password». subtracker invece risponde «Email già registrata», che rivela
  chi è iscritto.

Dopo l'invio: pagina «Controlla la posta» con «Rispedisci la mail» (al massimo una ogni
minuto).

### 4.3 Conferma

- Link `https://…/conferma/<token>`: token casuale di 256 bit, nel database solo il suo hash
  (come per inviti e sessioni), valido 24 ore, una sola volta.
- La conferma attiva l'account e apre la sessione (niente secondo login). In modalità
  `approvazione` l'account passa a «da approvare» e gli amministratori ricevono una mail.
- Gli account mai confermati si eliminano dopo 7 giorni.

### 4.4 Accesso e recupero

- Accesso con **nome utente o mail** e password.
- **Password dimenticata** (`/password-dimenticata`): mail con un link valido un'ora;
  stessa risposta che l'account esista o no. Cambiare la password chiude le altre sessioni.
- Gli inviti dell'amministratore possono partire per mail (`POST /api/users/invites
  {mail, admin}`), oltre che come link da copiare.
- Gli account nati da inviti prima di questa fase non hanno la mail: al primo accesso la
  chiede e la conferma.

### 4.5 Invio delle mail

- `lettre` con TLS in Rust (`tokio1-rustls-tls`), niente OpenSSL.
- Coda nel database (`outbox`) con nuovi tentativi: una mail che non parte non blocca
  l'iscrizione, e si vede in *Utenti…*.
- Testi in italiano, con una versione in testo semplice accanto all'HTML.
- Per prove e sviluppo: `[mail] cartella = "…"` scrive i messaggi in file `.eml` invece di
  spedirli; i test leggono il link da lì.

### 4.6 Com'è fatta (fase 10.2, 14 novembre 2026)

Cambiamenti rispetto a quanto scritto sopra:

- **La modalità la sceglie l'amministratore** in *Utenti…* → «Iscrizioni» (tre scelte:
  solo su invito, iscrizione libera, con approvazione) e si salva in `system.db`
  (`settings`), non nel file. Se il file la indica (`[iscrizioni] modalita`), vale quella e
  nell'interfaccia è bloccata. Senza `[mail]` le due modalità aperte sono spente: ci si
  iscrive solo con un invito.
- **Conferma con un pulsante**: il link della mail apre una pagina con «Conferma la mail»
  (POST). Alcuni programmi di posta aprono i link da soli per controllarli: con il solo GET
  confermerebbero al posto dell'utente.
- **Freno** per modulo e per indirizzo (iscrizione, rimando della conferma, password
  dimenticata): 3 di fila, poi una ogni 30 secondi. L'indirizzo è quello della connessione;
  `X-Forwarded-For` vale solo se la connessione viene da loopback (un proxy sulla stessa
  macchina). In più campo trappola e tempo minimo di 2 secondi; ALTCHA non c'è (si aggiunge se
  servirà).
- **Mail** in testo semplice, in coda in `outbox` con tentativi crescenti (1, 2, 4… minuti,
  al massimo 8 tentativi); spedite, il testo (con i link) si cancella. `[mail] cartella`
  scrive file `.txt` leggibili al posto dell'SMTP, per le prove.
- Schema di `system.db` alla versione 2: `users.status` (`attivo`, `in_attesa`,
  `da_approvare`), `tokens.data`, `settings`, `consents`, `outbox`.
- **Consensi separati** (aggiunta del 14 novembre, testo identico a subtracker, caselle
  sempre presenti): termini e privacy policy; clausole approvate specificamente (artt.
  1341-1342 c.c., configurabili); comunicazioni tecniche (obbligatorie); comunicazioni
  commerciali (facoltative, revocabili da «Il mio account»). Ognuno una riga in `consents`,
  i cambi si aggiungono. Termini e privacy: un indirizzo esterno, o li pubblica il server da
  `<data>/pagine/*.md` (`/pagina/termini`, `/pagina/privacy`), con l'impronta del testo come
  versione.
- **SMTP più tollerante**: spazi tolti, `host:porta`, `smtp://`, `smtps://`; controllo DNS
  all'avvio; il server SMTP compare negli errori di spedizione.
- Dettagli, pagine e API in `docs/utenti.md`, «Iscrizione (fase 10.2)».

## 5. Profilo e cancellazione

Pagina `/profilo` (oggi è il dialogo *Il mio account…*, che diventa una pagina come in
subtracker, raggiungibile anche dal menu dell'utente):

- nome utente e mail; **cambio della mail** (conferma al nuovo indirizzo, avviso al vecchio);
- cambio della password; chiavi API; **sessioni aperte** con «Esci da tutti gli altri
  dispositivi»; dispositivi collegati per la sincronizzazione (fase 10.7);
- preferenze delle mail;
- **«Scarica i miei dati»**: uno zip con tutti i propri spazi in JSON (il formato dei file) e
  i dati dell'account;
- **«Elimina l'account»**, in fondo, in un riquadro rosso.

Eliminare l'account:

1. Si chiede la password (o un link via mail per chi non la ricorda) e di scrivere il nome
   utente.
2. Si mostra cosa succede: gli spazi propri, e per quelli condivisi quante persone perdono
   l'accesso; il consiglio di scaricare i dati prima.
3. L'ultimo amministratore attivo non si elimina (come in subtracker).

Cosa sparisce e cosa resta:

| | |
|---|---|
| Spazi propri (con cestino, cronologia, immagini, schema utente) | eliminati |
| Ruoli negli spazi degli altri | tolti |
| Commenti e proposte negli spazi degli altri | restano, con autore «account eliminato» |
| Sessioni, chiavi API, dispositivi collegati | revocati subito |
| Mail e nome utente | riservati per i 30 giorni, poi liberi per una nuova iscrizione |
| Registro (`audit`) | resta la riga dell'eliminazione, senza la mail |

**Dopo 30 giorni** (deciso il 14 novembre): lo stato diventa `in_eliminazione`, l'utente
esce, e per 30 giorni può annullare entrando di nuovo (gli spazi intanto non si vedono più,
neanche ai membri, e il server manda una mail con il link per annullare); poi un compito
notturno elimina tutto. Protegge da errori e da chi ruba una sessione. Un amministratore può
eliminare subito un account in eliminazione, su richiesta.

### 5.1 Com'è fatta (fase 10.3, 14 novembre 2026)

- **`/profilo`** è una pagina (non più il dialogo): nome, mail, password, consensi, sessioni
  aperte, chiavi API, «Scarica i miei dati», «Elimina l'account» in un riquadro rosso. I menu
  «Account» portano lì.
- **Sessioni**: si ricorda programma (User-Agent) e indirizzo all'accesso, e l'ultimo uso
  (aggiornato al più ogni 5 minuti). Ognuna si chiude da sé; «Esci da tutti gli altri
  dispositivi» lascia solo quella in uso.
- **Scarica i miei dati**: zip con `LEGGIMI.txt`, `account.json` (account, consensi, chiavi
  senza segreti, sessioni, spazi, registro) e `spazi/<nome (id)>/…` nel formato dei file
  (anche il cestino), più `schema/` con i propri tipi.
- **Eliminazione**: riepilogo (spazi propri, quante persone perdono l'accesso, cestino), poi
  password e nome utente. L'ultimo amministratore attivo non si elimina. Lo stato diventa
  `in_eliminazione` con `delete_at` a 30 giorni; sessioni, chiavi e link si revocano; gli
  spazi spariscono anche ai membri (il nucleo li sospende); parte una mail con il link
  `/annulla-eliminazione/<token>`. Chi entra con la password giusta vede «Account in
  eliminazione» con il pulsante per annullare.
- **Allo scadere** il compito orario elimina gli spazi propri (senza cestino), toglie
  l'account da membri e ruoli negli spazi degli altri, cancella il suo schema e la riga in
  `users` (sessioni, chiavi, link, consensi vanno con lei); nel registro resta «account
  eliminato» con il nome utente, senza mail; parte la mail «eliminato». Commenti e proposte
  negli spazi degli altri restano, con autore «account eliminato». Un amministratore può
  farlo subito da Utenti… («Elimina subito», solo per account già in eliminazione).
- **Cambio della mail**: oltre alla conferma al nuovo indirizzo, un avviso al vecchio (se era
  confermato).
- Schema di `system.db` alla versione 3: `users.delete_at`; `sessions.agent`, `address`,
  `last_seen`.
- Non fatto: il link via mail per chi vuole eliminare l'account senza ricordare la password
  (si passa da «password dimenticata»); i dispositivi collegati arrivano con la 10.7.

## 6. Cifratura degli spazi (approfondimento)

### 6.1 Da cosa protegge

| Minaccia | Protetto? |
|---|---|
| Chi gestisce il server, o chi ne ruba dischi e backup | sì: il server ha solo dati cifrati |
| Furto del computer con lo spazio **bloccato** | sì |
| Furto del computer con lo spazio **sbloccato**, programmi malevoli sul computer | no |
| Un server compromesso che modifica i dati | si accorge l'app: ogni blocco è autenticato con il suo posto (spazio, oggetto, blocco) |
| Un server che toglie o riporta indietro interi oggetti | in parte: vedi §6.8 |
| Metadati | no: il server vede quanti oggetti e blocchi, le loro dimensioni, quando cambiano, gli id |

### 6.2 Algoritmi e librerie (tutte Rust puro, RustCrypto e BLAKE3)

| Uso | Scelta | Crate |
|---|---|---|
| Cifratura autenticata | **XChaCha20-Poly1305**: nonce casuali di 192 bit, nessun rischio di ripeterli | `chacha20poly1305` |
| Dalla password alla chiave | **Argon2id**, 64 MiB, 3 passaggi, 1 thread (come SiYuan in memoria e passaggi); parametri salvati nel file, si possono alzare | `argon2` (c'è già) |
| Sottochiavi | **HKDF-SHA256** con etichette fisse | `hkdf`, `sha2` |
| Impronte e nomi dei file | **BLAKE3 con chiave** | `blake3` (c'è già) |
| Pulizia della memoria | `zeroize`, `secrecy` | |
| Casualità | sistema operativo | `getrandom` |

AES-GCM è l'alternativa, ma con nonce di 96 bit casuali ha un limite di messaggi per chiave;
XChaCha20 evita il problema ed è veloce anche senza istruzioni AES.

### 6.3 Chiavi

```text
password del portachiavi ──Argon2id(sale)──▶ KEK ──┐
chiave di recupero (256 bit) ──HKDF──▶ RK ─────────┼─ cifrano ▶ chiave principale MK (casuale, 256 bit)
                                                    │
MK ─cifra▶ chiave dello spazio DEK₁, DEK₂, …  (slot «portachiavi» in space.json)
password dello spazio (facoltativa) ─Argon2id▶ ─cifra▶ DEK (slot «password»)

DEK ─HKDF▶ k_testo (blocchi, campi, titolo, relazioni, commenti)
         ▶ k_media (immagini) · k_nomi (nomi dei file delle immagini)
         ▶ k_impronte (cronologia, deduplicazione) · k_indice (riservata)
```

Rispetto al documento di sviluppo (A10, confermato il 14 novembre) c'è un passo in più, la **chiave principale**:
cambiare la password o rigenerare la chiave di recupero tocca solo il portachiavi, non gli
slot di ogni spazio. È anche il modo in cui un secondo computer apre tutto con la stessa
password.

- **Portachiavi** (`<dati>/portachiavi.json`, uno per utente): sale e parametri Argon2id,
  MK cifrata con KEK, MK cifrata con RK, verificatore. Viaggia con la sincronizzazione
  (il server lo conserva senza poterlo aprire).
- **Chiave di recupero**: 256 bit mostrati una volta come 13 gruppi di 4 caratteri
  (base32 Crockford, senza lettere ambigue), da stampare. Apre il portachiavi e permette di
  scegliere una password nuova.
- **Slot riservati per dopo**: «utente» (DEK cifrata con la chiave pubblica X25519 di un
  altro utente) per condividere uno spazio cifrato. Il formato lo prevede da subito, il
  codice no.

### 6.4 Cosa si cifra

Un oggetto di uno spazio cifrato è un file con la stessa struttura di prima, ma con il
contenuto in buste:

```json
{
  "format": 3, "id": "01a…", "cifrato": 1,
  "meta": { "n": "…nonce…", "c": "…testo cifrato…" },
  "body": [ { "id": "01b…", "n": "…", "c": "…" }, … ]
}
```

- **In chiaro**, perché servono alla sincronizzazione: id dell'oggetto e dei blocchi,
  ordine dei blocchi, formato.
- **Cifrati**: ogni blocco del testo (una busta per blocco); in `meta` tipo, titolo, campi,
  relazioni, figli, alias, autori, date, statistiche.
- **Dati associati** di ogni busta: id dello spazio, dell'oggetto, del blocco (o «meta») e
  versione: una busta copiata altrove non si apre.
- **Impronta per i conflitti**: BLAKE3 del testo cifrato. Un blocco si ricifra solo se cambia
  (un nonce nuovo cambierebbe l'impronta e creerebbe falsi conflitti).
- **`space.json`**: nome e istruzioni cifrati; in chiaro proprietario, membri (sempre solo il
  proprietario, per ora), slot.
- **Immagini**: cifrate per intero con `k_media`; il nome del file è BLAKE3 con `k_nomi` del
  contenuto, così due immagini uguali restano un file solo senza rivelarlo.
- **Cronologia** (`history/`): blocchi cifrati come sopra; le impronte dei blocchi con
  `k_impronte` (risolve il punto aperto di `docs/revisione.md`).
- **Commenti e proposte**: cifrati come i blocchi.
- **Dialoghi con l'AI** di uno spazio cifrato: cifrati con la sua chiave. ❓ E prima di
  mandare testo di uno spazio cifrato a un servizio esterno, l'app lo chiede (una volta per
  spazio).

**Granularità di `meta`** (deciso il 15 novembre): **tre buste**, `campi` (con titolo e
tipo), `relazioni`, `figli`, come le parti che oggi cambiano con operazioni diverse; così
spostare un figlio e cambiare un campo da due parti non diventano un conflitto.

### 6.5 Sblocco e blocco

- **Sblocco** (password del portachiavi, una volta per sessione dell'app): MK in memoria;
  ogni spazio cifrato si apre quando serve (DEK in memoria, cache costruita).
- **Blocco automatico** dopo 10 minuti senza attività sullo spazio (dalle impostazioni);
  «Blocca tutto» nel menu. Al blocco: chiavi azzerate, cache eliminata, schede di quello
  spazio chiuse con un avviso, eventi WebSocket solo «bloccato».
- Lo spazio bloccato compare nell'albero con 🔒 e il nome «Spazio cifrato».

### 6.6 Ricerca e cache

La cache (`cache.db`: albero, backlink, relazioni inverse, ricerca FTS5) di uno spazio
cifrato non può stare in chiaro su disco. Le strade possibili, approfondite il 14 novembre:

| | Come | Dipendenze | Apertura dello spazio | Cosa resta su disco | Note |
|---|---|---|---|---|---|
| **A. In memoria** | SQLite in memoria, costruito decifrando tutti i file allo sblocco | nessuna | ricostruzione completa: da misurare, si stimano pochi secondi per qualche migliaio di oggetti | niente | la più semplice; lenta con spazi grandi |
| **B. In memoria con istantanea cifrata** (proposta) | come A, ma al blocco (e ogni tanto) il database in memoria si salva in un blob (`Connection::serialize` di `rusqlite`, funzionalità `serialize`) cifrato con `k_indice` (XChaCha20-Poly1305); allo sblocco si decifra e si carica (`deserialize`), poi `cs-index` aggiorna solo i file cambiati (lo fa già, con l'impronta dei file) | solo la funzionalità `serialize` di `rusqlite`, già nel progetto | decifrare un blob di qualche MB più gli oggetti cambiati: quasi immediata | `cache.cifrata`, un blob autenticato | se l'istantanea manca o non si apre si torna ad A; scrittura del blob intero (pochi MB) al blocco |
| **C. SQLCipher con la libcrypto di sistema** | `cache.db` cifrato pagina per pagina, chiave da HKDF della DEK | `rusqlite` con `bundled-sqlcipher`: su Linux e Windows serve OpenSSL installato; su macOS usa Security.framework | immediata | `cache.db` cifrato | rompe la regola del progetto (niente OpenSSL); su Windows complica la distribuzione |
| **D. SQLCipher con OpenSSL compilato** | come C | `bundled-sqlcipher-vendored-openssl`: compila OpenSSL (serve perl e make) | immediata | come C | build più lunga e una seconda libreria crittografica accanto a RustCrypto |
| **E. SQLite3 Multiple Ciphers** | variante di SQLite in C con cifrari incorporati (anche ChaCha20-Poly1305), senza OpenSSL | non c'è una funzionalità di `libsqlite3-sys`: servirebbe compilarla da noi o una crate non ufficiale | immediata | `cache.db` cifrato | promettente, ma da mantenere a mano |
| **F. VFS cifrato scritto da noi** | uno strato sotto SQLite che cifra le pagine con XChaCha20 | nessuna libreria nuova, ma codice delicato (journal, WAL, dimensioni delle pagine) | immediata | `cache.db` cifrato | troppo rischioso per il guadagno |

**Scelta: B** (A9, 14 novembre). Non aggiunge librerie crittografiche (tutto passa da
`chacha20poly1305`, come il resto della cifratura), apre gli spazi grandi quasi subito e, se
qualcosa va storto, ricade su A senza perdere dati: la cache resta ricostruibile dai file,
come sempre.

Dettagli di B:

- **Quando si salva l'istantanea**: al blocco dello spazio, alla chiusura dell'app e dopo un
  certo numero di modifiche (o minuti); scrittura atomica (file temporaneo e rinomina), come i
  file degli oggetti.
- **Formato**: versione, nonce, testo cifrato; dati associati: id dello spazio, «indice»,
  versione della cache. Un'istantanea di un'altra versione della cache si scarta e si
  ricostruisce.
- **Cosa non protegge nessuna delle strade**: mentre lo spazio è aperto, la cache è in
  memoria in chiaro e il sistema può scriverla nello swap. Vale anche per SQLCipher (le pagine
  lette stanno in memoria decifrate). Chi vuole di più cifra il disco o lo swap.
- **Misurato nella 10.5** (5000 oggetti, 900 000 parole): A 1,6 s, B 0,1 s con un'istantanea
  di 15 MB. Si usa B, con A quando l'istantanea manca o è di un'altra versione.

Alternative scartate per la ricerca: un indice in Tantivy (un secondo motore accanto a FTS5)
e gli «indici ciechi» (impronte con chiave delle parole scritte su disco), che rivelano quante
volte compare ogni parola.

### 6.7 Uno spazio esistente diventa cifrato (e viceversa)

- Comando nel menu ⋮ dello spazio (solo proprietario, solo nell'app desktop, spazio non
  condiviso): riscrive tutti i file, cronologia e immagini comprese.
- Le copie in chiaro restano dove c'erano prima: nel cestino del sistema, nei backup, sul
  server (versioni vecchie). L'app lo dice; sul server la sincronizzazione sostituisce i file
  e il server cancella le versioni in chiaro.
- **Esportazione in chiaro**: un comando esplicito scrive una cartella JSON leggibile, con
  l'avviso che quella copia non è protetta.
- Uno spazio cifrato non si modifica a mano nei file e il watcher ignora le modifiche esterne
  che non si decifrano (le segnala).

### 6.8 Integrità oltre il singolo blocco

L'autenticazione per blocco impedisce di cambiare o spostare un blocco, ma un server ostile
potrebbe togliere un oggetto o riportarlo a una versione vecchia. ❓ Proposta per dopo la
prima versione: un **registro firmato** dello spazio (versione, elenco degli oggetti con le
loro impronte, MAC con la DEK) che l'app controlla a ogni sincronizzazione.

**Fatto il 19 novembre** come registro autenticato con la chiave dello spazio (dal 21
novembre anche firmato da chi lo scrive, e con chi ha firmato ogni file, §6.12.1): `registro.json` sul server, scritto da chi manda file,
controllato da chi riceve (modifiche applicate solo se confermate, versioni vecchie,
eliminazioni inventate e registri vecchi segnalati con un allarme); in più l'app non torna a
una chiave dello spazio vecchia. Dettagli in `docs/sincronizzazione.md`, «Registro dello
spazio».

### 6.9 Prove

- Vettori noti per ogni primitiva; busta spostata in un altro oggetto o blocco → errore;
  password sbagliata, chiave di recupero, cambio password senza toccare gli spazi.
- Nessun testo in chiaro su disco dopo una sessione di lavoro su uno spazio cifrato (grep
  sui file e sulla cartella temporanea).
- Blocco: chiavi azzerate, cache sparita, API che rispondono «bloccato».
- Sincronizzazione (fase 10.7): il server riceve e restituisce solo buste.

### 6.10 Cosa resta fuori dalla prima versione

Spazi cifrati condivisi tra utenti, apertura dal browser in modalità server, registro
firmato, cifratura dei file temporanei dell'esportazione (si scrivono in una cartella
privata e si cancellano). *(Gli spazi condivisi sono arrivati con la 10.8a, il registro
autenticato il 19 novembre.)*

### 6.11 Decisione del 15 novembre: sul server tutto cifrato

Cambia l'impostazione di questa sezione e delle §6.4, 6.10.

- **Sul computer** si cifrano solo gli spazi che l'utente sceglie (come prima).
- **Sul server di sincronizzazione tutto è cifrato**, anche gli spazi normali: l'app mette
  gli oggetti nelle buste al momento di mandarli e li apre quando li riceve. Un furto dei
  dati del server non rivela alcun testo, titolo, campo o immagine; restano visibili i
  metadati (id, quanti oggetti, dimensioni, quando cambiano).
- **Condivisione solo tramite l'app** (strada 2): la chiave di ciò che si condivide si cifra
  per ogni persona con la sua chiave pubblica (slot «utente», X25519). **Nessun accesso ai
  contenuti dal browser**: il server tiene account, iscrizioni, profilo, amministrazione,
  sincronizzazione e l'elenco delle chiavi pubbliche.
- **Portachiavi** (alternativa A): nasce al primo spazio cifrato **o** alla prima
  sincronizzazione, quello che viene prima; contiene anche la coppia di chiavi X25519
  dell'utente.
- Password e chiave di recupero perse insieme: dati persi anche sul server. Lo si dice
  chiaramente quando si crea il portachiavi.

Risposte del 15 novembre: sul server c'erano solo prove, si riparte da zero (nessuna
migrazione); l'editor nel browser resta nel codice ma spento (§6.12.7); verifica delle
chiavi al primo uso; la crittografia a chiave pubblica dev'essere post-quantistica.

### 6.12 Condivisione cifrata (progetto)

#### 6.12.1 Crittografia post-quantistica

La parte simmetrica è già adatta: chiavi di 256 bit (XChaCha20-Poly1305, HKDF-SHA256, BLAKE3),
che un computer quantistico (Grover) riduce al più a 128 bit di sicurezza; Argon2id non ne
risente. Il rischio quantistico riguarda solo la crittografia a chiave pubblica, cioè la
condivisione: un avversario può registrare oggi le chiavi cifrate per le altre persone e
aprirle domani («raccogli ora, decifra dopo»).

**Scelta: X-Wing**, l'incapsulamento ibrido ML-KEM-768 (FIPS 203, NIST) + X25519, con il
combinatore SHA3-256 di draft-connolly-cfrg-xwing-kem (bozza 11, settembre 2026). Ibrido:
resta sicuro finché tiene **uno** dei due (ML-KEM contro i computer quantistici, X25519 se un
giorno si scoprisse un difetto in ML-KEM, che è giovane). Crate `x-wing` 0.1.1 di RustCrypto
(con `ml-kem` 0.3, `x25519-dalek` 3), Rust puro: dichiara la bozza 06, ma dà esattamente il
vettore di prova della bozza 11 (controllato il 15 novembre; le bozze 07–11 non cambiano il
calcolo). Chiave pubblica 1216 byte, privata un seme di 32, testo incapsulato 1120.

Nota sulle librerie: nessuna implementazione Rust di ML-KEM ha ancora una revisione
indipendente (RustCrypto lo dichiara); `libcrux-ml-kem` è verificata formalmente, ma nel
febbraio 2026 sono stati trovati errori nelle specifiche delle prove (non nel codice).
L'ibrido serve proprio a non dipendere da una sola di queste.

**Firme** (chi ha scritto cosa): ML-DSA-65 (FIPS 204) insieme a Ed25519, sempre ibride.
**Fatte il 21 novembre 2026**: ogni versione mandata al server porta la firma di chi la manda,
le app la controllano, il registro dice chi l'ha firmata (così il server non può toglierla) e
gli autori dei blocchi arrivati vengono dalla firma, non da ciò che dice il file. Il JSON degli
oggetti non cambia. Dettagli in `docs/sincronizzazione.md`, «Firme», e `docs/cifratura.md`.

#### 6.12.2 Chiavi

```text
spazio:   DEK (casuale, negli slot di space.json)
oggetto:  chiave = HKDF(DEK, "scrivistorie 1 oggetto" ‖ id ‖ generazione)
immagine: chiave = HKDF(DEK, "scrivistorie 1 immagine" ‖ nome)
persona:  coppia X-Wing nel portachiavi (privata cifrata con la MK)
```

- **Chiavi per oggetto derivate**, non conservate: chi ha la DEK le calcola, chi riceve un
  documento riceve solo le chiavi di quegli oggetti. La **generazione** (un numero, in chiaro
  nel file) cambia quando si toglie l'accesso a qualcuno: chiave nuova, oggetto ricifrato;
  chi aveva la chiave vecchia non può calcolare la nuova (non ha la DEK).
- Blocchi, le tre buste di `meta`, commenti e proposte di un oggetto si cifrano con la sua
  chiave.
- **Immagini**: ogni immagine ha la sua chiave; le chiavi delle immagini usate da un oggetto
  stanno nella sua busta `meta/campi`, così chi riceve il documento può aprirle. I nomi dei
  file delle immagini restano BLAKE3 con chiave dello spazio (stessa immagine, un file).

#### 6.12.3 Condividere

- **Uno spazio intero**: slot «utente» in `space.json` con la DEK incapsulata per la persona
  (X-Wing → HKDF → busta), legata a spazio e persona.
- **Un documento** (con i suoi figli): per ogni oggetto, la sua chiave incapsulata per la
  persona, in un file di condivisione sul server (`condivisioni/<persona>/<spazio>`), cifrato
  come sopra. Un figlio aggiunto dopo: l'app di chi ha la DEK aggiunge la sua chiave.
  *(Fatto il 27 novembre in una forma un po' diversa: una sola chiave della condivisione
  incapsulata per la persona, ricavata dalla DEK, e le chiavi degli oggetti in buste piccole
  con quella, nel file `condivisioni/<persona>.json` dello spazio; ciò che crea la persona è
  cifrato con chiavi che vengono dalla chiave della condivisione. Vedi `docs/condivisione.md`.)*
- **Togliere l'accesso**: nuova generazione per gli oggetti tolti (o una DEK nuova per uno
  spazio intero, con tutti gli slot riscritti); chi resta riceve le chiavi nuove.

#### 6.12.4 Permessi sul server

Il server non legge, ma i ruoli (membri, condivisioni, ruolo per oggetto) restano **metadati
in chiaro** e il server li applica a ciò che riceve: un lettore non manda modifiche, un
commentatore solo commenti e proposte (file separati), solo il proprietario cambia membri e
slot. L'elenco delle immagini usate da un oggetto è in chiaro (nomi, non contenuto), perché il
server sappia chi può scaricarle. Il controllo vero dei contenuti lo fa l'app di chi legge:
una busta che non si apre si scarta e si segnala.

#### 6.12.5 Fiducia nelle chiavi pubbliche

Il server pubblica la chiave pubblica di ogni account. **Verifica al primo uso**: l'app
ricorda la chiave di ogni persona la prima volta che la usa e, se cambia, avvisa e non
condivide più finché non la si accetta. Impronta per chi vuole confrontarla a voce:
BLAKE3 della chiave pubblica, 10 gruppi di 4 caratteri (base32 Crockford, come la chiave di
recupero).

#### 6.12.6 Cosa resta visibile al server

Id di spazi, oggetti e blocchi, ordine dei blocchi, generazioni, dimensioni, orari, chi è
membro di cosa e con che ruolo, quali immagini usa un oggetto, le chiavi pubbliche. Nessun
testo, titolo, nome di spazio, campo, relazione, commento o immagine.

#### 6.12.7 L'editor nel browser

Resta nel codice ma **spento** in `scrivistorie-server`: dopo l'accesso c'è solo la pagina
dell'account (profilo, utenti per gli amministratori). È lo stesso codice dell'app desktop,
e i ruoli e la condivisione della fase 8 serviranno nell'app per gli spazi condivisi.
L'opzione nascosta `[sperimentale] contenuti_web = true` lo riaccende (solo per le prove).

**3 dicembre 2026**: tolto dal server (`docs/utenti.md`, «Nel browser solo l'account»): il
server non apre più spazi; restano account, amministrazione e sincronizzazione.

#### 6.12.8 Fasi

| | Cosa |
|---|---|
| 10.4 bis | `cs-crypto`: coppia X-Wing nel portachiavi, impronta, buste per una persona, slot «utente», chiavi per oggetto — **fatta il 15 novembre**; editor nel browser spento nel server |
| 10.5 | spazi cifrati nell'app (come prima, con le chiavi per oggetto e le tre buste di `meta`) — **fatta il 15 novembre** |
| 10.6 | sincronizzazione lato server: solo buste; permessi su metadati; chiavi pubbliche — **fatta il 16 novembre** |
| 10.7 | sincronizzazione nell'app: cifra quando manda, apre quando riceve; portachiavi alla prima sincronizzazione — **fatta il 16–17 novembre** |
| 10.8 | condivisione nell'app: spazi e documenti, verifica al primo uso, togliere l'accesso — **10.8a (spazi interi) fatta il 17 novembre**, **10.8b (documenti) fatta il 27 novembre**, **10.8c (permessi, ricondivisione, cessioni) il 28–29 novembre** (`docs/condivisione.md`) |
| 10.9 | cronologia sincronizzata (righe cifrate aggiunte in fondo); da quale computer arriva una modifica — **fatta il 17 novembre** |

## 7. Collegare l'app al server

Per la sincronizzazione l'app ha bisogno di una chiave del server. Invece di copiare chiavi
a mano:

1. Nell'app: *Sincronizzazione → Collega un server…*, si scrive l'indirizzo.
2. L'app apre il browser su `https://server/collega?codice=ABCD-1234` (codice mostrato anche
   nell'app).
3. L'utente entra con la password (sempre, anche se il browser era già dentro: la sessione
   di prima si chiude), vede «Collegare *Scrivistorie sul portatile di Franz*?» e conferma.
   La conferma vale solo dalla sessione aperta per quel codice.
4. Il server crea una chiave API legata a quel dispositivo; l'app la riceve e la mette nel
   portachiavi del sistema. Dal profilo la si revoca.

È lo schema «device authorization» di OAuth, fatto in casa e senza fornitori esterni. La
chiave API manuale resta per gli script.

**Fatto il 16 novembre** (dettagli in `docs/sincronizzazione.md`, «Collegare l'app al
server»): codice di otto caratteri valido dieci minuti, conferma sul server dopo l'accesso,
chiave nel portachiavi del sistema (o in un file solo dell'utente), portachiavi degli spazi
cifrati e chiave pubblica allineati con il server. Poi la sincronizzazione degli spazi
(stesso giorno): scelta degli spazi, chiave di sincronizzazione per quelli in chiaro, giro
ricevi-invia con cursore, unione a tre vie blocco per blocco, eliminazioni nel cestino,
scaricare uno spazio su un altro computer. **10.7 chiusa il 17 novembre**: nomi delle
immagini con chiave sul server, slot che viaggiano (verificati), segno nel pannello, passaggio
al portachiavi del server quando due computer ne hanno due diversi.

## 8. Fasi

| Fase | Cosa | Stima |
|---|---|---|
| **10.0** | Due eseguibili (`cs-web`, `scrivistorie`, `scrivistorie-server`); AI solo nel desktop — **fatta il 14 novembre** (§2.1) | 1 g |
| **10.1** | `system.db` per gli account, migrazione da `users/`, mail nell'account, accesso con mail — **fatta il 14 novembre** (dettagli in `docs/utenti.md`, `cs-users`) | 1–2 g |
| **10.2** | Mail (SMTP, coda, cartella per le prove); modalità di iscrizione; form `/iscrizione`, conferma, password dimenticata, inviti via mail; protezione dei form — **fatta il 14 novembre** (§4.6) | 2–3 g |
| **10.3** | Pagina del profilo: mail, password, sessioni, scarica i miei dati, elimina l'account — **fatta il 14 novembre** (§5.1) | 2 g |
| **10.4** | `cs-crypto`: portachiavi, slot, buste, sottochiavi, prove (senza interfaccia) — **fatta il 15 novembre** (formato in `docs/cifratura.md`); **10.4 bis** (stesso giorno): coppia X-Wing post-quantistica, buste per una persona, slot «utente», chiavi per oggetto; editor nel browser spento nel server (§6.11–6.12) | 2 g |
| **10.5** | Spazi cifrati nell'app: creare, cifrare uno spazio esistente, sblocco e blocco, cache in memoria, esportazione in chiaro, immagini e cronologia — **fatta il 15 novembre** (dettagli in `docs/cifratura.md`); AI spenta negli spazi cifrati finché i dialoghi non sono cifrati (**accesa il 18 novembre**: dialoghi cifrati e consenso, `docs/cifratura.md`) | 3–4 g |
| **10.6** | Sincronizzazione lato server: registro delle modifiche con cursore, tombstone, API `changes`, spazi cifrati come buste — **fatta il 16 novembre** (`docs/sincronizzazione.md`, crate `cs-sync`) | 2–3 g |
| **10.7** | Sincronizzazione nell'app: collegamento (§7), scelta degli spazi, primo allineamento, pull/push, coda offline, conflitti; tutto cifrato verso il server (§6.11) — **fatta il 16–17 novembre** (`docs/sincronizzazione.md`) | 4–5 g |
| **10.8** | Condivisione cifrata nell'app: spazi e documenti, verifica delle chiavi al primo uso, togliere l'accesso (§6.12) — **10.8a fatta il 17 novembre**: spazi interi (slot «utente», verifica al primo uso con l'impronta, ruoli, togliere l'accesso con una chiave nuova adottata dagli altri computer, uscire), in `docs/condivisione.md`; **10.8b fatta il 27 novembre**: un documento con i figli (una chiave della condivisione per persona, ricavata da quella dello spazio, e con lei le chiavi degli oggetti del ramo; permessi per oggetto sul server; figli, commenti e immagini aggiunti dopo; generazioni nuove togliendo), in `docs/condivisione.md`; **10.8c fatta il 28–29 novembre**: permesso di esportare, copiare e duplicare (copia cifrata sul disco senza), copia eliminata togliendo l'accesso, «può condividere» con richieste firmate applicate dal proprietario, stato dei commenti da commentatore, cronologia a chi riceve dei documenti, passaggio di proprietà di spazi e documenti, in `docs/condivisione.md` | 3–4 g |
| **10.9** | Cronologia sincronizzata: le righe della cronologia (già cifrate una per una) viaggiano con il resto, aggiunte in fondo senza conflitti; un computer nuovo riceve anche le versioni di prima; nella cronologia, da quale computer arriva una modifica al posto di «modificato fuori dall'app» (deciso il 17 novembre: dopo la 10.8) — **fatta il 17 novembre** (una revisione per file sul server, `docs/sincronizzazione.md`); con lei commenti condivisi e sola lettura vera per lettori e commentatori (`docs/condivisione.md`) | 2 g |

Prima le parti utenti (10.0–10.3), che si provano da sole; poi la cifratura (10.4–10.5), che
fissa il formato dei file prima che la sincronizzazione lo porti sul server; infine la
sincronizzazione.

## 9. Note su subtracker

Due cose viste nel codice di subtracker, da non riportare in Scrivistorie (e da correggere
lì):

- in `src/utilities/sendmail.rs` mittente, server SMTP e **password SMTP sono scritti nel
  codice**: vanno in variabili d'ambiente e la password va cambiata, perché sta nella
  cronologia del repository;
- la registrazione risponde «Email già registrata», che permette di scoprire chi è iscritto.
