# Calendari, date della storia e linea del tempo

21 novembre 2026; calendari per progetto e date degli elementi il 22 novembre. Era il primo punto di «Dopo la fase 6» in `docs/schema.md`: le date dei
mondi inventati («anno 312 della Seconda Era»), base della linea del tempo.

## Idea

- Un **calendario** è un elemento dello spazio, di tipo `calendario` (nel nucleo). Viaggia, si
  sincronizza, si cifra e va nel cestino come gli altri elementi.
- **Calendari per progetto** (22 novembre). Un calendario che non sta dentro un altro calendario
  è un **calendario fondamentale**: i suoi giorni sono un asse del tempo, con date sempre
  coerenti (per esempio dall'anno 0 all'anno 10000). Vale per ciò che gli sta accanto e sotto:
  - in cima allo spazio, per tutto lo spazio;
  - dentro un romanzo, un racconto, un progetto, una raccolta di appunti («Condizionati»), per
    quell'elemento e tutto ciò che contiene. Così uno spazio può avere più romanzi, ognuno con
    il suo calendario;
  - l'ambito più vicino vince: una scena di «Condizionati» usa il calendario di «Condizionati»,
    anche se lo spazio ne ha uno in cima.
- I **calendari aggiuntivi** si creano **dentro** il calendario fondamentale (come elementi
  figli; anche più in basso, dentro un altro aggiuntivo: contano per lo stesso fondamentale).
  Ognuno copre un periodo del fondamentale (per esempio dal 1000 al 3000) con nomi suoi: mesi,
  ere, lunghezza dell'anno. Una data di un calendario aggiuntivo diventa un punto dell'asse del
  suo fondamentale contando i giorni dal suo inizio.
- Un fondamentale con i suoi aggiuntivi è una **famiglia**: un asse del tempo e una linea del
  tempo. Date di famiglie diverse non si confrontano.
- Ogni elemento può avere una **data sua**, nel campo «Quando» (`quando`): tutti i tipi del
  nucleo lo hanno (tranne commenti e calendari) e per i tipi dell'utente il pannello lo offre lo
  stesso. Altri campi di genere `story_date` («Data della storia») si aggiungono da «Tipi e
  campi…». Una data si può dare anche a un **paragrafo**. Il pulsante 📅 della barra degli
  strumenti fa l'una e l'altra cosa.
- La **linea del tempo** mette una famiglia sul suo asse, in ordine: una barra verticale con,
  per ogni voce, la data nel fondamentale, il titolo e le prime due righe del testo; accanto,
  una linea parallela per ogni calendario aggiuntivo, con le sue date.

## Il calendario

I campi dell'elemento calendario:

| Campo | Cosa | Se è vuoto |
|---|---|---|
| Nome | il titolo | «Calendario senza nome» |
| Fondamentale | archiviato il 22 novembre: fondamentale o aggiuntivo lo dice la posizione nell'albero | — |
| Mesi | uno per riga, il nome e i giorni: `Brumaio 30` | i dodici mesi del calendario gregoriano (365 giorni) |
| Ere | una per riga, il nome e l'anno del calendario in cui comincia: `Seconda Era 1000`. Quell'anno diventa l'anno 1 dell'era | niente ere: gli anni si scrivono con il loro numero |
| Ore al giorno | per scrivere l'ora | 24 |
| Primo anno | il numero del primo anno | 0 per il fondamentale, 1 per gli altri |
| Ultimo anno | solo per il fondamentale: fin dove arriva | senza fine |
| Comincia nell'anno | solo per un aggiuntivo: l'anno del fondamentale in cui comincia il suo primo anno | il primo anno del fondamentale, con un avviso |
| Finisce nell'anno | solo per un aggiuntivo: l'ultimo anno del fondamentale che copre | senza fine |

Nel nucleo un calendario propone come figlio un calendario (il `+` sulla riga crea un aggiuntivo).

**Niente anni bisestili**: ogni anno di un calendario ha gli stessi giorni (la somma dei mesi).
Anche il calendario gregoriano usato quando i mesi sono vuoti ha 365 giorni. Le settimane e le
lune non ci sono (scelta del 21 novembre: ere, mesi, giorni e ore).

