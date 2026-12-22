# Revisione, autori e versioni (fase 9)

Stato: **decisa e fatta il 10 novembre 2026**: cronologia, versioni con nome e colori per
autore (9.1 e 9.2), suggerimenti e modalità revisione (9.3), unione guidata dei conflitti
(9.4), più rinomina, eliminazione ed esportazione delle versioni e la revisione per le
modifiche esterne. Le decisioni sono nella sezione "Decisioni"; l'esplorazione delle
soluzioni resta sotto, per memoria.

## Decisioni (10 novembre 2026)

1. **Archivio per blocchi** (soluzione 3), in file JSONL.
2. **Le revisioni nascono per quantità di modifiche, non per tempo.**
   - Una modifica è *sostanziale* quando le parole aggiunte più quelle tolte dall'ultima
     revisione arrivano al 5% delle parole del testo, con un minimo di 100 e un massimo di 500
     (un capitolo di 3.000 parole: 150; un testo di 100.000: 500). Spostare blocchi non conta.
   - In più, **una revisione al giorno**: il primo salvataggio di un giorno chiude le
     modifiche ancora in sospeso dei giorni prima.
   - **Nessun diradamento nel tempo**: le revisioni sono già poche.
   - L'utente **salva una versione con un nome quando vuole**, dal menu.
3. **Il ripristino riguarda solo il testo** (campi e relazioni restano quelli attuali).
   Prima di ripristinare si confronta con il testo attuale; il testo sostituito resta nella
   cronologia.
4. **La cronologia la vede solo chi modifica** (editor e proprietario; nei documenti con un
   ruolo, chi è editor di quel documento).
5. **Niente varianti**: bastano le versioni con nome, che si vedono esplorando la cronologia.
6. **Colori per autore** con "Mostra gli autori", solo per proprietario ed editor.
7. **Esportazione in git e sincronizzazione** più avanti (fase 10).

## Com'è fatto (9.1 e 9.2)

- `cs-store/src/history.rs`: l'archivio su disco (`history/<id>/revisions.jsonl`,
  `blocks.jsonl`, `state.json`), spostato con l'oggetto nel cestino e cancellato con
  l'eliminazione definitiva.
- `cs-core/src/history.rs`:
  - ogni salvataggio di un testo passa da `record_history` (chiamata dentro `persist`; un
    errore della cronologia non fa mai fallire il salvataggio);
  - aggiorna gli autori dei blocchi (`state.json`) e decide se nasce una revisione;
  - tipi di revisione: `start` (il testo iniziale: un oggetto nato con un testo, come da
    un'importazione, o scritto prima che ci fosse la cronologia), `auto` (modifiche
    sostanziali), `daily` (una al giorno), `version` (con nome e nota), `restore` (il testo
    prima di un ripristino);
  - `history`, `revision`, `diff_revisions` (per blocco, e per parole dentro i blocchi
    cambiati), `save_version`, `restore_revision`, `block_authors`; tutto richiede di poter
    modificare il documento;
  - l'ultima revisione di ogni oggetto toccato si tiene in memoria, per decidere senza
    rileggere l'archivio a ogni salvataggio.
- API:

