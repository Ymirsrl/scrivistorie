# L'app sul telefono

21 dicembre 2026. Prova tecnica su Android: l'app parte, tiene i testi e ci si scrive. Non è
ancora un'app da distribuire: vedi «Resta».

## Scelta

La stessa app, con Tauri 2 mobile: il server di `cs-web` gira nel processo dell'app e la pagina
sta nella web view del sistema, come sul computer (`docs/app.md`). Scartate:

- **Dioxus** o un altro framework: l'interfaccia andrebbe riscritta, e l'editor (Tiptap)
  resterebbe comunque JavaScript in una web view;
- **una webapp**: la cifratura starebbe in pagine mandate dal server, che potrebbe cambiarle e
  prendere le chiavi; e l'editor nel browser è stato tolto apposta (`docs/utenti.md`).

## Com'è fatto

`cs-app` è una libreria con due avvii: `src/computer.rs` (l'eseguibile `scrivistorie-app`) e
`src/telefono.rs`. Il progetto Android è in `crates/cs-app/gen/android`, generato da
`cargo tauri android init` e poi modificato: **sta nel repository**.

- **Cartelle**: configurazione e cartella di lavoro nella cartella privata dell'app
  (`config/` e `Scrivistorie/`). Non si sceglie una cartella.
- **Porta**: scelta al primo avvio e poi fissa. Se la tiene un'altra app se ne usa una libera,
  perché a chi occupa la porta non va mandato il token.
- **HTTP in chiaro** solo verso `127.0.0.1` (`network_security_config.xml`).
- **Niente backup** del sistema né passaggio da un telefono all'altro (`allowBackup`,
  `data_extraction_rules.xml`): nella cartella ci sono le chiavi.
- **Chiavi** nel portachiavi del sistema, che su Android è il Keystore: vedi sotto.
- **Link esterni** nel browser del sistema (`tauri-plugin-opener`), aperti da un altro thread:
  chiesti da quello dell'interfaccia bloccano l'app.
- **Tastiera e barre del sistema**: `MainActivity.kt` restringe la pagina, così la riga che si
  scrive resta sopra la tastiera.

**Campi con indirizzi, nomi utente e mail**: hanno `inputmode` e niente correzioni
(`PER_INDIRIZZI` e `PER_NOMI_UTENTE` in `web/src/people.js`, e gli stessi attributi nelle pagine
di accesso), altrimenti la tastiera li crede frasi e mette uno spazio dopo ogni punto. Le pagine
di accesso sono del server: vale quando si aggiorna quello.

**Schermi stretti** (valgono anche per una finestra stretta sul computer): sotto i 900 px le
colonne laterali sono cassetti, aperti da ☰ e ⓘ; si chiudono aprendo un elemento o toccando il
testo. Sotto i 640 px la testata va a capo. Prova: `web/e2e/stretto.cjs`.

## Sincronizzazione (21 dicembre 2026)

È quella del computer (`docs/sincronizzazione.md`). Sul telefono conta che **pochi secondi dopo
che l'app va in sfondo Android le toglie la rete**, e poi ne congela il processo:

- **collegarsi**: la conferma si dà nel browser, quindi con l'app in sfondo. L'app aspetta finché
  il codice vale (dieci minuti) invece di arrendersi dopo cinque tentativi, e al ritorno il
  dialogo si rilegge. Prova: `la_conferma_arriva_anche_dopo_un_buco_di_rete`
  (`cs-web/tests/collegamento.rs`);
- **tornare in primo piano** fa partire subito un giro (`WindowEvent::Resumed` in `telefono.rs`),
  anche se le attese dopo un server che non risponde erano diventate lunghe;
- **in sfondo non si sincronizza**: arriva solo ciò che si è scritto subito prima di uscire. Il
  resto aspetta che l'app si riapra;
- la **pagina iniziale** ha «Sincronizzazione…»: un telefono nuovo non ha ancora spazi, e prima
  bisognava crearne uno per arrivare al menu (vale anche sul computer);
- il **nome proposto** è il modello del telefono.

## Chiavi nel Keystore (21 dicembre 2026)

