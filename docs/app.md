# L'app in una finestra (fase 7)

22 novembre 2026. Scrivistorie in una finestra nativa, senza browser: l'eseguibile
`scrivistorie-app` (crate `cs-app`, con [Tauri 2](https://tauri.app)).

## Idea

È la stessa app di `scrivistorie`: stessi argomenti, stessa configurazione
(`~/.config/scrivistorie/config.toml`), stesse cartelle di lavoro, stesso server HTTP in locale,
nello stesso processo. Cambia solo dove si vede l'interfaccia: invece di aprire il browser, si
apre una finestra con il motore web del sistema (WebKitGTK su Linux, WebKit su macOS, WebView2
su Windows) sull'indirizzo del server. Il frontend non cambia: è lo stesso di `web/dist/`,
servito dallo stesso server.

```text
scrivistorie-app ─┬─ server Axum (cs-web) su 127.0.0.1:<porta>, come scrivistorie
                  └─ finestra Tauri ──► http://127.0.0.1:<porta>/?token=…
```

Perché così e non con le pagine dentro l'eseguibile e i comandi di Tauri (IPC): il server serve
già tutto (pagine, API, WebSocket degli eventi, AI con il ponte MCP, sincronizzazione), e
l'interfaccia resta una sola per il browser e per la finestra. La finestra aggiunge solo ciò
che il browser fa da sé e una finestra no (sotto). Le pagine nella finestra non hanno accesso
alle API di Tauri (`withGlobalTauri: false`, nessun permesso): restano pagine web come nel
browser.

`scrivistorie` resta com'è: per chi preferisce il browser, per le prove nel browser (e2e) e per
lo sviluppo.

## Cosa aggiunge la finestra

- **Una sola istanza.** Un secondo avvio porta in primo piano la finestra che c'è ed esce
  (`tauri-plugin-single-instance`). Non vale con `--data`, `--config` o `--config-dir`: lì si
  vogliono proprio più istanze (prove, due account).
- **Posizione e dimensione** della finestra ricordate (`tauri-plugin-window-state`, in
  `~/.config/eu.scrivistorie.Scrivistorie/.window-state.json`). La prima volta 1280×860,
  centrata.
- **Il titolo** della finestra è quello della pagina («Scrivistorie — Romanzi»).
- **Link esterni nel browser del sistema.** La finestra mostra solo l'app: un link verso un
  altro indirizzo (un campo «indirizzo web», un link in una risposta dell'AI, la pagina del
  server per collegare l'app, i termini d'uso) si apre nel browser (o nel programma di posta
  per `mailto:`), anche quando la pagina chiede una finestra nuova. Gli altri schemi
  (`file:`, `javascript:`…) non si aprono. Il link passa al sistema senza una shell (3
  dicembre 2026): su Windows `rundll32 url.dll,FileProtocolHandler`, non più `cmd /C start`,
  che leggeva `&`, `|`, `^` e `%…%` del link come comandi (`reveal::open_url`).
- **Salva con nome.** Nel browser un'esportazione o il pacchetto di uno spazio si scaricano.
  Nella finestra la pagina manda il file al server (`POST /api/app/salva?nome=…`), che apre la
  finestra di dialogo del sistema «Salva» (proposta: Scaricati, poi l'ultima cartella scelta)
  e lo scrive. L'avviso «Esportato: Neve.pdf» ha **Mostra nella cartella**
  (`POST /api/app/mostra`, solo per i file salvati dall'app in questa sessione). «Annulla» nel
  dialogo lascia aperto il dialogo dell'esportazione.
- **Stampa** (la chiave di recupero): da un riquadro nascosto invece che da una finestra nuova.
- **La cartella di lavoro con il dialogo del sistema.** Alla prima apertura, accanto a «Usa la
  cartella «Scrivistorie»», c'è **Scegli una cartella…**; nel dialogo delle cartelle di lavoro
  (menu File) **Sfoglia con il sistema…**. La cartella scelta si apre subito
  (`POST /api/app/scegli-cartella`). Lo sfoglia della pagina resta, come nel browser.
- **Pacchetti aperti con l'app** (22 novembre). Un doppio clic su un file `*.scst` (un
  elemento o uno spazio esportato come pacchetto; anche `*.scrivistorie.json`, l'estensione di
  prima del 23 novembre) apre Scrivistorie, o la porta in primo piano se è già aperta; il file
  arriva anche come argomento (`scrivistorie-app Neve.scst`) o, su macOS, dall'evento «apri
  file». Il file va in coda e la pagina
  chiede **in quale spazio importarlo** (proposto: quello aperto; gli spazi cifrati chiusi non
  ci sono), con «Importa» e «Non importare»; gli elementi vanno in fondo allo spazio, come con
  «Importa un pacchetto Scrivistorie…». La coda aspetta finché non c'è uno spazio aperto (alla
  prima apertura, dopo la scelta della cartella). La pagina legge solo i file in coda
  (`GET /api/app/aperti`, `POST /api/app/aperti/leggi`, `POST /api/app/aperti/scarta`).
- **Uscire.** «Spegni Scrivistorie…» diventa **Esci da Scrivistorie**, senza domanda.
  Chiudere la finestra fa lo stesso: la pagina salva il testo in sospeso
  (`window.__scrivistorieEsci`), poi spegne il server, e allo spegnimento l'app esce. Se la
  pagina non risponde entro sei secondi, il server si spegne lo stesso (gli spazi cifrati si
  bloccano come sempre). Spegnere il server in un altro modo (Ctrl+C, `SIGTERM`, un
  `scrivistorie` di un'altra versione che prende il posto) chiude anche la finestra.
- **Menu**: sono quelli della pagina, come nel browser. Su macOS Tauri aggiunge da sé la barra
  dei menu del sistema (Scrivistorie, Modifica con Copia e Incolla, Finestra), che serve alle
  scorciatoie ⌘C ⌘V.
- **WebKitGTK e certi driver** (NVIDIA, alcune configurazioni Wayland) mostrano una finestra
  vuota con il rendering DMA-BUF: l'app imposta `WEBKIT_DISABLE_DMABUF_RENDERER=1`, se chi la
  avvia non l'ha già impostata (con `=0` si riaccende).

- **Controllo ortografico**: lo fa l'app stessa, uguale nel browser e nella finestra su ogni
  sistema (`docs/ortografia.md`); quello del motore web è spento.

La pagina sa di essere nella finestra da `window.__SCRIVISTORIE_APP__ = {server}`, messo dalla
finestra prima che la pagina parta (`web/src/nativa.js`). `server: false` quando la finestra
si apre su uno Scrivistorie già in esecuzione (sotto): allora uscire non lo spegne.

## Avvio

```sh
scrivistorie-app                          # come un'applicazione
scrivistorie-app --data ~/prova --config-dir ~/prova/config   # cartella e configurazione a mano
```

- Gli argomenti sono quelli di `scrivistorie` (`cs_desktop::Args`); `--no-browser` non serve.
- **Porta**: quella della configurazione (4321). Se c'è già Scrivistorie:
  - della stessa versione (lo stesso eseguibile, cioè l'app stessa): ci pensa l'istanza
    unica;
  - di un'altra versione (per esempio `scrivistorie` nel browser): lo spegne e prende il suo
    posto, come fa `scrivistorie`;
  - un altro programma: lo dice in una finestra di messaggio ed esce.
- La **prima apertura** è quella di sempre: la pagina chiede la cartella di lavoro (dentro la
  finestra).
- Il **ponte MCP** per gli agenti AI è lo stesso eseguibile (`scrivistorie-app mcp-ponte`),
  come per `scrivistorie`.

## Compilare

Su Linux servono le librerie di WebKitGTK 4.1 (e GTK 3):

| Sistema | Pacchetti |
|---|---|
| Arch, CachyOS, Manjaro | `webkit2gtk-4.1` (con `base-devel`) |
| Debian, Ubuntu | `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev` |
| Fedora | `webkit2gtk4.1-devel gtk3-devel librsvg2-devel` |

Su macOS e Windows il motore web c'è già (su Windows, WebView2 è incluso in Windows 10 e 11).

```sh
cargo build -p cs-app                 # target/debug/scrivistorie-app
cargo build -p cs-app --release
```

`cs-app` sta nel workspace ma non tra i `default-members`: `cargo build` e `cargo test` senza
`-p` (e senza `--workspace`) lo lasciano fuori, così chi non ha WebKitGTK compila il resto come
prima. `cargo test --workspace` e `cargo clippy --workspace` lo comprendono.

**Pacchetti installabili**, con la riga di comando di Tauri (`cargo install tauri-cli
--version "^2" --locked`, una volta):

```sh
cd crates/cs-app
cargo tauri build                     # .deb, .rpm e AppImage in target/release/bundle/
cargo tauri build --bundles deb       # solo uno
```

I pacchetti hanno nome, icona e voce nel menu delle applicazioni («Scrivistorie», categoria
Produttività). Su macOS e Windows l'associazione dei file `.scst` la dichiara
`bundle.fileAssociations` di `tauri.conf.json` (da provare su quei sistemi). Su Linux (`.deb`, `.rpm`) installano anche il tipo **«pacchetto Scrivistorie»**
(`application/x-scrivistorie-pacchetto`, i file `*.scst` e quelli di prima `*.scrivistorie.json`:
`pacchetti/scrivistorie-mime.xml` in `/usr/share/mime/packages/`) e una voce che apre quei file
(`pacchetti/scrivistorie.desktop`, con `%F`: il modello di Tauri non passa i file aperti);
`pacchetti/postinst.sh` e `postrm.sh` aggiornano le banche dati dei tipi e delle applicazioni.

**Compilata da sorgente**, senza pacchetti (per esempio su Arch o CachyOS):

```sh
cargo build -p cs-app --release
crates/cs-app/pacchetti/installa-utente.sh      # voce nel menu, icona, doppio clic sui pacchetti
crates/cs-app/pacchetti/installa-utente.sh --rimuovi
```

Lo script scrive solo nella cartella dell'utente (`~/.local/share`): la voce del menu punta
all'eseguibile compilato (o a quello dato come argomento), e Scrivistorie diventa l'app
predefinita per i pacchetti.

L'AppImage scarica i suoi strumenti la prima volta (serve la rete). Per distribuirla c'è lo
script apposito (sotto, «AppImage da distribuire»). Su macOS (`.app`, `.dmg`) e
Windows (`.msi`, NSIS) si compila sul sistema stesso; la firma del codice (notarizzazione Apple,
certificato per Windows) è da fare quando si distribuirà.

### AppImage da distribuire (4 dicembre 2026)

```sh
crates/cs-app/pacchetti/appimage/build.sh          # nel container Ubuntu 22.04 (Docker o Podman)
crates/cs-app/pacchetti/appimage/build.sh --qui    # su questo sistema
```

Risultato: `target/appimage/Scrivistorie-<versione>-x86_64.AppImage`.

- **Cartella target sua**: la compilazione sta in `target/appimage/ubuntu-22.04/` (o
  `target/appimage/qui/`), non in `target/release/`. `cargo build --release -p cs-app` resta
  com'è: niente binario sovrascritto, niente ricompilazioni per le feature diverse
  (`cargo tauri build` aggiunge `tauri/custom-protocol`) né per il compilatore del container.
- **Perché nel container**: un'AppImage parte solo dove la glibc è uguale o più nuova di
  quella con cui è compilata. Ubuntu 22.04 (glibc 2.35) copre Ubuntu 22.04+, Debian 12,
  Fedora 36+ e le Arch aggiornate; compilata su CachyOS non partirebbe su quelle più vecchie.
  `--qui` va bene per provarla su questo computer.
- **Il container** (`pacchetti/appimage/Dockerfile`): le librerie di sviluppo di Tauri
  (WebKitGTK 4.1, GTK 3, appindicator, librsvg, xdo, dbus), Rust stable e `tauri-cli`. Gira con
  l'utente di chi lancia lo script (i file in `target/` restano suoi); registro di Cargo e
  strumenti scaricati da Tauri (linuxdeploy) in due volumi, `scrivistorie-appimage-cargo` e
  `scrivistorie-appimage-home`, così il secondo giro ricompila solo ciò che è cambiato. Si
  tolgono con `docker volume rm` quando non servono più. Rust stable si aggiorna rifacendo
  l'immagine (`docker build --no-cache`).
- **Chi la usa**: serve `libfuse2` (non c'è di default su Ubuntu 24.04 e Fedora recenti),
  oppure `./Scrivistorie-….AppImage --appimage-extract-and-run`. Voce nel menu e doppio clic
  sui `.scst` non si installano da soli (Gear Lever, AppImageLauncher, o
  `installa-utente.sh` con il percorso dell'AppImage). Su alcuni driver grafici la WebKit
  inclusa mostra una finestra bianca: `WEBKIT_DISABLE_DMABUF_RENDERER=1`.
- **Programmi del sistema** (6 dicembre 2026): il lanciatore dell'AppImage imposta per
  l'app `LD_LIBRARY_PATH`, `XDG_DATA_DIRS`, `QT_PLUGIN_PATH`, `GTK_PATH`, `GIO_MODULE_DIR`…
  verso le librerie interne. Ereditate dai programmi lanciati dall'app, li rompevano:
  «Mostra nella cartella» non apriva il gestore dei file (Dolphin con le librerie di Ubuntu
  22.04). `cs_core::ambiente` toglie dall'ambiente di ogni programma lanciato (gestore dei
  file, browser, git, agenti AI, comando delle chiavi) i percorsi dentro l'AppImage
  (`$APPDIR`) e le variabili dell'AppImage; fuori da un'AppImage non cambia niente. Prova:
  `ambiente::tests`.
- **Copia il percorso**: la WebKit dentro l'AppImage (quella di Ubuntu 22.04) rifiuta gli
  appunti se tra il clic e la copia c'è un'attesa (la richiesta del percorso). Il menu ⋮
  chiede il percorso quando si apre, e al clic lo copia subito (`copyTextNow`).
- **Provata** (4 dicembre 2026): 112 MB, glibc richiesta al più 2.35; parte (`--help`) in
  un container `ubuntu:22.04` pulito, senza WebKit, con le sole librerie che l'AppImage dà
  per presenti su ogni desktop (fontconfig, freetype, X11, GL/EGL, harfbuzz, fribidi, nss,
  alsa…, la *excludelist* di linuxdeploy). La finestra vera non è ancora provata da
  un'AppImage (`web/e2e/finestra-vera.sh` vuole Xvfb).

### Flatpak (20 dicembre 2026)

```sh
crates/cs-app/pacchetti/flatpak/costruisci.sh             # costruisce
crates/cs-app/pacchetti/flatpak/costruisci.sh --installa  # e installa per l'utente
```

Risultato: `target/flatpak/Scrivistorie-<versione>-x86_64.flatpak`, da installare con
`flatpak install --user …flatpak` (il runtime GNOME 51 viene da Flathub). ID dell'app
`eu.scrivistorie.Scrivistorie`, lo stesso identificativo di Tauri (prima era
`it.scrivistorie.scrivistorie`: la posizione della finestra ricordata si perde una volta).

- **Da sorgente, offline**, come vuole Flathub: il manifest
  (`pacchetti/flatpak/eu.scrivistorie.Scrivistorie.yml`) compila con il Rust del SDK
  (`org.freedesktop.Sdk.Extension.rust-stable`, 26.08) le dipendenze di `Cargo.lock`, scaricate
  prima in `cargo-sources.json` da `flatpak-cargo-generator.py` (flatpak-builder-tools, a un
  commit fisso). `cargo-sources.json` si rifà quando `Cargo.lock` è più nuovo e sta nel
  repository (si committa con `Cargo.lock`): basta copiarlo per Flathub, e si compila senza
  `uv` né il generatore. Il frontend non si compila: `web/dist/` è già nel repository.
- **Serve** flatpak, `uv` (per il generatore) e da Flathub, per l'utente:
  `org.flatpak.Builder`, `org.gnome.Sdk//51`, `org.freedesktop.Sdk.Extension.rust-stable//26.08`.
  `flatpak-builder` gira come flatpak (`org.flatpak.Builder`): lo script gli passa
  `FLATPAK_USER_DIR`, senza il quale cerca i runtime dell'utente nella sua sandbox e dice «SDK
  non installato».
- **Il sorgente** è il repository com'è sul disco (anche le modifiche non salvate in git),
  senza `target/`, `.git/`, `node_modules/` e le cartelle private. Per Flathub andrà un
  sorgente `git` con url e tag della versione pubblicata.
- **git** non è nel runtime GNOME: il manifest lo compila (2.56, con la sua parte in Rust). Sta
  dentro la sandbox perché il programma che gli passa le credenziali (`GIT_ASKPASS`, l'app
  stessa) deve girare accanto a lui. SSH e i dizionari Hunspell (anche `it_IT`) sono già nel
  runtime.
- **Permessi** (`finish-args`): rete (il server dell'app su 127.0.0.1, sincronizzazione,
  servizi AI), tutta la cartella home (le cartelle di lavoro sono dove le sceglie l'utente),
  `~/.config/scrivistorie`, il portachiavi (`org.freedesktop.secrets`), il gestore dei file
  (`org.freedesktop.FileManager1`, «Mostra nella cartella»), l'agente SSH, e
  `org.freedesktop.Flatpak` per lanciare programmi sul sistema.
- **Configurazione**: dentro un flatpak `$XDG_CONFIG_HOME` è
  `~/.var/app/eu.scrivistorie.Scrivistorie/config`; `cs_web::config::config_dir` usa lo stesso
  `~/.config/scrivistorie` dell'app installata in altro modo, così la configurazione, le
  cartelle di lavoro e il token restano quelli.
- **Programmi sul sistema**: gli agenti AI e il comando che dà la chiave di un servizio AI
  sono programmi dell'utente, installati sul sistema: si cercano e si lanciano con
  `flatpak-spawn --host` (`cs_core::ambiente::sul_sistema` e `cerca_sul_sistema`; prova
  `ambiente::tests::flatpak_spawn_con_cartella_e_variabili`). Girano con le variabili della
  sessione del sistema più quelle dell'agente (non con l'ambiente ridotto: le variabili della
  sandbox, `PATH` e `XDG_…`, lì non valgono); `--watch-bus` li chiude se l'app li chiude o
  esce. Il permesso `org.freedesktop.Flatpak` rende la sandbox aggirabile: va motivato a
  Flathub (gli agenti sono programmi esterni per scelta). Browser e gestore dei file passano
  per i portali (`xdg-open` del runtime).
- **Salva con nome** dal portale (dialogo di KDE): un nome cambiato restava senza estensione
  («Il porto» invece di «Il porto.pdf»). Il dialogo ha ora il filtro del tipo (`PDF`, `EPUB`…),
  e il server aggiunge l'estensione proposta a un nome che non ne ha, se un file con quel nome
  non c'è già (`finestra::con_estensione`, prova `estensione_aggiunta_se_manca`).

## Dove sta

- `crates/cs-desktop/src/lib.rs`: l'avvio comune (`Args`, `prepara` → `Avvio::Pronto` o
  `GiaInEsecuzione`, ponte MCP). `src/main.rs` è `scrivistorie`.
- `crates/cs-app/`: `src/main.rs` (finestra, istanza unica, chiusura, link, salva con nome),
  `tauri.conf.json` (nome, identificativo `eu.scrivistorie.Scrivistorie`, pacchetti),
  `icons/` (l'icona in tutte le misure), `finestra/index.html` (la pagina che Tauri vuole
  avere, mai mostrata: la finestra si apre già sul server), `pacchetti/` (voce del menu, tipo
  dei pacchetti, script dei pacchetti Linux, `installa-utente.sh`, `appimage/`, `flatpak/`).
- `crates/cs-web/src/finestra.rs`: le rotte della finestra (`/api/app/salva`, `/api/app/apri`,
  `/api/app/mostra`, `/api/app/scegli-cartella`, `/api/app/aperti…`), la coda dei file aperti e
  il tratto `Finestra` che `cs-app` implementa con i dialoghi di Tauri. Senza finestra
  rispondono 404; in modalità server non ci sono; rispondono anche senza cartella di lavoro
  (prima apertura).
- `web/src/nativa.js`: la pagina nella finestra (salvare, stampare, uscire); il dialogo dei
  pacchetti aperti in `web/src/pacchetto.js`, la cartella in `web/src/folders.js`.

## Prove

- `cs-web`: `finestra::tests` (nomi dei file proposti, indirizzi che si aprono fuori).
- `web/e2e/finestra.cjs`: nel browser, con `window.__SCRIVISTORIE_APP__` messo dalla prova e
  il server avviato con `SCRIVISTORIE_FINESTRA_PROVA=<cartella>` (salva con nome senza
  dialogo, in quella cartella): esportazione e pacchetto salvati come file e non scaricati,
  «Mostra nella cartella», «Esci da Scrivistorie», un file non salvato dall'app che non si
  mostra, chiusura con il testo in sospeso salvato e il server spento; poi, riavviato con un
  pacchetto «aperto con l'app» (`SCRIVISTORIE_FINESTRA_APRI`), il dialogo che lo importa nello
  spazio scelto, la coda vuota dopo, un file fuori coda che non si legge, la cartella scelta.
- `web/e2e/finestra-vera.sh`: la finestra vera sotto Xvfb con openbox, comandata con xdotool,
  wmctrl e curl (`bash web/e2e/finestra-vera.sh /tmp/prova target/debug/scrivistorie-app`):
  un pacchetto dato all'avvio in coda (anche senza cartella di lavoro), un secondo avvio con un
  altro pacchetto che esce e lo passa al primo, «Salva» con il dialogo del sistema in
  Scaricati, «Scegli una cartella» annullato, la X che salva e spegne in pochi decimi di
  secondo, la posizione della finestra ricordata.

## Da fare

- Aggiornamenti automatici (`tauri-plugin-updater`) e firma dei pacchetti: serve decidere dove
  pubblicare le versioni.
- Le prove su macOS e Windows, compreso il doppio clic sui `.scst` (dichiarato in
  `bundle.fileAssociations`; l'app riceve il file come argomento su Windows e dall'evento
  «apri file» su macOS).
