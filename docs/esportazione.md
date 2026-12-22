# Esportazione

## Come funziona

Esportare vuol dire trasformare uno o più oggetti in un file. Il percorso è unico per tutti i formati:

1. **Raccolta** (`Core::collect`). Si parte da un oggetto e, se richiesto, si prendono tutti i suoi discendenti in ordine di lettura: ogni genitore viene prima dei figli, e i figli seguono l'ordine salvato nel genitore. Ogni oggetto porta la sua profondità (0 per la radice).
2. **Documento intermedio** (`cs_export::ExportDoc`). È una lista di sezioni con profondità, titolo, tipo, campi e blocchi del testo.
3. **Impaginazione** (`layouts`). Le regole sono comuni a tutti i formati e stabiliscono quali sezioni hanno un'intestazione e di che livello, di quanto si spostano i titoli scritti nel testo e dove va un cambio di scena.
4. **Formato**. È una funzione da `ExportDoc` a byte. Aggiungere un formato non tocca né la raccolta né gli altri formati.

API: `GET /api/spaces/{s}/objects/{id}/export?format=md|typ|pdf&template=romanzo-a5&scope=tree|single&metadata=0|1&section_titles=0|1&untitled=scena`; `GET /api/export/templates` elenca i modelli. Risponde con il file e con `Content-Disposition: attachment`; il nome del file è il titolo della radice.

`GET /api/spaces/{s}/objects/{id}/export/types` restituisce i tipi dei discendenti con il numero di oggetti: servono alle caselle "Titoli da stampare" del dialogo, che diventano il parametro `untitled`.

Nell'interfaccia l'esportazione si avvia dal pulsante "Esporta…" nel pannello dettagli oppure da File → Esporta il documento attivo. Le ultime scelte si ricordano nel browser.

## Regole di impaginazione

- La radice ha un titolo di primo livello, i figli di secondo, i nipoti di terzo, e così via fino al sesto.
- Con **metadati in testa** il titolo della radice va nei metadati e i figli partono dal primo livello: è la convenzione di Pandoc e degli strumenti che producono libri, dove i capitoli sono `#`.
- I titoli scritti dentro il testo di una sezione scendono sotto il titolo della sezione.
- **Titoli da stampare.** Il dialogo mostra una casella per ogni tipo presente tra i discendenti: capitoli, scene, racconti di una raccolta, appunti, personaggi, tipi creati dall'utente. Per i tipi senza spunta (di default la scena) non si stampa il titolo, solo il testo. Tra due sezioni di quel tipo di seguito c'è un cambio di scena; dopo il titolo del genitore no. Le scelte valgono per tipo e il browser le ricorda. Il titolo della radice si stampa sempre: in Typst e PDF lo riceve il modello, per il frontespizio.
- Il cambio di scena ha l'aspetto che decide il modello (`cambio-scena()`): lo stesso vale per quello inserito nel testo con il pulsante ⁂ e per quello aggiunto tra due scene.
- L'API accetta ancora `section_titles=0` (nessun titolo sotto la radice), che il dialogo non usa più.

## Contenuti da esportare

Accanto ai titoli da stampare, il dialogo ha una casella per ogni tipo tra i figli in "Contenuti da esportare". Un tipo senza spunta non si esporta: quegli oggetti si tolgono **con tutto ciò che contengono**. Per esempio, in una raccolta di racconti si tolgono gli appunti e restano i racconti. La radice si esporta sempre. Parametro `exclude=appunto,…`; la scelta si ricorda nel browser.

## ODT (14 dicembre 2026)

Per LibreOffice e per chi usa i formati aperti (InDesign non importa gli `.odt`: per lui resta il DOCX). Parametro `format=odt`, voce «OpenDocument (ODT)» nel dialogo Esporta, accanto a Word; non usa modelli di pagina. Il file è generato come il DOCX (`odt.rs`): zip scritto dall'app, con `mimetype` come prima voce e non compresso (metodo 0), poi `content.xml`, `styles.xml`, `meta.xml`, `Pictures/` e `META-INF/manifest.xml`. Stessa struttura, stesse misure (corpi, spaziature, rientri, margini A4), stesso testo; lo stesso input dà sempre gli stessi byte (il file è deterministico).

**Stili.** Dove LibreOffice ha uno stile predefinito con lo stesso ruolo si usa il suo nome interno, così lo mostra tradotto e lo riconosce; i due stili che non ha portano il nome del DOCX.

| Ruolo | Stile ODT | Stile DOCX |
| --- | --- | --- |
| titolo dell'opera | `Title` | `Title` |
| sottotitolo | `Subtitle` | `Subtitle` |
| autore | `Autore` | `Author` (nome visibile «Autore») |
| titoli 1…6 | `Heading_20_1`…`Heading_20_6` (`text:h` con `outline-level`) | `Heading1`…`Heading6` |
| paragrafi | `Standard` | `Normal` |
| citazioni | `Quotations` | `Quote` |
| elenchi | `List_20_Paragraph`, con `List_20_1` (puntato) o `Numbering_20_123` (numerato) | `ListParagraph` |
| cambio di scena | `Cambio_20_di_20_scena` | `SceneBreak` |
| tabelle: celle, intestazione | `Table_20_Contents`, `Table_20_Heading` | `TableText`, `TableHeading` |
| figura, didascalia | `Figure`, `Caption` | `Figura`, `Caption` |
| titolo dell'indice, voci | `Contents_20_Heading`, `Contents_20_1`… | `TOCHeading`, `TOC1`… |
| codice | carattere `Source_20_Text` | `Codice` |
| collegamenti | carattere `Internet_20_link` | `Hyperlink` |

