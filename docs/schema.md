# Schema a tre livelli (*fase 6, documento di sviluppo*)

Come Scrivistorie descrive i suoi oggetti: quali **tipi** esistono, quali **campi** ha ogni tipo e di che genere sono i loro valori, quali **relazioni** collegano i tipi, con il lato inverso e la cardinalità. Riprende la parte "Schema a tre livelli" di `scrivistorie-formato.md`, la confronta con il codice di oggi e la trasforma in un piano di lavoro.

Documento del 7 novembre 2026, con le decisioni dello stesso giorno (riassunte in fondo). Lo stato del lavoro è in "Stato".

## Da dove partiamo

Oggi lo schema non esiste: tutto è libero, e qualche regola è scritta nel codice.

| Cosa | Oggi | Dove |
| --- | --- | --- |
| Tipi | una stringa qualsiasi nel campo `type`; nove proposti nel dialogo "Nuovo oggetto", gli altri con "Altro…" | `PRESET_TYPES` in `cs-web/src/ui.rs` |
| Campo del titolo | `nome` per personaggio e luogo, `titolo` per il resto; in lettura il primo tra `titolo`, `nome`, `title` | `title_field()`, `TITLE_FIELDS` |
| Campi | chiavi e valori liberi, modificati come testo | `fields` dell'oggetto, `Op::SetField` |
| Relazioni | nomi liberi, con suggerimenti per tipo (`personaggi`, `luogo`, `famiglia`…); scritte solo dal lato che parte, l'altro lato le vede in "Collegato da" | `rel`, `relation_suggestions()` |
| Albero | relazione speciale `figli`, ordinata, tenuta dal genitore | `REL_CHILDREN` |
| Campi usati dal codice | `alias`, `autore` (esportazione), i campi dei commenti (`blocco`, `oggetto`, `da`, `a`, `citazione`, `stato`, `autore`, `in_risposta_a`) | `cs-model`, `cs-export` |
| Cache | `field_values(object, field, value)` come testo, `relations(src, rel, dst, pos)` con indice inverso | `cs-index` |

Nei dati dell'utente ci sono già tipi e campi liberi, per esempio i campi arrivati dalle intestazioni YAML dell'importazione. Lo schema deve accoglierli senza riscrivere i file.

## Obiettivi

1. **Tipi dichiarati**, ciascuno con:
   - un nome da mostrare e il campo che fa da titolo;
   - se ha un corpo;
   - i tipi proposti per i figli;
   - i campi, in un ordine.
2. **Campi tipizzati**: testo, numero, sì/no, data, scelta da un elenco… Il pannello dei dettagli mostra il controllo adatto e il server rifiuta i valori sbagliati in scrittura.
3. **Relazioni dichiarate**, ciascuna con:
   - nome e nome inverso;
   - tipi di partenza e di arrivo;
   - cardinalità dei due lati;
   - ordine, ed eventualmente simmetria.

   Il lato inverso si vede e si modifica dall'altro oggetto, ma su disco la relazione resta scritta una volta sola.
4. **Tre livelli** (nucleo, standard, utente) con lo stesso formato di definizione.
5. **Nessuna perdita di dati**:
   - i valori che non rispettano lo schema restano nel file;
   - i campi e le relazioni senza definizione restano visibili come "altri campi" e "altre relazioni";
   - nessuna modifica dello schema cancella dati.
6. **I file degli oggetti non cambiano formato**: le chiavi già in uso diventano chiavi dello schema.

## I tre livelli

| | Nucleo | Standard | Utente |
| --- | --- | --- | --- |
| Dove vive | nel programma (`crates/cs-schema/nucleo.json`, `include_str!`) | `<dati>/schema/standard/pacchetto.json` | `<dati>/schema/users/<id utente>/` |
| Chi lo cambia | lo sviluppatore, con una nuova versione | gli admin, senza ricompilare | l'utente, dall'interfaccia |
| Cosa contiene | ciò su cui il codice costruisce funzioni: titolo, alias, autore, albero, commenti, personaggi e luoghi delle scene | tipi, campi e relazioni comuni a tutti | estensioni personali: tipi nuovi, campi e relazioni anche sui tipi degli altri livelli |
| Identità | `id` UUIDv7 fisso + chiave leggibile e riservata (`scena`, `titolo`, `personaggi`) | `id` UUIDv7, che fa anche da chiave | `id` UUIDv7 + chiave leggibile, ricavata dal nome alla creazione e mai cambiata |
| Evoluzione | con le versioni del programma; se serve, una migrazione del formato degli oggetti | numero di versione del pacchetto, solo aggiunte | solo aggiunte; i dati vecchi si leggono comunque |

**Schema effettivo di uno spazio** = nucleo + pacchetto standard + schema utente del **proprietario dello spazio**. Uno spazio condiviso mostra a tutti i membri lo schema di chi l'ha creato (fatto nella fase 8, vedi `docs/utenti.md`): `space.json` ha il campo `owner`; in modalità locale è l'utente locale (uuid nil). Ognuno modifica dal menu "Tipi e campi…" solo il proprio schema.

### Identità: `id` e `key` (*deciso*)