Nei dettagli di un calendario c'è un riquadro con la sua forma («Calendario fondamentale di
«Condizionati»: 1 mesi…», «Calendario aggiuntivo di «Calendario della Terra»: 2 mesi, 200 giorni
l'anno, 1 era») e i problemi della definizione: righe dei mesi senza il numero dei
giorni, ere senza l'anno, inizio mancante. Il pulsante «Linea del tempo» apre la linea della
sua famiglia.

### Come si allineano

```text
fondamentale (365 giorni l'anno, dall'anno 0)
  giorno 0 = 1 gennaio 0 ········ 1 gennaio 1000 ································ 31 dicembre 3000
                                   │
Elfi (200 giorni l'anno, «Comincia nell'anno» 1000, «Finisce nell'anno» 3000)
                                   1 Brina 1 ··· 3 Foglia 5 = 22 giugno 1002 del fondamentale
```

Il punto sull'asse di una data è il numero di giorni (con la frazione dell'ora) dal primo
giorno del fondamentale. Per un calendario aggiuntivo si parte dal primo giorno dell'anno del
fondamentale in cui comincia, poi si contano i giorni con i suoi anni e i suoi mesi. Le date
oltre la fine del periodo coperto non trovano posto.

## La data nel file

```json
"quando": { "calendario": "019a…", "anno": 1311, "mese": 2, "giorno": 3, "ora": 18 }
```

- `anno` è sempre il numero dell'anno nel calendario (con le ere, l'anno vero: `1311`, che si
  legge «312 (Seconda Era)» se la Seconda Era comincia nel 1000).
- `calendario` è l'id dell'elemento calendario. Dal 22 novembre si scrive sempre, anche per il
  fondamentale: spostando l'elemento in un altro progetto la data non cambia significato (resta
  sul suo calendario, e nel pannello il calendario compare tra le scelte). Una data senza
  `calendario` (scritta prima) vale per il fondamentale più vicino all'elemento.
- `mese` e `giorno` contano da 1. `ora` va da 0 alle ore del giorno, anche con i decimali
  (18:30 è `18.5`).
- Le date incomplete vanno bene: solo l'anno, oppure il mese e l'anno. Il giorno vuole il mese,
  l'ora il giorno.
- Il genere (`cs-schema`) controlla la forma. Che il mese e il giorno esistano, e che la data
  stia nel periodo del calendario, lo controlla il nucleo, che conosce i calendari dello spazio.

Le date dei paragrafi stanno nel campo interno `date_paragrafi` dell'elemento: `{"<id del
blocco>": <data>}`. Non compare tra gli «altri campi», nelle tabelle né nelle esportazioni.
Quando una data cambia, le date di paragrafi che non ci sono più si tolgono. Due computer che
cambiano insieme le date dei paragrafi dello stesso elemento fanno un conflitto di campo: vale
quello del computer che riceve (come per ogni campo).

## Scrivere una data

Nel pannello dei dettagli (campo «Quando») e nel dialogo 📅 si scrive come si legge, nel
calendario scelto (si propone il fondamentale più vicino; l'elenco ha prima i calendari della
famiglia più vicina, poi quelli degli ambiti più larghi, fino a quelli in cima allo spazio):