- **Caratteri.** Grassetto, corsivo, sottolineato, barrato, apice, pedice ed evidenziato sono stili automatici di testo, uno per combinazione.
- **Collegamenti.** `text:a`, solo gli indirizzi sicuri (`safe_href`); gli altri perdono il collegamento e tengono il testo.
- **Elenchi.** `text:list` annidati dentro la voce. Una tabella dentro una voce d'elenco (OpenDocument non la ammette) diventa una riga di testo per riga, con le celle separate da tabulazioni.
- **Immagini.** JPEG, PNG e GIF così come sono; WebP e SVG diventano PNG come nel DOCX. Immagine mancante: il testo alternativo in corsivo.
- **Metadati.** `meta.xml` con titolo, autore (`meta:initial-creator`, `dc:creator`), lingua e gli altri campi della radice come proprietà personalizzate (`meta:user-defined`); la lingua anche in `styles.xml`.
- **Note a piè di pagina.** Non ci sono, come nel DOCX (il modello non le ha).

**Verifiche.** Test in `cs-export` (struttura dello zip, testo e stili, indice e metadati, immagini, XML ben formato) e `odt_si_apre_con_libreoffice`, che converte in PDF un documento completo con `soffice` (saltato se manca; un file rotto viene rifiutato, quindi la prova distingue). Manca un validatore RelaxNG di ODF: la validità è provata con LibreOffice. `format=odt` nell'API: `crates/cs-web/tests/api.rs`; `web/e2e/esporta.cjs` lo scarica dal dialogo e controlla il nome `.odt` e `mimetype` come prima voce.

## Indice

Esportando un oggetto con i figli, il file ha un **indice** delle sezioni con un titolo, se sono almeno due. L'indice va dopo il titolo e il testo della radice (per esempio la dedica), prima del primo capitolo. Si toglie con la casella "Indice" del dialogo (parametro `toc=0`).

| Formato | Indice |
| --- | --- |
| PDF, Typst | `#outline` di Typst, su una pagina sua, con i numeri di pagina; il titolo ha lo stile dei capitoli del modello |
| DOCX | il sommario di Word (campo TOC) già compilato con le voci, ognuna collegata al suo titolo. Per i numeri di pagina basta aggiornare il campo (F9, o tasto destro → Aggiorna campo); LibreOffice lo legge come indice aggiornabile. Stili `TOCHeading`, `TOC1`… |
| ODT | `text:table-of-content` già compilato (titolo e una voce per sezione, ognuna collegata al segnalibro del suo titolo; sorgente per stili `Heading_20_1`…, come il `\o` del DOCX). I numeri di pagina li aggiunge LibreOffice aggiornando l'indice (Strumenti → Aggiorna → Tutti gli indici) |
| EPUB | l'indice del lettore elenca sempre capitoli e sottosezioni; con l'opzione è anche una pagina del libro, dopo il frontespizio |
| HTML | `<nav class="indice">` con elenchi annidati di collegamenti ai titoli |
| Markdown | elenco di collegamenti, con le ancore che generano GitHub e la maggior parte dei visualizzatori |

## Un file per ogni figlio

Con "Un file per ogni figlio, raccolti in un archivio .zip" (parametro `split=1`), ogni figlio diretto dell'oggetto esportato diventa un documento a sé, con i suoi discendenti. Per esempio, la raccolta "Condizionati" diventa `Condizionati.zip` con `1 - La cascata.docx`, `2 - Il barista.docx` e così via.
- **Testo dell'oggetto**: se l'oggetto esportato ha del testo suo (una dedica, una premessa), ha anche lui un file, per primo.
- **Nomi**: i file sono numerati nell'ordine di lettura; i nomi ripetuti prendono un numero.
- **Opzioni**: ogni file usa le stesse scelte (formato, modello, contenuti, titoli, indice).
- **File indice**: per primo, `0 - Indice.<formato>` ha il titolo dell'opera e l'elenco delle parti, ognuna con il collegamento al suo file (indirizzo relativo, quindi funziona se i file restano nella stessa cartella).

## Tabelle

Il blocco tabella si esporta in ogni formato: `<table class="tabella">` con `<thead>` in HTML ed EPUB, tabella GFM in Markdown (le barre nel testo diventano `\|`), `tabular` con colonne di uguale larghezza in LaTeX, `#table` con `table.header` in Typst e nel PDF, tabella di Word nel DOCX (sotto).

## Immagini

Prima di esportare, ogni blocco immagine si risolve una volta: se il file c'è, prende un nome leggibile e unico nella cartella `images/` dell'esportazione (da `name`: `Mappa valle.png` diventa `images/Mappa-valle.png`, solo caratteri ASCII); se manca, al suo posto va il testo alternativo tra parentesi quadre, in corsivo.
- **Formati che incorporano le immagini**: PDF, DOCX, ODT ed EPUB, sempre un file solo.
- **Formati che le collegano**: HTML, Markdown, LaTeX e sorgente Typst. Se il testo esportato contiene almeno un'immagine, il risultato è uno **zip** con il file e la cartella `images/`, anche per un oggetto solo; senza immagini resta il file singolo. Con "Un file per ogni figlio" la cartella `images/` è una sola, nella radice dello zip.
- **Dimensione**: la frazione della larghezza del testo scelta nell'editor (un terzo, due terzi, tutta), mai oltre la dimensione naturale a 150 dpi, per non ingrandire le immagini piccole (gli SVG non hanno questo limite).
- **Conversioni**: DOCX e ODT accettano JPEG, PNG e GIF; pdfLaTeX JPEG e PNG. Le altre (WebP, SVG, e GIF per LaTeX) diventano PNG con le librerie che arrivano già con Typst (`image` e `resvg`).

