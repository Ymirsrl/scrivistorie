# Scrivistorie — formato dei dati

Bozza del 2 novembre 2026. Riassume le decisioni prese finora; le parti segnate come *proposta* sono ancora da confermare.

## Decisioni prese

1. **I file sono la fonte di verità, il database è solo una cache.** SQLite si può cancellare e ricostruire in qualsiasi momento a partire dai file.
2. **Contenuti strutturati con riferimenti ad altri contenuti, anche bidirezionali.**
3. **Nessuna compatibilità con i file `.sy` di SiYuan.** Il formato è nostro e potrà evolvere.
4. **Gli ID sono UUIDv7** (crate `uuid`, feature `v7`, `Uuid::now_v7()`).
   - Sono strettamente crescenti anche dentro lo stesso millisecondo (verificato su 1 milione di ID con `uuid` 1.29).
   - Su disco usano la forma testuale minuscola, il cui ordine alfabetico coincide con quello temporale.
   - In SQLite sono `BLOB` da 16 byte.
   - La data di creazione si ricava dall'ID con `get_timestamp()`.
5. **Schema ibrido**: alcuni tipi sono fissi e non modificabili dagli utenti, altri sono creati e gestiti dagli utenti.
6. **I tipi fissi non sono modificabili dagli utenti, ma gli admin devono poterli estendere senza ricompilare** (vedi "Schema a tre livelli").
7. **Architettura client-server fin da subito, installabile come app desktop standalone.** Oggi non servono documenti condivisi, ma editing, correzione e lavoro condiviso sono obiettivi futuri (vedi "Architettura").

8. **Il lavoro condiviso è asincrono, non in tempo reale sullo stesso testo.** Niente CRDT: bastano le operazioni per blocco con rilevamento dei conflitti (vedi "Revisione e commenti").

9. **Il primo tipo di blocco è il testo**, con un editor che permette di creare riferimenti ad altri oggetti. I testi non sono solo capitoli: ci sono anche articoli, racconti, appunti semplici e appunti strutturati (vedi "Testo ed editor").

10. **Decisioni del 3 novembre 2026** (dettagli nel documento di sviluppo):
    - il contenitore di primo livello si chiama "spazio" e non è un documento;
    - i permessi si assegnano per spazio o per documento (ereditati da tutti i discendenti), e stanno in `space.json`; vedi `docs/utenti.md`;
    - `space.json` può avere `"ai": {"istruzioni": "…"}`: le istruzioni per l'AI dello spazio, scritte dal proprietario (vedi `docs/ai-piano.md`). I dialoghi con l'AI invece non stanno nello spazio: sono privati, in `<dati>/ai/dialoghi/`;
    - il frontend non usa framework: HTML dal server, htmx, JavaScript puro per editor e pannelli;
    - lo schema utente appartiene all'utente ed è condiviso tra i suoi spazi; le modifiche valgono subito per tutti i membri e possono solo aggiungere;
    - la sincronizzazione tra app desktop e server avviene tramite API, parte quando nell'app si aggiunge l'URL di un server attivo e ci si autentica (login o chiave API), ed è bidirezionale; l'utente sceglie quali spazi sincronizzare;
    - spazi cifrati end-to-end, per blocco, usati per ora solo dall'app desktop; per questi spazi il server fa solo da sincronizzazione;
    - copia locale cifrata come in SiYuan, con esportazione in JSON leggibile su richiesta;
    - una chiave per spazio e un portachiavi con una sola password, separata da quella di login (vedi documento di sviluppo, "Cifratura degli spazi");
    - una sola chiave di recupero, per il portachiavi; blocco automatico dopo 10 minuti di inattività, configurabile dall'interfaccia;
    - ordine manuale nell'albero: l'ordine dei figli è l'elenco `figli` del genitore, quello degli oggetti di primo livello è `root_order` in `space.json`; di default vale l'ordine di creazione. Niente liste collegate: uno spostamento cambia un solo file;
    - cestino: è uno spazio di sistema con `"kind": "trash"` nel suo `space.json`, creato all'avvio e non eliminabile. Spostare un oggetto nel cestino sposta i file suoi e dei discendenti nella cartella del cestino. L'elenco `trash` di `space.json` ricorda, per ogni oggetto spostato, spazio e genitore di provenienza, posizione, data (secondi Unix) e numero di oggetti: servono per ripristinarlo e per eliminarlo dopo 30 giorni. Eliminare uno spazio sposta nel cestino tutti i suoi oggetti di primo livello (una voce ciascuno) e poi toglie la cartella dello spazio; ripristinandone uno, lo spazio viene ricreato con lo stesso id e lo stesso nome (`from_space`, `from_space_name`). Nel cestino non si crea e non si modifica nulla;
    - nessun login esterno.