| Si scrive | Diventa |
|---|---|
| `3 Brumaio 312` | 3 Brumaio 312 |
| `Brumaio 312` | il mese, senza il giorno |
| `312` | solo l'anno |
| `312 della Seconda Era`, `3 Brumaio 312 Seconda Era` | l'anno 312 dell'era (l'anno vero è inizio + 311) |
| `2/3/312` | giorno, mese, anno con i numeri |
| `… ore 18`, `… 18:30` | con l'ora |

Maiuscole e minuscole non contano. Un mese con meno giorni, un'ora oltre quelle del giorno o
una data fuori dal calendario si rifiutano con il motivo («Brina ha 100 giorni»). Si mostra
sempre nella forma «3 Brumaio 312 (Seconda Era), ore 18».

## Il pulsante 📅: paragrafo o elemento intero

Il pulsante 📅 della barra degli strumenti apre un dialogo con **Data di**: «questo paragrafo»
(quello dove sta il cursore, anche un titolo o una voce di elenco) o «tutto l'elemento» (il campo
«Quando», con la data che c'è già); poi calendario, data, «Salva», «Togli la data». Un paragrafo
con una data ha un segno a margine («📅 3 Foglia 5 (Era del Sole)») e il 📅 della barra è
acceso. La data si lega all'id del paragrafo: resta se il paragrafo si sposta o si modifica,
si perde se il paragrafo si elimina.

## La linea del tempo

Si apre da **Vista → Linea del tempo**, dal menu ⋮ dello spazio o di un elemento (la linea del
calendario che vale lì), dal ⏳ accanto a un campo «Quando» (quella della data) o dal riquadro di
un calendario (la linea della sua famiglia). È una scheda come il grafo, una per spazio.

- **Quale linea**: se lo spazio ha più calendari fondamentali, in alto «Linea del tempo di» li
  elenca con il loro ambito («Calendario di Marte — Condizionati», «Calendario della Terra —
  tutto lo spazio»). Si vedono le date della famiglia scelta: quelle scritte nei suoi calendari
  e quelle senza calendario degli elementi del suo ambito.

- **Voci**: gli elementi con una data in un campo `story_date` (una voce per campo) e i
  paragrafi con una data. Sono in ordine sull'asse, e a parità di punto per titolo.
- **Linea principale**: a sinistra, ogni voce ha la data nel calendario fondamentale, anche
  quando è scritta in un aggiuntivo: si calcola dal punto sull'asse, precisa quanto la data
  scritta (una data con il solo anno resta un anno). Il punto di una data scritta in un
  aggiuntivo è tratteggiato. Poi il titolo (se c'è), il tipo («Scena», o «Scena · paragrafo»)
  e le prime due righe del testo: dell'elemento, o del paragrafo.
- **Linee parallele** (21–22 novembre 2026): una per ogni calendario aggiuntivo della famiglia,
  tra la linea principale e le schede, con il nome in testa. La linea c'è solo nel periodo che
  il calendario copre, da «inizia «…»» (l'anno d'inizio nel fondamentale e il primo anno
  dell'aggiuntivo) a «finisce «…»» se ha una fine. Su ogni voce di quel periodo la linea
  mostra la stessa data letta nell'aggiuntivo: con il punto pieno se è scritta lì, con un
  trattino se è calcolata. Esempio: un aggiuntivo che inizia nel 2034 con l'anno 0; «2 luglio
  3» scritto lì sta sulla linea principale come «2 luglio 2037».
- Le linee parallele si nascondono e si rimostrano dalle caselle con il loro nome in alto (la
  scelta resta nella scheda); nascoste, la data scritta in un aggiuntivo torna sotto quella
  principale, più chiara.
- Un **separatore per anno**: l'anno del fondamentale sulla linea principale, e quello di un
  aggiuntivo sulla sua linea quando cambia. Tra due voci lontane la barra si allunga un poco
  (in modo logaritmico, al più 80 pixel): le distanze si intuiscono senza perdere spazio.
- In un **pannello medio** le colonne si stringono; in uno **stretto** senza aggiuntivi la
  barra va a sinistra e la data sta sopra la scheda; in uno molto stretto le linee parallele
  spariscono e le loro date vanno sotto quella principale.
- **Filtri**: testo (titolo, righe, date) e «Paragrafi» per mostrare o no le date dei
  paragrafi.
- **Clic**: i dettagli dell'elemento nella colonna destra. **Doppio clic** o Invio: apre il
  testo in un pannello accanto, al paragrafo se è la data di un paragrafo.
- **In fondo**: le date che non trovano posto (calendario eliminato, fuori dal periodo, mese
  che non c'è più) con il motivo, e i problemi dei calendari.
- Si aggiorna da sola quando cambia qualcosa nello spazio.

Senza calendari la scheda lo dice e offre «Nuovo calendario…».

## Tabelle e ordinamento

Nella tabella di un tipo (`docs/schema.md`, «Viste per campo») una colonna `story_date` mostra
la data com'è scritta e si ordina sull'asse del suo fondamentale; date di fondamentali diversi
non si confrontano, quindi vanno per famiglia (nell'ordine in cui i fondamentali sono stati
creati). Le date che non trovano posto vanno in fondo.

## Esportazione

Nei metadati (frontespizio, front matter) un campo `story_date` si esporta come si legge, con i
nomi del calendario. Le date dei paragrafi restano fuori.

## API

| | |
|---|---|
| `GET /api/spaces/{id}/calendari?oggetto=` | i calendari che valgono per l'elemento (senza: tutti), dal più vicino: `{calendari: [{id, nome, fondamentale, famiglia, ambito, mesi, ere, avvisi}]}` |
| `GET /api/spaces/{id}/tempo?famiglia=&calendario=&vicino=` | la linea del tempo della famiglia (o di quella del calendario, o di quella che vale per l'elemento `vicino`; senza, la prima): `{families, family, calendars: [{id, name, fundamental, parent, span, warnings}], items: [{object, block, title, type, type_label, field, date, calendar, calendar_id, main, year, parallel: [{calendar, date, year, own}], pos, excerpt}], marks: [{calendar, name, kind: start/end, pos, main, year, date}], problems}`. `date` è com'è scritta, `main` nel fondamentale, `parallel` negli aggiuntivi che coprono il punto |
| `GET /api/spaces/{id}/objects/{oggetto}/date` | le date dell'elemento: `{date: [{blocco, valore, testo}], elemento: {valore, testo} \| null}` |
| `PUT /api/spaces/{id}/objects/{oggetto}/date` | la data dell'elemento intero («Quando»): `{testo, calendario}` o `{valore}`; `DELETE` la toglie |
| `PUT /api/spaces/{id}/objects/{oggetto}/date/{blocco}` | `{testo, calendario}` (scritta a mano) o `{valore}` (forma del file); come `GET` |
| `DELETE /api/spaces/{id}/objects/{oggetto}/date/{blocco}` | toglie la data |

Il campo «Quando» si scrive come gli altri campi: dal pannello (`POST …/fields` con `value` e
`calendario`) o con un `SetField` che porta la forma del file.

## Dove sta

- `crates/cs-schema/src/value.rs`: il genere `story_date` (forma e controlli che non
  dipendono dai calendari).
- `crates/cs-core/src/calendario.rs`: calendari dagli elementi, per famiglia
  (`Core::calendars` → `SpaceCalendars`, `Core::families_for`, `Core::default_family`), lettura
  e scrittura delle date, punto sull'asse, date dei paragrafi e dell'elemento
  (`set_block_date`, `set_object_date`), linea del tempo.
- `crates/cs-web/src/viste.rs`: le API; `crates/cs-web/src/ui.rs`: il campo nel pannello e il
  riquadro del calendario.
- `web/src/tempo.js` (la scheda), `web/src/datestoria.js` (il segno a margine), il dialogo 📅 in
  `web/src/main.js`.

## Prove

- `cs-core`: `calendario::tests` (mesi, ere, lettura e scrittura, ore; calendario aggiuntivo
  allineato al fondamentale, periodo coperto, andata e ritorno sull'asse),
  `calendari_date_della_storia_e_linea_del_tempo` (il fondamentale dello spazio con un
  aggiuntivo dentro e il fondamentale di un progetto; «Quando», data di un paragrafo e di un
  personaggio; nel progetto vale il suo calendario; due linee del tempo separate; tabella).
- `web/test/viste.test.js`: la distanza sulla barra.
- `calendario_aggiuntivo_sulla_linea_principale`: un aggiuntivo che inizia nel 2034 con l'anno
  0; «2 luglio 3» è il 2 luglio 2037 sulla linea principale, con il segno d'inizio.
- `web/e2e/calendario.cjs`: nel browser, dai calendari alla linea del tempo con la linea
  parallela degli Elfi (date scritte e calcolate, inizio e fine, nascondere la linea),
  passando per il campo «Quando» e il pulsante 📅 (paragrafo ed elemento intero nel progetto),
  fino alla linea del tempo del progetto.

## Numeri fuori scala (14 dicembre 2026)

Una data con un anno oltre `NUMERO_MAX` (10^12) in valore assoluto, con mese o giorno che non stanno in `u32` o con un'ora non finita o negativa si rifiuta; i calcoli dei giorni saturano invece di andare in overflow, anche per una data già nel file, e le ore di un calendario si riportano tra 1 e 1 000 000.
