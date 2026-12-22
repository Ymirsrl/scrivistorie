# Immagini

Come Scrivistorie conserva, inserisce, mostra ed esporta le immagini. Il progetto è realizzato (vedi "Stato" in fondo per ciò che resta e per le differenze rispetto al progetto). Prima le immagini esistevano solo come blocchi conservati dall'importazione Markdown (`{"type": "image", "src", "alt"}`): ora quei blocchi si leggono come immagini.

## Obiettivi e limiti

- **Immagini a blocco**: illustrazioni, mappe, fotografie di riferimento, schemi, copertine. Ogni immagine è un blocco del testo, con didascalia e testo alternativo, come un paragrafo.
- **Niente immagini dentro una riga di testo.** In narrativa e saggistica non servono, complicano offset, commenti ed esportazioni, e nessun formato di uscita le gestisce bene. Se serviranno, si aggiungeranno come segmento atomico, come i riferimenti.
- **Il file originale non si tocca**: si conserva così come è stato caricato, senza ricomprimerlo. Le copie ridotte, se servono, sono cache.
- **Le esportazioni devono restare autosufficienti**: chi riceve un DOCX, un EPUB o un PDF deve vedere le immagini senza altri file.

## Dove stanno i file

```text
spaces/<id spazio>/
  space.json
  objects/<id>.json
  media/
    3f9a1c…e2.jpg        # nome = impronta BLAKE3 del contenuto (32 cifre esadecimali) + estensione
    a07b44…19.png
```

- **Una cartella `media/` per spazio.** Lo spazio è l'unità di permessi, sincronizzazione e cifratura futura: le immagini seguono le stesse regole del testo. Una biblioteca comune a tutti gli spazi romperebbe questi confini.
- **Nome dato dal contenuto** (BLAKE3, già usato per i blocchi; prime 32 cifre esadecimali), non dal nome originale.
  - **Doppioni**: la stessa immagine caricata due volte è un file solo.
  - **Niente conflitti**: un file non cambia mai. Un'immagine modificata è un file nuovo, con un nome nuovo. La sincronizzazione futura non ha nulla da unire.
  - **Copie sicure**: si possono copiare tra spazi senza rischio di sovrascrivere.
  - **Nome originale**: per mostrarlo e per i nomi dei file esportati, va nel blocco (campo `name`).
- **Estensione dal contenuto**, riconosciuta dai primi byte del file e non dal nome: `jpg`, `png`, `gif`, `webp`, `svg`.
- **I file restano la fonte di verità**: non c'è una tabella delle immagini nella cache; larghezza e altezza stanno nel blocco, e la pulizia legge i file degli oggetti.
- **Il watcher continua a seguire solo `objects/`.** Un'immagine aggiunta o tolta a mano in `media/` si nota alla prima richiesta.

## Il blocco immagine

```json
{ "id": "01a3…", "type": "image",
  "src": "media/3f9a1c…e2.jpg",
  "alt": "Mappa della valle con il rifugio",
  "caption": [ { "text": "La valle di " }, { "text": "Fassa", "marks": ["em"] } ],
  "size": "medium",
  "width": 2400, "height": 1600,
  "name": "mappa-valle.jpg" }
```