## Testo ed editor (*proposta*)

### Testo come capacità, non come tipo

- Ogni tipo dichiara nello schema se ha un corpo (`body`). L'editor è uno solo e lavora sul `body` di qualsiasi oggetto.
- Esempi:
  - articolo, racconto, appunto, scena e capitolo hanno un corpo;
  - personaggio e luogo possono averlo, per una scheda descrittiva;
  - un tipo puramente relazionale può non averlo.
- "Capitolo" non è un genere di testo: è un testo collegato a un progetto da una relazione ordinata. Racconto autonomo e capitolo hanno lo stesso formato.

### Struttura del corpo

```json
"body": [
  { "id": "01a1...", "type": "heading", "level": 2,
    "content": [ { "text": "Il rifugio" } ] },
  { "id": "01a2...", "type": "paragraph",
    "content": [
      { "text": "Quando " },
      { "ref": "01b7...", "anchor": "Anna", "display": "static" },
      { "text": " entrò, il fuoco era " },
      { "text": "già spento", "marks": ["em"] },
      { "text": "." } ] },
  { "id": "01a3...", "type": "list", "items": [
      { "id": "01a4...", "content": [ { "text": "punto da sviluppare" } ],
        "children": [ { "id": "01a5...", "type": "paragraph", "content": [ ] } ] } ] }
]
```

- **Ogni blocco ha un UUIDv7.** L'ID è a livello di blocco, non di frase: è la granularità usata da operazioni, conflitti e commenti.
- **Il contenuto inline è piatto**: una lista di segmenti, ciascuno con un testo e l'insieme dei mark che si applicano a quel testo. Le sovrapposizioni non creano annidamenti (`{"text":"spento","marks":["em","strong"]}`).
  - SiYuan è già quasi piatto a livello di paragrafo: combina le formattazioni sovrapposte in un solo mark, come `"strong code"`. Però porta con sé i nodi di sintassi del parser Lute (link e immagini spezzati in parentesi, blocchi di codice spezzati in recinzioni). Il nostro formato contiene solo segmenti di contenuto.
  - È lo stesso modello che ProseMirror usa internamente per il testo inline, quindi la conversione tra editor e file è uno a uno.
- **Normalizzazione canonica**, applicata dal server a ogni salvataggio. Lo scopo è che lo stesso testo a schermo produca sempre lo stesso JSON, senza diff o conflitti falsi.
  1. Niente segmenti con testo vuoto.
  2. I segmenti adiacenti con lo stesso insieme di mark vengono uniti.
  3. I mark sono ordinati secondo un ordine fisso definito nel codice, e non si ripetono.
  4. I mark con attributi sono oggetti (`{"type":"link","href":"…"}`) e si confrontano per valore.
  5. I riferimenti sono segmenti atomici: non hanno mark interni, non si uniscono al testo vicino e non possono essere spezzati.
  6. Il testo è in Unicode NFC.
  - Risultato: due blocchi sono uguali se e solo se il loro JSON è uguale.
- **Offset nel testo** (per commenti e suggerimenti):
  - sono contati in punti di codice Unicode sulla sequenza dei segmenti, con un riferimento che vale 1;
  - si convertono da e verso UTF-16 al confine con l'editor;
  - la citazione del testo salvata nel commento fa da rete di sicurezza.
