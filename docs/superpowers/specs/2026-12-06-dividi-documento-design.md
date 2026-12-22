# Dividere un documento in figli (design, 6 dicembre 2026)

## Perché

Un manoscritto arriva spesso tutto intero: importato da un file Markdown o incollato in un
solo documento. Per lavorarci con l'albero (un oggetto per capitolo) bisogna spezzarlo a mano.
Il comando lo fa senza AI: si sceglie il marcatore che fa da stacco (titolo di livello 1, 2…,
oppure il cambio di scena) e ogni pezzo diventa un figlio.

Il testo originale **non sparisce subito**: l'autore confronta i figli con l'originale e
decide capitolo per capitolo se eliminarlo dal padre.

## Obiettivi

- Nel menu ⋮ di un oggetto (accanto a Rinomina, Duplica…): **Dividi…**
- Nel dialogo d'importazione: un'opzione per dividere ogni file importato allo stesso modo.
- Il documento originale resta, come **padre** dei figli creati.
- Il testo copiato nei figli viene proposto per l'eliminazione nel padre con **una proposta
  per figlio**, da accettare o rifiutare dopo il confronto.

## Non obiettivi

- Nessuna AI.
- Niente divisione a più livelli in un colpo solo (parti → capitoli): si divide un livello
  per volta, poi si dividono i figli.
- Niente spostamento dei blocchi: i figli ricevono una **copia** con id di blocco nuovi (come
  «Duplica», `cs-core/src/copia.rs`; la funzione è `unione::fresh_copy`).
- Niente divisione di testo libero (per esempio a «Capitolo 3» scritto come paragrafo normale):
  solo i blocchi `Heading` e `SceneBreak`.

## Da evitare (sarebbe un fallimento anche se funziona)

- Testo perso: niente va eliminato dal padre senza una decisione dell'autore.
- Proposte che un'app più vecchia applica male (per esempio eliminando un solo blocco invece
  dell'intervallo).
- Centinaia di proposte a margine, una per paragrafo.

## Approcci considerati

| | Come | Perché sì / no |
|---|---|---|
| A | Una proposta di eliminazione per blocco (il meccanismo di oggi) | niente da cambiare in `cs-core`, ma migliaia di proposte e nessun confronto per capitolo |
| **B (scelto)** | **Una proposta per figlio, che elimina un intervallo di blocchi** | il flusso voluto: confronti, accetti un capitolo; serve estendere le proposte |
| C | Spostare subito i blocchi | escluso dall'utente: il testo deve restare finché non decide |

## Come funziona

### Le regole della divisione (comuni ad app e importazione)

Una funzione pura, in `cs-model` (la usano `cs-core` e `cs-import`), sul testo di primo
livello:

```
split_body(body: &[Block], marker: Marker) -> Split { prima: Vec<Block>, pezzi: Vec<Pezzo> }
Marker = Titolo(livello 1..=6) | Scena
Pezzo  = { titolo: Option<String>, marcatore: Option<Block>, blocchi: Vec<Block> }
```

- Uno stacco è un blocco di primo livello che corrisponde al marcatore: `Heading` con quel
  livello esatto, oppure `SceneBreak`. I titoli di altri livelli restano dentro i pezzi.
- **Prima del primo stacco**: quel testo (`prima`) resta nel padre e non viene proposto per
  l'eliminazione.
- **Titolo**: con un titolo come stacco, il suo testo semplice diventa il titolo del figlio e
  il blocco del titolo non viene copiato nel testo del figlio. Con il cambio di scena il
  titolo è «Scena 1», «Scena 2»… (chiave di traduzione con il numero).
- Un pezzo senza blocchi dopo lo stacco (due titoli di fila) diventa comunque un figlio, vuoto:
  il titolo da solo può servire (per esempio un capitolo da scrivere).
- Con meno di uno stacco non si divide (errore «nessun «Titolo 2» in questo documento»).

### Nell'app: «Dividi…»

**Dialogo** (menu ⋮ dell'oggetto, solo con il permesso di modificare e se l'oggetto ha un
testo):

```
Dividi «Il romanzo»
  Stacco:  (•) Titolo 1 (12)   ( ) Titolo 2 (40)   ( ) Cambio scena (85)
  Tipo dei figli: [Capitolo ▾]
  Anteprima:
     (resta qui: 3 paragrafi)
     1. Il rifugio          1.240 parole
     2. La valanga            980 parole
     …
  Il testo dei capitoli resta nel documento come proposta da eliminare: decidi tu,
  capitolo per capitolo, dopo averlo confrontato.
                                              [Annulla]  [Dividi]
```

- Si mostrano solo i marcatori presenti nel documento, con quanti stacchi ci sono.
  Il predefinito è il titolo di livello più alto presente.
- Tipo dei figli: i tipi figli previsti dallo schema per il tipo del padre
  (`Schema::children_of`); il predefinito è il primo. Se lo schema non ne prevede, i tipi
  creabili con un testo.
- L'anteprima viene dal server (stessa API, `anteprima: true`), così le regole stanno in un
  posto solo.

**API**: `POST /api/spaces/{space}/objects/{id}/dividi`
`{ marcatore: "titolo:2" | "scena", tipo: "capitolo", anteprima: bool }`
- con `anteprima: true`: `{ marcatori: [{ marcatore, quanti }], prima: n_blocchi,
  pezzi: [{ titolo, parole }] }` (senza creare niente);
- senza: crea e risponde `{ figli: [id…], proposte: [id…] }`.