| Formato | Immagine | Didascalia |
| --- | --- | --- |
| PDF / Typst | `#figure(layout(size => image("images/…", width: …)), numbering: none)`; il motore Typst dell'app legge le immagini dal documento | `caption` della figura |
| DOCX | in linea (`w:drawing`) nel paragrafo `Figura`, centrato, con le misure in EMU; InDesign la importa ancorata al testo | paragrafo `Caption` (Didascalia) |
| ODT | `draw:frame` ancorato come carattere nel paragrafo `Figure`, centrato, con la larghezza del DOCX (150 dpi); testo alternativo in `svg:desc`; file in `Pictures/` | paragrafo successivo con lo stile `Caption` |
| EPUB | `<figure><img src="images/…"></figure>`, file in `OEBPS/images/` dichiarati nel manifest | `<figcaption>` |
| HTML | come l'EPUB, con `width` in percentuale e `max-width` in pixel | `<figcaption>` |
| Markdown | `![alt](images/…)` | nella riga sotto, in corsivo (a capo forzato) |
| LaTeX | `\includegraphics[width=…\linewidth]` in un ambiente `center`, nel suo punto del testo (niente `figure`, che la sposterebbe); se il file manca si compila lo stesso con il testo alternativo | sotto, in corpo piccolo |

## Frontespizio e metadati con lo schema

Dalla fase 6.6 l'esportazione conosce lo schema (`ExportDoc::with_schema`):
- i metadati della radice hanno le **etichette** dei campi e delle opzioni, con date e numeri all'italiana, nell'ordine dei campi del tipo; i campi liberi seguono con la chiave come nome;
- tre campi hanno un **posto loro**:
  - `copertina`: l'immagine prima del titolo (HTML, EPUB, DOCX; in LaTeX su una `titlepage`); nell'EPUB è anche la copertina del libro (`properties="cover-image"` e `<meta name="cover">`); nel PDF e nel sorgente Typst arriva al modello come `metadati.copertina` (il percorso dell'immagine nel documento), e i modelli di libro (Romanzo A5, Tascabile, Trade 6×9) la mettono su una pagina a sé prima del frontespizio, fuori dalla numerazione; il manoscritto no;
  - `sottotitolo`: sotto il titolo (stile `Subtitle` nel DOCX, `\large` nel titolo LaTeX);
  - `autore` (o `autrice`, `author`): sotto, e nei metadati del file (`dc:creator` in EPUB e DOCX, `\author` in LaTeX);
- le proprietà personalizzate del DOCX prendono le etichette come nome;
- Markdown (YAML) e Typst (`metadati:` del modello) restano con le chiavi: servono a reimportare e ai modelli.

### Più autori (17 dicembre 2026)

Il campo `autore` è un elenco (`docs/schema.md`, «Autori»); un testo di prima vale come elenco diviso dalle virgole (`meta::names`). `SectionMeta::authors` ha i nomi, `SectionMeta::author` la riga del frontespizio («Anna Rossi, Bruno Bianchi»):
- HTML, DOCX, ODT: la riga sotto il titolo;
- EPUB: un `dc:creator` per autore;
- DOCX e ODT: nelle proprietà del file i nomi separati da `;` (`dc:creator`, come li scrive Word);
- LaTeX: `\author{Anna Rossi \and Bruno Bianchi}`;
- Markdown: nell'intestazione YAML `autore: ["Anna Rossi","Bruno Bianchi"]` (gli elenchi di testi, anche gli alias, ora si scrivono; l'importazione li rilegge come elenchi);
- Typst e PDF: al modello arrivano `metadati.autore`, la riga (i modelli scritti prima continuano a funzionare), e `metadati.autori`, l'elenco; i modelli di serie mettono l'elenco nei metadati del PDF (`set document(author: metadati.at("autori", default: ()))`).

Prove: `autori::piu_autori_in_ogni_formato`, `autori::pdf_con_piu_autori`, `autori::autore_su_tutti_i_tipi` (`cs-export/src/tests.rs`).

### Copertina di un capitolo o di un racconto (17 dicembre 2026)

Anche `capitolo` e `racconto` hanno il campo `copertina` nel nucleo. Esportando il capitolo o il racconto da solo è la copertina del documento, come quella del libro. Dentro un libro (o un altro genitore) la copertina di una sezione interna sta **prima del suo titolo** (`Section::inner_cover`):
- HTML ed EPUB: `<figure class="immagine copertina">` prima del titolo, nel file del capitolo; nell'EPUB non è la copertina del libro (`cover-image` resta solo quella della radice);
- Markdown, DOCX, ODT: l'immagine prima del titolo;
- LaTeX: una pagina sua senza intestazioni (`\clearpage`, `\thispagestyle{empty}`, immagine centrata), senza `titlepage` che ricomincerebbe la numerazione;
- Typst e PDF: `#pagebreak(weak: true)` e `#figure(kind: "copertina", …)` con l'immagine grande quanto la pagina; i modelli la sistemano con `#show figure.where(kind: "copertina"): …`: Romanzo A5 e Trade 6×9 su una pagina pari, di fronte al capitolo che comincia sulla dispari; Tascabile su una pagina sua; il manoscritto la toglie (`none`). Un modello dell'utente senza la regola la mostra come una figura su una pagina nuova;
- esportando un file per ogni figlio (`ExportDoc::split`) la copertina del capitolo diventa quella della sua parte.