- **Il riferimento inline** è un segmento atomico, con tre campi:
  - `ref`: l'ID di un oggetto o di un blocco;
  - `anchor`: il testo mostrato;
  - `display`: `static` se il testo resta quello scritto, `dynamic` se segue il titolo del target.
  - Il testo può essere diverso dal titolo: "John" o "Smith" possono puntare a John Smith. I backlink si basano sull'ID, quindi funzionano comunque.
  - Con `dynamic`, l'editor e l'esportazione mostrano il titolo attuale. `anchor` conserva l'ultimo titolo noto, che si usa se il target non esiste più.
- **Alias**: il campo `alias` di un oggetto contiene nomi alternativi, separati da virgole o punti e virgola (oppure una lista di stringhe). La cache li indicizza insieme al titolo; il menu `[[` li trova e li inserisce come testo del riferimento.
- **Primi tipi di blocco**:
  - paragrafo;
  - titolo;
  - lista con figli annidati (per gli appunti strutturati);
  - citazione;
  - separatore di scena;
  - immagine (vedi sotto e `docs/immagini.md`);
  - tabella (vedi sotto).

### Tabelle

```json
{ "id": "01a7...", "type": "table", "header": true,
  "rows": [
    [ { "id": "01a7...c1", "content": [ { "text": "Partenza" } ] },
      { "id": "01a7...c2", "content": [ { "text": "Arrivo" } ] } ],
    [ { "id": "01a7...c3", "content": [ { "text": "7:10" } ] },
      { "id": "01a7...c4", "content": [] } ] ] }
```

- **Celle**: una riga è un elenco di celle; ogni cella ha un suo `id` e il contenuto inline dei paragrafi (segni, collegamenti, riferimenti `[[…]]`). Una cella contiene un solo paragrafo: niente elenchi né tabelle annidate.
- `header`: la prima riga è l'intestazione (si scrive solo se vera).
- **Celle unite** non ci sono: tutte le righe hanno lo stesso numero di celle (la normalizzazione completa le righe corte con celle vuote).
- **Commenti, ricerca, riferimenti, conteggi e cronologia** trattano ogni cella come un paragrafo, con il suo id.

### Immagini

```json
{ "id": "01a6...", "type": "image",
  "src": "media/3f9a1c0b5e…e2.jpg",
  "alt": "Mappa della valle con il rifugio",
  "caption": [ { "text": "La valle di " }, { "text": "Fassa", "marks": ["em"] } ],
  "size": "small", "width": 2400, "height": 1600, "name": "mappa-valle.jpg" }
```

