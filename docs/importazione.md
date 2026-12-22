# Importazione

## Da dove

Si importa una **cartella di file Markdown**: l'esportazione di SiYuan, una cartella di Obsidian o di Tolaria, oppure qualunque cartella di `.md`. Si è scelto il Markdown invece di un lettore dedicato ai file `.sy` di SiYuan per tre motivi:
- vale per molti programmi;
- non dipende dai cambiamenti del formato interno di SiYuan;
- è il percorso inverso dell'esportazione Markdown, con gli stessi blocchi.

Rispetto ai file `.sy`, l'esportazione Markdown di SiYuan perde:
- gli ID dei blocchi;
- i riferimenti a blocchi `((id "testo"))`;
- gli attributi personalizzati;
- l'ordine manuale dei documenti.

Per testi senza relazioni né backlink, resta in gioco solo l'ordine.

## Come si interpreta la cartella

- **Struttura**
  - La cartella scelta è la radice; il suo nome diventa il nome proposto per lo spazio.
  - Ogni sottocartella diventa un oggetto, e i file e le cartelle al suo interno diventano i suoi figli.
  - Il testo di una cartella sta in `Nome.md` accanto alla cartella `Nome/` (convenzione di SiYuan e Obsidian), oppure in `index.md`, `README.md` o `_index.md` dentro di lei. Una cartella senza testo diventa un oggetto contenitore senza corpo.
  - Si saltano le cartelle e i file nascosti (`.obsidian`, `.git`…), le cartelle `assets/` e `attachments/` e i file che non sono Markdown. Questi ultimi compaiono nel resoconto.
- **Ordine**: i fratelli sono in ordine naturale di nome, senza distinguere maiuscole e accenti ("2 Autunno" prima di "10 Inverno").
- **Titolo**
  - Si usa `title` dell'intestazione YAML; altrimenti il primo `#`, se viene prima di qualunque altro testo; altrimenti il nome del file.
  - Un `#` iniziale uguale al titolo non si ripete nel testo.