Prove: `copertina_del_capitolo` e `pdf_con_la_copertina_del_capitolo` (`cs-export/src/tests.rs`).

## Markdown (fatto)

- È CommonMark più il barrato di GFM.
- Grassetto `**`, corsivo `*`, barrato `~~`, codice con i backtick.
- Sottolineato, evidenziato, apice e pedice diventano `<u>`, `<mark>`, `<sup>` e `<sub>`: CommonMark non li prevede, ma i lettori Markdown e Pandoc li riconoscono.
- Dove un delimitatore Markdown non verrebbe riconosciuto (per esempio `**` tra una lettera e una virgoletta, o due delimitatori uguali attaccati) si usa il tag HTML corrispondente.
- I test fanno leggere il risultato a un parser CommonMark (pulldown-cmark) e confrontano l'HTML che ne esce.
- I riferimenti diventano il loro testo e il cambio di scena diventa `* * *`.
- I metadati sono in YAML: titolo, tipo e i campi semplici della radice.

## Typst e PDF (fatto)

Il PDF passa da Typst, compilato dalla libreria incorporata nell'app (`typst` 0.15), senza programmi esterni:

```
file JSON → ExportDoc → sorgente Typst (modello + contenuto) → compilatore Typst → PDF
```

- **Contenuto e aspetto sono separati.** Il contenuto usa solo elementi standard di Typst (`=` per i capitoli, paragrafi, elenchi, `#quote`, `#strong`, `#emph`, `#underline`, `#highlight`, `#strike`, `#super`, `#sub`, `#link`, `#raw`) più `#cambio-scena()`. Pagina, caratteri, frontespizio, titoli e cambio di scena li decide il **modello**.
- **Modelli.** Sono file `.typ` nella cartella `modelli/` della cartella dati. Alla prima partenza il server ci copia quelli predefiniti, e dopo non li sovrascrive più: si possono modificare o aggiungere e compaiono subito nel dialogo (si rileggono a ogni esportazione). Dall'app si creano, si modificano e si provano con «Modelli di impaginazione…» (sotto, «Modelli dall'app»). Un modello deve definire `documento(titolo:, tipo:, metadati:, body)` e `cambio-scena()`; il contratto completo è in `crates/cs-export/modelli/README.md`.
- **Modelli predefiniti.**
  - Romanzo A5: capitoli su pagina dispari, testo giustificato, frontespizio.
  - Tascabile 11 × 18 cm.
  - Trade paperback 6 × 9 in: titolo e autore nelle testatine, adatto alla stampa su richiesta.
  - Manoscritto A4 per gli editori: spaziatura fissa, circa 30 righe da 60 battute, autore e titolo in testa.
- **Caratteri.** Sono incorporati Libertinus Serif, New Computer Modern e DejaVu Sans Mono. In più si possono usare quelli di sistema e quelli in `modelli/caratteri/`. Il motore si prepara all'avvio del server, in background.
- **Uscita `.typ`.** È lo stesso sorgente da cui nasce il PDF, con il modello in testa: si compila anche altrove con `typst compile`.
- **Errori.** Un errore nel modello arriva al dialogo con il nome del modello e la riga (`nel modello «Rotto», riga 3: …`). Se manca una delle due funzioni del contratto, il messaggio lo dice.
- **Sicurezza.** Il compilatore vede un solo file: nessun accesso ad altri file né alla rete. Le chiavi dei modelli ammettono solo lettere minuscole, cifre, `-` e `_`.
- **Peso.** Il binario di release passa da circa 10 MB a circa 54 MB senza simboli. Buona parte viene dai caratteri incorporati, in particolare dalle molte varianti di New Computer Modern; si possono ridurre incorporando solo Libertinus e DejaVu.

## Modelli dall'app (23 novembre 2026)

Menu File → **Modelli di impaginazione…**, oppure «Modelli…» accanto al menu dei modelli nel dialogo di esportazione (`web/src/modelli.js`, `crates/cs-web/src/modelli.rs`). Su un server li cambia solo un amministratore (sono di tutti); nell'app chi la usa.

