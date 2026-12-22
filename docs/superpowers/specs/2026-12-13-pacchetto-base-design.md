# Pacchetto base per tradurre (design, 13 dicembre 2026)

## Perché

Con i pacchetti di lingua (`2026-12-13-lingue-aggiuntive-design.md`) una lingua si aggiunge senza
ricompilare, ma per prepararla bisogna avere i `.ftl` del repository e la riga di comando
`scrivistorie-server lingua pacchetto`. Chi traduce (Franz, la sua squadra, altri) deve poter
partire dall'app stessa: scaricare un **pacchetto base in inglese**, tradurlo, e reinstallarlo
per provarlo.

## Obiettivi

- Nel dialogo **Vista → Lingue…** (e nella sezione Lingue dell'amministrazione, che usa lo stesso
  dialogo) una voce **«Scarica il pacchetto base…»** accanto a «Installa da file…».
- Il pacchetto base è uno **`.zip`** con:
  - i quattro `.ftl` dell'**inglese incorporato** (`interfaccia.ftl`, `web.ftl`, `server.ftl`,
    `schema.ftl`), da tradurre;
  - **`lingua.toml`** da compilare (`lingua = ""`, `nome = ""`, `versione = 1`,
    `direzione = "ltr"`, e `riferimento` = versione di Scrivistorie, già scritto);
  - **`LEGGIMI.txt`** con le istruzioni in breve, nella lingua dell'interfaccia (che cosa
    tradurre e che cosa no: identificativi, `{ $argomenti }`, i soli tag `kbd`/`strong`/`em`/`code`;
    come reinstallarlo; come farlo firmare).