- **Campi**
  - L'intestazione YAML diventa campi, tranne `title`.
  - `alias` o `aliases` diventa il campo `alias`.
  - Nel dialogo si sceglie che cosa diventa ogni campo (dalla fase 6.6):
    - un **campo del tipo** scelto per i file, proposto se la chiave o il nome corrispondono: i valori si convertono al suo genere (date e numeri anche all'italiana, le scelte per nome o per chiave); quelli che non si convertono restano testo, e l'avviso finale li conta;
    - un **campo nuovo**, aggiunto al tipo nello schema dell'utente con la stessa chiave e il genere indovinato dai valori (sì/no, numero con i decimali, etichette, data, indirizzo, testo lungo, scelta se pochi valori si ripetono);
    - un **campo libero**, com'è;
    - **niente**: proposto per `date`, `lastmod`, `updated` e `created`, che in SiYuan sono le date dell'esportazione, non quelle della scrittura.

## Conversione del testo (pulldown-cmark)

| Markdown | Scrivistorie |
| --- | --- |
| paragrafi, `#`…`######`, citazioni, elenchi annidati | blocchi omonimi |
| `***`, `---` | cambio di scena |
| a capo forzato (due spazi, `\`, `<br>`) | nuovo paragrafo (l'editor non ha a capo dentro un paragrafo; così i versi restano righe) |
| `**` `*` `~~` `` ` `` link, `<u>` `<mark>` `<sup>` `<sub>` `<s>` `<b>` `<i>`, `==…==` | mark corrispondenti |
| `[[Titolo]]`, `[[Titolo\|testo]]`, link a un altro `.md` importato | riferimenti (per titolo, alias o nome del file; per percorso relativo) |
| blocchi di codice recintati (```` ``` ````, `~~~`) | un paragrafo per riga, con il formato codice; quelli vuoti si tolgono |
| un recinto ```` ``` ```` mai chiuso | tolto: per CommonMark farebbe codice tutto il resto del file (vedi sotto) |
| righe rientrate di 4 spazi o un tab | testo normale: per CommonMark sarebbero codice, ma in un racconto vengono quasi sempre da un testo incollato da PDF o Word |
| tabelle GFM (`\|a\|b\|` con la riga di trattini) e tabelle a griglia di Pandoc (`+---+`, celle su più righe, da documenti Word) | un blocco tabella (con l'intestazione se c'è la riga di trattini, o la riga `+===+` nelle tabelle a griglia); se le celle di una tabella a griglia contengono più paragrafi o elenchi (per esempio due versioni di un testo affiancate), i paragrafi di ogni cella, una cella dopo l'altra |
| immagini `![alt](percorso)` | blocco immagine; il percorso si risolve rispetto al file `.md` e, se il file è nella cartella scelta, l'immagine si copia nella cartella `media/` dello spazio (vedi sotto). Dentro un titolo o una cella resta il testo alternativo |
| HTML a blocchi | il suo testo |
| residui di Pandoc (`[]{#anchor}`, `{#id}`, `{.classe}`) | tolti |
| U+200D dei paragrafi vuoti di SiYuan | tolto |

### I recinti spaiati di SiYuan

In molte note esportate da SiYuan, sotto il titolo ci sono tre righe ```` ``` ```` di seguito. Le prime due formano un blocco di codice vuoto, la terza ne apre uno che non si chiude mai. Per CommonMark, quindi, tutto il resto del file è codice: altri programmi lo mostrerebbero in carattere a spaziatura fissa, con l'asterisco e le altre marcature non interpretate. Nella cartella "testi e note" capita in circa 60 file.

L'importer toglie i blocchi di codice vuoti e le aperture mai chiuse, e il resoconto conta le righe tolte. I blocchi di codice veri, aperti e chiusi, restano codice.

### Immagini

- **Analisi**: il server elenca i file immagine citati dai testi, con il percorso risolto rispetto al file che li cita (`../Pictures/a.jpg` in `Racconti/Best of/Clima.md` diventa `Racconti/Pictures/a.jpg`).
- **Invio**: il browser manda solo quei file, se sono tra quelli scelti, uno per uno (`POST /api/import/{id}/images`, percorso nell'intestazione `X-File-Path`); restano in una cartella temporanea fino alla conferma. Le altre immagini della cartella non si caricano, e le immagini citate non contano tra i file ignorati.
- **Conferma**: ogni immagine ricevuta va nella cartella `media/` dello spazio (una volta sola anche se è citata più volte) e il blocco prende il nuovo `src`, con larghezza e altezza.
- **Mancanti**: un file che non c'è (per esempio i `Pictures/…` delle conversioni da Word, se la cartella non li contiene) resta un'immagine mancante, con il percorso originale nel campo `source`: nell'editor è un segnaposto con il pulsante **Scegli il file…**.
- **Indirizzi web**: non si scaricano; restano immagini mancanti con l'indirizzo come `src`.
- Il resoconto dice quante immagini sono state trovate, quante mancano e quante sono indirizzi web; il messaggio finale quante sono state copiate.

## Come si usa

Nel menu **File** o **Spazi** si sceglie "Importa una cartella Markdown…", poi la cartella. Il dialogo mostra:
- un'anteprima ad albero con una casella per ogni elemento, per escludere file e cartelle;
- i **tipi** da assegnare alle cartelle (di default `progetto`) e ai file (`appunto`);
- che cosa diventano i campi dell'intestazione (un campo del tipo, un campo nuovo, un campo libero, niente);
- la destinazione: uno **spazio nuovo**, oppure uno **spazio esistente**, al primo livello o dentro un oggetto, con o senza un oggetto per la cartella radice;
- il resoconto di cosa è stato convertito.

## Come funziona

1. Il browser legge i file e li manda a lotti di circa 4 MB (`POST /api/import/uploads`, `…/uploads/{id}`), poi chiede l'analisi (`…/uploads/{id}/analyze`). Per poche cose c'è anche `POST /api/import` in un colpo solo.
2. Il server costruisce il piano (`cs_import::plan`) e lo conserva in memoria per un'ora. Il piano è l'albero con id già scelti, così i riferimenti tra file importati sono giusti fin dall'inizio.
3. `POST /api/import/{id}` riceve destinazione, tipi, esclusioni e `field_map` (che cosa diventa ogni chiave: `""` libero, `"-"` niente, `"+"` campo nuovo, altrimenti la chiave del campo); i campi nuovi si creano prima di scrivere gli oggetti. `Core::import_tree` scrive gli oggetti in blocco:
   - i figli prima dei genitori, così un'interruzione lascia oggetti di primo livello e non riferimenti rotti;
   - i file vanno sul disco tutti insieme alla fine, invece di aspettare la conferma file per file;
   - alla fine parte un solo evento d'albero.

Se la conferma fallisce, il piano resta disponibile e si può riprovare senza ricaricare i file.

## Misure

Sulla cartella "testi e note" (1.151 file, 84 MB):
- analisi in circa 4 secondi;
- scrittura di 1.148 oggetti in circa 12 secondi (versione di release, su un disco lento).

Il tempo di scrittura dipende soprattutto dall'indice della ricerca a testo pieno.

Per misurarlo è stato corretto un difetto dell'indice che valeva anche per i salvataggi normali: cancellare le righe di ricerca di un oggetto scorreva tutta la tabella. Ora una tabella `search_rows` collega ogni oggetto alle sue righe. La versione della cache è passata a 2, quindi al primo avvio la cache si ricostruisce da sola dai file.

## Dividere i file (6 dicembre 2026)

Nel dialogo, **Dividi ogni file**: no, a ogni titolo di un livello (1–6) o a ogni cambio di
scena, con il **tipo dei pezzi** (il predefinito è il primo figlio previsto dallo schema per il
tipo dei file, altrimenti lo stesso tipo dei file). Ogni pezzo diventa un figlio del suo file,
prima dei figli che il file aveva già; il testo prima del primo stacco resta nel file. Qui non ci
sono proposte da accettare: il documento non esisteva, non c'è un originale da confrontare (nell'app
invece «Dividi…» lascia il testo come proposta: `docs/revisione.md`).

Il primo `#`, quando fa da titolo del file, l'importazione lo toglie dal testo. Dividendo ai
titoli di livello 1 quel `#` torna invece al suo posto e diventa il primo pezzo, e il file prende
il nome del file: un manoscritto con soli `# Capitolo 1`, `# Capitolo 2`… diventa «Romanzo» con
tutti i capitoli come figli, non «Capitolo 1» con il primo capitolo dentro e gli altri figli
(`Node::split` e `Node::title_heading` in `cs-import`; prova `manoscritto_diviso_al_livello_uno`).
Un nodo che comincia con un `#` uguale al suo titolo, senza che l'importazione l'abbia preso da
lì, non si divide a quel titolo. Le regole sono quelle dell'app (`cs_model::split_body`).
In `POST /api/import/{id}`: `dividi` (`"titolo:2"`, `"scena"`) e `tipo_pezzi`; uno stacco non
valido, o un tipo dei pezzi che lo schema della destinazione non ha (o senza testo), è un 400 e
non consuma l'anteprima. Lo schema è quello dello spazio scelto, o il proprio per uno spazio nuovo.

Scegliendo lo stacco, l'albero dell'anteprima mostra già i pezzi sotto ogni file, senza casella
(seguono il loro file); le spunte tolte restano. Li calcola il server su una copia del piano,
`POST /api/import/{id}/dividi` con `{ dividi }`, che risponde con l'albero come all'analisi.
Prove: `importare_e_dividere` (`tests/api.rs`) e `web/e2e/importa.cjs`.

## Prove

- `cargo test -p cs-import`: struttura, convenzioni SiYuan e Obsidian, conversioni.
- `cargo run -p cs-import --example analizza -- <cartella> [profondità] [chiave]` analizza una cartella senza scrivere nulla e può riconvertire un file in Markdown per confrontarlo con l'originale.
- `web/e2e/importa.cjs` prova il dialogo, con una cartella di prova o con una vera passata come terzo argomento.
  - Con Playwright, una cartella sopra i 30–40 MB blocca il Chromium di prova anche su una pagina vuota: è un limite dello strumento di prova.
  - L'importazione completa è stata verificata con le stesse chiamate a lotti del dialogo.
- Dividere: `crates/cs-import/src/tests.rs` (`dividere_un_nodo`, `il_titolo_del_file_non_e_uno_stacco`, `scene_e_figli_delle_cartelle`), `crates/cs-web/tests/api.rs` (`importare_e_dividere`).

## Profondità massima (14 dicembre 2026)

Una cartella annidata oltre `cs_model::PROFONDITA_MASSIMA` livelli (64, cartelle e file insieme) si rifiuta prima di costruire l'albero (`cs_import::too_deep`, errore `web-importazione-troppo-profonda`): la costruzione e la conta dei nodi sono ricorsive. Lo stesso limite vale per un pacchetto con una catena di figli troppo lunga e per `Core::import_tree` (errore `core-albero-troppo-profondo`, prima di scrivere).

Due conseguenze da sapere. (a) Uno spazio più profondo di 64 livelli si esporta come pacchetto, ma non si reimporta: l'importazione si ferma con l'errore tradotto, senza scrivere niente. (b) I capitoli divisi sotto un file già profondo possono superare il limite: il rifiuto arriva alla conferma dell'importazione, senza scrivere niente.

## Importazione non riuscita (20 dicembre 2026)

Importando in uno spazio nuovo, se un passo non riesce lo spazio appena creato si elimina: prima
restava lì, vuoto, e a ogni tentativo se ne aggiungeva uno. L'anteprima resta, per riprovare.
Prova: `importazione_di_una_cartella_markdown`.