Le chiavi che sul computer vanno nel portachiavi del sistema (quella del collegamento, il seme
della firma, le chiavi dei fornitori di AI) su Android stanno in `shared_prefs/keyring-default.xml`,
cifrate con AES-GCM da una chiave che nasce nel Keystore e non ne esce
(`android-native-keyring-store`). `keyring` 4 rifiuta Android, quindi `cs_ai::chiavi` passa da
`keyring-core` e sceglie l'archivio una volta sola.

- **Chi aveva le chiavi in file** (le versioni di prova di prima): all'avvio passano nel Keystore
  (`LinkState::sposta_nel_portachiavi`). Il file si cancella solo dopo aver riletto lo stesso
  valore; se il Keystore non va, resta il file. Cancellare un file non ne cancella le tracce nella
  memoria: per una chiave nuova si scollega e si ricollega l'app.
- **Se il Keystore perde la chiave**, quelle salvate non si leggono più: si ricollega l'app, che
  allora le tiene in file, e il dialogo della sincronizzazione lo dice. Caso non provato.
- **Non protegge**: i testi degli spazi in chiaro e le loro chiavi di sincronizzazione
  (`config/sincronizzazione/`), che stanno nella cartella privata come sul computer; né da un
  telefono sbloccato con l'app aperta. Per i testi c'è lo spazio cifrato.
- **Nessuna impronta o PIN** all'apertura.

Prove: `cs-web/tests/portachiavi_sistema.rs`, con un portachiavi finto. Sull'emulatore:
aggiornamento di un'app collegata con i file, riavvio, collegamento da zero, scollegamento.

## Usabilità (21 dicembre 2026)

- **Si sa di essere sul telefono.** La finestra mette `window.__SCRIVISTORIE_TELEFONO__` prima che
  la pagina parta (`initialization_script` in `telefono.rs`); `base.html` aggiunge la classe
  `telefono` a `<html>` e `web/src/telefono.js` esporta `TELEFONO`.
- **Voci nascoste.** Ciò che ha la classe `solo-computer` non si vede sul telefono: cartelle di
  lavoro, «Esci», archivio git, dividere i riquadri, agenti da riga di comando; nel menu ⋮ della
  riga mancano «Mostra nella cartella» e «Copia percorso».
- **Un riquadro solo.** Sul telefono non si divide: ciò che si aprirebbe accanto va in una
  scheda, e una disposizione salvata con più riquadri si riunisce in uno (`onePane`).
- **Tasto Indietro.** `MainActivity.kt` chiede prima alla pagina (`window.scrivistorieIndietro`):
  chiude, uno alla volta, l'ultimo dialogo (come Esc, con l'evento `cancel`), un menu, il menu
  della riga o i suggerimenti, un cassetto. Se non c'è niente da chiudere torna alla pagina di
  prima, o manda l'app in sfondo. Il plugin `app` di Tauri registra un suo callback dopo
  `onCreate`, e vince l'ultimo registrato: il nostro si registra di nuovo a ogni `onResume`.
- **Ultimo spazio.** Quando il sistema ha chiuso l'app, la pagina iniziale riapre l'ultimo spazio
  (`localStorage`), se c'è ancora; scegliere «Pagina iniziale» dal menu, dopo, non rimanda
  indietro (`sessionStorage`).
- **Bersagli per il dito** (`@media (pointer: coarse)`): righe dell'albero alte 40 px, ⋮ e «+»
  larghi 40 px, voci dei menu più alte; la barra dell'editor sta su una riga che scorre di lato
  (alta 49 px, prima circa 180 px su tre righe).
- **Testi più grandi** (21 dicembre 2026, dopo la prova sul telefono vero): `MainActivity.kt`
  mette lo zoom del testo della WebView al 112% della dimensione dei caratteri scelta nelle
  impostazioni di Android (la WebView da sola la ignora). Ingrandisce tutte le scritte nella
  stessa misura, senza toccare il CSS.
- Durante il primo scaricamento di uno spazio l'elenco dice «Sincronizzazione in corso…»
  (`docs/sincronizzazione.md`, «Uno spazio che sta arrivando»).