- **I file** stanno nella cartella `media/` dello spazio (`spaces/<id>/media/`), con il nome dato dal contenuto: le prime 32 cifre esadecimali del BLAKE3 più l'estensione riconosciuta dai primi byte (`jpg`, `png`, `gif`, `webp`, `svg`). Un file non cambia mai: la stessa immagine caricata due volte è un file solo, e una modifica è un file nuovo.
- **Campi**:
  - `src`: percorso relativo allo spazio. Se non è un file di `media/` che esiste (per esempio un percorso rimasto da un'importazione, o un indirizzo web), l'immagine è *mancante*;
  - `alt`: testo alternativo;
  - `caption`: didascalia, con lo stesso contenuto inline dei paragrafi;
  - `size`: `small` (un terzo della larghezza del testo), `medium` (due terzi, predefinito), `full`;
  - `width`, `height`: pixel dell'originale;
  - `name`: nome originale del file;
  - `source`: da dove viene (il percorso nell'importazione), finché l'immagine è mancante.
- **Normalizzazione**: i campi vuoti, `size: "medium"` e la didascalia vuota non si scrivono; la didascalia segue le regole del contenuto inline.
- I blocchi `image` scritti dalle importazioni prima di questo tipo (`src` e `alt`) si leggono così come sono.
- **Commenti, ricerca e riferimenti** trattano la didascalia come un paragrafo; la ricerca trova anche il testo alternativo.
- **Spostamenti**: un oggetto che va in un altro spazio (cestino, ripristino, eliminazione di uno spazio) porta con sé una copia delle sue immagini. Le immagini che nessun oggetto dello spazio usa più si eliminano dopo 30 giorni.

### Conteggi del testo

Un oggetto con un corpo ha nel file il campo `stats`, ricalcolato dal server a ogni scrittura:

```json
"stats": { "chars": 12840, "chars_no_spaces": 10712, "words": 2215 }
```

- Si contano il testo del corpo (paragrafi, titoli, voci di elenco, citazioni, didascalie delle immagini; un riferimento con il suo testo), non il titolo né i campi.
- `chars`: caratteri Unicode, spazi inclusi; tra un blocco e l'altro non si aggiunge niente (come Word e LibreOffice, che non contano gli a capo).
- `chars_no_spaces`: gli stessi senza spazi, tabulazioni e a capo.
- `words`: sequenze separate da spazi che contengono almeno una lettera o una cifra ("dell'anima" è una parola; un trattino lungo da solo no).
- È un dato derivato: chi legge può ricalcolarlo dal corpo. È arrivato con il **formato 2** (la migrazione da 1 a 2 non cambia niente: il campo si scrive alla prossima modifica).

### Identità dei blocchi

- **Invio a metà paragrafo**: la prima parte tiene l'ID, la seconda riceve un ID nuovo.
- **Unione di due paragrafi**: sopravvive l'ID del primo. L'ID del secondo viene registrato come assorbito dal primo, così i riferimenti a quel blocco vengono reindirizzati invece di rompersi.
- **Copia e incolla**: i blocchi incollati ricevono ID nuovi.

### Editor

- Tiptap (`@tiptap/core`, senza framework), costruito su ProseMirror: il suo modello (nodi con attributi, mark, nodi inline atomici) combacia con il formato sopra. La conversione tra i due modelli è in `web/src/model.js`, con le prove in `web/test/model.test.js`.
- Le modifiche dell'editor sono a livello di carattere; il client le converte in operazioni sui blocchi modificati prima di inviarle al server.
- Creazione dei riferimenti: digitando `[[` o `@` si apre una ricerca servita dalla cache FTS; l'utente sceglie un oggetto esistente oppure ne crea uno nuovo sul momento.
- Idea: quando si menziona un personaggio nel testo di una scena, l'app propone di aggiungerlo alla relazione tipizzata "personaggi".

## Architettura (*proposta*)

- **Un solo codice in due modalità.**
  - *Standalone*: shell desktop (Tauri) con il server Rust (axum) nello stesso processo; l'utente non vede la struttura interna.
  - *Server* (futuro): lo stesso server installato su una macchina, con autenticazione e più utenti.
  - L'interfaccia è web ed è identica nelle due modalità.
- **Sicurezza in standalone.** Il server locale ascolta solo su `127.0.0.1`, su una porta casuale, e si protegge con:
  - un token generato a ogni avvio e passato solo alla finestra dell'app;
  - il controllo dell'header `Origin`, contro pagine web e DNS rebinding.
- **Il server è l'unico che scrive i file.** I client inviano operazioni all'API; il server le applica, scrive i file e aggiorna la cache.
- **Operazioni a livello di blocco** (inserisci, modifica, sposta, elimina), ciascuna con la versione su cui si basa. Il server rileva i conflitti invece di sovrascrivere.
- **Un utente esiste fin da subito**: in standalone è implicito e unico. Ogni modifica registra chi l'ha fatta, così correzioni e revisioni future avranno un autore.
- **WebSocket per le notifiche push**:
  - oggi: file modificati sul disco e cache aggiornata;
  - in futuro: le modifiche degli altri utenti.
- **In modalità server lo schema standard è distribuito dal server stesso.**

## Revisione e commenti (*proposta*)

Commenti e suggerimenti sono tipi del nucleo. Ognuno è salvato come file, con UUIDv7 e autore. Il collegamento al blocco è tenuto solo dal loro lato; la vista "commenti su questo blocco" viene dalla cache.

- **Commento**
  - È ancorato a un blocco tramite il suo ID.
  - Opzionalmente indica un intervallo di testo e la citazione del testo originale. La citazione permette di ritrovare il punto quando il blocco cambia, oppure di segnalare il commento come "staccato".
  - Ha un thread di risposte e uno stato (aperto / risolto).
  - *Implementato* come oggetto di tipo `commento`, nello stesso spazio del blocco, fuori dall'albero e dalla ricerca. Campi:
    - `blocco` (id del blocco);
    - `oggetto` (l'oggetto che conteneva il blocco quando il commento è stato scritto);
    - `da` e `a` (intervallo in punti di codice);
    - `citazione`;
    - `stato`, `autore`, `in_risposta_a` (le risposte stanno sullo stesso blocco del commento a cui rispondono).
    Il testo è il `body`.
  - Se il blocco sparisce, il commento resta "staccato": si ritrova grazie a `oggetto` e si mostra in fondo ai commenti dell'oggetto, con la citazione.
  - I commenti seguono l'oggetto: vanno con lui nel cestino, tornano con il ripristino e si eliminano con lui.
- **Suggerimento**
  - Contiene le operazioni proposte sui blocchi e la versione dei blocchi su cui si basano.
  - *Accettato*: il server applica le operazioni. Se i blocchi sono cambiati nel frattempo, l'app mostra il confronto invece di applicare alla cieca.
  - *Rifiutato*: viene archiviato, non cancellato.
  - *Implementato* come commento (tipo `commento`) con un campo `proposta`:
    `{azione: modifica|eliminazione|inserimento, prima, prima_hash, dopo, nuovi, dopo_il_blocco}`;
    `stato` vale anche `accettato` o `rifiutato`, con `deciso_da` e `deciso_il`. Dettagli in
    `docs/revisione.md`.
  - Le proposte di campo (`azione: campo`, con `campo`, `valore_prima`, `valore`) e di
    elemento nuovo (`azione: oggetto`, con `tipo`, `campi`, `nuovi`, `genitore` e, dopo
    l'accettazione, `creato`) stanno sul documento, senza `blocco`. Vedi `docs/revisione.md`.
  - Commenti e suggerimenti scritti dall'AI per conto di un utente hanno due campi in più:
    `via_ai` (il modello, testo libero) e `dialogo_ai` (l'id del dialogo con l'AI, privato
    dell'utente). L'autore resta l'utente. Vedi `docs/ai-piano.md`, fase 11.3.
- **Modalità revisione**: per il correttore, le modifiche diventano suggerimenti invece di essere scritte direttamente nel testo. Usa le stesse operazioni dell'editing normale. *Implementata*: le proposte si inviano con un comando esplicito.
- **Due autori che modificano lo stesso blocco**: vale la concorrenza ottimistica. La seconda scrittura riceve un conflitto, e l'app propone un confronto per l'unione delle modifiche. *Implementato*: unione a tre vie per parole nell'app; si sceglie solo dove le stesse parole sono cambiate da entrambi.

## Bidirezionalità: una sola copia su disco (*proposta*)

- Ogni relazione viene scritta **una sola volta**, nel file dell'oggetto che ne è proprietario.
- Il lato inverso è dichiarato nello schema e calcolato nella cache.
- Se la relazione viene modificata dal lato inverso, l'app scrive comunque nel file del proprietario.
- Il proprietario è il lato che possiede gli eventuali dati della relazione, per esempio l'ordine: il capitolo elenca le sue scene.
- Motivazione: SiYuan scrive le relazioni bidirezionali delle attribute view su entrambi i file (`updateTwoWayRelationDestAttrViewInBlock`), e questo può portare i due lati a divergere. I suoi block-ref, invece, sono salvati solo nel blocco sorgente e hanno i backlink derivati. Seguiamo il secondo modello.

### Due tipi di riferimento

- **Menzioni inline** nella prosa: un nodo inline con l'ID del target (un oggetto o un singolo blocco). I backlink vengono derivati nella cache.
- **Relazioni tipizzate**: stanno nel campo `rel` dell'oggetto e sono definite nello schema, con nome, inverso e cardinalità.

## Schema a tre livelli

Il documento di sviluppo, con le decisioni e lo stato del lavoro, è `docs/schema.md`. Qui sotto la proposta iniziale; dove le due differiscono vale `docs/schema.md` (per esempio: chiavi leggibili con un `id` per le definizioni dell'utente, relazioni strutturali sull'albero).

Tutti i livelli usano **lo stesso formato di definizione**. Cambiano solo il posto in cui vivono e chi può modificarli.

| | Nucleo | Standard | Utente |
|---|---|---|---|
| Dove vive | nel binario (`include_str!`) | pacchetto di schema distribuito dagli admin | `schema/users/<user-id>/`, un file per tipo, valido in tutti gli spazi dell'utente |
| Chi lo modifica | lo sviluppatore, ricompilando | gli admin, senza ricompilare | l'utente |
| Contenuto | tipi e campi su cui il codice costruisce funzioni (struttura capitolo → scene, campi usati da timeline e schede) | tipi, campi e relazioni comuni a tutti gli utenti | estensioni personali |
| Identificatore | chiave stabile leggibile (`scena`, `personaggio`) | UUIDv7 | UUIDv7 |
| Evoluzione | migrazioni nel codice, legate alla versione `format` | versione del pacchetto, solo modifiche additive | nessuna migrazione: la validazione è tollerante |

Dare un UUID a tipi, campi e relazioni dei livelli standard e utente permette di rinominarli senza toccare i file degli oggetti.

### Regole per il livello standard

- Il codice dichiara un **contratto minimo**: i tipi, i campi e le relazioni del nucleo, con il loro tipo di dato.
- Al caricamento l'app verifica che il pacchetto standard rispetti il contratto; se non lo rispetta, lo rifiuta e continua con l'ultimo pacchetto valido.
- Gli admin possono aggiungere tipi, campi e relazioni, anche sui tipi del nucleo, e possono cambiare le etichette.
- I campi non si cancellano: si deprecano, così i dati già scritti restano leggibili.
- Il pacchetto ha un numero di versione; l'app applica la versione più recente che riceve.
- *Opzionale*: per un blocco reale (non solo nell'interfaccia), il pacchetto viene firmato dagli admin con Ed25519 (`ed25519-dalek`). L'app contiene la chiave pubblica e scarta i pacchetti modificati.

Percorso tipico: un utente chiede un campo utile a tutti → un admin lo aggiunge al pacchetto standard → gli utenti lo ricevono senza aggiornare l'app.

### Tipi di sistema iniziali

Decisi il 7 novembre 2026: sono in `docs/schema.md` ("Il nucleo") e in `crates/cs-schema/nucleo.json`. In breve:
- tipi appunto, progetto, libro, capitolo, scena, racconto, articolo, personaggio, luogo, oggetto, più commento (nascosto);
- relazioni strutturali sull'albero (`libro_capitolo`, `capitolo_scena`…);
- relazioni trasversali molti a molti (`personaggi`, `luogo`, `oggetti`, `possiede`; dal 14 dicembre 2026 anche `collegamento`, simmetrica, fra elementi di qualsiasi tipo).

### Esempio di tipo utente

```json
// schema/types/01a19e10-....json
{ "id": "01a19e10-...", "name": "Fazione", "format": 1,
  "fields": [ { "id": "01a19e11-...", "name": "Motto", "kind": "text" } ] }

// schema/relations/01a19e12-....json
{ "id": "01a19e12-...", "name": "appartiene a", "inverse_name": "membri",
  "from": "personaggio", "to": "01a19e10-...",
  "cardinality": "many", "ordered": false }
```

Le relazioni possono collegare tipi di sistema e tipi utente in qualsiasi combinazione.

### Esempio di oggetto

```json
// objects/01a19e06-26cd-708d-9cc6-700617cd735b.json
{ "format": 2, "id": "01a19e06-26cd-708d-9cc6-700617cd735b",
  "type": "personaggio",
  "updated": "2026-11-02T21:52:00Z",
  "stats": { "chars": 1840, "chars_no_spaces": 1532, "words": 312 },
  "fields": { "nome": "Anna", "01a19e11-...": "..." },
  "rel": { "01a19e12-...": ["01a19e20-..."] },
  "body": [ { "id": "...", "type": "paragraph", "content": [ ... ] } ] }
```

L'oggetto ha anche `updated_by` (chi l'ha cambiato per ultimo) e `created_by` (chi l'ha
creato), con l'id dell'account: in modalità server l'utente che ha fatto la modifica; nell'app
collegata a un server l'account del collegamento (le modifiche fatte lì le firma lui); nell'app
non collegata niente. Anche la cronologia (`by` delle revisioni, autori dei blocchi) e i
commenti (`autore`, `deciso_da`) usano lo stesso id. `created_by` conta per i permessi: chi ha
creato un documento ne è autore insieme al proprietario dello spazio, e ne cambia il testo
direttamente (vedi `docs/revisione.md`). I file senza `created_by` (creati prima, o nell'app
non collegata) hanno come autore solo il proprietario.

### Modifiche allo schema utente

- **Campo eliminato**: i valori restano nei file e vengono ignorati, senza cancellazioni automatiche. Se il campo viene ripristinato, i dati ricompaiono.
- **Tipo con oggetti esistenti**: l'eliminazione è bloccata, oppure il tipo viene archiviato. Gli oggetti non vengono mai cancellati in modo implicito.
- **Riferimenti a oggetti mancanti**: vengono tollerati e mostrati come rotti.

## Categorie e tag

- Un oggetto può avere `"categorie": [id, …]`, le categorie a cui appartiene; l'albero delle
  categorie sta in `categorie.json` nella radice della cartella.
- I tag liberi sono personali e non stanno nell'oggetto: `tag/<id utente>.json`.
- Dettagli in `docs/categorie.md`.
- Date della storia (21 novembre): un campo di genere `story_date` vale `{"calendario", "anno",
  "mese", "giorno", "ora"}`; il campo interno `date_paragrafi` tiene le date dei paragrafi,
  `{"<id del blocco>": <data>}`. I calendari sono oggetti di tipo `calendario`. Dettagli in
  `docs/calendari.md`.

## Formato 3: legami con capi (14 dicembre 2026)

- Un legame può essere `{"id", "da", "a", "attrs"}` con `da` e `a` segnalibri (`docs/segnalibri.md`).
- Un file si scrive in **formato 3** solo se ha almeno un legame con capi; altrimenti resta al 2.
  Tolto l'ultimo legame con capi, il file torna al 2.
- `CURRENT_FORMAT` resta 2 (lo usa anche `space.json`); `FORMAT_ANCORE = MAX_FORMAT = 3`.
- Un'app più vecchia rifiuta con `FormatTooNew` solo i file di formato 3; gli altri li legge.
  Un file 3 non si riscrive a ogni lettura (`needs_rewrite` guarda `CURRENT_FORMAT`).
- Un `da` o `a` vuoto è rifiutato (`EmptyAnchor`); i capi sono normalizzati in NFC.
- Cache: `relations(src, rel_id, dst, pos, da, a)`.

## Scrittura e cache
- Un file per oggetto, scrittura atomica (file temporaneo e poi rename). La cache viene aggiornata solo dopo la scrittura.
- Ogni file ha un campo `format`; le migrazioni vengono applicate al caricamento come catena `vN → vN+1` su `serde_json::Value`.
- In Rust i blocchi sono un `enum` con `#[serde(tag = "type")]`, più una variante di ripiego per i tipi sconosciuti.
- Cache SQLite generica:
  - `objects(id, type, updated, path)`;
  - `field_values(object_id, field_id, value)`;
  - `relations(src, rel_id, dst, pos)`;
  - `refs(src_block, dst, kind)`;
  - FTS5 per la ricerca.
- La cache viene aggiornata in modo incrementale tramite un watcher (`notify`) e un hash del contenuto.

## Domande aperte

- ~~Necessità della firma sul pacchetto standard~~: fatta il 21 novembre per `scrivistorie-server` (chiavi ammesse nel file del server, `docs/schema.md`).
- L'elenco definitivo dei tipi e delle relazioni di sistema.
- Altri tipi di blocco oltre a quelli iniziali (le immagini ci sono).
- ~~Editor~~: Tiptap, in uso dalla fase 5 (vedi «Editor» sopra).