- **Elenco**: i modelli della cartella, con «fornito con l'app», «fornito, modificato» o «tuo».
- **Modifica**: nome, descrizione (vanno nelle righe `// nome:` e `// descrizione:` in testa al file) e il sorgente Typst, in un campo a larghezza fissa (Tab rientra di due spazi; Esc e poi Tab per uscire; Ctrl S salva, Ctrl Invio fa l'anteprima).
- **Salva**: scrive il file e prova il modello con un documento d'esempio; se non si compone, il modello resta salvato e gli errori compaiono sotto, con la riga: un clic sull'errore seleziona la riga nel sorgente.
- **Anteprima**: compone le prime pagine (fino a 8) del documento d'esempio o del documento da esportare, con il sorgente non ancora salvato, e le mostra accanto (SVG, `typst-svg`), con quante pagine ha il documento intero. Il documento d'esempio (`template::sample_objects`) è un romanzo breve con frontespizio (sottotitolo, autore), dedica, due capitoli, scene, cambio di scena, citazione, elenco e un titolo nel testo.
- **Duplica…** / **+ Nuovo modello…**: una copia del modello aperto con un nome nuovo; la chiave (il nome del file) si ricava dal nome (`Il mio A5` → `il-mio-a5`, `-2` se c'è già).
- I modelli **forniti con l'app** non si eliminano (tornerebbero al prossimo avvio): «Ripristina l'originale» li rimette com'erano. Gli altri si eliminano.
- **Caratteri…**: le famiglie disponibili (incorporate, del sistema, aggiunte) e i file della cartella `modelli/caratteri/`; «Aggiungi un carattere…» accetta TTF, OTF, TTC (al più 40 MB, e solo se Typst lo legge come carattere), «Togli» lo cancella. Il motore Typst si ricarica alla prossima composizione, senza riavviare.

| Metodo e percorso | Cosa fa |
| --- | --- |
| `GET /api/export/templates` | l'elenco, con `builtin` e `modified` |
| `POST /api/export/templates` `{name, description, from}` | un modello nuovo, copia di `from` (201) |
| `GET` · `PUT` · `DELETE /api/export/templates/{key}` | il modello con il sorgente · salva `{name, description, source}` e risponde `{template, errors, warnings}` · elimina (409 per quelli forniti) |
| `POST /api/export/templates/{key}/ripristina` | rimette un modello fornito com'era |
| `POST /api/export/anteprima` `{source, name, space?, object?, pages?}` | `{pages: [svg…], total, errors, warnings}`; gli errori di composizione non sono un errore della richiesta |
| `GET` · `POST /api/export/caratteri` · `DELETE /api/export/caratteri/{nome}` | famiglie e file · aggiunge (il file nel corpo, il nome in `X-File-Name`) · toglie |

## Resoconto dell'esportazione (23 novembre 2026)

Dopo un'esportazione con qualcosa da sapere, al posto dell'avviso «Esportato» compare un dialogo con l'elenco (`cs_export::report`). La risposta lo porta nell'intestazione `X-Resoconto` (JSON codificato come un URL): `{avvisi: [{genere, testo, sezione, pagine, dpi}]}`.

- **Immagine mancante** (tutti i formati): al suo posto c'è il testo alternativo; con il titolo della sezione.
- **Risoluzione** (PDF): per ogni immagine raster si misura, sulla pagina composta da Typst, quanto è grande stampata (con le trasformazioni dei gruppi), e quindi a quanti punti per pollice arriva: dipende dal modello e dalla dimensione scelta nell'editor. Sotto **200 dpi** «si vedrà sgranata» (`risoluzione_insufficiente`), sotto **300** «sotto i 300 consigliati» (`risoluzione_bassa`). Un'immagine che compare più volte ha un avviso solo, con la risoluzione più bassa e le pagine. Gli SVG non contano. Le immagini si riconoscono dai byte (quelle del documento contro quelle messe in pagina). Poiché un'immagine piccola non si ingrandisce oltre i 150 dpi (sopra, «Dimensione»), un PNG di 300 pixel a tutta pagina dà 150 dpi.
- **Avvisi del modello** (Typst e PDF): quelli del compilatore (per esempio un carattere che non c'è), con la riga del modello.

## Archivio git (23 novembre 2026)

Menu File → **Archivio git…** (solo nell'app; `crates/cs-web/src/git.rs`, `web/src/archiviogit.js`). Per chi vuole una copia con la storia, o portare gli spazi su un altro computer senza il server di sincronizzazione. Usa il programma `git` installato sul computer, senza mai domande sul terminale (`GIT_TERMINAL_PROMPT=0`, `ssh -o BatchMode=yes`).

**Accesso al remoto** (24 novembre 2026). Nel dialogo, «Accesso al remoto»: utente e **token di accesso personale** (GitLab: «Access tokens» con `write_repository`; GitHub: token con «Contents: read and write»; senza utente vale `oauth2`, che GitLab accetta). Git li chiede all'app stessa: l'app gli passa `GIT_ASKPASS` = il proprio eseguibile e le credenziali in due variabili d'ambiente del solo processo git; il programma, avviato da git con `SCRIVISTORIE_GIT_ASKPASS`, risponde con il nome o il token ed esce (`cs_web::git_askpass`, chiamata all'inizio di `main` in `scrivistorie` e `scrivistorie-app`). Il token non passa dalla riga di comando, né dall'indirizzo, né da un file di git. «Ricorda il token su questo computer» lo salva in `<dati>/git.json` (permessi 0600); togliendo la spunta si dimentica. Il nome utente si ricorda sempre. Valgono anche le credenziali già configurate in git (un gestore delle credenziali). Per `git@…` vale la chiave SSH del computer (senza frase o con ssh-agent). Se il remoto rifiuta, il messaggio dice che servono utente e token. Servono anche per leggere un archivio privato dall'indirizzo.

Il repository:

```text
LEGGIMI.md                          cos'è e come riaprirlo, con l'elenco degli spazi
_scrivistorie/repository.json       formato, ora dell'esportazione, spazi (id, nome, cifrato, cartella, fin dove arriva la cronologia, elementi)
_scrivistorie/spazi/<id>/           la cartella di ogni spazio com'è sul disco: space.json, objects/, media/, history/… (cifrata se lo spazio lo è)
_scrivistorie/schema/               i tipi e i campi dell'utente
_scrivistorie/portachiavi.json      il portachiavi, chiuso dalla sua password (solo se ci sono spazi cifrati)
<Nome dello spazio>/                gli spazi in chiaro in Markdown, da leggere (anche su GitHub)
  01 Neve.md                        i campi in testa (YAML), poi il testo
  01 Neve/01 Il ritorno.md          i figli nella cartella con lo stesso nome; il numero tiene l'ordine
```

La cartella degli spazi da reimportare è `_scrivistorie/`, visibile (la prima versione, del 23 novembre, la chiamava `.scrivistorie/`, nascosta nei gestori di file: un archivio così si legge ancora e alla prossima esportazione la cartella si sposta). Ci sono le cartelle degli spazi e non pacchetti `.scst`: un pacchetto lascia fuori cronologia, commenti e suggerimenti e cambia gli id; la cartella com'è sul disco rimette lo spazio identico.

- **Esporta**: la cartella (vuota, o un archivio di Scrivistorie; una cartella con altro dentro si rifiuta), facoltativo l'indirizzo del repository remoto e «Invia al remoto». Prima ogni revisione della cronologia degli spazi in chiaro che non è ancora nel repository diventa un commit: il Markdown del documento in quel momento, con l'autore della revisione (per le proprie, la configurazione di git) e la sua ora; il messaggio dice il titolo e il genere della revisione («120 parole», «versione «Prima stesura»», «modifica esterna»…). Poi un commit con lo stato attuale: Markdown, cartelle degli spazi, schema, portachiavi. Senza cambiamenti nessun commit (l'ora dell'esportazione cambia solo con il resto). Se git non ha un nome configurato, firma «Scrivistorie». Cartella e remoto si ricordano (`<dati>/git.json`).
- **Remoto con commit in più** (24 novembre 2026): prima dell'invio si scarica il remoto (`git fetch`); se ha commit che qui non ci sono (il README creato da GitLab o GitHub con il repository, un'esportazione da un altro computer) si uniscono, con `-X ours`: dove lo stesso file è cambiato da tutte e due le parti vale quello di questo computer (un file tolto da una parte e cambiato dall'altra: quello di qui). L'elenco degli spazi comprende anche quelli del remoto che qui non ci sono, e quegli spazi **restano** nelle esportazioni seguenti: l'app ricorda (`esportati` in `git.json`) quali spazi ha messo lei nell'archivio, e toglie solo quelli eliminati qui. Così due computer possono esportare nello stesso remoto, ognuno i suoi spazi; quelli dell'altro si importano con «Importa». Niente `--force`.
- **Spazi cifrati**: vanno nel repository così come sono sul disco, cifrati: niente Markdown, niente cronologia nei commit (la loro è dentro la cartella, cifrata), e nemmeno il nome in `repository.json` e in `LEGGIMI.md` (sul disco è cifrato anche quello; fino al 24 novembre ci finiva se lo spazio era aperto). Restano visibili solo l'id dello spazio e quanti elementi ha. Con loro va il portachiavi, che si apre solo con la sua password.
- **Importa**: una cartella o un indirizzo (`https://…`, `git@…`, `file://…`: si clona in `<dati>/tmp/`, togliendo i cloni delle letture di prima; se il ramo principale del remoto non è quello dell'archivio si prende `main`, o il primo ramo). «Leggi l'archivio» elenca gli spazi, segnando quelli che ci sono già; «Importa» rimette quelli scelti com'erano, con lo stesso id (`Core::import_space_dir`): **uno spazio che c'è già si sostituisce**, dopo una conferma. I file dei tipi e dei campi che qui mancano si aggiungono. Il portachiavi dell'archivio si usa se qui non ce n'è uno; se ce n'è un altro, gli spazi cifrati restano chiusi (un avviso lo dice). Uno spazio cifrato importato si apre subito se il portachiavi è aperto. Non si uniscono le modifiche: per lavorare su più computer insieme c'è la sincronizzazione.
- **Sostituzione sicura** (14 dicembre 2026, F9 della revisione EN): `import_space_dir` copia la cartella dell'archivio in una cartella nascosta accanto a quella dello spazio (`spaces/.<id>.importa-….tmp`, che deposito e osservatore ignorano) e la scrive su disco (`fsync` di file e cartelle); solo dopo la cartella dello spazio si sposta da parte, la copia prende il suo nome e la vecchia si toglie. Se la copia non riesce (disco pieno, un file che non si legge) lo spazio di prima resta com'era e la copia a metà si toglie; se non riesce a prendere il posto, la vecchia torna al suo (e se nemmeno questo riesce, l'errore dice dove sono la vecchia e la copia completa, che restano). Dopo lo scambio un `fsync` o la rimozione della vecchia che non riescono sono solo avvisi nel registro. Un'interruzione (crash) fra i due rinomina si ripara alla prossima apertura, prima che deposito, cache e osservatore guardino gli spazi (`archivio::recover_swaps`, da `Core::open`): una `.<id>.vecchio-….tmp` senza `spaces/<id>` torna al suo posto (lo spazio di prima), le altre `.vecchio-…` (accanto a uno `spaces/<id>` con il suo `space.json`) e tutte le `.importa-…` rimaste si tolgono; si guardano solo le cartelle (un file con un nome simile non si tocca), e se `spaces/<id>` esiste senza `space.json` non si toglie e non si sposta niente: resta un avviso nel registro. Il permesso sullo spazio si ricontrolla con il blocco dello scrittore preso. Prima si cancellava lo spazio e poi si copiava. Prove: `cs-core` `sostituzione_spazio_fallita_lascia_il_vecchio`, `sostituzione_interrotta_si_ripara_all_apertura`, `sostituzione_interrotta_tocca_solo_le_cartelle_sue`, `importazione_della_cartella_autorizzata_sotto_il_blocco`.

| Metodo e percorso | Cosa fa |
| --- | --- |
| `GET /api/git` | versione di git (o `null`), cartella e remoto ricordati, ultima esportazione, `utente`, `token_salvato` |
| `POST /api/git/esporta` `{cartella, remoto?, invia?, utente?, token?, ricorda?}` | `{cartella, commit, revisioni, spazi, inviato, unito, avvisi}` |
| `POST /api/git/leggi` `{origine, utente?, token?, ricorda?}` | `{cartella, esportato, spazi: [{id, nome, cifrato, oggetti, esiste, nome_qui}]}` |
| `POST /api/git/importa` `{cartella, spazi}` | `{spazi, sostituiti, tipi, portachiavi, avvisi}` |

Prove: `cs-export` (`resoconto_*`, `modelli::*`), `crates/cs-web/tests/api.rs` (`modelli_dall_app`, `resoconto_dell_esportazione`, `archivio_git_esportato_e_reimportato`: due computer, un remoto `--bare`; `archivio_git_unito_al_remoto`: il README del servizio, due computer sullo stesso remoto, uno spazio eliminato), e2e `web/e2e/modelli-revisione.cjs`.

## Lingua (24 novembre 2026)

Ogni esportazione ha una lingua: quella dell'elemento esportato (campo `lingua`), o quella
ereditata dagli antenati, o l'italiano. Le sezioni in un'altra lingua la indicano dove il formato
lo permette (HTML e Typst/PDF), e le parole aggiunte dall'esportazione (titolo dell'indice,
«Indice dei file:», «Senza titolo») sono nella lingua del documento. Esportando in parti, ogni
parte ha la lingua del suo figlio. Tabella dei formati in `docs/lingua.md`.

Nei modelli Typst la lingua arriva in `metadati.lingua`; dopo il `#show:` del modello c'è un
`#set text(lang: …)` che la impone anche ai modelli che dichiarano l'italiano.

## Word (DOCX, fatto)

Pensato per l'impaginazione in **InDesign**, che importa i `.docx` ma non gli `.odt` (per LibreOffice c'è anche l'ODT, sotto), e per chi lavora con Word. Il file è generato direttamente: un archivio zip di XML scritto dall'app, con un piccolo scrittore zip (`zip.rs`, deflate con `flate2`) che serve anche all'EPUB.

**Si esportano testo e struttura, non l'aspetto.** Ogni elemento ha uno stile con nome; chi impagina li rimappa sui suoi. Importando un `.docx`, InDesign propone di associare ogni stile di Word a uno stile di paragrafo o di carattere del documento.

| Scrivistorie | Stile di Word |
| --- | --- |
| titolo dell'opera (con i metadati) | `Title` (in Word "Titolo") |
| titoli di sezione e titoli nel testo | `Heading1`…`Heading6` ("Titolo 1"…"Titolo 6"), con il livello di struttura: navigazione di Word, sommari, segnalibri del PDF |
| paragrafi | `Normal` |
| citazioni | `Quote` ("Citazione") |
| elenchi | `ListParagraph` con la numerazione di Word: puntati o numerati, annidati; ogni elenco numerato riparte da 1 |
| testo che continua una voce di elenco | `ListParagraph` rientrato, senza numero |
| cambio di scena | `SceneBreak` ("Cambio di scena"): paragrafo centrato con `* * *` |
| tabelle | tabella di Word con i bordi; celle in `TableText`, intestazione in `TableHeading`, ripetuta in cima a ogni pagina |
| codice | stile di carattere `Codice` |
| collegamenti | collegamenti veri, stile di carattere `Hyperlink` |

- **Caratteri.** Grassetto, corsivo, sottolineato, barrato, apice, pedice ed evidenziato sono formattazione diretta, che InDesign conserva.
- **Testo speciale.** I riferimenti `[[…]]` diventano il loro testo. Gli a capo dentro un paragrafo diventano interruzioni di riga, le tabulazioni restano tabulazioni.
- **Proprietà del documento.** Con i metadati, titolo e autore vanno in File → Proprietà e gli altri campi della radice diventano proprietà personalizzate, con le etichette dello schema.
- **Cosa non si esporta.** I blocchi sconosciuti.
- **Determinismo.** Lo stesso documento dà sempre lo stesso file.

**Verifiche.** Il file di prova (`romanzo_completo` nei test) è stato aperto con python-docx (stile di ogni paragrafo, formattazione, numerazione), con Pandoc (struttura) e con LibreOffice (resa della pagina). I test Rust rileggono l'archivio e controllano l'XML; `web/e2e/esporta.cjs` lo scarica dal dialogo e lo apre con python-docx.

## HTML ed EPUB (fatto)

- **HTML.** Una pagina sola con il CSS incorporato, anche in tema scuro. Usa i tag semantici:
  - `h1`…`h6`, `blockquote`, `ul` e `ol` annidati;
  - `strong`, `em`, `u`, `s`, `mark`, `sup`, `sub`, `code`, `a`;
  - il cambio di scena come `<p class="cambio-scena">`.

  Con i metadati, il titolo dell'opera e i campi stanno in un `<header>`. Il markup è scritto in forma XML, quindi vale anche come XHTML.
- **EPUB 3.** Lo stesso contenuto, diviso in file:
  - un frontespizio, con il titolo, i campi e il testo della radice (per esempio la dedica);
  - un file per ogni capitolo: ogni sezione con il titolo del livello più alto ne apre uno nuovo;
  - l'indice (`nav.xhtml`) e il foglio di stile.

  Metadati: titolo, lingua, autore (campo `autore`), identificativo (l'id della radice) e data di modifica. Il file di prova passa **EPUBCheck 5.3** (il validatore ufficiale del W3C) senza errori né avvisi.

## LaTeX (fatto)

Un sorgente autosufficiente, che si compila con pdfLaTeX, XeLaTeX o LuaLaTeX.
- **Struttura**:
  - classe `book` per più oggetti, `article` per uno solo;
  - il titolo dell'opera e l'autore (campo `autore`) in `\maketitle`;
  - capitoli `\chapter*`, sezioni `\section*` e così via, senza numeri come nei romanzi, ma presenti nell'indice (`\tableofcontents`, intitolato "Indice").
- **Testo**: citazioni in `quote`, elenchi in `itemize` ed `enumerate`, cambio di scena con il comando `\cambioscena`, ridefinibile nel preambolo.
- **Caratteri**:
  - grassetto, corsivo, apice, pedice e codice con i comandi standard;
  - sottolineato e barrato con `ulem`, evidenziato con `\colorbox`, collegamenti con `hyperref`;
  - i caratteri speciali di LaTeX sono protetti.
- **Pacchetti facoltativi**: `ulem` e l'italiano di babel si caricano solo se installati, quindi il file si compila anche con TeX minimo (senza `ulem` il barrato si ignora).
- **Caratteri non europei**: con pdfLaTeX emoji e alfabeti non latini non si compilano; servono XeLaTeX o LuaLaTeX.
- **Verifica**: i test compilano il romanzo di prova con ogni motore installato, con due passate per l'indice. Un motore che non compila neanche un documento vuoto (un'installazione incompleta) si salta.

## Pacchetto Scrivistorie (fatto)

Per portare elementi da uno spazio a un altro, anche da uno cifrato a uno in chiaro o in
un'altra cartella di lavoro: gli oggetti **come sono**, nel formato JSON della piattaforma,
**non cifrati**. Codice in `crates/cs-core/src/pacchetto.rs`, API in
`crates/cs-web/src/pacchetto.rs`, interfaccia in `web/src/pacchetto.js`.

```text
<titolo>.scst
{"formato": "scrivistorie-pacchetto", "versione": 1, "esportato": "<RFC 3339>",
 "spazio": "<nome dello spazio d'origine>", "radici": [id, …],
 "oggetti": [<oggetto come in objects/<id>.json, in chiaro>, …],
 "immagini": {"<nome del file in media/>": "<base64>", …}}
```

L'estensione è **`.scst`** (SCrivistorie STorie) dal 23 novembre 2026: una sola, corta, e il
doppio clic funziona anche dove conta solo l'ultima estensione (Windows, macOS). Il contenuto
resta JSON. I file di prima, `<titolo>.scrivistorie.json`, si importano come sempre (anche con
il doppio clic, nell'app in una finestra). `.scs` non va: è dei mod di Euro Truck Simulator e
dei salvataggi di SimCity Societies.

- **Esportare**: nel dialogo «Esporta» il formato «Pacchetto Scrivistorie (.scst)», con o senza i
  figli; dal menu ⋮ di uno spazio «Esporta lo spazio (non cifrato)…» (per uno spazio
  cifrato chiede conferma). API `GET /api/spaces/{id}/pacchetto?object=<id>&scope=tree|single`
  (senza `object`, tutto lo spazio). Uno spazio cifrato dev'essere aperto.
- **Importare**: menu ⋮ dello spazio o menu «Spazi» → «Importa un pacchetto Scrivistorie…»;
  gli elementi vanno al primo livello dello spazio. API `POST /api/spaces/{id}/pacchetto`
  (`?parent=<id>` per metterli dentro un elemento), corpo il pacchetto.
- All'importazione **ogni oggetto e ogni blocco riceve un id nuovo**, riscritto anche nelle
  relazioni e nei riferimenti interni al pacchetto: lo stesso pacchetto si importa più volte,
  anche accanto agli originali. I riferimenti verso elementi fuori dal pacchetto restano come
  sono. Le immagini si copiano (il nome è l'impronta del contenuto, quindi i riferimenti
  restano validi).
- Non entrano: cronologia, commenti e suggerimenti, tag personali.
- Prove: `pacchetto_da_uno_spazio_cifrato_a_uno_in_chiaro` (cs-core) e `web/e2e/pacchetto.cjs`.

## Link sicuri (3 dicembre 2026)

HTML (anche per la stampa), EPUB, Word, ODT, PDF e, dal 20 dicembre 2026, Markdown e LaTeX scrivono un link solo se è `http`, `https`,
`mailto`, `tel` o un indirizzo relativo (`#ancora`, `capitolo.html`): `cs_export::safe_href`.
Un link `javascript:`, `data:`, `file:`… (l'editor non li crea, ma possono arrivare da
un'importazione o da un documento ricevuto) perde il collegamento e tiene il testo. Prova:
`link_pericolosi_non_arrivano_nei_file_esportati`.

## Formati non ancora fatti

Nessuno per ora. (L'ODT, prima qui, è fatto: sezione «ODT (14 dicembre 2026)».)

Typst ha un'esportazione HTML sperimentale, ma i modelli sono pensati per la pagina stampata: l'HTML scritto dall'app è più semplice e prevedibile.

### Perché non Pandoc per tutto

Pandoc copre tutti i formati, ma l'app standalone e desktop dovrebbe portarsi dietro un eseguibile esterno di circa 150 MB, rilasciato con licenza GPL. Avrebbe anche un comportamento diverso da una versione all'altra di Pandoc. I formati elencati sopra sono testo o zip di testo, e generarli dal documento intermedio è lavoro contenuto e prevedibile. Pandoc resta utile come uscita facoltativa: il Markdown con metadati è già pensato per lui, e in seguito l'app potrà chiamarlo se lo trova installato, per i formati che non gestisce.