- **Registro su file.** Sul telefono l'uscita standard non va da nessuna parte: il registro
  dell'app va in `scrivistorie.log` nella cartella dei dati (oltre 2 MB all'avvio diventa
  `scrivistorie.log.1`). Con l'APK di prova si legge con `adb shell run-as
  eu.scrivistorie.Scrivistorie cat files/scrivistorie.log` (il percorso esatto dipende da
  `app_data_dir`).
- Gli spazi grandi arrivavano a metà sulla rete del telefono: `docs/sincronizzazione.md`,
  «Risposte interrotte e rilettura».
- Di passaggio: le chiamate `htmx.ajax` passano da `ajax()` in `main.js`, che raccoglie la
  promessa rifiutata senza rete (htmx la rifiuta con `undefined` dopo `htmx:sendError`); prima,
  un aggiornamento dei dettagli partito mentre il server si spegneva dava un errore della pagina.

## Compilare

Servono JDK 21, Android SDK (piattaforma 37, build-tools) e NDK 28, con `JAVA_HOME`,
`ANDROID_HOME` e `NDK_HOME` impostati, e il target Rust
(`rustup target add aarch64-linux-android`; `x86_64-linux-android` per l'emulatore).

```sh
cd crates/cs-app
CARGO_PROFILE_DEV_DEBUG=0 cargo tauri android build --debug --target x86_64 --apk
adb install -r gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
```

### APK piccolo (23 dicembre 2026)

`crates/cs-app/pacchetti/android/costruisci.sh` (con `--installa` lo mette sul telefono collegato)
fa `target/android/Scrivistorie-<versione>-arm64.apk`: 82 MB invece dei 280 e più della versione
`--debug`, che ha codice non ottimizzato e simboli. È firmato con la chiave di debug del computer,
quindi si installa sopra la versione di debug senza perdere i dati; per distribuirlo serve una
chiave propria. Un APK di debug molto più grande del suo contenuto ha spazio vuoto lasciato da
Gradle, che aggiorna il file precedente: si cancella e si ricompila.

## Provato

Su un emulatore Android 16 (Pixel 7, x86_64), con Gboard in inglese: creare uno spazio e un
documento; scrivere con la correzione automatica, cancellare, andare a capo; `[[` con la scelta
dal menu; testo salvato andando in sfondo subito dopo aver scritto e ritrovato dopo la chiusura
del processo; server che risponde dopo 25 secondi in sfondo.

Sincronizzazione, con un server e un computer sulla stessa macchina dell'emulatore: collegarsi con
20 secondi in sfondo; scaricare uno spazio aprendo il portachiavi; modifiche nei due sensi in 2-3
secondi; scrivere e uscire subito; ritorno dopo 15 secondi in sfondo e dopo 25 di processo
congelato; 35 secondi senza server; processo ucciso con una modifica non mandata. La conferma del
codice è stata data dal browser del computer, non da quello del telefono.

Usabilità, sull'emulatore con tocchi veri (`adb shell input tap`): menu senza le voci del
computer; il tasto Indietro chiude nell'ordine il menu della riga, il cassetto, il menu e il
dialogo, poi manda l'app in sfondo; dopo la chiusura forzata si riapre l'ultimo spazio; una
disposizione con due riquadri torna in uno; nessun errore nella pagina.

## Resta

- Provare su un telefono vero (`aarch64`), con la tastiera in italiano, la dettatura e altre
  tastiere; soste lunghe in sfondo.
- Con il server vero in HTTPS la sincronizzazione funziona (prova di Franz dal telefono, 21
  dicembre). Restano da provare cambio di rete, spazi cifrati e condivisi con un'altra persona.
- Sincronizzare in sfondo (`WorkManager`), se servirà.
- I testi che dicono «questo computer».
- Impronta o PIN per aprire l'app o il portachiavi, se servirà.
- Esportare, importare e condividere file con i selettori del sistema: ora non funzionano.
- Provare il tasto Indietro e i gesti di ritorno su un telefono vero; riordinare le voci dei menu
  pensando al dito (oggi sono quelle del computer, meno le nascoste).
- Versione `release` firmata; peso (Typst è compreso).
- iOS.