**In `cs-core`**: `Core::split_object(actor, space, id, marker, tipo) -> Result<SplitOutcome>`:

1. Permesso di modificare il padre (e di creare figli lì).
2. `split_body` sul testo attuale.
3. Per ogni pezzo crea un figlio (tipo scelto, campo titolo dello schema, testo copiato con
   **id di blocco nuovi**), in fondo ai figli già presenti, nell'ordine del testo.
4. Per ogni figlio crea nel padre una proposta di eliminazione dell'intervallo (sotto),
   a nome di chi divide.
5. Se qualcosa fallisce a metà, i figli già creati vanno nel cestino e non resta nessuna
   proposta: o tutto o niente.

Gli eventi sono quelli normali (oggetti creati, commenti cambiati): albero e margine si
aggiornano da soli.

### La proposta: eliminazione di un intervallo

`ProposalKind::Eliminazione` con due campi nuovi in `Proposal`:

- `blocchi: Vec<Uuid>` (il campo esiste già, oggi usato dallo spostamento): i blocchi da
  eliminare, consecutivi e in ordine; stacco compreso.
- `prime: Vec<Block>`: i blocchi com'erano alla divisione, per accorgersi se sono cambiati.
- `copiati_in: Option<Uuid>`: il figlio che ne ha la copia (per il riquadro e il confronto).

La proposta è ancorata al primo blocco dell'intervallo. **Il campo `prima` resta vuoto**, così
un'app più vecchia che riceve la proposta tramite sincronizzazione, provando ad accettarla,
si ferma con «proposta senza base» invece di eliminare un solo blocco. Va detto in
`docs/sincronizzazione.md`, nelle note di aggiornamento.

**Accettare** (`accept_suggestion`, ramo `Eliminazione` con `blocchi` non vuoto):

- i blocchi che non ci sono più si saltano;
- se qualcuno dei rimasti è cambiato dopo la divisione (impronta diversa da quella di
  `prime`) e non si è passato `forza`, si risponde con un conflitto che dice quanti sono
  cambiati. La finestra chiede «N blocchi sono cambiati dopo la divisione: eliminarli
  comunque?», come oggi per un blocco solo (`mergeSuggestion`);
- poi un `DeleteBlock` per blocco, in un solo `apply_ops` (una revisione).

**Rifiutare** toglie solo la proposta: il figlio resta (se non serve si elimina dall'albero,
come qualunque oggetto). «Accetta tutte» e «Rifiuta tutte» funzionano anche su queste.

**Nel margine** (`web/src/suggestions.js`), come lo spostamento: i blocchi dell'intervallo
evidenziati come eliminazione (`cs-suggested-delete`), un solo riquadro dopo l'ultimo:

```
Hai proposto di eliminare 42 blocchi, copiati in «Il rifugio».
[Apri «Il rifugio»]  [Accetta]  [Rifiuta]
```

«Apri» apre il figlio in un pannello accanto, per il confronto.

### Nell'importazione

Nel dialogo d'importazione (`web/src/importer.js`), una scelta in più:
«Dividi ogni file: no / ai titoli di livello N / al cambio scena», con il tipo dei pezzi
(predefinito: i figli previsti per il tipo dei file). In `Commit` (`crates/cs-web/src/import.rs`)
due campi: `dividi: Option<String>` (stesso formato dell'API), `tipo_pezzi: String`.

Prima di creare gli oggetti, ogni nodo-file con un testo passa da `split_body`: il nodo tiene
`prima` come testo e riceve i pezzi come figli (nodi nuovi, prima dei figli che avesse già).
Qui **non ci sono proposte**: l'oggetto non esisteva, quindi non c'è un originale da
confrontare. L'anteprima dell'importazione mostra già i pezzi.

## Vincoli

- Testi e messaggi in italiano e inglese (`web.ftl`, `server.ftl`), chiavi nuove nei due file.
- `web/dist/` ricostruito.
- Permessi: dividere richiede di poter modificare; un commentatore o un lettore non vede la
  voce. In un documento ricevuto da editor la proposta è a nome dell'editor e la decide chi
  può decidere le proposte.
- Spazi cifrati: nessun caso speciale, passa tutto da `Core`.

## Prove

- `cs-model`: `split_body` (testo prima del primo stacco, livelli diversi lasciati dentro,
  due titoli di fila, nessuno stacco, cambio di scena con titoli numerati).
- `cs-core`: dividere crea i figli nell'ordine con testo uguale; una proposta per
  figlio; accettarla elimina proprio quell'intervallo; un blocco cambiato chiede `forza`; un
  blocco già eliminato si salta; rifiutare lascia il testo; una proposta senza `prima` non
  viene applicata dal ramo del blocco singolo.
- `cs-web`: API (anteprima, divisione, permessi: un lettore riceve 403); importazione con
  `dividi`.
- e2e: `web/e2e/documenti.cjs` o un file nuovo `dividi.cjs`: menu ⋮ → Dividi → figli
  nell'albero, accettare un capitolo dal margine.

## Lasciato a chi costruisce

- Nell'importazione, quando il titolo del file viene dal primo `#` e si divide al livello 1:
  quel primo titolo non deve diventare anche il primo pezzo (o, se lo diventa, il file
  prende il titolo del nome del file). Scegliere e dirlo nella documentazione.
- I nomi esatti in Rust (`Marker`, `Pezzo`…), seguendo quelli vicini.
- Dove sta nell'albero la voce del menu, tra «Duplica» e «Copia» o subito dopo.