| Campo | Significato |
| --- | --- |
| `src` | percorso relativo allo spazio. Un percorso che non esiste (per esempio dopo un'importazione senza i file) rende l'immagine **mancante**: il blocco resta, con un segnaposto |
| `alt` | testo alternativo: accessibilità, EPUB, PDF taggato, e ciò che si legge se l'immagine manca |
| `caption` | didascalia facoltativa, con lo stesso contenuto inline dei paragrafi: corsivo, riferimenti `[[…]]` |
| `size` | `small` (un terzo della larghezza del testo), `medium` (due terzi), `full` (tutta). Le esportazioni lo traducono nelle loro unità. Non si usano misure assolute: la pagina dipende dal modello |
| `width`, `height` | pixel dell'originale, letti al caricamento: impaginazione senza aprire il file, avvisi di risoluzione |
| `name` | nome originale del file |
| `source` | facoltativo: da dove viene (URL o percorso dell'importazione), per ritrovarlo o sostituirlo |

- **Il tipo `image` diventa noto al modello** (`BlockKind::Image`). I blocchi già importati come blocchi conservati `image` (con `src` e `alt`) si leggono così come sono, quindi non serve una migrazione.
- **Normalizzazione**: la didascalia segue le regole del contenuto inline. Una didascalia vuota non si scrive, e nemmeno `size` quando vale il predefinito (`medium`).
- **Commenti**: un commento su un'immagine si ancora al blocco intero, oppure a un intervallo della didascalia.
- **Ricerca**: didascalia e testo alternativo vanno nell'indice a testo pieno, così un'immagine si trova per quello che rappresenta.

## Caricamento

| Da dove | Come |
| --- | --- |
| barra dell'editor | pulsante **Immagine** → scelta di uno o più file |
| trascinamento | file trascinati dal computer nel punto dell'editor dove si rilasciano |
| appunti | incollare un'immagine copiata, per esempio uno screenshot o un'immagine da una pagina web |
| importazione Markdown | le immagini citate nei file `.md`, se sono nella cartella scelta (vedi sotto) |

- **Il percorso di un caricamento**:
  1. `POST /api/spaces/{s}/media` con il file come corpo (nome originale in un'intestazione);
  2. il server controlla il tipo dai primi byte, calcola l'impronta, legge le dimensioni e scrive il file in `media/` (scrittura atomica come per gli oggetti; se il file c'è già, non fa nulla);
  3. risponde con `{src, width, height, name, type}`;
  4. l'editor inserisce il blocco nel punto scelto.
- **Durante il caricamento**: un segnaposto con l'icona di attesa al posto dell'immagine, con lo stesso meccanismo dei salvataggi. Se il caricamento fallisce, il segnaposto sparisce e compare un messaggio.
- **Limiti**:
  - formati JPEG, PNG, GIF, WebP e SVG;
  - massimo 50 MB per file, configurabile.
  - **HEIC/HEIF** (le foto degli iPhone) non lo legge né il browser né Typst: l'app lo rifiuta con un messaggio chiaro ("esporta la foto in JPEG"). Convertirlo richiederebbe una libreria nativa.
- **SVG**: si serve con `Content-Security-Policy: sandbox` e `X-Content-Type-Options: nosniff`, e nell'editor sta dentro `<img>`: eventuali script contenuti nel file non vengono mai eseguiti.

## Visualizzazione nell'editor

- **Il blocco nell'editor** è un nodo Tiptap `image` con una vista propria, `<figure>` con `<img>` e `<figcaption>`:
  - l'immagine non si modifica come testo; un clic la seleziona e la tastiera la sposta o la cancella come un blocco;
  - la didascalia si scrive direttamente sotto l'immagine, come un paragrafo; anche un collegamento `[[…]]` funziona;
  - selezionata l'immagine, una piccola barra offre: dimensione (piccola, media, piena), testo alternativo, sostituisci, mostra nella cartella, apri l'originale.
- **Indirizzo**: le immagini arrivano da `GET /api/spaces/{s}/media/{file}`, con lo stesso accesso del resto dell'app (il cookie vale anche per `<img>`). Il nome è l'impronta, quindi la risposta si memorizza nel browser per sempre (`Cache-Control: immutable`).
- **Copie ridotte per lo schermo.** L'editor chiede `…/media/<file>?w=1600`: se l'originale è un JPEG, PNG o WebP con il lato lungo oltre 1600 px, il server manda una copia ridotta (lato lungo 1600 px, orientamento EXIF già applicato; JPEG di qualità 82, o PNG se l'immagine ha trasparenze); altrimenti l'originale. GIF (che può essere animata) e SVG restano sempre l'originale. Le miniature del pannello dei dettagli sono `?w=240`. Sono le sole due larghezze: ogni altra richiesta riceve l'originale.
  - **Cache**: le copie stanno in `cache-immagini/` nella cartella dati, con il nome dell'originale più la larghezza (`<impronta>-1600.jpg`; un file `.orig` vuoto ricorda che non serve una copia). Il nome dell'originale è l'impronta del contenuto, quindi una copia non cambia mai e vale per tutti gli spazi. La cartella si può cancellare: si ricostruisce. La pulizia oraria toglie le copie delle immagini che non ci sono più in nessuno spazio.
  - **Spazi cifrati**: le copie delle immagini cifrate non vanno sul disco; si riducono a ogni richiesta, e il browser le tiene in cache come gli originali (`immutable`).
  - **Esportazioni, apri e "Mostra nella cartella"** usano sempre l'originale.
- **Immagine mancante**: un riquadro tratteggiato con il testo alternativo, il percorso originale e un pulsante **Scegli il file…**, che carica il file e aggiorna `src`.
- **Pannello dei dettagli**: la sezione **Immagini** elenca le immagini del documento in ordine, con la miniatura e la didascalia (o il testo alternativo, o il nome del file); un clic porta all'immagine. Le mancanti hanno un riquadro tratteggiato e il percorso o l'indirizzo da cui venivano.

## Spostamenti, cestino, pulizia

- **Spostare un oggetto in un altro spazio**: nel cestino, ripristinando, eliminando uno spazio. Le immagini usate dall'oggetto si **copiano** nella cartella `media/` di destinazione. I file non cambiano mai, quindi copiare è sicuro, e lo spazio di partenza resta coerente.
- **Copiare testo con immagini tra pannelli di spazi diversi**: prima di incollare, l'editor chiede al server di copiare le immagini (`POST /api/spaces/{to}/media/copy` con spazio e file di origine).
- **Pulizia**: un'immagine che nessun oggetto usa più, cestino compreso, si elimina dopo 30 giorni, con la stessa pulizia oraria del cestino. Così annullare una cancellazione, o ripristinare dal cestino, ritrova sempre le immagini. Per sapere quali file sono usati, la pulizia legge gli oggetti dello spazio (`media_refs`); uno spazio con un file illeggibile non si tocca.

## Esportazione

L'esportazione riceve, accanto al documento, un **fornitore di immagini**: dato `src`, restituisce i byte e il tipo, oppure "mancante". Le regole comuni:
- **Immagine mancante**: si esporta come testo alternativo in corsivo tra parentesi quadre, e il resoconto dell'esportazione la segnala.
- **Dimensione**: `size` diventa una frazione della larghezza del testo (⅓, ⅔, 1), mai oltre la dimensione naturale dell'immagine a 150 dpi, per non ingrandire immagini piccole.
- **Formati da convertire**: quando il formato di uscita non accetta il tipo dell'immagine, la si converte in PNG con le librerie già presenti nel programma, che arrivano con Typst: `image` per WebP e GIF, `resvg` per SVG.
- **Risoluzione per la stampa** (PDF): il resoconto dell'esportazione dice le immagini stampate sotto i 300 dpi, misurate sulla pagina composta («L'immagine «Mappa» è stampata a 150 dpi»); sotto i 200 si vedranno sgranate. DOCX e LaTeX no: lì la misura finale la decide chi impagina.

- **Formati che incorporano le immagini** (PDF, DOCX, ODT, EPUB): un file solo, come sempre.
- **Formati che collegano le immagini** (HTML, Markdown, LaTeX, sorgente Typst): se il testo esportato contiene almeno un'immagine, il risultato è uno **zip** con il file esportato e la cartella `images/` con le immagini collegate, **anche quando si esporta un oggetto solo**. Senza immagini resta il file singolo di sempre.
- **Nomi nella cartella `images/`**: leggibili, presi da `name` (`mappa-valle.jpg`), con un numero se due immagini diverse hanno lo stesso nome.
- **File separati (zip)**: una sola cartella `images/` nella radice dello zip, condivisa da tutte le parti e dal file indice. Un'immagine usata in più racconti c'è una volta sola.

| Formato | Immagini | Didascalia | Note |
| --- | --- | --- | --- |
| **PDF** | `#figure(image("images/….jpg", width: 66%, alt: "…"), caption: […])`. Il "mondo" Typst dell'app risponde alle richieste di file con il fornitore di immagini | `caption` di `figure`, formattata dal modello (i modelli possono ridefinire `show figure`) | Typst legge JPEG, PNG, GIF, WebP e SVG da sé |
| **Typst (sorgente)** | come per il PDF | come per il PDF | Zip con `.typ` e `images/`, così si ricompila |
| **ODT** | `Pictures/imageN.ext` nel manifest, `draw:frame` come carattere nel paragrafo `Figure`, larghezza dal DOCX | paragrafo successivo con lo stile `Caption` | JPEG, PNG e GIF così come sono; SVG e WebP si convertono in PNG |
| **DOCX** | `word/media/imageN.ext`, una relazione e `<w:drawing><wp:inline>` con le misure in EMU dalla larghezza del testo | paragrafo successivo con lo stile `Caption` (in Word "Didascalia") | InDesign importa le immagini incorporate nel DOCX come immagini ancorate al testo. SVG, WebP e GIF si convertono in PNG |
| **EPUB** | file in `OEBPS/images/`, dichiarati nel manifest; `<figure><img></figure>` nei capitoli | `<figcaption>` | JPEG, PNG, GIF, WebP e SVG sono tutti tipi ammessi da EPUB 3. Verifica con EPUBCheck. Il campo `copertina` del libro è la copertina (`cover-image`) |
| **HTML** | `<figure><img src="images/nome.jpg"></figure>` | `<figcaption>` | Zip con la pagina e `images/` |
| **Markdown** | `![alt](images/nome.jpg)` | paragrafo in corsivo subito dopo | Zip con `Titolo.md` e `images/` |
| **LaTeX** | `\includegraphics[width=0.66\textwidth]{images/nome}` in un ambiente centrato. Niente `figure`, che sposterebbe l'immagine lontano dal suo punto del racconto | riga sotto in corpo piccolo | Zip con `.tex` e `images/`. pdfLaTeX accetta solo PNG, JPEG e PDF: WebP, GIF e SVG si convertono in PNG |

## Importazione

- **Il browser invia anche le immagini.** Oggi manda solo il testo dei `.md`; d'ora in poi manderà anche i file immagine della cartella scelta, ma solo quelli citati nei Markdown, per non caricare cartelle intere di foto. Si usano gli stessi lotti di caricamento.
- **Il server**:
  - risolve ogni `![…](percorso)` rispetto al file `.md` che lo contiene (anche `assets/`, `attachments/` e le varianti già riconosciute);
  - carica i file trovati in `media/` e riempie `src`, `width`, `height` e `name`.
- **Riferimenti non risolti** (come i 554 `Pictures/…` della cartella "testi e note", i cui file non sono nell'esportazione): diventano immagini **mancanti** con `source` = percorso originale. Si vedono come segnaposto, si trovano nel pannello e si possono sostituire.
- **Indirizzi web** (43 nella stessa cartella): restano mancanti, con l'indirizzo in `src`. Si scaricano solo per scelta esplicita: **Scarica** nel segnaposto dell'immagine, o **Scarica le N immagini esterne** nella sezione Immagini dei dettagli, che le scarica tutte e dice quali non è riuscito a prendere. L'app scarica solo `http` e `https`, al massimo 50 MB e 30 secondi per immagine, e accetta solo i formati del caricamento; l'immagine scaricata prende il posto del segnaposto (testo alternativo e didascalia restano) e il nome del file viene dall'indirizzo. Lo fa solo l'app: la versione server non fa richieste verso indirizzi scelti da chi la usa.
- **Il resoconto dell'importazione** conta le immagini caricate, quelle mancanti e quelle esterne.

## API

| Richiesta | Uso |
| --- | --- |
| `POST /api/spaces/{s}/media` | carica un'immagine (corpo = file, `X-File-Name`); risponde `{src, width, height, name, type}` |
| `GET /api/spaces/{s}/media/{file}` | il file, con `Cache-Control: immutable` |
| `GET /api/spaces/{s}/media/{file}?w=1600` · `?w=240` | la copia ridotta per lo schermo o la miniatura (l'originale se è già piccola) |
| `POST /api/spaces/{s}/media/scarica` | `{url}`: scarica un'immagine esterna; risponde come il caricamento |
| `POST /api/spaces/{s}/media/copy` | copia in questo spazio un'immagine di un altro spazio |
| `GET /api/spaces/{s}/media/{file}/path` · `POST …/reveal` | percorso del file; mostralo nella cartella |
| `POST /api/import/{id}/images` | un'immagine citata dai testi di un'importazione (corpo = file, `X-File-Path`) |

## Stato

**Fatto** (7 novembre 2026):
- cartella `media/` con nomi dal contenuto, blocco `image` nel modello (`cs-model`), lettura delle dimensioni dall'intestazione dei file (con l'orientamento EXIF dei JPEG), rifiuto di HEIC, AVIF, TIFF, BMP e PDF con un messaggio;
- caricamento con il pulsante 🖼, il trascinamento e l'incolla; didascalia scrivibile (Invio va al paragrafo dopo), dimensione, testo alternativo, sostituzione, "Mostra nella cartella"; segnaposto per le mancanti con **Scegli il file…**; nell'editor un'immagine piccola non si ingrandisce oltre la sua dimensione;
- incolla o trascinamento tra pannelli di spazi diversi: il file si copia nello spazio di destinazione;
- copia delle immagini con gli oggetti che vanno nel cestino o tornano indietro, pulizia dopo 30 giorni;
- esportazione in tutti i formati, con le conversioni in PNG per DOCX, ODT e LaTeX e gli zip con `images/`;
- importazione Markdown con le immagini;
- ricerca anche per didascalia e testo alternativo (versione della cache 5).

**Fatto** dopo:
- (17 dicembre 2026) copertina anche per capitoli e racconti: nell'esportazione sta prima del titolo della sezione (`docs/esportazione.md`, «Copertina di un capitolo o di un racconto»);
- copertina: il campo `copertina` del libro è la copertina dell'EPUB (`cover-image`) e, nei modelli di libro del PDF (Romanzo A5, Tascabile, Trade 6×9), una pagina a sé prima del frontespizio (il manoscritto no); in HTML, DOCX e LaTeX sta prima del titolo (`docs/esportazione.md`);
- cifratura delle immagini con lo spazio (`docs/cifratura.md`);
- (20 novembre 2026) copie ridotte per lo schermo e miniature, elenco delle immagini nel pannello dei dettagli, download delle immagini esterne.

**Fatto** il 23 novembre 2026: avvisi di risoluzione per la stampa, nel resoconto dell'esportazione in PDF (`docs/esportazione.md`, «Resoconto dell'esportazione»): sotto i 200 dpi l'immagine si vedrà sgranata, sotto i 300 è sotto la soglia consigliata.

## Scelte confermate

1. **Una cartella `media/` per spazio**, invece di una biblioteca comune: permessi, sincronizzazione e cifratura seguono lo spazio. Una stessa immagine usata in due spazi esiste due volte.
2. **Originali conservati così come sono**, senza ridurli al caricamento.
3. **HTML, Markdown, LaTeX e sorgente Typst con immagini: uno zip** con il file e la cartella `images/`, anche per un oggetto solo.
4. **Solo immagini a blocco**, niente immagini dentro una riga.

## Immagini esterne: solo indirizzi pubblici (30 novembre 2026)

Dalla verifica generale (`reports/Correzioni verifica generale.md`, 4.2). Lo scarico di
un'immagine esterna (`POST /api/spaces/{s}/media/scarica`, solo nell'app) non raggiunge più il
computer stesso né la rete locale: un indirizzo in un testo importato poteva far fare all'app
richieste al router di casa o a un servizio sul computer. Si rifiutano `localhost`, gli
indirizzi di loopback, privati, link-local e riservati, scritti come numeri o raggiunti
risolvendo un nome (il controllo è nel risolutore DNS, quindi vale anche dopo un redirect e al
momento della connessione), e i redirect verso di loro. Per le prove,
`SCRIVISTORIE_PROVA_IMMAGINI_LOCALI=1` li permette. Prove: `media::tests_indirizzi`,
`tests/api.rs` (`immagini_esterne_scaricate`).