| Metodo e percorso | Cosa fa |
|---|---|
| `GET …/objects/{id}/history` | revisioni dalla più recente (tipo, nome, nota, autori con il nome, parole, parole cambiate) e la soglia attuale |
| `GET …/objects/{id}/history/{rev}` | l'oggetto com'era |
| `GET …/objects/{id}/history/{rev}/diff[?to=rev]` | confronto con il testo attuale (o con un'altra revisione) |
| `POST …/objects/{id}/history/versions` `{name, note}` | salva una versione con nome |
| `POST …/objects/{id}/history/{rev}/restore` | ripristina il testo |
| `GET …/objects/{id}/authors` | chi ha scritto ogni blocco, con nome e data |

- Interfaccia:
  - **Cronologia e versioni…** nei dettagli del documento, nel menu ⋮ dell'albero e nel menu
    File (documento attivo). A sinistra: il testo attuale, le versioni salvate, poi tutte le
    revisioni per giorno. A destra: *Confronta con il testo attuale* (blocchi uguali
    riassunti, parole aggiunte e tolte evidenziate) o *Leggi questa versione*;
    *Ripristina questo testo…* chiede conferma.
  - **Salva una versione…** nello stesso dialogo, nel menu ⋮ e nel menu File.
  - **Vista → Mostra gli autori**: un bordo del colore dell'autore accanto a ogni blocco, con
    nome e data al passaggio del mouse; la scelta si ricorda; si aggiorna dopo i salvataggi.
  - Nei dettagli, in modalità server e nell'app per gli spazi condivisi: "Modificato … da Bruno" (per chi modifica; vedi `docs/sincronizzazione.md`, «Chi ha cambiato che cosa»).
- Test:
  - `cs-core`: cronologia, versioni, confronto, ripristino del solo testo, cestino;
    revisione giornaliera, autori, permessi, eliminazione definitiva; testo iniziale;
  - `cs-web/tests/server_mode.rs`: cronologia e autori negati al lettore;
  - e2e `cronologia.cjs` (revisione automatica, versione con nome, confronto, lettura,
    ripristino e suo annullamento, colori per autore) e `utenti.cjs` (niente cronologia per
    il lettore).

## Com'è fatto (9.3 e 9.4)

### Suggerimenti

- **Un suggerimento è un commento** (tipo `commento`) con un campo `proposta`:
  `{azione: modifica|eliminazione|inserimento, prima, prima_hash, dopo, nuovi,
  dopo_il_blocco}`. Così eredita ancora al blocco, risposte, permessi, file su disco e
  pannello dei commenti senza un tipo nuovo. Lo `stato` ha in più `accettato` e
  `rifiutato`; `deciso_da` e `deciso_il` dicono chi e quando (nuovi campi in `nucleo.json`).
- Una proposta aperta per autore e blocco: una seconda proposta sullo stesso blocco
  sostituisce la prima (upsert).
- Può suggerire chi può commentare (commentatore in su). Accetta o rifiuta solo l'autore:
  il proprietario, o l'editor che ha creato il documento (`created_by`; `Core::can_edit_text`).
  **Negli altri documenti l'editor non cambia il testo direttamente**: per lui la modalità
  revisione è sempre attiva e non si esce (il server rifiuta le operazioni sui blocchi con
  403). L'editor cambia ancora campi, relazioni e struttura, ma non elimina documenti.
  Anche ripristinare una revisione è dell'autore.
- Chi ha proposto vede "Ritira la modifica", nel testo e nei dettagli: la proposta si
  cancella. Nei dettagli la riga dice chi propone e, dopo, chi ha deciso ("Accettato da
  Anna: bruno proponeva di modificare").
- Un suggerimento accettato o rifiutato non è più un commento sul testo: il blocco non resta
  evidenziato.
- **Accettare** applica le operazioni come una modifica normale; non crea una revisione
  propria, ma i blocchi cambiati sono attribuiti a chi ha suggerito (autori e revisione
  successiva). Se il blocco è cambiato dopo la proposta, il server risponde 409 e l'app
  unisce a tre vie (base = `prima` della proposta, la proposta, il testo attuale): se non
  ci sono conflitti accetta il risultato unito, altrimenti apre il dialogo di unione.
- Rifiutare archivia: il suggerimento resta nei dettagli con "Rifiutato:".
- "Accetta tutti" / "Rifiuta tutti" nei dettagli; quelli in conflitto restano aperti e si
  contano nel messaggio.
- **Proposte sul documento** (12 novembre 2026, fase 11.3), senza blocco: stanno nei
  dettagli, non nel testo.
  - `campo`: `{azione: campo, campo, valore_prima, valore}`. Il valore si controlla con lo
    schema del tipo quando si propone; una proposta che non cambia niente si rifiuta. Una
    seconda proposta sullo stesso campo aggiorna la prima. Se il campo è cambiato dopo la
    proposta, accettare risponde 409 (`changed`) e l'app chiede «Accetta comunque»
    (`{"forza": true}`).
  - `oggetto`: `{azione: oggetto, tipo, campi, nuovi, genitore}`: un elemento nuovo (per
    esempio una scheda personaggio) che si crea solo all'accettazione, sotto `genitore` (al
    primo livello se non c'è più). Dopo, `creato` è l'id dell'elemento («Apri l'elemento
    creato» nei dettagli). Ogni proposta di oggetto è a sé.
  - Le scrivono l'AI (`proponi_campo`, `proponi_oggetto`) e, per i campi, le persone in
    modalità revisione dal pannello dei dettagli (sotto, «Spostamenti, campi e titoli»).

### Modalità revisione

- Pulsante ✎ nella barra (per il commentatore è con il pulsante commento l'unico attivo;
  per l'editor è sempre acceso).
  In modalità revisione l'editor non salva: le modifiche restano in sospeso finché si
  preme "Invia i suggerimenti" (oppure "Scarta"). Una scelta esplicita evita una pioggia di
  proposte a ogni tasto e permette di ripensarci.
- Le modifiche diventano una proposta per blocco (`opsToProposals`): i blocchi nuovi
  consecutivi sono un solo inserimento. Gli spostamenti (dal 23 novembre) si calcolano
  dall'ordine dei blocchi prima e dopo (`moveProposals`): restano fermi i blocchi della
  sottosequenza crescente più lunga, gli altri si sono spostati, e quelli vicini sono una
  proposta sola. Così spostare il primo blocco in fondo è «sposta A dopo C», non «sposta B e
  C all'inizio».
- Nel testo i blocchi con suggerimenti aperti sono evidenziati e sotto ognuno c'è il
  riquadro con le parole aggiunte e tolte, e Accetta/Rifiuta per chi può decidere.

### Unione guidata dei conflitti (9.4)

- Si fa nell'app (`web/src/merge.js`): confronto a tre vie per parole (spazi e punteggiatura
  sono parole a sé; la formattazione resta). Base = il testo su cui l'utente ha iniziato a
  scrivere, che l'app ha già: non serve chiederlo all'archivio.
- `rebase` lavora su tutto il documento: i blocchi toccati da uno solo dei due si prendono
  da quella parte, così non si annullano le modifiche dell'altro.
- Nel banner del conflitto, "Unisci le modifiche…" è la scelta principale: se le modifiche
  sono in punti diversi si uniscono da sole ("Modifiche unite"); altrimenti un dialogo
  chiede per ogni punto: la mia, quella salvata o entrambe. Restano "Copia il mio testo" e
  "Scarta le mie e carica la versione salvata".

### Versioni, modifiche esterne

- Rinominare una versione (nome e nota) può chi modifica; eliminarla solo il proprietario
  (riscrive `revisions.jsonl` in modo atomico e compatta `blocks.jsonl`).
- "Esporta…" su una revisione apre il dialogo di esportazione con quella revisione
  (`?rev=`), solo per quel documento.
- Un file cambiato fuori dall'app, quando l'indice lo rilegge, lascia una revisione
  `external` ("Modifica esterna") e gli autori dei blocchi cambiati si azzerano.

- Quando cambia lo stato di un suggerimento, l'app rilegge anche il testo; tornando alla
  finestra rilegge testi e commenti aperti, nel caso qualche evento sia andato perso.

### API

- `PATCH|DELETE /api/spaces/{s}/objects/{id}/history/{rev}`
- `POST /api/spaces/{s}/objects/{id}/suggestions` `{proposte}`; `…/suggestions/accept-all`,
  `…/suggestions/reject-all`
- `POST /api/spaces/{s}/suggestions/{sid}/accept` (corpo facoltativo `{block, base}` con il
  blocco unito dall'app), `…/reject`
- `GET …/export?…&rev=<revisione>`

### Prove

- `cs-core`: `suggerimenti_proposti_accettati_rifiutati`,
  `versioni_rinominate_eliminate_e_modifiche_esterne`; `web/test/merge.test.js`;
- e2e `revisione.cjs` (unione automatica e guidata, modalità revisione, accettazione dal
  testo, suggerimento su testo cambiato, rifiuta tutti, versioni) e `utenti.cjs` (il
  commentatore suggerisce, la proprietaria accetta).

### Spostamenti, campi e titoli (23 novembre 2026)

- **Spostamento** (`spostamento`): `{blocchi, dopo_il_blocco, etichetta, etichetta_dove}`,
  uno o più blocchi consecutivi da mettere dopo un blocco (all'inizio senza). Ancorato al
  primo blocco spostato; una seconda proposta della stessa persona che sposta lo stesso
  primo blocco aggiorna la prima. Uno spostamento che lascia tutto com'è, o un blocco dopo sé
  stesso, si rifiuta. Accettare sposta i blocchi che ci sono ancora; se il punto d'arrivo non
  c'è più, non si applica (si rifiuta e si sposta a mano). Le etichette (l'inizio del primo
  blocco e di quello d'arrivo, 60 caratteri) descrivono la proposta anche dopo.
- **Nell'editor**: in modalità revisione si trascina un capitolo nella Struttura dei
  dettagli (anche da commentatore), o si taglia e incolla: lo spostamento resta nell'editor e
  parte con «Invia i suggerimenti». Nel testo i blocchi da spostare sono evidenziati, il
  riquadro dice «↕ questo blocco e quello che segue all'inizio del testo» (o «dopo «…»»), e
  nel punto d'arrivo c'è il segno «↳ qui andrebbe «…»».
- **Campi e titolo dai dettagli**: con il ✎ acceso (non per l'editor, che i campi li cambia
  direttamente) i campi del documento nei dettagli si possono cambiare anche da commentatore,
  e ogni cambiamento diventa una proposta di campo (`POST /ui/spaces/{s}/objects/{id}/fields/proponi`,
  lo stesso modulo di `…/fields`, con le stesse conversioni: numeri, date, date della storia).
  Il titolo è il campo `titolo` (o `nome`). Il resto dei dettagli resta com'è. Sotto il campo
  compare la proposta aperta («✎ Bruno propone: La valle nascosta») con Accetta e Rifiuta per
  l'autore, Ritira per chi l'ha fatta. Si propongono anche «Quando» e i campi liberi che
  l'elemento ha già (il valore resta testo).
- Prove: `cs-core` (`proposte_di_spostamento`, `proposte_di_campo_e_di_elemento_nuovo`),
  `web/test/suggestions.test.js`, e2e `modelli-revisione.cjs`.

### Dividere un documento (6 dicembre 2026)

Nel menu ⋮ di un oggetto di un tipo con un testo (le righe dell'albero hanno `data-has-text`),
**Dividi…** spezza il testo in figli a ogni titolo di un livello
scelto (1–6) o a ogni cambio di scena. Serve soprattutto per un manoscritto arrivato in un solo
documento (importato o incollato). Non usa l'AI.

- **Il dialogo** mostra solo gli stacchi presenti nel testo, con quanti sono (il predefinito è
  il titolo di livello più alto), il tipo dei figli (quelli che lo schema prevede per il tipo
  del documento, con un testo) e l'anteprima dei pezzi con le parole. L'anteprima viene dal
  server, così le regole stanno in un posto solo: `cs_model::split_body`.
- **I figli** vanno in fondo a quelli già presenti, nell'ordine del testo. Il titolo è il testo
  del titolo-stacco, che non viene ripetuto nel testo del figlio; con il cambio di scena è
  «Scena 1», «Scena 2»… Il testo è una copia con id di blocco nuovi (`unione::fresh_copy`, come
  «Duplica»). Il testo prima del primo stacco resta nel documento e basta.
- **Il documento resta intero**: per ogni figlio una proposta di eliminazione dell'intervallo
  dei suoi blocchi, stacco compreso, a nome di chi divide. Nel testo i blocchi sono evidenziati
  come da eliminare, con un riquadro «Hai proposto di eliminare N blocchi, copiati in «Uno»» e
  il pulsante **Apri «Uno»** per confrontare in un pannello accanto. Accettarla toglie quei
  blocchi; rifiutarla toglie solo la proposta (il figlio resta).
- **La proposta d'intervallo** è `Eliminazione` con `blocchi` (consecutivi, in ordine),
  `prime` (i blocchi com'erano) e `copiati_in` (il figlio); `etichetta` è il titolo del figlio,
  anche «Scena 2» per le scene (lo passa «Dividi…»; senza, l'inizio del primo blocco). Nel
  pannello dettagli il collegamento al figlio dice anch'esso «Apri «Uno»». Accettando, i blocchi già tolti a mano si saltano; se
  qualcuno è cambiato dopo la divisione serve la conferma (`forza`, 409 `changed`).
  Il campo `prima` resta vuoto apposta: un'app più vecchia, che elimina da `prima`, rifiuta la
  proposta («proposta senza base») invece di eliminare un solo blocco.
- **O tutto o niente**: se la divisione si ferma a metà, i figli già creati vanno nel cestino.
  Se nemmeno il cestino riesce (lo spazio non si può più scrivere), l'errore lo dice con quanti
  figli restano nell'albero, da eliminare a mano (`core-divisione-figli-rimasti`). Questo caso
  non ha una prova: non si riesce a far fallire il cestino subito dopo che la creazione è riuscita.
- **API**: `POST /api/spaces/{space}/objects/{id}/dividi` con
  `{ marcatore: "titolo:2" | "scena", tipo, anteprima }`; l'anteprima risponde
  `{ marcatori, marcatore, prima, pezzi, tipi }`, la divisione `{ figli, proposte }`.
- Si divide un livello per volta: per parti e capitoli, prima ai titoli 1, poi ogni parte ai
  titoli 2.

Prove: `crates/cs-model/src/split.rs` (le regole), `crates/cs-core/src/tests.rs`
(`eliminare_un_intervallo`, `intervallo_*`, `dividere_*`, `scene_numerate`, `anteprima`),
`crates/cs-web/tests/api.rs` (`dividere_*`, `righe_dell_albero_con_il_testo`), `web/e2e/dividi.cjs`.

### Resta da fare

Niente: le proposte sulle relazioni (collegare o scollegare un elemento) e sul tipo sono state
tolte dal piano il 29 novembre 2026.

Fatti il 29 novembre:

- **Stato dei commenti da commentatore.** Un commentatore risolve o riapre anche i commenti
  degli altri, con una nota di stato (una risposta con `"imposta_stato"`) che le altre app
  applicano al commento; nei dettagli si vede «X ha risolto il commento»
  (`docs/condivisione.md`, «Lo stato dei commenti da commentatore»).
- **La cronologia a chi riceve dei documenti da editor**, chiusa con le chiavi della
  generazione di ogni revisione (`docs/condivisione.md`, «La cronologia a chi riceve dei
  documenti»). La regola 4 sopra vale anche lì: lettori e commentatori non la vedono.

L'esportazione in git è fatta: `docs/esportazione.md`, «Archivio git».

Fatti il 17 novembre:

- La revisione «del giorno» guarda il giorno nel fuso orario del computer (`jiff`), non in
  UTC: una modifica alle 0:30 di notte è del giorno nuovo.
- La cronologia si sincronizza con gli spazi (fase 10.9, `docs/sincronizzazione.md`): le
  revisioni nate su un altro computer dicono da quale.
- **Paragrafi uniti.** Unendo due paragrafi pieni (Canc alla fine del primo, ← all'inizio del
  secondo) resta l'id del primo, e i commenti (e i suggerimenti) del secondo si spostano sul
  primo con l'intervallo spostato della lunghezza del primo (`Core::reanchor_merged`): non
  restano staccati. Con una riga vuota in mezzo l'editor toglie la riga vuota e il paragrafo
  tiene il suo id. Anche i riferimenti `[[…]]` al **secondo** paragrafo, negli altri documenti
  dello spazio che chi unisce può modificare, passano al primo: si riscrivono quei documenti
  (un editor aperto su di loro si ricarica). Nello stesso documento il riferimento non si
  riscrive (l'editor aperto lo rimetterebbe com'era): lì, come negli altri casi, la cache
  ricorda che il secondo è finito nel primo (`block_aliases`), e il riferimento si risolve
  finché la cache non si ricostruisce. Prove: `cs-core` (`paragrafi_uniti_tengono_i_commenti`,
  `paragrafi_uniti_i_riferimenti_al_secondo_vanno_sul_primo`) e e2e `unione-paragrafi.cjs`.

## Esigenze

1. **Chi ha cambiato cosa.** Oggi, se un editor modifica un testo, la modifica è salvata ma
   non si vede di chi è.
   - Il file ha già `updated_by`, ma è solo l'ultimo autore dell'intero file: un salvataggio
     di Anna cancella la traccia di quello di Bruno.
   - L'interfaccia non lo mostra.
   - Non c'è nessuna cronologia.
2. **Suggerimenti e modalità revisione** (già previsti in `scrivistorie-formato.md`): un
   correttore propone modifiche che l'autore accetta o rifiuta.
3. **Versioni di un oggetto.** L'autore vuole tenere una versione vecchia di un testo e
   continuare a lavorare su quella nuova.
   - Le versioni vecchie non compaiono nella colonna sinistra né nel grafo.
   - Si raggiungono come *versioni di quell'oggetto*.
4. **Unione guidata dei conflitti** (fase 9 nel README): quando due persone cambiano lo stesso
   blocco, serve vedere il testo da cui si era partiti.

Le esigenze 1, 3 e 4 hanno la stessa radice: **serve conservare gli stati passati degli
oggetti, con chi li ha prodotti**. Conviene risolverle con un solo meccanismo.

## Tre concetti da tenere distinti

| Concetto | Chi lo crea | A cosa serve | Esempi altrove |
|---|---|---|---|
| **Cronologia automatica** | l'app, da sola, mentre si scrive | tornare indietro, vedere chi ha cambiato cosa, recuperare un errore | cronologia di Google Docs; "data history" di SiYuan; "file recovery" di Obsidian |
| **Versione con nome** | l'autore, con un comando ("Salva una versione…") | fissare uno stato ("Prima stesura", "Inviata all'editore") e continuare | "Snapshots" di Scrivener; versioni con nome di Google Docs |
| **Variante** | l'autore, se vuole due testi vivi | due versioni alternative di una scena, entrambe nell'albero | "Duplica" |

Una versione con nome è semplicemente un punto della cronologia a cui si dà un nome, e che
quindi non si cancella mai.

### "Salvare le modifiche in un nuovo file": quale oggetto resta vivo?

Ci sono due modi di intendere "tengo la vecchia e salvo le modifiche in un nuovo file".

- **A: l'oggetto resta lo stesso, la vecchia versione va nell'archivio.** Consigliato.
  - L'id resta quello: riferimenti `[[…]]`, relazioni, commenti, permessi sui documenti e
    posizione nell'albero continuano a funzionare senza toccare niente.
  - La versione vecchia è una copia congelata, raggiungibile da "Versioni".
- **B: nasce un oggetto nuovo per il testo nuovo, il vecchio si nasconde.** Sconsigliato.
  - Tutto ciò che puntava al vecchio id andrebbe spostato: menzioni in altri testi, relazioni,
    commenti ancorati ai blocchi, ruoli sui documenti.
  - Oppure resterebbe a puntare alla versione vecchia, che di solito non è ciò che si vuole.

La proposta adotta **A**. Il caso "voglio due testi vivi" è la **variante**: un oggetto nuovo,
con id nuovi, visibile nell'albero e collegato all'originale.

## Le soluzioni possibili per conservare gli stati passati

### 1. Copie numerate o datate accanto al file

Per esempio `versions/<id>/2026-11-10T10-44_prima-stesura.json`, fuori da `objects/` così
indice e watcher non le vedono.

- **Pro**
  - semplicissimo;
  - leggibile a occhio, apribile da fuori;
  - ricalca gli snapshot di Scrivener.
- **Contro**
  - ogni versione è una copia intera: con una cronologia automatica (un salvataggio ogni
    pochi secondi di pausa) lo spazio cresce in fretta;
  - non dice chi ha cambiato quale blocco;
  - confronti e unioni vanno costruiti comunque;
  - pulizia e diradamento sono a mano.
- **Verdetto**: va bene *solo* per le versioni con nome. È un primo passo possibile, ma non
  risolve autori, cronologia e conflitti.

### 2. Git integrato

Due varianti:

- **(a)** un repository con la cartella dello spazio come area di lavoro;
- **(b)** git usato solo come archivio interno: un repository nudo in
  `spaces/<s>/history.git`, in cui l'app scrive direttamente blob, alberi e commit, senza area
  di lavoro né indice.

Le librerie disponibili:
- `git2`, che lega libgit2 in C (0.21);
- `gix` (gitoxide), Rust puro: sa creare commit e alberi, diff tra alberi e diff di righe; la
  sua lista delle funzioni ha un "merging" senza dettagli e il push poco descritto.

- **Pro**
  - formato standard, compressione delta ottima, strumenti esterni (`git log`, `gitk`);
  - un commit ha naturalmente autore, data e messaggio;
  - un tag è una versione con nome;
  - in teoria potrebbe servire anche alla sincronizzazione.
- **Contro**
  - **Granularità sbagliata.**
    - Git ragiona per file e per righe, Scrivistorie per oggetti e per blocchi con id.
    - Il nostro JSON è annidato: un `git blame` per righe non corrisponde ai blocchi.
    - Confronti, autori per blocco e unione a tre vie andrebbero comunque riscritti sopra
      git, al livello dei blocchi.
  - **Troppi commit.**
    - L'editor salva dopo 600 ms di pausa: un commit per salvataggio vuol dire migliaia di
      commit al giorno.
    - Vanno raggruppati, e raggruppare dopo vuol dire riscrivere la storia.
  - **Cancellare è difficile.**
    - "Elimina definitivamente" (cestino) e il diradamento della cronologia vecchia richiedono
      di riscrivere commit e fare `gc`.
    - In git è pesante e rischioso; in un archivio nostro è cancellare righe.
  - **Permessi.**
    - Un repository per spazio contiene la storia di tutti i documenti.
    - Chi vede solo alcuni documenti (ruoli sui documenti) va filtrato comunque dal server.
    - Git non aiuta.
  - **Convivenza con il git dell'utente.**
    - Chi tiene la cartella dati sotto git (o Syncthing, Dropbox) si troverebbe un secondo
      repository dentro il primo, oppure dovrebbe escluderlo.
    - La variante (a) è peggio ancora: due programmi che scrivono nella stessa area di lavoro.
  - **Dipendenza e peso.** libgit2 in C (compilazione, binario) oppure gix, ancora in parte
    incompleto per merge e push.
  - **Sincronizzazione.** È già deciso che passi per l'API, per spazio, con spazi cifrati end
    to end: git non è il canale.
- **Verdetto**: possibile, ma il valore che conta (autori per blocco, confronti per blocco,
  unione a tre vie, filtri per permesso, cancellazione, diradamento) va comunque scritto
  sopra. Si paga la dipendenza senza risparmiare il lavoro.
  - Ha senso come **esportazione**: "esporta la cronologia come repository git", per chi
    vuole gli strumenti di git.
  - E bisogna fare in modo che la cartella della cronologia si possa escludere dal git
    dell'utente.

### 3. Archivio delle revisioni per blocchi, con impronte di contenuto (consigliato)

È l'idea di git applicata al nostro formato. I blocchi sono già normalizzati in modo canonico
e hanno già un'impronta BLAKE3, la stessa che usano le operazioni (`base`) per i conflitti.

- Ogni **versione di un blocco** si salva una sola volta, indicizzata dalla sua impronta.
- Ogni **revisione di un oggetto** è un elenco leggero:
  - chi, quando, perché;
  - tipo, campi, relazioni;
  - l'elenco delle impronte dei blocchi in ordine.

Una revisione che cambia un paragrafo su trecento aggiunge un paragrafo e una riga di elenco,
non una copia del testo.

- **Pro**
  - **Autori per blocco gratis**: chi ha scritto un blocco è l'autore della prima revisione in
    cui compare la sua impronta attuale.
  - **Confronti per blocco**: due revisioni si confrontano per impronte (blocchi aggiunti,
    tolti, spostati, cambiati). Dentro un blocco cambiato si fa un confronto per parole.
  - **Unione a tre vie vera**: un `update_block` in conflitto porta `base`, l'impronta da cui
    il client era partito. Il server ritrova nell'archivio il testo di quell'impronta e può
    mostrare *base / tua / sua*. Oggi la base non si ritrova.
  - **Suggerimenti**: un suggerimento salva le impronte su cui si basa. Accettandolo, anche se
    il testo è cambiato, l'archivio dà il testo di partenza per il confronto.
  - **Deduplicazione**: versioni con nome, revisioni automatiche e ripristini condividono i
    blocchi uguali.
  - **Cancellare è facile**: diradare vuol dire togliere righe di revisione e poi i blocchi
    non più usati.
  - **Permessi**: l'archivio è per oggetto, quindi i ruoli sui documenti valgono così come
    sono.
  - **Sincronizzazione**: le revisioni sono solo aggiunte e indirizzate per contenuto, quindi
    unire due cronologie è unire due insiemi.
  - **Nessuna dipendenza nuova.** I file restano leggibili (JSON per riga).
- **Contro**
  - Va scritto e mantenuto da noi: formato, scrittura, diradamento, pulizia dei blocchi orfani.
  - Non si guarda con gli strumenti di git (rimedio: l'esportazione in git).
- **Verdetto**: consigliato. Copre cronologia, versioni con nome, autori, suggerimenti e
  conflitti con un solo meccanismo, sopra ciò che il formato ha già.

### 4. Registro delle operazioni (event sourcing)

Si salva ogni gruppo di operazioni dell'API (`insert_block`, `update_block`, …) con l'autore,
e lo stato passato si ricostruisce rigiocandole.

- **Pro**
  - autore e momento di ogni singola modifica;
  - è lo stesso linguaggio dei suggerimenti.
- **Contro**
  - per vedere uno stato vecchio bisogna rigiocare tutto dall'ultimo stato completo salvato;
  - le modifiche fatte fuori dall'app (file cambiati a mano, sincronizzazione) non sono
    operazioni e andrebbero ricostruite da un confronto;
  - un errore nel rigioco corrompe la storia.
- **Verdetto**: non come archivio principale. Le operazioni restano dove servono: nei
  suggerimenti, che *sono* operazioni proposte.

### 5. CRDT (Automerge, Yjs, Loro)

Cronologia completa e autore per ogni carattere, ma impone un formato di documento diverso. È
stato escluso per scelta ("il lavoro condiviso è asincrono… niente CRDT"). **Escluso.**

### Riepilogo

| | Copie | Git integrato | Archivio per blocchi | Registro operazioni |
|---|:-:|:-:|:-:|:-:|
| Versioni con nome | ✓ | ✓ (tag) | ✓ | ✓ (con stati completi salvati) |
| Cronologia automatica | spazio ✗ | commit da raggruppare | ✓ | ✓ |
| Chi ha scritto un blocco | ✗ | per righe, da adattare | ✓ | ✓ |
| Base per unione a tre vie e suggerimenti | ✗ | da adattare | ✓ | ✓ |
| Cancellare e diradare | facile | difficile | facile | difficile |
| Permessi per documento | ✓ | da filtrare | ✓ | ✓ |
| Dipendenze nuove | no | libgit2 o gix | no | no |
| Leggibile da fuori | ✓ | con git | JSON per riga | JSON per riga |

## Proposta

### Formato su disco

La cronologia sta nello spazio, accanto agli oggetti, fuori da `objects/`: indice, watcher,
albero, grafo e ricerca non la vedono.

```text
spaces/<space>/
  objects/<id>.json              l'oggetto vivo, come oggi
  history/<id>/revisions.jsonl   una riga per revisione, solo aggiunte
  history/<id>/blocks.jsonl      una riga per versione di blocco: {"h": impronta, "b": blocco}
```

Una riga di `revisions.jsonl`:

```json
{"rev":"019a…","at":"2026-11-10T09:44:12Z","by":["<uuid bruno>"],"kind":"auto",
 "type":"capitolo","fields":{"titolo":"Uno"},"rel":{},
 "blocks":["9f2c…","41ab…","…"],"words":3120}
```

- **`kind`** dice da dove viene la revisione:
  - `auto`: salvataggi normali, raggruppati;
  - `version`: una versione con nome, con `name` e `note`;
  - `restore`: lo stato salvato prima di un ripristino, così il ripristino si annulla;
  - `suggestion`: un suggerimento accettato; `by` contiene chi l'ha proposto e chi l'ha accettato;
  - `external`: un file cambiato fuori dall'app, visto dal watcher, senza autore;
  - `import`;
  - `create`.
- **`blocks`** sono le impronte dei blocchi di primo livello in ordine. Una lista con figli è un
  blocco solo, come oggi per l'impronta.
- La cartella `history/<id>/` **segue l'oggetto**: va nel cestino con lui, torna con il
  ripristino, si cancella con "Elimina definitivamente".
- Gli spazi cifrati (fase 10) cifreranno anche i blocchi della cronologia. Le impronte vanno
  calcolate sul testo cifrato, o con una chiave, per non svelare il contenuto: da decidere
  insieme alla cifratura.

Variante possibile: un unico `history.db` SQLite per spazio. È più robusto con molti oggetti
e più facile da interrogare, ma è un file binario, mentre finora i dati sono file leggibili e
SQLite è solo la cache ricostruibile. **Proposta: file JSONL**; si può passare a SQLite più
avanti senza cambiare l'API.

### Quando nasce una revisione

Vedi "Decisioni", punto 2: per quantità di modifiche (5% delle parole, tra 100 e 500), una al
giorno, a mano con un nome, prima di un ripristino, e il testo iniziale. Nessun diradamento.

### Autori

- **Per oggetto**: "Ultima modifica: Bruno, oggi alle 10:32". Si legge già da `updated` e
  `updated_by`: basta mostrarlo nei dettagli, anche subito.
- **Per blocco**:
  - la cache calcola dalla cronologia chi ha scritto la versione attuale di ogni blocco e
    quando, in una tabella `block_authors`;
  - si ricalcola quando cambia `revisions.jsonl`;
  - nell'editor, un comando "Mostra gli autori" colora il bordo dei blocchi per autore, con
    il nome al passaggio del mouse;
  - nella colonna destra: "Scritto da Anna, modificato da Bruno il 10 novembre".
- **Nelle versioni**: ogni revisione nell'elenco ha autori, data, parole aggiunte e tolte.

### Versioni con nome e varianti (l'esigenza 3)

- **"Salva una versione…"**, dal menu ⋮ del documento o dalla barra:
  - si dà un nome ("Prima stesura") e una nota facoltativa;
  - nasce una revisione `version`;
  - si continua a scrivere sullo stesso oggetto.
- **Pannello "Versioni"**, una sezione nella colonna destra o una scheda. Elenca:
  - le versioni con nome, in alto;
  - la cronologia automatica raggruppata per giorno.

  Su ogni voce:
  - **Apri**: la versione in una scheda in sola lettura, con la fascia «Versione "Prima
    stesura" del 3 novembre»;
  - **Confronta con l'attuale** (o tra due versioni): blocchi aggiunti, tolti o spostati;
    dentro i blocchi cambiati, le parole aggiunte e tolte;
  - **Ripristina**:
    - il testo attuale diventa una revisione `restore`, quindi si annulla;
    - si può ripristinare tutto o un solo blocco dal confronto;
    - campi e relazioni si ripristinano solo se si sceglie;
  - **Esporta** quella versione, con lo stesso dialogo di esportazione;
  - **Rinomina** o **elimina** una versione con nome (il proprietario).
- Le versioni **non compaiono** in albero, grafo, ricerca, collegamenti e menzioni. Un
  riferimento a un blocco porta sempre all'oggetto vivo.
- I commenti stanno sull'oggetto vivo. Aprendo una versione si vedono quelli i cui blocchi
  esistono ancora in quella versione.

### Suggerimenti e modalità revisione

Come in `scrivistorie-formato.md`, con l'archivio a sostegno.

- **Il suggerimento** è un oggetto del nucleo (`suggerimento`), fuori dall'albero come i
  commenti. Contiene:
  - le operazioni proposte (`update_block`, `insert_block`, …);
  - le impronte di partenza dei blocchi (`base`);
  - autore e stato (`aperto`, `accettato`, `rifiutato`).
- **Modalità revisione**:
  - un interruttore nella barra dell'editor;
  - attivo, le modifiche diventano suggerimenti invece di essere scritte;
  - nell'editor si vedono come testo inserito (sottolineato) e tolto (barrato), con il
    colore dell'autore;
  - per un commentatore la modalità revisione è l'unico modo di modificare: suggerisce, non
    scrive.
- **Accettare**:
  - se i blocchi non sono cambiati dalla base, si applicano le operazioni;
  - se sono cambiati, l'archivio dà il testo di base e l'app mostra il confronto a tre vie
    invece di applicare alla cieca;
  - nasce una revisione `suggestion` con autore chi ha proposto e chi ha accettato.
- **Rifiutare**: il suggerimento resta archiviato, non si cancella.
- **Accetta tutto / rifiuta tutto** per un documento.

### Conflitti (l'esigenza 4)

Oggi un `update_block` con `base` diverso dall'impronta attuale riceve un conflitto. Con
l'archivio:
- il server risponde con *base* (dall'archivio), *attuale* e *proposta*;
- l'app mostra l'unione guidata per blocco: le parti cambiate da uno solo si uniscono da sole,
  quelle cambiate da entrambi si scelgono.

### Permessi

- **Cronologia, versioni con nome, autori per blocco, ripristino**: solo chi può modificare
  il documento (editor e proprietario). La cronologia mostra anche il testo cancellato, che un
  lettore normalmente non vede.
- **Suggerimenti**: li crea chi commenta (commentatore e oltre), li accetta o rifiuta chi
  modifica.
- Valgono i ruoli sui documenti: la cronologia di un documento la vede chi ha il ruolo su
  quel documento.

### API (bozza)

| Metodo e percorso | Cosa fa |
|---|---|
| `GET …/objects/{id}/history` | elenco delle revisioni (senza i blocchi): id, tipo, nome, autori, data, parole ± |
| `GET …/objects/{id}/history/{rev}` | l'oggetto com'era in quella revisione |
| `GET …/objects/{id}/history/{a}/diff/{b}` | confronto per blocco e per parola (`b` può essere `current`) |
| `POST …/objects/{id}/versions` `{name, note}` | salva una versione con nome |
| `PATCH` / `DELETE …/objects/{id}/versions/{rev}` | rinomina o elimina una versione con nome |
| `POST …/objects/{id}/restore` `{rev, blocks?, fields?}` | ripristina tutto, o alcuni blocchi |
| `POST …/objects/{id}/variant` `{rev}` | crea una variante da una revisione |
| `GET …/objects/{id}/authors` | autori per blocco |
| `GET …/blocks/{hash}` | il testo di un'impronta (per conflitti e suggerimenti) |
| `…/suggestions` | creare, elencare, accettare e rifiutare suggerimenti |

### Eliminare la cronologia (5 dicembre 2026)

«Elimina la cronologia…» nel menu ⋮ di un elemento toglie le revisioni (e i blocchi vecchi)
dell'elemento, o anche di ciò che contiene, da questo computer, dal server di
sincronizzazione o da tutti e due. Il testo e gli autori dei blocchi restano. Dettagli e
sincronizzazione in `docs/sincronizzazione.md` («Eliminare la cronologia»).

### Git: dove resta utile

- **Esportazione**, facoltativa: "Esporta la cronologia come repository git". Un commit per
  revisione, autore e data veri, e un tag per ogni versione con nome. Per chi vuole `git log` o
  un archivio esterno.
- **Convivenza**: chi tiene la cartella dati sotto il suo git può escludere `history/` (o
  tenerla: sono file di testo che crescono solo in fondo). Il watcher ignora `.git`.

## Sottofasi proposte

1. **9.1 Autori e cronologia**
   - archivio `history/` e scrittura raggruppata delle revisioni;
   - revisioni `external`, `import` e `create`;
   - diradamento e pulizia;
   - cache `block_authors`;
   - "Ultima modifica di…" nei dettagli;
   - pannello Versioni con apertura, confronto e ripristino.
2. **9.2 Versioni con nome e varianti**: salva, rinomina, elimina, esporta una versione; crea
   una variante.
3. **9.3 Suggerimenti e modalità revisione**: tipo `suggerimento`, editor con inserito e tolto,
   accetta e rifiuta, commentatori che suggeriscono.
4. **9.4 Unione guidata dei conflitti**: confronto a tre vie con la base dall'archivio.
5. **9.5 (facoltativa)** Esportazione della cronologia in git.

Si può anticipare subito, a costo quasi zero, "Ultima modifica: Bruno, alle 10:32" nei
dettagli, perché `updated_by` c'è già.

## Fonti

- Stato delle funzioni di gitoxide (`gix`):
  https://github.com/Byron/gitoxide/blob/c8bef2c39d4a6f8f547422405eb1827d520ea96d/crate-status.md
- `git2` (binding di libgit2), ultima versione 0.21.0: https://docs.rs/crate/git2/latest