Ogni definizione (un tipo, un campo, un'opzione di una scelta, una relazione) è un oggetto con due identificatori:

- **`id`**: un UUIDv7, assegnato alla creazione e mai cambiato. È l'identità della definizione:
  - dà il nome al suo file (`types/<id>.json`), come per gli oggetti, i cui file hanno solo l'id nel nome;
  - lega le versioni di una definizione e, in futuro, le sue copie sincronizzate;
  - distingue due definizioni nate con la stessa chiave, per esempio due utenti che creano ciascuno un campo `motto`.
- **`key`**: la chiave leggibile che sta nei file degli oggetti (`"type": "fazione"`, `"fields": {"motto": …}`, `"rel": {"membri": …}`). Si ricava dal nome alla creazione e poi resta fissa, anche se il nome cambia. Anche le definizioni si citano tra loro per chiave: i tipi di partenza e di arrivo di una relazione, il campo del titolo, i figli proposti.

Regole per livello:

- **Nucleo**: chiavi scelte da noi e riservate; anche gli `id` sono fissi, scritti in `nucleo.json`.
- **Standard**: la chiave è l'`id` stesso. I pacchetti arrivano dopo che gli schemi degli utenti esistono già, e un UUID non si scontra con niente.
- **Utente**, regole di formazione della chiave dal nome:
  - minuscole;
  - le lettere accentate perdono l'accento;
  - spazi e punteggiatura diventano `_`;
  - restano solo `a-z`, `0-9` e `_`, e il primo carattere è una lettera;
  - al massimo 40 caratteri;
  - per esempio `Data di nascita` → `data_di_nascita`, `Città` → `citta`.

  Le chiavi dei campi sono uniche dentro il tipo, quelle di tipi e relazioni in tutto lo schema effettivo. Se la chiave c'è già si aggiunge un numero (`motto_2`). Le chiavi del nucleo sono vietate.
- **Adozione delle chiavi esistenti**: un campo libero già presente nei file (per esempio `stato` dall'importazione) diventa un campo dello schema con la stessa chiave e un `id` nuovo, senza riscrivere nessun file. Lo stesso vale per i tipi liberi (`"type": "fazione"`) e per le relazioni libere (`"rel": {"famiglia": …}`).
- **Chiavi riservate per il futuro**: una versione futura del nucleo potrebbe voler usare una chiave che un utente ha già. Per ridurre il rischio, il nucleo riserva fin d'ora un elenco di chiavi probabili (`data`, `timeline`, `evento`, `capitolo_scena`…). Un'aggiunta al nucleo che si scontra con una chiave dell'utente sarà comunque una migrazione esplicita, con conferma.

## Formato delle definizioni

Lo stesso per i tre livelli. Il campo `format` è la versione del formato dello schema, distinta da quella degli oggetti.

### Tipo

```json
{
  "format": 1,
  "id": "01a1b7c0-0000-7000-8000-000000000009",
  "key": "personaggio",
  "label": "Personaggio",
  "plural": "Personaggi",
  "body": true,
  "title_field": "nome",
  "children": ["appunto"],
  "fields": [
    { "id": "01a1b7c0-…", "key": "nome", "label": "Nome", "kind": "text" },
    { "id": "01a1b7c0-…", "key": "alias", "label": "Alias", "kind": "aliases" },
    { "id": "01a1b8f2-…", "key": "data_di_nascita", "label": "Data di nascita", "kind": "date" },
    { "id": "01a1b8f3-…", "key": "ruolo", "label": "Ruolo", "kind": "select",
      "options": [ { "id": "01a1b8f4-…", "key": "protagonista", "label": "Protagonista" },
                   { "id": "01a1b8f5-…", "key": "comprimario", "label": "Comprimario" },
                   { "id": "01a1b8f6-…", "key": "comparsa", "label": "Comparsa" } ] }
  ]
}
```

| Proprietà | Significato |
| --- | --- |
| `id`, `key` | identità e chiave (vedi sopra) |
| `label`, `plural` | nome singolare e plurale (per la vista Tipi) |
| `body` | se gli oggetti di questo tipo hanno un testo. Gli oggetti con un corpo lo tengono anche se il tipo dice di no: diventa solo nascosto |
| `title_field` | il campo che fa da titolo nell'albero, nelle schede e nei riferimenti |
| `children` | tipi proposti quando si crea un figlio (`+` sulla riga). È una proposta, non un vincolo (*deciso*): l'albero accetta qualsiasi tipo. I tipi di arrivo delle relazioni strutturali del tipo (vedi sotto) si aggiungono da soli a questo elenco |
| `fields` | i campi, nell'ordine in cui si mostrano |
| `deprecated` | tipo archiviato: non si propone più per oggetti nuovi, ma quelli esistenti restano |
| `hidden` | tipo di sistema che non si crea a mano (`commento`) |

### Estensione di un tipo di un altro livello

Un livello può aggiungere campi a un tipo di un livello sotto: lo standard al nucleo, l'utente al nucleo e allo standard. Il file ha `extends` al posto delle proprietà del tipo:

```json
{ "format": 1, "extends": "scena",
  "fields": [ { "key": "meteo", "label": "Meteo", "kind": "text" } ] }
```

I campi aggiunti vengono dopo quelli del livello di sotto. Un'estensione non cambia il nome del tipo, il titolo, il corpo né i campi esistenti. **Eccezione:** lo standard può cambiare le etichette del nucleo, per tradurre o rinominare.

### Generi di campo (*deciso*)

Proposta per la prima versione. Ogni genere ha:
- una forma nel file, che il server scrive sempre uguale;
- regole di validazione in scrittura;
- un controllo nel pannello dei dettagli;
- un modo di essere ordinato, cercato, esportato e convertito all'importazione.

Proprietà comuni a tutti i campi:
- `help`: suggerimento sotto il controllo;
- `deprecated`: campo archiviato, nascosto se vuoto e sempre visibile se ha un valore;
- `default`: valore proposto alla creazione di un oggetto, mai scritto da solo negli oggetti esistenti.

**Non c'è `required`**: un oggetto incompleto è normale mentre si scrive.

Regole comuni a tutti i generi:
- **Valore vuoto = campo assente**: svuotare un campo lo toglie dal file, come oggi. Così "non compilato" e "vuoto" sono la stessa cosa e il file resta pulito.
- **Testo normalizzato**: NFC, come il resto, e senza spazi all'inizio e alla fine.
- **Ricerca**: ogni valore entra nella ricerca come testo, con l'etichetta delle opzioni invece della chiave.
- **Valore non valido già nel file**: si mostra com'è, segnato, e si corregge con il controllo normale. Il server non lo riscrive finché l'utente non lo cambia.

| `kind` | Nel file | Esempio |
| --- | --- | --- |
| `text` | stringa su una riga | `"nome": "Anna Rossi"` |
| `long_text` | stringa con a capo | `"descrizione": "Alta, capelli scuri.\nParla poco."` |
| `number` | numero JSON | `"eta": 34`, `"altezza": 1.72` |
| `boolean` | `true` | `"morto": true` |
| `date` | `"AAAA-MM-GG"`, `"AAAA-MM"` o `"AAAA"` | `"nascita": "1952-03"` |
| `select` | chiave dell'opzione | `"ruolo": "protagonista"` |
| `multi_select` | elenco di chiavi | `"generi": ["giallo", "storico"]` |
| `tags` | elenco di stringhe | `"temi": ["perdono", "montagna"]` |
| `url` | stringa | `"fonte": "https://…"` |
| `image` | `src` di un'immagine dello spazio | `"ritratto": "media/3f9a…e2.jpg"` |
| `aliases` | come oggi | solo per il campo `alias` del nucleo |

**`text`**: una riga.
- **Scrittura**: gli a capo diventano spazi.
- **Controllo**: casella di testo.
- **Esportazione e importazione**: il testo così com'è; all'importazione, qualunque valore scalare diventa testo.

**`long_text`**: testo semplice su più righe (una descrizione, una nota).
- **Senza formattazione**: niente grassetto né riferimenti. Il testo formattato sta nel corpo dell'oggetto, che ha già editor, riferimenti e commenti.
- **Controllo**: area di testo che cresce con il contenuto.
- **Esportazione**: le righe vuote separano i paragrafi.

**`number`**, con le opzioni:
- `decimals`: 0 per un intero, al massimo 6;
- `unit`: da mostrare, per esempio "anni" o "km";
- `min` e `max`: facoltativi.

Come funziona:
- **Scrittura**: il valore deve essere un numero finito; si arrotonda ai decimali ammessi; fuori da `min`/`max` si rifiuta.
- **Controllo**: accetta la virgola ("1,72"), mostra il punto delle migliaia ("12.500") e l'unità.
- **Ordinamento** per valore (colonna `num` nella cache).
- **Importazione**: `34`, `"34"` e `"1,72"` si convertono; il resto resta testo.

**`boolean`**: sì oppure niente.
- **Nel file**: c'è solo `true`; togliere la spunta toglie il campo. "No" e "non compilato" sono la stessa cosa: per una domanda a tre risposte serve un `select` (sì, no, non si sa).
- **Controllo**: una casella.
- **Esportazione**: "sì".
- **Importazione**: `true`, `sì`, `si`, `yes`, `1` → sì; `false`, `no`, `0` → campo assente.

**`date`**: una data del calendario reale, anche incompleta. Le date incerte sono frequenti nelle biografie e nelle ricerche: "nata nel 1952", "marzo 1944".
- **Scrittura**:
  - `AAAA-MM-GG` dev'essere una data vera (il 30 febbraio si rifiuta);
  - anni da 1 a 9999;
  - niente ore.
- **Controllo**: tre caselle (giorno, mese, anno), con giorno e mese facoltativi, e un calendario da cui scegliere.
- **Visualizzazione all'italiana**: "3 marzo 1952", "marzo 1952", "1952".
- **Ordinamento**: in ordine di data (colonna `date` nella cache: il testo ISO si ordina già bene; "1952" viene prima di "1952-03").
- **Importazione**: date YAML; `03/03/1952` letto come giorno/mese/anno; date con ore tenute solo nella parte della data.
- **Escluse**: anni negativi e calendari inventati: per quelli c'è il genere `story_date` (sotto).

**`story_date`** (aggiunto il 21 novembre 2026): una data nel calendario inventato della storia, la base della linea del tempo. Tutto in `docs/calendari.md`.
- **Nel file**: `{"calendario": "<id dell'elemento calendario>", "anno": 1311, "mese": 2, "giorno": 3, "ora": 18}`; mese, giorno e ora facoltativi (il giorno vuole il mese, l'ora il giorno). Senza `calendario` (date scritte prima del 22 novembre), il calendario fondamentale più vicino all'elemento: i calendari valgono per il progetto (o romanzo…) in cui stanno.
- **«Quando»** (`quando`): la data dell'elemento intero, in tutti i tipi del nucleo tranne commenti e calendari; per i tipi dell'utente il pannello lo offre anche se non lo dichiarano.
- **Controllo**: una casella dove si scrive come si legge («3 Brumaio 312 della Seconda Era, ore 18») e, se lo spazio ha più calendari, il calendario.
- **Ordinamento**: sull'asse del suo calendario fondamentale (per famiglia di calendari).
- **Esportazione**: com'è scritta, con i nomi del calendario.

**`select`**: una scelta da un elenco.
- **Opzioni**: ognuna ha `id`, `key` (leggibile, ricavata dall'etichetta come le altre chiavi), `label` e un `color` facoltativo. Rinominare un'opzione ne cambia solo l'etichetta; un'opzione archiviata resta nei file ma non si propone più.
- **Scrittura**: la chiave di un'opzione non archiviata.
- **Controllo**: menu, con "Aggiungi un'opzione…" per lo schema dell'utente.
- **Ordinamento**: nell'ordine delle opzioni, non in ordine alfabetico, così "Prima stesura, Revisione, Finito" restano in quest'ordine. Nella vista Tipi si potrà raggruppare per opzione.
- **Esportazione**: l'etichetta.
- **Importazione**:
  - un valore corrisponde a un'opzione se coincide con la sua etichetta o con la sua chiave, senza badare a maiuscole e accenti;
  - creando un campo nuovo dall'importazione, i valori diversi diventano le opzioni, fino a 30; oltre, il campo si propone come `tags`.

**`multi_select`**: più scelte dallo stesso elenco.
- **Nel file**: un elenco di chiavi senza ripetizioni, scritte nell'ordine delle opzioni.
- **Controllo**: etichette da spuntare.
- **Esportazione**: le etichette separate da virgole.

**`tags`**: etichette libere (temi, parole chiave), senza un elenco fisso. È la differenza con `multi_select`.
- **Scrittura**: senza ripetizioni (contando uguali maiuscole e minuscole), nell'ordine dato.
- **Controllo**: etichette con suggerimenti presi dai valori già usati nello spazio.
- **Importazione**: un elenco YAML, oppure un testo con virgole.

**`url`**: un indirizzo.
- **Scrittura**: `http://`, `https://` o `mailto:`, con un dominio; un indirizzo senza schema prende `https://`.
- **Controllo**: casella di testo con un pulsante per aprire il link.
- **Esportazione**: un collegamento vero, dove il formato lo consente.

**`image`**: un'immagine dello spazio (copertina, ritratto, mappa).
- **Scrittura**: un `src` della cartella `media/` dello stesso spazio.
- **Controllo**: anteprima, con Scegli, Sostituisci e Togli; il caricamento è quello delle immagini nel testo.
- **Il file è "usato"**: le immagini dei campi contano per la pulizia (`media_refs` le deve leggere) e si copiano con l'oggetto nel cestino.
- **Esportazione**: il campo `copertina` del libro diventa la copertina dell'EPUB e la prima pagina del PDF; quello di un capitolo o di un racconto (17 dicembre 2026) sta prima del suo titolo (`docs/esportazione.md`); le altre immagini non si esportano.

**`aliases`**: solo per il campo `alias` del nucleo, con il comportamento di oggi (testo separato da virgole o elenco; il menu `[[` li usa).

**Allargamenti ammessi** quando il genere di un campo cambia, perché non perdono dati:

| Da | A | Effetto |
| --- | --- | --- |
| `text` | `long_text` | nessuno |
| `select` | `multi_select` | un valore si legge come elenco di uno |
| `number` con `decimals` *n* | `number` con più decimali | nessuno |
| `boolean` | `select` | ci vuole un'opzione per `true`; i file non cambiano finché non si riscrivono |

Tutto il resto (per esempio da testo a numero) si fa con un campo nuovo e la copia dei valori convertibili, dopo una conferma.

**Esclusi dalla prima versione, e perché**:
- date della storia: servono i calendari, sono la base della timeline;
- durata, valuta, colore, email: rari in un'app di scrittura, e coperti da `number`, `text` e `url`;
- campi calcolati: chiedono un linguaggio di formule;
- testo formattato in un campo: c'è già il corpo;
- un campo che punta a un altro oggetto: è il lavoro delle relazioni.

### Relazione

```json
{
  "format": 1,
  "id": "01a1b7c0-0000-7000-8000-000000000101",
  "key": "personaggi",
  "label": "Personaggi",
  "inverse_label": "Appare in",
  "from": ["scena", "capitolo", "racconto"],
  "to": ["personaggio"],
  "cardinality": "many",
  "inverse_cardinality": "many",
  "ordered": true
}
```

| Proprietà | Significato |
| --- | --- |
| `id`, `key` | identità; la chiave è quella in `rel` del file del proprietario |
| `structural` | relazione dell'albero: i collegamenti sono quelli di `figli` (vedi "Relazioni strutturali") |
| `label`, `inverse_label` | come si chiama vista dal proprietario e vista dall'altro lato |
| `from`, `to` | tipi ammessi ai due capi; un elenco vuoto vuol dire qualsiasi tipo |
| `cardinality` | quanti oggetti può collegare il proprietario: `one` o `many` |
| `inverse_cardinality` | da quanti proprietari può essere collegato un oggetto: `one` o `many`. Dettagli in "Cardinalità" |
| `ordered` | l'ordine dei collegamenti del proprietario conta e si può cambiare trascinando |
| `symmetric` | la relazione è uguale nei due versi (`amici`, `coniuge`): un solo nome, e i due lati mostrano gli stessi collegamenti |
| `attributes` | campi della relazione stessa, per ogni collegamento (`ruolo` della scena → personaggio: protagonista, comparsa). Nel file: `{"id": …, "attrs": {…}}`. Nell'interfaccia dal 21 novembre (vedi "Stato") |
| `deprecated` | non si propone più; i collegamenti esistenti restano visibili |

**Proprietario.** È sempre il lato `from`: la relazione si scrive nel file di quell'oggetto, anche quando la si crea dall'altro lato. È già la regola di "Bidirezionalità" nel formato. Per una relazione simmetrica il proprietario è l'oggetto da cui si crea il collegamento; la cache unisce i due versi.

### Relazioni strutturali: l'albero con un nome

Le relazioni come `libro_capitolo` o `libro_racconto` descrivono la struttura dell'opera, cioè chi contiene chi. Sono dichiarate nello schema come tutte le altre (nome, nome inverso, tipi ai due capi), con `"structural": true`. I loro collegamenti però **sono quelli dell'albero**: stanno una volta sola nell'elenco `figli` del genitore, come oggi, e non anche in `rel`.

```json
{ "format": 1, "id": "01a1b7c0-0000-7000-8000-000000000201", "key": "libro_capitolo",
  "label": "Capitoli", "inverse_label": "Libro",
  "from": ["libro"], "to": ["capitolo"], "structural": true }
```

- **Un collegamento strutturale** è un figlio dell'albero il cui genitore è di un tipo `from` e che è a sua volta di un tipo `to`. Un capitolo dentro un libro è un collegamento `libro_capitolo`.
- **Cardinalità e ordine** non si dichiarano, li dà l'albero: un genitore ha molti figli, in ordine; un figlio ha un solo genitore.
- **Nel pannello del libro** c'è la sezione "Capitoli" con i capitoli in ordine. **Aggiungi** crea un capitolo nuovo dentro il libro, oppure ne sposta uno che c'è già (che lascia il genitore di prima, come trascinandolo nell'albero). Nel pannello del capitolo c'è "Libro: …".
- **I figli proposti** di un tipo comprendono da soli i tipi `to` delle sue relazioni strutturali.
- **Nessun vincolo**: si può comunque mettere un capitolo dentro un progetto o un appunto dentro un luogo. Un figlio che non corrisponde a nessuna relazione strutturale si vede solo nell'albero.
- **Perché non due copie**: la stessa informazione scritta in `figli` e in `rel` potrebbe divergere, con un capitolo che risulta in un libro nell'albero e in un altro nelle relazioni. È il problema di SiYuan che il formato evita fin dall'inizio.

Le altre relazioni dello schema sono *trasversali*: una scena con i suoi personaggi, un personaggio con gli oggetti che possiede. Stanno in `rel`.

## Il nucleo (*deciso*)

Tipi:

| Tipo | Titolo | Corpo | Campi del nucleo | Figli proposti (oltre alle relazioni strutturali) |
| --- | --- | --- | --- | --- |
| `appunto` | `titolo` | sì | `titolo`, `alias`, `autore` | appunto |
| `progetto` | `titolo` | sì | `titolo`, `alias`, `autore` | appunto |
| `libro` | `titolo` | sì | `titolo`, `alias`, `autore`, `sottotitolo`, `copertina` (immagine) | appunto |
| `capitolo` | `titolo` | sì | `titolo`, `alias`, `autore`, `copertina` (immagine) | appunto |
| `scena` | `titolo` | sì | `titolo`, `alias`, `autore` | appunto |
| `racconto` | `titolo` | sì | `titolo`, `alias`, `autore`, `copertina` (immagine) | appunto |
| `articolo` | `titolo` | sì | `titolo`, `alias`, `autore` | appunto |
| `personaggio` | `nome` | sì | `nome`, `alias`, `autore`, `ritratto` (immagine) | appunto |
| `luogo` | `nome` | sì | `nome`, `alias`, `autore`, `mappa` (immagine) | appunto |
| `oggetto` | `nome` | sì | `nome`, `alias`, `autore`, `immagine` | appunto |
| `commento` | — | sì | quelli di oggi (`blocco`, `oggetto`, `da`, `a`, `citazione`, `stato`, `autore`, `in_risposta_a`), nascosto | — |

**Autori (17 dicembre 2026).** Tutti i tipi del nucleo hanno il campo `autore`, che è un **elenco** di nomi (genere `tags`): nel pannello si scrive «Anna Rossi, Bruno Bianchi», nel file è `["Anna Rossi", "Bruno Bianchi"]`. In `libro`, `racconto` e `articolo` era un testo: un testo già scritto resta valido e si legge come elenco di uno (diviso dalle virgole, quindi «Rossi, Anna» diventerebbe due nomi: si scrive «Anna Rossi»). Il commento tiene il suo `autore`, che è chi l'ha scritto (un id di persona, nascosto). Il calendario ha anche lui `autore`. Nell'esportazione: `docs/esportazione.md`, «Più autori».

`oggetto` è un oggetto importante che ricorre nella storia: un anello, una lettera, un'arma.

**Il nome "oggetto" nell'interfaccia.** Oggi "oggetto" è anche la parola generica per qualsiasi elemento ("Nuovo oggetto…", "Sposta l'oggetto nel cestino"). Perché non si confondano (*deciso*):
- il tipo si mostra come **"Oggetto"** ma con la sua icona;
- la parola generica nell'interfaccia diventa **"elemento"** ("Nuovo elemento…", "Sposta nel cestino");
- nel codice e nei documenti tecnici "oggetto" resta il termine generico, e la chiave del tipo è `oggetto`, che non si confonde con le chiavi dei campi.

Relazioni strutturali (sull'albero):

| Chiave | Da → a | Nome / inverso |
| --- | --- | --- |
| `progetto_libro` | progetto → libro | Libri / Progetto |
| `progetto_racconto` | progetto → racconto | Racconti / Progetto |
| `progetto_articolo` | progetto → articolo | Articoli / Progetto |
| `libro_capitolo` | libro → capitolo | Capitoli / Libro |
| `libro_racconto` | libro → racconto | Racconti / Libro (un'antologia) |
| `capitolo_scena` | capitolo → scena | Scene / Capitolo |
| `racconto_scena` | racconto → scena | Scene / Racconto |
| `luogo_luogo` | luogo → luogo | Luoghi interni / Si trova in |

Relazioni trasversali (in `rel`). Le chiavi descrivono il significato e non i tipi, perché una stessa relazione parte da più tipi; `personaggi` e `luogo` sono le chiavi già suggerite oggi, quindi i collegamenti esistenti diventano subito dichiarati (`luogo` resta al singolare per questo, anche se ora ammette più luoghi). Tutte e cinque sono molti a molti:

| Chiave | Da → a | Nome / inverso | Cardinalità (proprietario / inverso) | Ordinata |
| --- | --- | --- | --- | --- |
| `personaggi` | scena, capitolo, racconto → personaggio | Personaggi / Appare in | molti / molti | sì |
| `luogo` | scena, capitolo, racconto → luogo | Luoghi / Ambientato qui | molti / molti (un capitolo con scene in luoghi diversi) | sì |
| `oggetti` | scena, capitolo, racconto → oggetto | Oggetti / Compare in | molti / molti | sì |
| `possiede` | personaggio → oggetto | Possiede / Appartiene a | molti / molti (la macchina di Anna e Mario) | — |
| `collegamento` | qualsiasi ↔ qualsiasi, simmetrica | Collegamenti / Collegamenti | molti / molti | — |

Un oggetto con un tipo che lo schema non conosce, per esempio scritto a mano o da una versione più recente, si apre normalmente. Si mostra con la chiave come nome, i campi come "altri campi" e il pannello propone **Aggiungi questo tipo al mio schema**.

## Dove stanno i file dello schema

```text
<dati>/
  schema/
    standard/
      pacchetto.json              # tutto il livello standard in un file, con "version"
      pacchetto.precedente.json   # l'ultimo pacchetto valido, se il nuovo viene rifiutato
    users/
      <id utente>/                # in locale l'utente è 00000000-0000-0000-0000-000000000000
        types/<id>.json           # tipi nuovi ed estensioni (extends)
        relations/<id>.json
  spaces/…
```

- **Un file per tipo o relazione** nello schema utente: due modifiche a cose diverse non si toccano mai, e la sincronizzazione futura non ha conflitti da unire.
- **Il pacchetto standard è un file solo**: si sostituisce intero e in modo atomico, con il suo numero di versione.
- **Scrittura atomica** come per gli oggetti; il watcher segue anche la cartella `schema/`. Una modifica fatta a mano si carica da sola e manda l'evento `schema_changed`.
- **I file dello schema sono la fonte di verità**, come gli oggetti: lo schema effettivo si ricostruisce in memoria all'avvio e a ogni cambiamento. È piccolo, quindi non serve una tabella nella cache.

## Caricamento e regole

### Unione dei livelli

1. Si parte dal nucleo, che è sempre valido (lo garantiscono i test).
2. Si applica il pacchetto standard e si controlla il **contratto**: i tipi, i campi e le relazioni del nucleo devono esserci ancora, con lo stesso genere. Se il pacchetto toglie qualcosa del nucleo, ne cambia il genere o usa una chiave riservata, si rifiuta tutto il pacchetto, si usa `pacchetto.precedente.json` e il problema si mostra all'admin.
3. Si applica lo schema dell'utente. Un file sbagliato (JSON non valido, chiave riservata, estensione di un tipo che non c'è) si salta **da solo**, con un avviso nell'interfaccia, e non blocca il resto.

### Solo aggiunte

Per tutti i livelli, come già deciso:
- si possono aggiungere tipi, campi, opzioni e relazioni;
- si possono cambiare etichette, aiuti, ordine dei campi, figli proposti;
- **non** si cancella niente: tipi, campi, opzioni e relazioni si *archiviano* (`deprecated`). I dati restano nei file e ricompaiono se l'archiviazione si annulla;
- il genere di un campo non cambia, tranne gli allargamenti che non perdono niente:
  - `text` → `long_text`;
  - `select` → `multi_select`: un valore singolo si legge come elenco di uno;
  - `number` con meno decimali → `number` con più decimali.

  Per altri cambi si crea un campo nuovo. L'interfaccia può offrire di copiare i valori convertibili, scrivendo i file dopo una conferma.

### Validazione

- **In lettura è tollerante.** Un valore che non rispetta il genere del suo campo (un testo in un campo numero, una data scritta male, un'opzione che non esiste) resta nel file. Nel pannello appare com'è, segnato come *valore non valido*, e si corregge a mano. Le relazioni che superano la cardinalità o collegano tipi non ammessi si mostrano tutte, con un avviso.
- **In scrittura è rigorosa per ciò che lo schema conosce.**
  - `Op::SetField` su un campo dichiarato controlla il genere e, per `select`, che l'opzione esista; un valore sbagliato risponde 400 con un messaggio leggibile.
  - `Op::AddRelation` su una relazione dichiarata controlla i tipi dei due capi e la cardinalità (vedi "Cardinalità").
- **Campi e relazioni liberi restano possibili** (*deciso*): l'importazione porta chiavi che lo schema non conosce, e anche scrivere un campo a mano deve funzionare. Si vedono in fondo, con **Aggiungi al tipo…** per adottarli nello schema.
- **File dello schema scritti dall'app** (14 dicembre 2026, F11 della revisione EN): ogni file (tipo, estensione, relazione) si scrive con `cs_store::atomic_write` (temporaneo, `fsync`, rinomina, `fsync` della cartella), con il blocco dello scrittore; poi si ricarica lo schema e, se lo schema rifiuta proprio quel file, si rimette quello di prima (anche lui con `atomic_write`) o si toglie quello nuovo: il file rifiutato non resta. Se rimetterlo non riesce, l'errore lo dice (`core-schema-non-ripristinato`), invece di tacere. Una scrittura che non riesce non lascia temporanei. Prova: `cs-core` `schema_non_valido_non_resta_su_disco`.
- **Le relazioni collegano oggetti dello stesso spazio** (*deciso*): i permessi sono per spazio, e un collegamento verso un altro spazio mostrerebbe il titolo di un oggetto a chi non può leggerlo. Oggi il codice non lo impedisce: va aggiunto il controllo.

### Cardinalità (*deciso*)

Le relazioni trasversali del nucleo sono tutte molti a molti: un capitolo o una scena possono avere più personaggi, luoghi e oggetti, ciascuno può tornare in quante scene si vuole, e un oggetto può avere più proprietari. Le regole qui sotto servono quindi alle relazioni che l'utente definirà (`madre`, `coniuge`, `comanda`…).

Ogni relazione trasversale dichiara due limiti:
- **`cardinality`**, dal lato del proprietario: quanti oggetti può collegare ciascun proprietario;
- **`inverse_cardinality`**, dal lato inverso: da quanti proprietari può essere collegato ciascun oggetto di arrivo.

| Proprietario / inverso | Esempio | Significato |
| --- | --- | --- |
| molti / molti | `personaggi` | una scena ha molti personaggi; un personaggio appare in molte scene |
| uno / molti | `madre` (di un utente) | un personaggio ha una sola madre; una madre ha molti figli |
| molti / molti | `possiede` | un personaggio possiede molti oggetti; un oggetto può appartenere a più persone (la macchina di Anna e Mario) |
| molti / uno | `comanda` (di un utente) | un capitano comanda molti soldati; ogni soldato ha un solo comandante |
| uno / uno | `coniuge` (simmetrica, di un utente) | una persona ha un solo coniuge, e viceversa |

Il problema nasce quando un collegamento nuovo supererebbe un limite. Per rispettarlo bisogna togliere un collegamento vecchio, e il collegamento vecchio sta scritto nel file del suo proprietario. La regola proposta dipende da **quale file cambia**:

> **Se l'unico file che cambia è quello dell'elemento che si sta modificando, il vecchio collegamento si sostituisce senza domande (e si può annullare). Se cambia anche il file di un altro elemento, si chiede conferma dicendo quale e come cambia.**

I casi, con relazioni che un utente potrebbe definire:

**A. Lato del proprietario pieno, dal proprietario.** La madre di Anna è Lucia; nel pannello di Anna si sceglie come madre Rosa.
- Cambia solo il file di Anna, che è l'elemento aperto: Lucia viene sostituita da Rosa.
- Nel pannello una relazione `one` non è un elenco con "Aggiungi" ma un posto solo con **Cambia** e **Togli**, quindi la sostituzione è ciò che l'utente vede fare. Annulla la riporta indietro.
- Server: `SetRelation` con un elemento solo, oppure `AddRelation` che sostituisce.

**B. Lato del proprietario pieno, dall'altro lato.** Nel pannello di Rosa, sotto "Figli", si aggiunge Anna, che ha già come madre Lucia.
- Il collegamento si scrive nel file di Anna, e Lucia va tolta da lì. Cambia un elemento diverso da quello aperto.
- Si chiede: «La madre di Anna è Lucia. Sostituirla con Rosa?», con **Sostituisci** e **Annulla**.
- Server: senza conferma risponde 409 con i dati del conflitto (`{"conflict": "cardinality", "owner": Anna, "current": Lucia}`); il client mostra la domanda e ripete con `"replace": true`.

**C. Lato inverso pieno.** Con una relazione `comanda` (molti / uno), il soldato Luca è comandato da Marco; nel pannello di Giulia si aggiunge Luca a "Comanda".
- Per rispettare "un solo comandante" bisogna togliere Luca dal file di Marco, un elemento diverso da Giulia.
- Si chiede: «Luca è comandato da Marco. Passarlo a Giulia?».
- Con la conferma il server fa due scritture: prima aggiunge il collegamento nel file di Giulia, poi lo toglie da quello di Marco. Se qualcosa si interrompe in mezzo, Luca risulta comandato da entrambi (un eccesso, visibile e segnalato) invece che da nessuno (un collegamento perso).
- Lo stesso succede dal pannello di Luca, dove "Comandato da" è un posto solo con **Cambia**: cambiare da Marco a Giulia è la stessa operazione.

**D. Entrambi i lati `one` (uno / uno).** Anna è sposata con Marco e si vuole sposarla con Paolo, che è sposato con Lucia.
- I collegamenti da togliere possono essere due (Anna–Marco e Paolo–Lucia), in file diversi.
- Una sola domanda li elenca tutti: «Anna non sarà più collegata a Marco, Paolo non sarà più collegato a Lucia».
- Per una relazione simmetrica il collegamento può stare in uno qualsiasi dei due file: si toglie da dove si trova.

**E. Limiti già superati nei file.** Un file modificato a mano, un'importazione, una sincronizzazione futura, o un collegamento creato prima che la relazione fosse dichiarata possono superare un limite: per esempio un personaggio con due madri.
- Si mostrano tutti i collegamenti, con l'avviso «La relazione ammette una sola madre: ce ne sono 2».
- Niente viene tolto da solo. Si può togliere, non aggiungere, finché il limite non è rispettato.

**F. Elementi nel cestino o mancanti.** Non contano per i limiti. Il collegamento verso un elemento nel cestino resta nel file; si mostra come "nel cestino" e torna normale con il ripristino. Se nel frattempo il posto è stato occupato da un altro, al ripristino si ha il caso E.

**G. Scritture contemporanee.** I controlli avvengono sul server, sotto lo stesso blocco che serializza le scritture, con la cache aggiornata dopo ogni scrittura. Due finestre che assegnano insieme un comandante a Luca non possono riuscire entrambe: la seconda riceve il conflitto del caso C.

**H. Cambiare la cardinalità nello schema.** Da `one` a `many` è un allargamento ammesso, e non cambia nessun file. Da `many` a `one` non è ammesso, perché renderebbe sbagliati dei dati che ci sono: si crea una relazione nuova.

**Tipi ai due capi.** Sono un controllo più semplice:
- un collegamento verso un tipo non ammesso si rifiuta in scrittura;
- nella ricerca dell'elemento da collegare si propongono solo i tipi ammessi;
- un collegamento già nel file che non rispetta i tipi (per esempio dopo un cambio di tipo) si mostra con un avviso, come nel caso E.

L'alternativa più semplice sarebbe rifiutare sempre e chiedere di togliere prima il vecchio collegamento a mano. È più prevedibile ma più faticosa: per cambiare la madre di un personaggio servirebbero due azioni.

### Cambio di tipo

Come oggi, campi, relazioni e testo restano. Con lo schema:
- i campi che il tipo nuovo non dichiara diventano "altri campi";
- le relazioni il cui tipo di partenza non è più ammesso restano, con l'avviso.

Il dialogo del cambio di tipo dice prima quanti campi e relazioni resteranno fuori dallo schema.

## Il lato inverso

- **Nella cache c'è già tutto**: `relations(src, rel, dst, pos)` con l'indice `relations_inverse (dst, rel)`. Lo schema aggiunge solo il nome da mostrare e le regole.
- **Nel pannello dell'altro oggetto**, ogni relazione dichiarata che lo ha come arrivo si mostra con il suo `inverse_label` ("Appare in: Scena 3, Scena 7"), come una sezione normale e non più in un generico "Collegato da".
- **Creare un collegamento dal lato inverso** ("Aggiungi" sotto "Appare in" di un personaggio) scrive nel file della scena: il server applica `AddRelation` all'oggetto proprietario. Serve il permesso di modifica sul proprietario, che oggi coincide con lo spazio. Se la cardinalità obbliga a togliere un collegamento in un altro file, si chiede conferma (casi B e C di "Cardinalità").
- **Relazioni strutturali**: il lato inverso è il genitore nell'albero ("Libro: …"); cambiarlo è uno spostamento nell'albero.
- **L'ordine** è quello del proprietario. Dal lato inverso i collegamenti si mostrano nell'ordine dell'albero, per esempio le scene nell'ordine del libro, e non si riordinano.
- **Relazioni simmetriche**: l'unione dei collegamenti scritti nei due versi. Togliere un collegamento lo toglie dal file in cui è scritto, qualunque dei due sia.

### Capi dei legami (14 dicembre 2026)

Un legame può avere due capi: `da`, un segnalibro nel testo del file che tiene il legame, e
`a`, un segnalibro nel testo del target (forma su disco in `docs/segnalibri.md`).

- **Identità**: (target, `da`, `a`). Aggiungere un legame con la stessa identità non fa niente;
  con capi diversi è un altro legame.
- **Cardinalità per legame**: ogni legame conta uno, anche se due vanno allo stesso oggetto con
  segnalibri diversi. Le rimozioni silenziose e le conferme dei casi B e C portano i capi del
  legame da togliere.
- **Relazioni simmetriche**: `da` e `a` sono relativi al file che tiene il legame; dall'altro
  capo si mostrano scambiati, e lo stesso legame scritto nei due file si vede una volta.
- **Lato inverso**: ogni legame in entrata è una voce, con i capi, in ordine di lettura.
- **Albero**: le relazioni strutturali non hanno capi (`core-capi-nell-albero`).
- `Op::AddRelation` e `Op::RemoveRelation` hanno `da` e `a` facoltativi; `link`, `unlink`,
  `set_relation_attr` e `reorder_relation` agiscono solo sul legame senza capi, le versioni
  `*_ends` su quello indicato.
- **Cache**: `relations` ha le colonne `da` e `a`; `CACHE_VERSION` 8, si ricostruisce da sola.
  `Index::incoming(dst, rel)` dà i legami in entrata con i capi.
- **Sincronizzazione**: l'unione a tre vie (`cs_core::unione::merge3`) confronta i legami di
  una relazione per identità (target, `da`, `a`): due legami verso lo stesso oggetto con capi
  diversi restano tutti e due, e togliere uno non tocca l'altro.
- **Forma corta**: un legame scritto in forma lunga senza capi né attributi (`{"id": …}`)
  torna stringa nel salvataggio (`Object::normalize`), così il file resta leggibile alle app
  che vogliono `attrs` nella forma lunga.

## Cache

- `field_values`: oltre al valore come testo (per la ricerca e la vista Tipi), una colonna `num` e una `date` per ordinare e filtrare per numero e per data. La versione della cache aumenta; la cache si ricostruisce da sola.
- `relations(src, rel, dst, pos, da, a)`: la chiave `rel` è la chiave dello schema; `da` e `a` sono i capi del legame (vuoti senza segnalibri), aggiunti il 14 dicembre 2026 con `CACHE_VERSION` 8 (vedi «Capi dei legami»). Più legami fra gli stessi due oggetti sono più righe; i «collegato da» (`backlinks`) le contano una volta per oggetto e relazione.
- Lo schema non entra nella cache. Un cambiamento dello schema non tocca i file degli oggetti; servono solo nuove viste (etichette, ordine), e quindi non c'è niente da reindicizzare. Si ricalcolano solo `num` e `date` dei campi a cui è cambiato il genere, con gli allargamenti ammessi.

## Interfaccia

- **Nuovo oggetto** e **cambio di tipo**: i tipi dello schema effettivo dello spazio, raggruppati per livello (prima nucleo e standard, poi i tipi dell'utente); "Altro…" crea un tipo nuovo nello schema utente invece di una chiave libera.
- **`+` sulla riga dell'albero**: propone per primi i tipi di `children` del genitore.
- **Pannello dei dettagli**:
  1. tipo, poi i campi dichiarati nell'ordine dello schema, ciascuno con il suo controllo;
  2. id e alias come oggi;
  3. **Altri campi**: quelli senza definizione, come testo, con **Aggiungi al tipo…**;
  4. **Relazioni**: una sezione per relazione dichiarata, in uscita e in entrata (con il nome inverso):
     - una relazione `one` ha un posto solo;
     - la ricerca dell'oggetto da collegare propone solo i tipi ammessi;
     - le relazioni ordinate si riordinano trascinando;
  5. **Altre relazioni**: quelle libere, come oggi.
- **Schema** (menu Scrivistorie → "Tipi e campi…"), un dialogo a due colonne: a sinistra i tipi e le relazioni, a destra la definizione scelta.
  - I tipi del nucleo e dello standard hanno un lucchetto: si possono solo estendere con campi propri.
  - I tipi dell'utente si modificano nel nome, nei campi (aggiungi, rinomina, riordina, archivia), nel corpo e nei figli proposti.
  - Per ogni tipo e campo si vede quanti oggetti lo usano.
  - L'archiviazione chiede conferma e dice che i dati restano.
- **Vista Tipi**: nomi e plurali dello schema; per i tipi con campi `select` o `date`, raggruppamento e ordinamento per quel campo (una fase successiva, vedi sotto).
- **Esportazione**: i metadati (frontespizio HTML, EPUB, DOCX) usano le etichette dello schema invece delle chiavi (oggi `data_di_nascita` diventa "data di nascita"), e le etichette delle opzioni. `autore`, `sottotitolo` e `copertina` del nucleo hanno un posto preciso nel frontespizio, invece della ricerca tra `autore`, `autrice` e `author` di oggi.
- **Importazione**: nell'anteprima, per ogni chiave dell'intestazione YAML:
  - si sceglie un campo del tipo di destinazione, oppure "campo libero" (come oggi), oppure "nuovo campo" (lo crea nello schema utente con il genere indovinato dai valori: date, numeri, elenchi);
  - i valori si convertono al genere del campo; quelli non convertibili restano come testo e il resoconto li conta.

## API

| Richiesta | Uso |
| --- | --- |
| `GET /api/schema?space=` | lo schema effettivo dello spazio, già unito, con il livello di ogni elemento e gli avvisi di caricamento |
| `POST /api/schema/types` | crea un tipo nello schema dell'utente (`label`, `body`, `children`, `fields`); la chiave la calcola il server, oppure `adopt` per una chiave già usata nei file |
| `PATCH /api/schema/types/{key}` | etichette, ordine dei campi, figli proposti, `deprecated`; su un tipo di un altro livello crea o aggiorna l'estensione |
| `POST /api/schema/types/{key}/fields` · `PATCH …/fields/{field}` | aggiunge o modifica un campo (solo gli allargamenti ammessi per il genere) |
| `POST /api/schema/relations` · `PATCH /api/schema/relations/{key}` | come sopra per le relazioni |
| `GET /api/schema/usage?space=` | quanti oggetti usano ogni tipo, campo e relazione; quali chiavi libere si trovano nei file (per l'adozione) |
| `PUT /api/schema/standard` | (admin) sostituisce il pacchetto standard; risponde con gli errori del contratto se lo rifiuta |

- Le operazioni sugli oggetti restano quelle di oggi (`SetField`, `AddRelation`, `RemoveRelation`, `SetRelation`), con la validazione descritta sopra.
- La creazione dal lato inverso usa `AddRelation` sull'oggetto proprietario.
- Nuovi permessi: `SchemaEdit`, per lo schema del proprio utente, e `SchemaAdmin`, per il pacchetto standard. In locale l'utente ha entrambi.
- Evento WebSocket `schema_changed`: i client ricaricano lo schema e ridisegnano il pannello dei dettagli.

## Codice

**Crate nuovo, `cs-schema`**. Dipende solo da `cs-model`, ed è usato da `cs-core`, `cs-index`, `cs-server`, `cs-import` e `cs-export`.

```rust
pub enum Level { Core, Standard, User }

pub struct Schema {
    types: IndexMap<String, TypeDef>,
    relations: IndexMap<String, RelationDef>,
    warnings: Vec<SchemaWarning>,
}

pub struct TypeDef {
    pub id: Uuid, pub key: String, pub label: String, pub plural: String, pub level: Level,
    pub body: bool, pub title_field: String, pub children: Vec<String>,
    pub fields: Vec<FieldDef>, pub deprecated: bool, pub hidden: bool,
}

pub struct FieldDef {
    pub id: Uuid, pub key: String, pub label: String, pub kind: FieldKind, pub level: Level,
    pub help: Option<String>, pub default: Option<Value>, pub deprecated: bool,
}

pub enum FieldKind {
    Text, LongText, Number { decimals: Option<u8>, unit: Option<String> }, Boolean, Date,
    Select { options: Vec<OptionDef> }, MultiSelect { options: Vec<OptionDef> },
    Tags, Url, Aliases, Image,
}

pub struct RelationDef {
    pub id: Uuid, pub key: String, pub label: String, pub inverse_label: String, pub level: Level,
    pub structural: bool,
    pub from: Vec<String>, pub to: Vec<String>,
    pub cardinality: Cardinality, pub inverse_cardinality: Cardinality,
    pub ordered: bool, pub symmetric: bool, pub attributes: Vec<FieldDef>, pub deprecated: bool,
}

impl Schema {
    pub fn load(core: &str, standard: Option<&str>, user_files: &[(PathBuf, String)]) -> Schema;
    pub fn check_contract(core: &Schema, standard: &Schema) -> Result<(), Vec<ContractError>>;
    pub fn type_def(&self, key: &str) -> Option<&TypeDef>;
    pub fn relations_from(&self, type_key: &str) -> impl Iterator<Item = &RelationDef>;
    pub fn relations_to(&self, type_key: &str) -> impl Iterator<Item = &RelationDef>;
    pub fn check_value(&self, type_key: &str, field: &str, v: &Value) -> Result<(), ValueError>;
    pub fn new_key(&self, label: &str, scope: KeyScope) -> String;
}
```

- **`cs-core`**:
  - tiene uno `Schema` per proprietario (`RwLock<HashMap<Uuid, Arc<Schema>>>`) e lo ricarica quando il watcher vede cambiare `schema/`;
  - `apply_ops` valida `SetField` e `AddRelation`;
  - nuove funzioni per modificare lo schema dell'utente, con scritture atomiche e l'evento `SchemaChanged`.
- **`cs-model`** non cambia; il formato degli oggetti resta il 2. `TITLE_FIELDS` resta come ripiego per i tipi sconosciuti. `Object::title()` prende un `title_field` facoltativo dallo schema.
- **`cs-server`**: `PRESET_TYPES`, `title_field()`, `type_label()` e `relation_suggestions()` spariscono a favore dello schema. Il template dei dettagli disegna i controlli secondo `FieldKind`.
- **Frontend**: un piccolo modulo `fields.js` per i controlli che htmx da solo non copre (etichette, date parziali, scelta dell'immagine); il dialogo dello schema è un modulo `schema.js`.

## Fasi di lavoro

| Fase | Contenuto | Verifica |
| --- | --- | --- |
| **6.1 Fondamenta** | crate `cs-schema`: formato, lettura, unione, contratto; `nucleo.json` con tipi, campi e relazioni della tabella sopra; sostituzione di `PRESET_TYPES` e delle altre regole scritte nel codice | test di unione, contratto, chiavi riservate e file sbagliati saltati; i test di oggi passano invariati |
| **6.2 Campi tipizzati** | pannello dei dettagli con i controlli per genere, "Altri campi", validazione di `SetField`, colonne `num` e `date` nella cache, immagini dei campi in `media_refs` | test API per ogni genere (valore buono, valore rifiutato, valore vecchio tollerato); test nel browser del pannello |
| **6.3 Relazioni dichiarate** | sezioni per relazione in uscita e in entrata, creazione dal lato inverso, cardinalità, tipi ammessi nella ricerca, riordino, simmetriche, controllo dello stesso spazio | test dei casi A–H di "Cardinalità" (sostituzione, conflitto con conferma, doppia scrittura nell'ordine sicuro, limiti già superati), relazioni strutturali sull'albero, test nel browser dai due lati |
| **6.4 Schema dell'utente** | file in `schema/users/…`, API, dialogo "Tipi e campi…", adozione delle chiavi libere, archiviazione, conteggio degli usi, watcher ed evento | test di aggiunta, rinomina senza toccare i file, archiviazione senza perdita, modifica a mano ricaricata |
| **6.5 Pacchetto standard** | caricamento, versione, contratto, ripiego sul pacchetto precedente, `PUT` per gli admin | test con pacchetti che rompono il contratto; la firma per la modalità server è arrivata il 21 novembre (vedi "Stato") |
| **6.6 Collegamenti con il resto** | etichette nell'esportazione, campi del frontespizio, mappatura dei campi nell'importazione, vista Tipi con nomi e plurali | test di esportazione e importazione con schema |

La 6.1 non cambia niente di visibile, ma toglie le regole sparse nel codice. Dopo la 6.2 e la 6.3 lo schema del nucleo è già utile anche senza schema utente.

## Dopo la fase 6

Tutti fatti il 21 novembre 2026 (dettagli in "Stato", in fondo):

- ~~**Date della storia**: un genere di campo per le date nei mondi inventati (calendari propri, "anno 312 della Seconda Era"), la base della timeline.~~ Calendari, genere `story_date`, date dei paragrafi e linea del tempo: `docs/calendari.md`.
- ~~**Viste per campo**: tabelle per tipo con colonne dei campi, ordinamento e filtri; raggruppamento per opzione nella vista Tipi.~~
- ~~**Attributi delle relazioni nell'interfaccia** (`ruolo` del personaggio in una scena).~~
- ~~**Firma del pacchetto standard**, quando ci sarà la modalità server.~~ Fatta, poi tolta il 3 dicembre 2026 con l'editor del server.

## Decisioni

**Prese il 7 novembre 2026**:
1. **Chiavi dello schema utente leggibili**, ricavate dal nome e poi fisse; ogni definizione ha comunque un `id` UUIDv7, che dà anche il nome al suo file.
2. **Nucleo**:
   - i tipi della tabella, con `oggetto` (un oggetto importante che ricorre nella storia) accanto a personaggio e luogo;
   - le relazioni strutturali `libro_capitolo`, `libro_racconto`… dichiarate sull'albero, senza una seconda copia;
   - le relazioni trasversali `personaggi`, `luogo`, `oggetti`, `possiede`, tutte molti a molti (un capitolo con scene in luoghi diversi, la macchina di Anna e Mario).
3. **Campi e relazioni liberi ammessi**, mostrati a parte e adottabili nello schema.
4. **Relazioni solo tra elementi dello stesso spazio.**
5. **`children` è una proposta, non un vincolo.**
6. **Generi di campo della prima versione**: `text`, `long_text`, `number`, `boolean`, `date`, `select`, `multi_select`, `tags`, `url`, `image` (più `aliases` del nucleo).

7. **Cardinalità**: sostituzione senza domande quando cambia solo il file dell'elemento aperto; conferma quando cambia il file di un altro elemento (vedi "Cardinalità", casi A–H).
8. **Il nome "oggetto"**: il tipo si chiama "Oggetto", e la parola generica nell'interfaccia diventa "elemento".
9. **Le relazioni strutturali sull'albero**: `libro_capitolo` e simili sono dichiarate nello schema, ma i collegamenti sono i `figli` del genitore, non duplicati in `rel`.

## Collegamento predefinito (14 dicembre 2026)

- Il nucleo dichiara la relazione **`collegamento`** (en «Links»): simmetrica, fra elementi di qualsiasi tipo, molti a molti, senza attributi. Nel pannello la sezione «Collegamenti» compare quando l'elemento ha almeno un collegamento; vuota non ha una sua riga, perché «+ Relazione» col nome vuoto fa già un collegamento.
- Il dialogo «Collega…» di un segnalibro la propone per prima e la sceglie all'apertura; nel modulo «+ Relazione» (prima «+ Altra relazione…»; nel dialogo «Nome libero…») il nome può restare vuoto e vale `collegamento` (`Core::link_ends`, anche con soli spazi). Si può sempre scegliere un'altra relazione o scrivere un nome libero.
- `collegamento` è una chiave riservata del nucleo: un file dell'utente con quella chiave è saltato con un avviso. Un pacchetto standard che ha una relazione con quella chiave è rifiutato per intero (regola «tutto o niente»): chi ha uno standard così deve rinominarla (prova: `pacchetto_standard_e_contratto`).

## Stato

**6.1 fatta** (7 novembre 2026):
- crate `cs-schema` con il formato delle definizioni (`def.rs`), le chiavi leggibili (`keys.rs`), l'unione dei livelli e le regole di caricamento (`load.rs`): file dell'utente saltati uno per uno con un avviso, pacchetto standard rifiutato tutto se rompe il contratto, con ripiego sul pacchetto precedente;
- `nucleo.json` con i tipi, i campi, le relazioni strutturali e trasversali di "Il nucleo" e le chiavi riservate;
- lo schema sta nel servizio (`Core::schema()`, ricaricato all'avvio da `<dati>/schema/`);
- spariti dal codice `PRESET_TYPES`, `title_field()`, `type_label()`, `relation_suggestions()` e i tipi scritti nel JavaScript:
  - i menu dei tipi, il campo del titolo, il nome mostrato e i suggerimenti per le relazioni vengono dallo schema;
  - nel menu dei tipi compare "Oggetto";
  - il `+` di una riga propone il figlio tipico (un capitolo in un libro, una scena in un capitolo);
- `GET /api/schema` restituisce lo schema effettivo.

**6.2 fatta** (7 novembre 2026):
- `cs-schema/src/value.rs`: controllo e forma canonica dei valori per ogni genere (`normalize_value`), lettura di ciò che si scrive nel pannello (`parse_input`: virgola nei numeri, date come `3/3/1952` o `3 marzo 1952`, etichette separate da virgole), visualizzazione (`show_value`, `display_value`);
- il servizio controlla i campi dichiarati in ogni `SetField` (anche via API) e li scrive nella forma canonica; un valore sbagliato risponde 400 con il nome del campo; i campi liberi restano come arrivano;
- pannello dei dettagli con un controllo per genere:
  - casella di testo, area di testo, numero con unità, casella sì/no, data all'italiana;
  - menu, caselle per le scelte multiple, etichette, indirizzo con il pulsante per aprirlo;
  - immagine con Scegli, Sostituisci e Togli;
- i valori non validi già nei file si segnalano; i campi senza definizione sono in "Altri campi";
- un valore rifiutato riporta il pannello al valore salvato. Invio in un campo non ricarica più la pagina (succedeva anche prima, con i campi liberi);
- immagini dei campi in `media_refs`: la pulizia non le cancella e vanno con l'oggetto nel cestino;
- cache: colonne `num` e `date` in `field_values` (versione 6), per ordinare e filtrare;
- nell'interfaccia la parola generica è "elemento" ("Nuovo elemento…"); le etichette dei campi vengono dallo schema ("Titolo", "Nome").

**Tipi e campi dall'interfaccia, anticipati dalla 6.4** (7 novembre 2026):
- menu Scrivistorie e File → "Tipi e campi…": a sinistra i tipi (🔒 quelli del nucleo e dello standard, barrati gli archiviati), a destra il tipo scelto;
- tipo nuovo: nome, plurale, nome del campo del titolo (chiave `titolo`, etichetta predefinita "Nome"), "Ha un testo"; la chiave si ricava dal nome e non cambia più;
- campo nuovo: nome, genere (tra quelli di `USER_KINDS`: testo, testo lungo, numero con decimali e unità, sì/no, data, scelta, scelta multipla, etichette, indirizzo web, immagine), opzioni una per riga, aiuto;
- tipi tuoi: nome, plurale, testo, archivia e ripristina;
- campi tuoi: nome, sposta su e giù, archivia e ripristina (non il titolo), allarga il genere senza perdere i valori (testo → testo lungo, scelta → scelta multipla), opzioni aggiunte, rinominate, archiviate;
- tipi del nucleo e dello standard: nome e campi esistenti restano, i campi tuoi vanno in un solo file di estensione per tipo (`extends`);
- nel pannello dei dettagli, ＋ accanto a un campo libero lo adotta: diventa un campo di testo del tipo con la stessa chiave, quindi nessun file cambia;
- ogni modifica scrive un file in `schema/users/<utente>/types/` in modo atomico e ricarica lo schema; se il file nuovo non si caricherebbe, si torna al precedente e la richiesta risponde con l'errore;
- evento `schema_changed` sul WebSocket: le altre finestre aggiornano menu dei tipi, dialogo di importazione e pannello senza ricaricare;
- permesso `SchemaEdit`;
- rotte: `GET /ui/schema?type=`, `POST /ui/schema/types[/{key}[/fields[/{field}]]]`, `POST /ui/spaces/{space}/objects/{id}/adopt`; per programmi esterni le stesse operazioni in JSON sotto `POST /api/schema/types…`.

**6.3 fatta** (7 novembre 2026):
- `cs-core/src/relations.rs`: le relazioni di un elemento per sezioni (`relation_view`) e i collegamenti con i controlli (`link`, `unlink`, `reorder_relation`);
- **sezioni nel pannello**, una per relazione e lato:
  - albero: il genitore ("Libro: …") e i figli per relazione strutturale ("Capitoli");
  - dichiarate in uscita ("Personaggi"), simmetriche (i due versi insieme) e in entrata con il nome inverso ("Appare in"), in ordine di lettura dell'albero;
  - libere, con il segno "libera", dai due lati;
  - le relazioni previste ma ancora vuote stanno in una riga di "+ Nome", ognuna con il suo modulo; "+ Relazione" per scegliere un nome (vuoto: `collegamento`); il collegamento vuoto non ha una sua riga; sotto una sezione con dei legami, "+ Aggiungi a «nome della relazione»" (14 dicembre 2026);
- **ricerca** dell'elemento da collegare limitata ai tipi ammessi (i risultati della ricerca portano il tipo); Esc e l'uscita dalla casella chiudono l'elenco;
- **posto unico** per le relazioni `one`, con **Cambia**; frecce ↑ ↓ per riordinare le relazioni ordinate (al posto del trascinamento);
- **collegamento dal lato inverso**: scrive nel file del proprietario; **albero**: "Sposta qui" mette l'elemento dentro il genitore scelto (in fondo), "Nuovo…" crea un figlio del tipo giusto;
- **cardinalità** come deciso, casi A–H:
  - sostituzione senza domande se cambia solo il file dell'elemento aperto (A);
  - conferma nel pannello, con l'elenco di cosa cambia, quando cambia il file di un altro elemento (B, C, D), con **Sostituisci** e **Annulla**;
  - con la conferma prima si scrive il collegamento nuovo, poi si tolgono i vecchi;
  - limiti già superati: avviso, si toglie ma non si aggiunge (E);
  - elementi nel cestino: non contano e restano (F);
  - controlli sotto il blocco delle scritture (G); solo allargamenti da `one` a `many` (H);
- **validazione in scrittura** anche per l'API: `AddRelation` e `SetRelation` su una relazione dichiarata controllano tipi e limiti; `AddRelation` sostituisce da solo se cambia solo quel file, altrimenti risponde 409 `cardinality` con i dettagli; le relazioni dell'albero si cambiano solo spostando;
- API: `POST /api/spaces/{space}/link` (`owner`, `rel`, `target`, `view`, `replace`; 409 `cardinality` se serve conferma), `POST /api/spaces/{space}/unlink` (`a`, `rel`, `b`), `GET /api/spaces/{space}/objects/{id}/relation-view`.

**6.4 fatta** (7 novembre 2026), oltre a tipi e campi:
- **relazioni dell'utente** nel dialogo "Tipi e campi…": elenco sotto i tipi (🔒 quelle del nucleo, "albero" e il tipo di partenza per quelle strutturali), riepilogo (da, a, quanti, nome dall'altro lato);
  - nuova: nome, nome dall'altro lato, tipi di partenza e di arrivo (nessuno: qualsiasi), quanti da ciascun lato, in ordine, simmetrica (che nasconde nome inverso e arrivo);
  - modifiche ammesse: nomi, tipi in più, "Ammetti più collegamenti" (da `one` a `many`), in ordine, archivia e ripristina;
  - file in `schema/users/<utente>/relations/<id>.json`; API `POST /api/schema/relations` e `POST /api/schema/relations/{key}`;
- **watcher sulla cartella `schema/`**: un file cambiato a mano fa rileggere lo schema poco dopo (una volta per raffica di eventi, anche nelle cartelle nuove); `schema_changed` parte solo se lo schema è davvero cambiato, quindi le scritture dell'app non generano doppioni.

**Vista Grafo** (7 novembre 2026, fuori dal piano): le relazioni disegnate con Cytoscape.js (`web/src/graph.js`), in una scheda dei pannelli. Di solito il **gruppo** di un elemento: lui, i suoi discendenti nell'albero, i collegamenti tra loro e quelli verso elementi esterni (`external`), senza caricare il resto dello spazio, che può avere molti gruppi separati; tutto lo spazio solo su richiesta (menu ⋮ dello spazio, Vista → Grafo dello spazio). Dati da `GET /api/spaces/{space}/graph?root=` (`Core::graph`), con le etichette dello schema dai due lati; i collegamenti dell'albero hanno il nome della relazione strutturale, o "Contiene".

**6.5 fatta** (9 novembre 2026), pacchetto standard:
- `cs_schema::check_upgrade`: una versione nuova del pacchetto può solo aggiungere rispetto a quella in uso:
  - la versione cresce;
  - tipi, campi, opzioni e relazioni restano con lo stesso id e la stessa chiave (si archiviano);
  - i generi si allargano solo senza perdite (testo → testo lungo, scelta → scelta multipla, numero con più decimali o senza limite);
  - le relazioni ammettono più tipi e passano da uno a molti, mai il contrario, e non cambiano natura;
- `Core::replace_standard` (permesso nuovo `SchemaAdmin`): contratto con il nucleo, confronto con il pacchetto in uso, prova a secco con i file dello schema dell'utente (quelli che oggi si caricano devono caricarsi ancora); se va bene, scrittura atomica, ricarica ed evento `schema_changed`; se no, errore `Contract` con i motivi e niente cambia;
- `Core::standard_info`: versione in uso, versione del file (anche se rifiutato), motivi del rifiuto, quanti tipi, campi e relazioni aggiunge;
- API: `GET /api/schema/standard` (stato e pacchetto in uso), `GET /api/schema/standard/file` (da scaricare), `PUT /api/schema/standard` (corpo: il file; 422 `contract` con i motivi in `details`);
- nel dialogo "Tipi e campi…", sezione **Condiviso → Pacchetto standard**: versione, avviso se il file è stato rifiutato (e cosa è in uso), conteggi, **Carica un pacchetto…** con i motivi del rifiuto sotto, **Scarica quello in uso**;
- la firma Ed25519 resta per la modalità server.

**6.6 fatta** (9 novembre 2026), collegamenti con il resto:
- **Esportazione**: `ExportDoc::with_schema`; i metadati del frontespizio (`cs_export::meta`) usano le etichette dei campi e delle opzioni, date e numeri all'italiana, nell'ordine del tipo, poi i campi liberi con la chiave. Posti precisi:
  - `copertina` prima del titolo (HTML ed EPUB nel frontespizio, con `cover-image` nel manifest dell'EPUB e `<meta name="cover">`; DOCX prima del titolo; LaTeX su una `titlepage`);
  - `sottotitolo` sotto il titolo (stile `Subtitle` nel DOCX, `\large` nel titolo LaTeX);
  - `autore` sotto il sottotitolo e nei metadati del file (`dc:creator` in EPUB e DOCX, `\author`);
  - le proprietà personalizzate del DOCX hanno le etichette come nome. Markdown e Typst restano con le chiavi, che servono a reimportare e ai modelli.
- **Importazione**: per ogni chiave delle intestazioni YAML il resoconto ha il genere indovinato dai valori (`cs_import::guess`: sì/no, numero con i decimali, etichette, data anche all'italiana, indirizzo, testo lungo, scelta se pochi valori si ripetono). Nell'anteprima, per ogni chiave: un campo del tipo dei file (proposto se chiave o nome corrispondono), **campo nuovo** con il genere indovinato (creato nello schema dell'utente con la stessa chiave), campo libero, non importare (proposto per `date`, `lastmod`, `updated`, `created`). I valori si convertono al genere del campo (opzioni anche per nome); quelli che non si convertono restano testo e l'avviso finale li conta, con i campi creati.
- **Vista Tipi**: i gruppi con il plurale dello schema ("Personaggi"), nell'ordine dei tipi dello schema; i tipi sconosciuti dopo, con la chiave.
- **Conteggi d'uso** (rimasti dalla 6.4): nel dialogo, quanti elementi per tipo (nell'elenco e accanto ad "Archivia il tipo"), quanti hanno ogni campo, quanti collegamenti ha ogni relazione; il cestino non conta. `GET /api/schema/usage`.

**La fase 6 è completa.** Le idee per dopo sono in "Dopo la fase 6".

## Dopo la fase 6: fatto (21 novembre 2026)

**Attributi delle relazioni.**
- Nel pannello dei dettagli, accanto a ogni collegamento di una relazione con attributi, un controllo per attributo (scelta, sì/no, testo, numero…), dai due lati: dalla scena e dal personaggio («Appare in Il porto — Protagonista»). Il valore si scrive nel file del proprietario (`Core::set_relation_attr`, controllato con il genere dell'attributo); togliendo l'ultimo attributo il collegamento torna un id semplice. `RelItem` ha `attrs`.
- Il nucleo dà a «Personaggi» l'attributo **Ruolo** (protagonista, antagonista, comprimario, comparsa, solo citato).
- Nel dialogo «Tipi e campi…», ogni relazione mostra i suoi attributi; a una relazione dell'utente se ne aggiungono (nome, genere, opzioni; niente immagini): `RelationChange.add_attribute`.
- `POST /ui/spaces/{space}/objects/{id}/rel-attr` (`rel`, `owner`, `other`, `attr`, `value`).

**Viste per campo.**
- **Tabella di un tipo**: il ▦ accanto a ogni gruppo della vista Tipi apre una scheda con una riga per elemento e una colonna per campo dichiarato (gli archiviati solo se qualcuno ha un valore), poi i campi liberi. Clic sull'intestazione: ordina (di nuovo: al contrario), con i vuoti in fondo; numeri come numeri, date in ordine di data, scelte nell'ordine delle opzioni, date della storia sull'asse. Filtri: testo in tutte le colonne, e per ogni campo di scelta un'opzione o «senza valore». «Colonne» nasconde e rimostra. Ordine, filtri e colonne si ricordano nella scheda. Clic: dettagli; doppio clic: apre.
- **Raggruppare per opzione**: nella vista Tipi, un gruppo con campi di scelta ha «raggruppa…»: le voci si dividono per opzione, nell'ordine delle opzioni, con «senza valore» in fondo (con una scelta multipla una voce sta in più gruppi). La scelta si ricorda per tipo (`web/src/tipi.js`).
- `Core::type_table` e `Core::field_values` (dalla cache, `Index::field_values_in_space`); `GET /api/spaces/{space}/types/{type}/tabella` (`crates/cs-core/src/viste.rs`, `web/src/tabella.js`).

**Firma del pacchetto standard** (modalità server). **Tolta il 3 dicembre 2026**: serviva solo
all'editor nel browser del server, che non c'è più (`docs/utenti.md`, «Nel browser solo
l'account»). Il pacchetto si sostituisce dall'app, come file JSON semplice; un vecchio
`pacchetto.firma.json` si cancella alla prossima sostituzione. Com'era:
- Firma ibrida ML-DSA-65 + Ed25519 come le firme delle versioni (`cs_crypto::SigningKey`), con una chiave sua che non viene da un portachiavi: `scrivistorie-server pacchetto chiave <file>` la crea (file 0600, da tenere lontano dal server) e stampa la chiave pubblica e l'impronta; `scrivistorie-server pacchetto firma <pacchetto.json> --chiave <file>` scrive `<pacchetto>.firmato.json`.
- Il pacchetto firmato contiene il testo del pacchetto byte per byte, la chiave pubblica e la firma (contesto `pacchetto standard`): `{"formato": "scrivistorie-pacchetto-firmato", "pacchetto", "alg", "chiave", "firma"}`.
- Nel file del server, `[pacchetto_standard] chiavi = ["<base64>"]`: con almeno una chiave, `PUT /api/schema/standard` accetta solo pacchetti firmati da una di quelle (422 con il motivo: non firmato, chiave non ammessa, testo cambiato dopo la firma). Così un account amministratore rubato non basta per cambiare lo schema di tutti. Senza chiavi, si accetta anche un pacchetto firmato (la firma si controlla) o semplice, come prima; nell'app vale lo stesso.
- La firma si controlla quando il pacchetto arriva; accanto resta `schema/standard/pacchetto.firma.json` (impronta della chiave e del testo), e il dialogo mostra «✓ Firmato da …» finché il pacchetto in uso è quel testo. Un file del pacchetto cambiato a mano sul disco non si ricontrolla: chi scrive nella cartella dei dati può cambiare anche il file del server.
- `crates/cs-web/src/firma_pacchetto.rs`; prove: `firma_pacchetto::tests`, `tests/api.rs` (`pacchetto_standard_firmato`).

## Il pannello dei dettagli non perde ciò che si scrive (23 dicembre 2026)

- **Invio dato subito dopo un ridisegno.** htmx collega i moduli nuovi alla fine dello scambio, e
  per impostazione aspettava 20 ms: in quel momento Invio era l'invio normale del browser, che
  ricaricava la pagina (`?azione=aggiungi&tag=…`) e perdeva il valore. Valeva per i dettagli e per
  «Tipi e campi…». Ora `defaultSettleDelay` è 0 (`base.html`): i moduli sono collegati insieme allo
  scambio.
- **Aggiornamento arrivato mentre si scrive.** `refreshDetails` non parte se il cursore è in un
  campo, ma una richiesta già partita ridisegnava lo stesso il pannello. Ora la risposta si scarta
  se riguarda l'elemento mostrato (`keepTypedDetails` in `main.js`); gli aggiornamenti forzati, come
  dopo un valore rifiutato, passano sempre.
- Prove: `web/e2e/categorie.cjs` (anche il testo che resta), `tipi-campi.cjs`, `riferimenti.cjs`,
  `lingua.cjs`.