- **«Installa da file…»** accetta anche lo `.zip` così compilato: l'app lo trasforma in pacchetto
  (non firmato, quindi «non ufficiale», con la conferma che c'è già) e lo installa.
- **`scrivistorie-server lingua pacchetto`** accetta lo stesso `.zip` al posto della cartella:
  nome, codice, versione e direzione vengono da `lingua.toml`, le opzioni della riga di comando
  li sostituiscono se date. Così la squadra firma la versione ufficiale dallo stesso file.

## Non obiettivi

- Scaricare come base una lingua già installata (per correggere una traduzione esistente): per
  ora si parte sempre dall'inglese incorporato.
- Un editor di traduzioni nell'app.
- Pacchetti `.zip` firmati: la firma resta nel formato `.lingua.json`.

## Da evitare

- Uno `.zip` malevolo che riempie la memoria o il disco (zip bomb) o scrive fuori dalla cartella:
  lo `.zip` non si estrae mai su disco, si legge in memoria con limiti.
- Che chi traduce perda il lavoro per un errore: un `.zip` sbagliato si rifiuta con un messaggio
  che dice che cosa manca o che cosa è sbagliato (campo di `lingua.toml` vuoto, `.ftl` con errori
  di sintassi, file sconosciuto…), senza installare niente.

## Approcci considerati

| | Come | Scelta |
| --- | --- | --- |
| A | Scaricare il `.lingua.json` dell'inglese e modificarlo | scartato: i `.ftl` sono stringhe JSON (`\n`, `\"`), facili da rompere, non apribili dagli strumenti per Fluent |
| B | `.zip` con i `.ftl` + `lingua.toml`, reinstallabile e firmabile | **scelto da Franz** |

## Come è fatto

### Lettura dello `.zip`

- Nuova funzione in `cs-i18n::pacchetto`, per esempio `da_zip(bytes: &[u8]) -> Result<Contenuto, ErrorePacchetto>`,
  usata dall'API e dalla riga di comando. Restituisce un `Contenuto` che poi segue la strada di
  sempre (serializzato, eventualmente firmato, `leggi`/`installa` con tutti i controlli).
- Dipendenza: il crate **`zip`** con le funzioni ridotte (solo lettura, solo deflate), non un
  lettore scritto a mano. Scelta di Claude: è un formato che arriva dall'esterno.
- Limiti: lo `.zip` stesso al massimo `DIMENSIONE_MASSIMA` (4 MB); somma delle dimensioni
  **decompresse** al massimo 4 MB, controllata mentre si legge (non fidandosi delle dimensioni
  dichiarate); al massimo 16 voci; ammessi solo i nomi `interfaccia.ftl`, `web.ftl`,
  `server.ftl`, `schema.ftl`, `lingua.toml`, `LEGGIMI.txt` (quest'ultimo ignorato), anche dentro
  **una** cartella di primo livello (molti programmi zippano la cartella); qualunque altro nome o
  percorso (`..`, assoluto, sottocartelle più profonde) → errore. Testi in UTF-8.
- `lingua.toml`: `lingua` e `nome` obbligatori e non vuoti; `versione` ≥ 1; `direzione`
  `ltr`/`rtl`; chiavi sconosciute → errore (per scoprire i refusi).
- Riconoscimento in «Installa da file…»: dai primi byte (`PK\x03\x04` → `.zip`, altrimenti
  `.lingua.json`), non dall'estensione. Il campo file del dialogo accetta `.json` e `.zip`.

### Il pacchetto base

- `GET /api/lingue/base.zip` costruisce lo `.zip` al volo con `cs_export::zip_files` (o con lo
  stesso crate `zip`, se più semplice) dai testi incorporati di `cs_i18n::SOURCES` per `en`;
  `LEGGIMI.txt` da una chiave Fluent (`lang-base-leggimi`, in `server.ftl` it/en) nella lingua
  della richiesta.
- Lo può scaricare chiunque abbia accesso al dialogo (anche chi non amministra il server: non
  cambia niente), nome file `scrivistorie-lingua-base-<versione>.zip`.
- Nel frontend: la voce usa `saveFile` di `web/src/nativa.js` (nella finestra «Salva con nome»,
  nel browser il download), come le esportazioni.

### Riga di comando

`scrivistorie-server lingua pacchetto <cartella | file.zip> [--lingua …] [--nome …] [--versione …] [--direzione …] [--firma …] [--id-chiave …] --out <file>`:
con uno `.zip`, i valori mancanti vengono da `lingua.toml`; con una cartella, come oggi (e se la
cartella contiene un `lingua.toml`, lo usa allo stesso modo). Più `lingua base --out <file.zip>`
per avere lo stesso pacchetto base senza l'app.

## Prove

- `cs-i18n`: `.zip` valido → `Contenuto` giusto; `.zip` dentro una cartella; rifiuti: troppo
  grande, decompresso oltre il limite (zip bomb piccola che si espande), nome sconosciuto, `..`,
  `lingua.toml` mancante o con `nome` vuoto o chiave sconosciuta, `.ftl` non UTF-8; il pacchetto
  base riletto da `da_zip` (dopo aver compilato `lingua.toml`) dà completezza 100 rispetto
  all'inglese.
- `cs-web`: `GET /api/lingue/base.zip` (contenuto, nome file); `POST /api/lingue` con uno `.zip`
  (409 non ufficiale, poi installazione con `conferma=1`).
- `cs-server`: `lingua pacchetto file.zip` e `lingua base`.
- e2e (`web/e2e/lingue.cjs`): scaricare il pacchetto base, modificarne un testo e `lingua.toml`
  nella prova, reinstallarlo dal dialogo, vedere il testo cambiato.

## Documentazione

`docs/lingua.md`, sezione datata «Pacchetto base per tradurre (13 dicembre 2026)»: come si
traduce partendo dall'app, che cosa non va tradotto, come si prova e come si fa firmare.

## Decisioni prese da Claude (da controllare)

- Base sempre l'inglese **incorporato** (non un eventuale pacchetto `en` installato sopra).
- `LEGGIMI.txt` nel pacchetto, nella lingua dell'interfaccia.
- Crate `zip` per leggere; limiti 4 MB compresso e decompresso, 16 voci, una cartella di primo
  livello ammessa.
- Il pacchetto base lo scarica anche chi non amministra il server.
- In più: `lingua base` a riga di comando, e `lingua.toml` letto anche da una cartella.
