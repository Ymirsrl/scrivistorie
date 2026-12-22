# Analisi del formato `.sy` di SiYuan

Fonte: https://github.com/siyuan-note/siyuan (kernel Go, guida integrata in `app/guide`). Analisi del 2 novembre 2026 su 334 documenti reali.

Principio di fondo: SiYuan salva su disco **l'AST del documento serializzato in JSON**. Tutto il resto (SQLite, indici, backlink) è cache derivata e ricostruibile.

## Struttura su disco

```
data/
  <notebookID>/
    .siyuan/conf.json        nome, icona, ordinamento del notebook
    .siyuan/sort.json        { "<docID>": posizione }, ordine manuale
    <docID>.sy               documento di primo livello
    <docID>/                 cartella con lo stesso ID = sotto-documenti
      <childID>.sy
    storage/av/<avID>.json   "database" (attribute view), file separati
    assets/
```

- La gerarchia dei documenti è data dal filesystem: un figlio sta nella cartella con l'ID del padre. Nel JSON non c'è alcun campo `parent`.
- Formato degli ID: `YYYYMMDDHHMMSS-xxxxxxx` (timestamp più 7 caratteri casuali). Sono ordinabili, unici a livello globale e stabili, e non dipendono da titolo o percorso.

## Formato del file `.sy`

```json
{ "ID": "...", "Spec": "2", "Type": "NodeDocument",
  "Properties": { "id": "...", "title": "...", "updated": "20261016202635", "icon": "1f64f" },
  "Children": [
    { "ID": "...", "Type": "NodeParagraph",
      "Properties": { "id": "...", "updated": "..." },
      "Children": [ { "Type": "NodeText", "Data": "testo" } ] } ] }
```

- **Blocchi** (paragrafo, titolo, lista, cella di tabella, callout…): hanno sempre `ID` e `Properties.id`/`updated`. Il blocco è l'unità indirizzabile e referenziabile.
- **Inline** (`NodeText`, `NodeTextMark`): non hanno ID e vivono dentro un blocco.
- **`Properties`**: mappa stringa→stringa (IAL kramdown). Gli attributi utente usano il prefisso `custom-*`; quelli di sistema sono `name`, `alias`, `memo`, `bookmark`, `fold`, ecc.
- **Campi specifici per tipo**: stanno piatti sul nodo (`HeadingLevel`, `ListData`, `CodeBlockInfo`, `CalloutType`…).
- **`Spec`**: versione del formato, presente solo sulla radice. Il kernel rifiuta un file con spec più nuova di quella che conosce (`ErrSpecTooNew`).
- **Formattazione inline**: un unico `NodeTextMark` con `TextMarkType`. I tipi si combinano separandoli con spazi, per esempio `"strong code"`.

## Relazioni

1. **Riferimenti tra blocchi**: un mark inline nel blocco sorgente.
   ```json
   { "Type": "NodeTextMark", "TextMarkType": "block-ref",
     "TextMarkBlockRefID": "20230106104645-o838uew",
     "TextMarkBlockRefSubtype": "s", "TextMarkTextContent": "Workspace" }
   ```
   - Sottotipo `s`: ancora statica, il testo resta quello scritto.
   - Sottotipo `d`: ancora dinamica, segue titolo o contenuto del blocco target.
   - Il riferimento è salvato solo dal lato sorgente. I backlink si ricavano percorrendo gli alberi e finiscono nella tabella SQLite `refs` (`block_id`, `def_block_id`, `def_block_root_id`…).
   - La tabella `blocktree` mappa ogni ID di blocco al suo file e percorso.
2. **Tag e link**: mark inline, rispettivamente `TextMarkType: "tag"` e `"a"` con `TextMarkAHref`.
3. **Relazioni tipizzate (attribute view)**: stanno in `storage/av/<id>.json`, fuori dai documenti.
   - Le colonne (`keyValues[].key`) hanno tipi come `text`, `relation`, `rollup`.
   - Una colonna `relation` punta a un'altra AV, con `isTwoWay` e `backKeyID`.
   - Ogni valore lega un `blockID` (la riga) ai suoi `relation.blockIDs` (i target).
   - Nel documento compare solo un nodo `NodeAttributeView` con `AttributeViewID`, che fa da finestra sul database.
   - La bidirezionalità qui è salvata su entrambi i lati.

## Scrittura (`kernel/filesys/tree.go`)

- Il documento viene sempre riscritto intero.
- Prima di scrivere, i byte vengono confrontati con la cache o con il disco; se non è cambiato nulla, la scrittura viene saltata.
- La scrittura è atomica con preflight: se il file su disco non è più quello letto, restituisce `ErrFileChanged`.
- Durante il caricamento c'è una fase di fix per i JSON malformati.

## Implicazioni per Scrivistorie (Rust)

- **Da adottare**:
  - un file per documento con ID stabili;
  - albero di blocchi con mappa di proprietà libera;
  - riferimenti salvati solo inline nel blocco sorgente;
  - tutti gli indici (backlink, ricerca, percorsi) ricostruiti all'avvio, per esempio con SQLite e FTS5.
- **Da semplificare**: i nodi "marker" ereditati dal parser Lute (`NodeCodeBlockFenceOpenMarker`, `NodeOpenBracket`, `NodeBang`…), a meno di volere la compatibilità con SiYuan.
- **Relazioni personaggio↔scena**: il modello AV con `isTwoWay` va bene per relazioni strutturate; i block-ref inline vanno bene per citazioni nella prosa.

## Note di implementazione (dal prototipo serde)

- Il prototipo `sy_format_main.rs` rilegge e riscrive identici tutti i 334 documenti ed estrae 967 block-ref.
- Per restare lossless, i campi non modellati vanno raccolti con `#[serde(flatten)] extra: Map<String, Value>`.
- `"Children": []` va distinto dall'assenza del campo: serve `Option<Vec<Node>>`.
- I nomi dei campi non seguono un PascalCase regolare (`TextMarkBlockRefID`, non `…RefId`): servono `rename` espliciti.
