# Condivisione cifrata (fase 10.8)

Il perché e il progetto sono nel piano (`docs/fase10-piano.md` §6.12); la sincronizzazione su
cui poggia è in `docs/sincronizzazione.md`. Qui c'è quello che fa l'app.

La 10.8 ha tre parti:

- **10.8a, uno spazio intero** (fatta il 17 novembre): condividere, verificare le chiavi al
  primo uso, cambiare ruolo, togliere l'accesso con una chiave nuova, uscire.
- **10.8b, un documento con i suoi figli** (fatta il 27 novembre): una chiave della
  condivisione incapsulata per la persona, le chiavi degli oggetti del ramo in buste con
  quella, permessi per oggetto sul server, figli e commenti aggiunti dopo, chiavi nuove
  togliendo. Sotto, «Condividere un documento».
- **10.8c, permessi, ricondivisione e cessioni** (28–29 novembre): il permesso di esportare,
  la copia eliminata togliendo l'accesso, «può condividere», lo stato dei commenti da
  commentatore, la cronologia a chi riceve dei documenti, cedere uno spazio o un documento.
  Sotto, «Permessi, ricondivisione e cessioni».

## Idea

Sul server uno spazio è un `space.json` con gli **slot** della sua chiave (la DEK) e file
cifrati con chiavi ricavate da quella. Condividere vuol dire aggiungere uno slot «utente»:
la DEK incapsulata con X-Wing (ML-KEM-768 + X25519) per la chiave pubblica della persona,
legata a spazio e persona. La persona lo apre con la parte privata della sua coppia, che sta
nel suo portachiavi. Il server non vede né la DEK né i contenuti: tiene solo **chi è membro
e con che ruolo**, e lo applica a ciò che riceve.

```text
space.json (server)
  cifratura.slot = [
    { tipo: portachiavi, portachiavi: <id>, busta }     ← il proprietario (tutti i suoi computer)
    { tipo: utente, utente: <bruno>, kem, busta }       ← Bruno: DEK incapsulata con X-Wing
  ]
membri (server, in chiaro): bruno → editor
```

## Condividere

Dal menu ⋮ dello spazio nel pannello, **Condividi…** (o dal dialogo «Sincronizzazione»,
accanto allo spazio). Se l'app non è collegata a un server lo dice e propone di collegarla; se
lo spazio non si sincronizza ancora propone «Sincronizza e condividi». Per uno spazio ricevuto
da un'altra persona la voce è **Persone…**: chi c'è, con che ruolo, senza poter cambiare
niente. Si scrive il nome utente (o la mail) della persona sul server e il ruolo:

| Ruolo | Sul server | Nell'app (oggi) |
|---|---|---|
| **può modificare** (editor) | scrive oggetti, immagini e cronologia, non `space.json` | scrive come sempre, e manda le modifiche |
| **può commentare** (commentatore) | scrive solo oggetti creati da lui | il testo è in sola lettura; commenti e suggerimenti sì, e partono |
| **può leggere** (lettore) | non scrive | tutto in sola lettura, non manda niente |

### Sola lettura e commenti (17 novembre)

L'app ricorda il ruolo che si ha sul server in ogni spazio ricevuto (nello stato della
sincronizzazione, così vale anche senza rete e all'avvio) e lo passa al nucleo
(`Core::set_remote_role`). Da **lettore** e da **commentatore** il nucleo applica le stesse
regole del server della fase 8: niente modifiche al testo, ai campi, all'albero; il
commentatore scrive commenti e suggerimenti. L'interfaccia lo mostra come per i ruoli della
fase 8 (`data-role` dello spazio). Da **editor**, nell'app, si scrive come il proprietario: le
modifiche si uniscono a quelle degli altri, non serve la modalità revisione.

I commenti (e i suggerimenti) sono oggetti a sé: da commentatore l'app manda solo quelli, e le
loro eliminazioni; il server accetta solo oggetti creati da chi scrive. Ciò che arriva dal
server (anche eliminazioni) si applica sempre, anche in uno spazio in sola lettura.

Cosa succede, in quest'ordine:

1. **La persona.** `GET /api/sync/persone/{nome}` sul server: nome utente **esatto** (o mail),
   non per parti di nome, così non si scorre l'elenco degli account; mai sé stessi, né account
   disattivati o non ancora attivi. Risponde id, nome utente, nome e chiave pubblica, se la
   persona ha già collegato un'app (la pubblica l'app quando si collega). Senza chiave non si
   condivide (`no_public_key`).
2. **Verifica al primo uso.** L'app confronta la chiave con quella ricordata per quella
   persona su quel server (`<configurazione>/persone.json`). Mai vista: la ricorda. Uguale:
   avanti. **Diversa: si ferma** (`409 key_changed`, nei dettagli le due impronte) finché non
   la si accetta.
3. **Lo slot.** La DEK incapsulata per la persona va negli slot del `space.json` (quelli dello
   spazio se è cifrato qui, quelli della chiave di sincronizzazione se è in chiaro qui) e
   `space.json` si manda subito.
4. **Il ruolo** sul server (`PUT /api/sync/spazi/{id}/membri/{persona}`). Solo adesso la
   persona vede lo spazio: lo slot c'è già.

L'**impronta** è BLAKE3 della chiave pubblica in 10 gruppi di 4 caratteri (base32 Crockford,
come la chiave di recupero), per esempio `X5AN-M20S-WARG-12YE-PQSH-1A2W-ZNN7-GDWB-JT4M-6AT3`.
La si vede accanto a ogni persona; confrontarla a voce (di persona, al telefono) è il modo per
essere sicuri che nessuno, server compreso, si sia messo in mezzo con una chiave sua.

### Una chiave cambiata

Se la chiave sul server non è più quella ricordata (la persona ha creato un portachiavi nuovo,
o qualcuno sta imbrogliando), nell'elenco compare con le due impronte, *prima* e *adesso*, e
il pulsante «Ho confrontato l'impronta: accetta la chiave nuova»
(`POST /api/sincro/persone/{persona}/accetta {impronta}`: l'impronta dev'essere quella che si
è vista, se la chiave cambia ancora si rifiuta). Fino ad allora non si condivide niente di
nuovo con quella persona e non si toglie l'accesso ad altri dallo stesso spazio (servirebbe
la sua chiave per lo slot nuovo). Cambiare ruolo invece si può: non tocca chiavi.

## Ricevere

Lo spazio condiviso compare nel dialogo «Sincronizzazione» di chi lo riceve, con il nome
(aperto con il suo slot) e «condiviso da anna · può modificare»; **Scarica** come per uno
spazio dello stesso account. Qui resta come lo tiene il proprietario: in chiaro o cifrato.

Uno spazio **cifrato** ricevuto si apre con lo slot «utente»: il portachiavi aperto dà la
coppia di chiavi, la coppia apre lo slot, lo slot dà la DEK (`Core::unlock_space_with_key`).
Nel pannello si apre come gli altri («Apri lo spazio…»).

Nell'elenco: **Esci** (si toglie da solo dai membri sul server; la copia qui resta).

## Togliere l'accesso

Nel dialogo «Condividi…», **Togli** accanto alla persona. Chi esce ha avuto la DEK: con
quella aprirebbe tutto ciò che si scrive dopo, se il server glielo desse. Il server non glielo
dà più, ma la cifratura non deve dipendere dal server. Quindi:

1. **Prima il server**: la persona non è più membro (non scarica più niente).
2. **Una chiave nuova** (`sincro::rotate_key`): DEK nuova, slot nuovi con il portachiavi del
   proprietario e le persone che restano (le loro chiavi ricordate; su un computer che non le
   ha ancora viste, quelle del server, verificate da qui in poi). Uno spazio cifrato qui si
   ricifra tutto (`Core::rekey_space`: oggetti, cronologia, immagini, ciò che ha nel cestino,
   tag); per uno in chiaro cambia solo la chiave di sincronizzazione.
3. **Tutto si rimanda** cifrato con la chiave nuova, `space.json` per primo. Le immagini hanno
   sul server un nome nuovo (BLAKE3 con chiave): le vecchie si eliminano.

Gli altri computer (del proprietario e delle persone che restano) trovano nel `space.json` slot
che si aprono, con il portachiavi o con il loro slot, ma danno una **chiave diversa**: la
adottano (`adopt_new_key`). Uno spazio cifrato si ricifra anche lì; i file che lì non erano
cambiati restano «uguali al server», così il giro dopo non manda né unisce niente.
`space.json` arriva sempre prima degli altri file (si chiede per primo, e il proprietario lo
manda per primo).

La **password dello spazio**, se c'era, si tiene ridandola nel dialogo «Togli» (19
novembre): l'app la controlla con lo slot di prima (sbagliata: non si tocca niente, nemmeno
il server) e la mette sulla chiave nuova. Lasciata vuota, la password si toglie e la si
rimette con «Password dello spazio…». `DELETE /api/sincro/spazi/{id}/persone/{persona}` con
`{"password_spazio": "…"}`; `GET …/persone` dice al proprietario se c'è (`password_spazio`).

Un server che rimandasse il `space.json` di prima (con la chiave vecchia, che chi è stato
tolto ha ancora) non fa tornare indietro gli altri computer: l'app ricorda le chiavi che lo
spazio ha avuto e non ne riprende una vecchia (vedi «Registro dello spazio» in
`docs/sincronizzazione.md`).

Per chi è stato tolto: al giro dopo lo spazio non è più tra i suoi sul server. L'app smette di
sincronizzarlo e, dal 29 novembre, **elimina la copia** (senza cestino), come per i documenti:
le finestre aperte lo dicono in un riquadro («Anna ti ha tolto l'accesso a «Romanzo». La copia
su questo computer è eliminata»; evento `access_revoked`). Ciò che aveva già visto non si può
togliere a nessuno (si può fotografare lo schermo o ricopiare); senza il permesso di
esportare (sotto) però non l'ha potuto esportare, copiare o portare in un altro spazio, e la
copia stava cifrata sul disco. Chi esce da sé («Esci») tiene la copia.

## API dell'app

| | |
|---|---|
| `GET /api/sincro/spazi/{id}/persone` | le persone (il proprietario compreso): ruolo, impronta, verifica (`ok`, `nuova`, `cambiata` con `impronta_nuova`, `senza_chiave`) |
| `POST /api/sincro/spazi/{id}/persone` `{nome, ruolo}` | condivide (solo il proprietario) |
| `PUT /api/sincro/spazi/{id}/persone/{persona}` `{ruolo}` | cambia il ruolo |
| `DELETE /api/sincro/spazi/{id}/persone/{persona}` | toglie l'accesso (chiave nuova); con il proprio id, esce |
| `POST /api/sincro/persone/{persona}/accetta` `{impronta}` | accetta una chiave cambiata |

`GET /api/sincro` dice anche `io` (il proprio id sul server) e, per ogni spazio sul server,
`ruolo` e `proprietario_nome`. Sul server, `GET /api/sync/stato` ha `proprietario_nome` per
ogni spazio e c'è `GET /api/sync/persone/{nome}`.

## Cosa vede il server

Come per la sincronizzazione: id, dimensioni, orari, chi è membro di cosa e con che ruolo, le
chiavi pubbliche. In più, negli slot, **chi** ha accesso a uno spazio (l'id della persona
accanto al suo slot): lo sa comunque, dai membri. Nessun nome di spazio, testo o immagine.

## Condividere un documento (fase 10.8b, 27 novembre 2026)

Dal menu ⋮ di un documento nel pannello, **Condividi…**: la persona riceve quel documento con
tutto ciò che contiene (anche ciò che si aggiunge dopo) e i commenti su di loro, non il resto
dello spazio. Stesse condizioni degli spazi (app collegata, spazio sincronizzato, la chiave
della persona verificata al primo uso), stessi ruoli. Il dialogo elenca chi ha il documento,
anche da un documento più in alto («da «Il valico»»: lì si toglie). Chi vede già tutto lo
spazio non ha bisogno dei documenti (`already_member`).

Nella colonna dei dettagli, per gli spazi sincronizzati, la sezione **Condiviso con** elenca
chi ha l'elemento e con che ruolo: chi vede tutto lo spazio (dal server; senza rete non si
sa), chi ha questo documento, chi lo ha da un documento più in alto («da «Il valico»»). Per
dei documenti ricevuti: il proprietario e il proprio ruolo. Si riempie dopo
(`GET /api/sincro/spazi/{id}/oggetti/{doc}/condiviso`) e resta nascosta se non c'è nessun altro.

Condividere scrive subito il file di condivisione (se il server lo rifiuta, il dialogo dice
il motivo e la condivisione non resta a metà), poi il giro manda gli oggetti. Lo stato dello
spazio si cambia con il giro fermo: prima un giro in corso poteva riscriverlo com'era e
perdere la condivisione appena fatta («il file di condivisione non è stato scritto sul
server», 28 novembre).

### Ruoli diversi su documenti diversi (27 novembre)

Il ruolo vale **per documento**: alla stessa persona, nello stesso spazio, si può dare
«Capitolo 1» da editor, «Capitolo 2» da lettore e «Capitolo 3» da commentatore. Nel file di
condivisione `ruoli` dà il ruolo di ogni documento condiviso (radice) e ogni oggetto dice in
`r` quello che vale per lui; `ruolo` è il più alto (i file di prima, senza `ruoli`, hanno un
ruolo solo per tutto). Se un documento sta dentro un altro condiviso con un altro ruolo, vale
il **più alto**: il capitolo da lettore con una sua scena da editor lascia scrivere la scena e
non il resto. Nel dialogo «Condividi…» il ruolo si cambia per quel documento; su un documento
che la persona ha da uno più in alto, sceglierne un altro lo dà proprio a quello.

Il server applica il ruolo oggetto per oggetto (colonna `ruolo` di `visibili`). L'app di chi
riceve lo passa al nucleo (`Core::set_remote_object_roles`): un oggetto, o un figlio creato
lì, prende il ruolo del primo antenato che ne ha uno; da lettore e commentatore il testo è in
sola lettura (da lettore niente commenti), e manda solo ciò che quel ruolo permette.

### Le chiavi

```text
chiave della condivisione = HKDF(chiave dello spazio, spazio, "scrivistorie 1 condivisione" ‖ id)
condivisioni/<persona>.json (sul server, lo scrive solo il proprietario)
  { formato: 1, condivisione: <id>, utente: <persona>, ruolo, modo, radici: [<id>…],
    ruoli: { <radice>: "lettore" | "commentatore" | "editor" },   (ruolo: il più alto)
    chiave: X-Wing(chiave della condivisione, per la persona),
    nome: busta(titoli delle radici),
    oggetti: { <id>: { g: <generazione>, c: <condivisione>?, r: <ruolo>?, k: busta(chiave dell'oggetto) } },
    immagini: { <nome sul server>: busta({ nome qui, chiave }) } }
```

- La persona apre la chiave della condivisione con il suo portachiavi, e con quella le chiavi
  degli oggetti e delle immagini del ramo. Non ha la chiave dello spazio: `space.json`, il
  registro e gli altri oggetti restano chiusi (e il server non glieli dà).
- La chiave della condivisione viene da quella dello spazio: il proprietario la ricalcola su
  ogni computer, e così chi vede tutto lo spazio. Ciò che crea la persona (commenti, scene
  nuove, immagini) è cifrato con chiavi che vengono da lei, e l'intestazione dell'oggetto lo
  dice (`"cifrato": {…, "condivisione": <id>}`): chi ha la chiave dello spazio lo apre, il
  proprietario ne mette la chiave nei file delle altre persone. Le immagini della persona
  hanno sul server un nome fatto con la chiave dei nomi della condivisione, e lo tengono.
- A ogni giro il proprietario ricalcola il ramo di ogni condivisione (figli e commenti nuovi,
  oggetti spostati altrove) e, se è cambiato, riscrive il file (`documenti::update_shares`).

### Sul server

Il server legge la parte in chiaro del file (ruolo, id degli oggetti, nomi delle immagini,
`cs_sync::controlli::leggi_condivisione`) e tiene due tabelle, `condivisi` (chi ha documenti
di quale spazio, con che ruolo) e `visibili` (quali file). Chi ha solo dei documenti:

| | legge | scrive |
|---|---|---|
| lettore | gli oggetti e le immagini del file, ciò che ha creato, il suo file | niente |
| commentatore | come sopra | oggetti nuovi (i commenti) e i propri |
| editor | come sopra | anche gli oggetti del file, e immagini nuove |

`space.json`, il registro e i file di condivisione degli altri no; la cronologia degli
oggetti che vede sì (29 novembre), e scrive la propria `richieste/<persona>.json` se ha il
permesso di condividere. Il proprio file di condivisione lo può eliminare (esce).
`GET /api/sync/stato` dà questi spazi con `"documenti": true`.

### Nell'app di chi riceve

Il dialogo «Sincronizzazione» mostra «Il valico — documenti condivisi da anna · può
modificare»; **Scarica** crea qui uno spazio con le radici al primo livello, in chiaro o
cifrato come lo tiene il proprietario (cifrato con una chiave di questo computer, nel suo
portachiavi). Si sincronizza con un giro suo (`documenti::sync_docs`): il file di
condivisione per primo (porta le chiavi; se cambia si rilegge tutto l'elenco, e ciò che non è
più condiviso va via se qui non è cambiato), poi oggetti e immagini; un file che non si apre
ancora (la chiave arriva al giro dopo) si richiede. Manda gli oggetti del ramo (da
commentatore solo i commenti), le eliminazioni (non delle radici) e le immagini nuove. Senza
registro (non ha la chiave dello spazio): valgono le firme. La cronologia arriva a chi
riceve da editor (29 novembre, sotto); a lettori e commentatori no, come per gli spazi.

Dalla parte del proprietario (e di chi vede tutto lo spazio) ciò che manda una persona con
dei documenti si applica se è firmato da lei, anche se il registro non lo conferma ancora, e
lo si aggiunge al registro.

### Togliere

Nel dialogo del documento, **Togli**: la persona perde quella radice; se non gliene restano,
il suo file si elimina e il server non le dà più niente. Gli oggetti che poteva aprire
prendono una **generazione nuova** della chiave (`"generazione"` nell'intestazione: 0, 1,
2…) e si rimandano; quelli cifrati con la chiave della sua condivisione passano a quella dello
spazio. Le altre persone ricevono le chiavi nuove nei loro file. Lo stesso per un oggetto che
esce dal ramo (spostato altrove). La persona può uscire da sola («Esci», come per gli spazi).

**Dall'altra parte** (28 novembre 2026). L'app di chi riceveva se ne accorge al giro dopo,
che parte da solo appena il server avvisa (non serve «Sincronizza ora»):
- **un documento tolto** (gliene restano altri), o un oggetto uscito dal ramo: dal file di
  condivisione nuovo mancano degli oggetti che c'erano nel vecchio. La copia qui di quegli
  oggetti (con i discendenti) si **elimina, senza cestino**, e si dimentica nello stato (non
  si rimanda come eliminazione). Un oggetto creato qui e non ancora mandato non c'era nel
  file vecchio, quindi resta, se non sta sotto un documento tolto;
- **tutto tolto** (il suo file è eliminato, o lo spazio non è più tra i suoi): la copia dello
  spazio si elimina, senza cestino;
- in tutti e due i casi, prima di eliminare, l'evento `access_revoked` (`{space, name, owner,
  ids, whole, deleted}`): se uno di quei documenti è aperto, un riquadro «Accesso tolto» dice
  chi l'ha tolto e che la copia qui è eliminata, e le schede si chiudono; se no, un avviso.
  Il dialogo della sincronizzazione, se è aperto, si rilegge.

Chi **esce da sé** («Esci») tiene la copia, come prima, e non riceve l'avviso. Dal 29
novembre anche per gli spazi interi (10.8a) la copia di chi è tolto si elimina (sopra).

**Uno stato rimasto indietro** (28 novembre). Il file di condivisione lo scrive solo il
proprietario; se il server ne ha una versione diversa da quella che l'app ricorda (scritta da
un altro computer dello stesso account, o uno stato rimasto indietro), il server risponde
«conflitto». Prima la condivisione restava bloccata («il file di condivisione non è stato
scritto sul server (conflitto)», anche dopo «Sincronizza ora»); ora l'app rilegge la versione
sul server e scrive sopra quella il file calcolato dal ramo (per togliere tutto: lo elimina
sopra quella, e se sul server non c'è già più, è fatto). Vale per Condividi, Togli, i ruoli e
il giro.

Una chiave nuova dello spazio (qualcuno tolto da tutto lo spazio, 10.8a) cambia anche le
chiavi delle condivisioni: il proprietario le incapsula di nuovo per ogni persona (con le
chiavi ricordate) e riscrive i file; chi riceve apre la chiave nuova con il portachiavi.

### API dell'app

| | |
|---|---|
| `GET /api/sincro/spazi/{id}/oggetti/{doc}/persone` | chi ha il documento: ruolo, `da_qui` o `da` (il titolo del documento più in alto), verifica della chiave |
| `POST /api/sincro/spazi/{id}/oggetti/{doc}/persone` `{nome, ruolo}` | condivide il documento |
| `DELETE /api/sincro/spazi/{id}/oggetti/{doc}/persone/{persona}` | toglie il documento (chiavi nuove) |
| `GET /api/sincro/spazi/{id}/oggetti/{doc}/condiviso` | «Condiviso con»: `{persone: [{utente, nome, io, ruolo, ambito: spazio \| documento, da}], offline, ricevuto}` |
| `PUT /api/sincro/spazi/{id}/oggetti/{doc}/persone/{persona}` `{ruolo}` | cambia il ruolo su quel documento (gli altri tengono il loro) |
| `PUT /api/sincro/spazi/{id}/condivisioni/{persona}` `{ruolo}` | lo stesso ruolo per tutti i documenti di quello spazio |
| `DELETE /api/sincro/spazi/{id}/condivisioni/{persona}` | toglie tutti i documenti; con il proprio id, esce |

### Prove

- `crates/cs-web/tests/documenti.rs`: un capitolo con le scene condiviso con Bruno (vede solo
  quel ramo, il server non gli dà il resto e non legge niente), Bruno che scrive e Anna che
  riceve su due computer, una scena nuova di Anna che arriva a Bruno, una di Bruno (con la
  chiave della condivisione) che Anna apre e corregge, Bruno commentatore che commenta,
  togliere (il server non dà più niente, generazione 1). Uno spazio cifrato: la copia di Bruno
  cifrata sul suo disco, le immagini nei due sensi, Carla tolta da tutto lo spazio (chiave
  nuova anche per la condivisione di Bruno, che continua), Bruno che esce.
- `crates/cs-web/tests/documenti.rs` (`ruoli_diversi_su_documenti_diversi`): editor, lettore e
  commentatore su tre documenti dello stesso spazio, una scena da editor dentro il documento da
  lettore, un ruolo cambiato su un solo documento.
- `crates/cs-sync/src/tests.rs` (`documenti_condivisi`, `ruoli_diversi_per_documento`):
  permessi e visibilità sul server.
- `web/e2e/documenti.cjs`: nel browser, dal menu ⋮ del capitolo, fino a «Togli»; Bruno, con
  il capitolo aperto, vede il riquadro «Accesso tolto», la scheda si chiude e lo spazio sparisce.
- `tests/documenti.rs` (`togliere_un_documento_con_lo_stato_indietro`): due documenti, lo
  stato di Anna indietro di una versione; tolto il primo, Bruno lo perde (senza cestino, senza
  rimandare eliminazioni) e tiene il secondo; tolto il secondo, anche lo spazio.

## Permessi, ricondivisione e cessioni (28–29 novembre 2026)

### Esportare, copiare e duplicare

Una casella in più nei dialoghi «Condividi…» (spazi e documenti): **può esportare, copiare e
duplicare**. Di predefinito no. Sul server: `membri.esporta`, `condivisi.esporta` (dal file di
condivisione, `"permessi": {"esporta": true}`), e `esporta` in `GET /api/sync/stato`.

Senza il permesso, l'app di chi riceve (`Core::set_remote_export`, errore `not_exportable`,
403):
- non esporta (nessun formato, anteprima, versione esportata, archivio git), non fa il
  pacchetto, non duplica né copia, non sposta in un altro spazio, non passa all'AI;
- nell'editor ferma copia, taglia e trascinamento fuori («Chi te l'ha condiviso non permette
  di copiare questo testo»); nel menu ⋮ quelle voci non ci sono (`data-no-export`);
- tiene la copia **cifrata sul disco**, anche se il proprietario la tiene in chiaro: uno
  spazio intero con la chiave del server (i file qui sono come quelli del server), dei
  documenti con una chiave di questo computer. Una copia in chiaro (permesso tolto dopo) si
  cifra al giro dopo.

Resta chi fotografa lo schermo o ricopia a mano: il permesso protegge da una copia
comoda, non da chi vuole a tutti i costi.

### Ricondividere: «può condividere» (documenti)

Una casella **può condividere con altri** nel dialogo di un documento. Chi riceve i documenti
non ha la chiave dello spazio, quindi non può dare le chiavi a un altro: le **chiede** al
proprietario (`crates/cs-web/src/documenti/richieste.rs`).

1. Nel menu ⋮ di un documento ricevuto c'è «Condividi…» (`data-can-share` sullo spazio). Il
   dialogo dice che la condivisione la fa l'app del proprietario; si sceglie la persona, un
   ruolo **al più come il proprio**, «può esportare» solo se lo si ha, «può condividere».
2. L'app controlla la persona sul server e la sua chiave (verifica al primo uso, come sempre)
   e scrive `richieste/<sé>.json`: `{"formato": 1, "busta": …}`, una busta con la chiave della
   propria condivisione, **firmata**. Il server la accetta solo dalla persona stessa e solo con
   il permesso (`condivisi.condivide`), e non la apre.
3. Al giro dell'app del proprietario: la richiesta vale solo se la firma è della persona (il
   server non può inventarla); per ogni voce si controllano il ruolo, l'esportazione e che
   l'impronta della chiave della persona nuova sia la stessa per chi chiede e per il
   proprietario; poi si condivide come da «Condividi…» (un ruolo e dei permessi solo più alti
   di quelli che ha già) e il file della richiesta si elimina.
4. Com'è andata va nel file di condivisione di chi ha chiesto (`"esiti"`, in una busta con la
   stessa chiave): il suo dialogo mostra le richieste in attesa (ritirabili) e quelle fatte
   («condiviso», o il motivo: ruolo troppo alto, persona non trovata, chiave diversa…).

### Lo stato dei commenti da commentatore

Un commentatore può risolvere o riaprire anche i commenti degli altri: la sua app non può
scrivere il commento di un altro (il server glielo rifiuta), quindi crea una **nota di stato**,
una risposta con `"imposta_stato": "risolto" | "aperto"`. Le app che la ricevono la applicano
al commento (se non è cambiato dopo). Nei dettagli la nota si vede come «X ha risolto il
commento». Le modifiche locali che un commentatore non potrà mai mandare (il testo, i
commenti degli altri) non prevalgono su quelle che arrivano.

### La cronologia a chi riceve dei documenti

A chi riceve un documento **da editor** arriva anche la sua cronologia. Un file di
cronologia è chiuso con la chiave dell'oggetto della sua generazione (e famiglia: dello
spazio o di una condivisione), che l'intestazione dice (`"generazione"`, `"condivisione"`);
nel file di condivisione ogni oggetto porta, in `"h"`, le chiavi delle generazioni passate che
chiudono le sue revisioni. Il server lascia leggere `history/<oggetto>/…` degli oggetti
visibili. Lettori e commentatori, come negli spazi interi, non vedono la cronologia.

### Cedere uno spazio

Nel dialogo «Condividi…» dello spazio, accanto a ogni persona: **Cedi lo spazio…**. Chi cede
sceglie che cosa diventa: «Resto e modifico», «Resto e leggo», «Esco dallo spazio».

- Si cede solo a chi vede già tutto lo spazio (ha uno slot: ha la chiave).
- L'offerta sta sul server (tabella `cessioni`; in `GET /api/sync/stato`, `cessione`
  `{da, a, resta, da_nome, a_nome}`) finché chi riceve non **accetta** dal dialogo della
  sincronizzazione («Accetta lo spazio» / «Rifiuta»); chi cede può ritirarla.
- Accettando: sul server lo spazio diventa suo (conta nella sua quota), chi cedeva diventa
  membro con il ruolo scelto (o esce). L'app di chi riceve aggiunge lo slot del suo
  portachiavi; se chi cedeva esce, lo spazio prende una **chiave nuova** (come togliendo una
  persona: gli slot sono di chi resta) e i file di condivisione dei documenti si
  incapsulano di nuovo.
- Chi è uscito cedendolo: quando chi lo riceve accetta, la sua copia **si elimina** (vedi sotto,
  «Avvisi e cessioni», 1 dicembre 2026).
- (1 dicembre 2026) Prima di accettare sul server, l'app di chi riceve guarda di avere la
  chiave dello spazio: uno spazio cifrato su disco dev'essere **aperto** su quel computer
  (altrimenti 423 `locked`, «apri lo spazio cifrato su questo computer, poi accetta», e la
  finestra propone di aprirlo). Prima l'accettazione andava al server e poi la chiave nuova
  falliva: chi riceveva era proprietario sul server, la chiave non era cambiata e le copie
  restavano ferme. Prova: `cedere_uno_spazio_cifrato_chiuso_non_lo_lascia_a_meta`
  (`tests/documenti.rs`).

### Avvisi e cessioni (1 dicembre 2026)

- **Cedere uscendo elimina la copia.** Chi offre lo spazio con «Esco dallo spazio» se lo segna
  nello stato dello spazio (`SpaceState::ceduto_a`, scritto con il giro fermo; a ogni giro si
  riallinea all'offerta sul server, quindi un rifiuto o un ritiro lo tolgono). Quando lo
  spazio sparisce dal server per lui (chi riceve ha accettato), `sincro::gone_as` manda
  l'evento `space_handed_over` (la finestra: «“…” ora è di …: la copia su questo computer è
  eliminata») ed elimina la copia senza cestino, come togliendo l'accesso. Il contenuto è sul
  server, di chi l'ha ricevuto. Chi cede restando (editor, lettore) tiene la copia.
- **Le schede aperte si chiudono** (1 dicembre 2026). La copia eliminata senza cestino (spazio
  ceduto uscendo, accesso tolto) manda solo `space_deleted`, non un `object_deleted` per
  oggetto come l'eliminazione dal cestino: le schede dello spazio restavano aperte, in sola
  vista e senza poter salvare. Ora `spaceDeleted` (`web/src/main.js`) segna le sessioni dello
  spazio come eliminate (niente salvataggio in sospeso) e chiude le sue schede, come
  `spaceLocked`. Prova: la fine dell'e2e `condivisione` (Bruno cede ad Anna il suo spazio
  uscendo con un documento aperto; senza la correzione la scheda resta).
- **Le offerte arrivano da sole.** A ogni giro l'app guarda le offerte per chi la usa
  (`sincro::note_offers`): spazi o documenti condivisi e non ancora qui, spazi e documenti
  ceduti. Se cambiano, l'evento `sync_offers`; la finestra rilegge `/api/sincro` e mostra un
  riquadro in alto a destra (`web/src/offerte.js`) con «Scarica» / «Accetta lo spazio» (o
  «Scarica e accetta», se lo spazio non è ancora qui) / «Rifiuta» / «Più tardi». Rifiutare
  uno spazio condiviso è uscirne (chi l'ha condiviso dovrà farlo di nuovo); un documento
  ceduto si porta in uno spazio dal dialogo della sincronizzazione («Scegli dove
  metterlo…»). «Più tardi» vale fino alla prossima apertura della finestra. Il riquadro si
  controlla anche all'apertura, per le offerte arrivate ad app chiusa.
- **Fatto, e lo si vede.** Condividere (spazio o documento), chiedere di condividere,
  cedere, accettare, rifiutare, scaricare, uscire: il dialogo della sincronizzazione e quello
  della condivisione si chiudono e un avviso dice com'è andata (`finished` in
  `sincronizzazione.js`; la prima condivisione con una persona tiene l'avviso con l'impronta
  della sua chiave per 20 secondi, da confrontare).
- Prove: `anna_cede_lo_spazio_a_bruno` (rifiuto: la copia resta; accettata: si elimina),
  `cedere_uno_spazio_cifrato_chiuso_non_lo_lascia_a_meta` (l'evento delle offerte, una volta
  per cambiamento) in `tests/documenti.rs`; gli e2e `condivisione`, `documenti`, `sincro`
  (riquadro, «Scarica» da lì, avvisi dopo condivisione e cessione).

### Cedere un documento

Nel dialogo «Condividi…» di un documento, accanto a ogni persona che l'ha ricevuto: **Cedi il
documento…**, scegliendo se restare editor o lettore
(`crates/cs-web/src/documenti/cessione.rs`).

1. L'app di chi cede condivide il documento con la persona da editor (dal 20 dicembre 2026
   senza il permesso di esportare: sotto) e registra l'offerta sul server (`cessioni_doc`, in `GET /api/sync/stato` come
   `cessioni_documenti` dello spazio).
2. Chi riceve, nel dialogo della sincronizzazione, sceglie uno **spazio suo** sincronizzato e
   preme «Prendi il documento». La sua app scarica i documenti se serve, **sposta** il ramo
   (con ciò che contiene, i commenti e la cronologia) in quello spazio, lo manda, dice al
   server dove l'ha messo e lo **ricondivide** con chi lo cedeva con il ruolo scelto. Gli
   oggetti spostati, nello spazio ricevuto, sono «ceduti»: non si ricevono più lì e toglierli
   non è un accesso tolto.
3. Al giro dell'app di chi cedeva: il ramo esce **definitivamente** dal suo spazio (lo ha
   l'altra persona) e dai file di condivisione, la cessione si chiude sul server e il
   documento ricondiviso si scarica appena c'è.

Il ramo si toglie solo dopo che è arrivato nello spazio dell'altra persona: se qualcosa si
ferma a metà, al più ci sono due copie, mai nessuna. Chi aveva quel documento dal vecchio
proprietario lo perde: il nuovo può condividerlo di nuovo.

### API dell'app (in più)

| | |
|---|---|
| `POST …/oggetti/{doc}/persone` `{nome, ruolo, esporta?, condivide?}` | anche i permessi; su documenti ricevuti, una richiesta al proprietario |
| `PUT …/oggetti/{doc}/persone/{persona}` `{ruolo?, esporta?, condivide?}` | ruolo e permessi |
| `DELETE /api/sincro/spazi/{id}/richieste/{richiesta}` | ritira una richiesta in attesa |
| `PUT /api/sincro/spazi/{id}/cessione` `{utente, resta}` / `DELETE` | offre lo spazio / ritira o rifiuta |
| `POST /api/sincro/spazi/{id}/cessione/accetta` | accetta lo spazio |
| `PUT /api/sincro/spazi/{id}/oggetti/{doc}/cessione` `{utente, resta}` / `DELETE` | offre il documento / ritira o rifiuta |
| `POST /api/sincro/spazi/{id}/oggetti/{doc}/cessione/accetta` `{spazio}` | prende il documento nel proprio spazio |

Sul server: `PUT|DELETE /api/sync/spazi/{id}/cessione`, `POST …/cessione/accetta`,
`PUT|DELETE /api/sync/spazi/{id}/cessioni/{oggetto}`, `POST …/cessioni/{oggetto}/accetta`.

### Prove (in più)

- `crates/cs-sync/src/tests.rs`: `richieste_di_condivisione`, `cedere_uno_spazio`,
  `cedere_un_documento`.
- `crates/cs-web/tests/documenti.rs`: `permesso_di_esportare`,
  `spazio_intero_senza_permesso_di_esportare`, `la_cronologia_arriva_a_chi_riceve`,
  `bruno_chiede_di_condividere_con_carla`, `anna_cede_lo_spazio_a_bruno`,
  `anna_cede_un_documento_a_bruno` (anche: nessun falso allarme del registro togliendo un
  file di condivisione).
- `crates/cs-web/tests/condivisione.rs`: un commentatore che risolve e riapre il commento di
  un altro.
- `web/e2e/documenti.cjs`: copia e duplica bloccate, «può condividere» e la richiesta, cedere
  un documento; `web/e2e/condivisione.cjs`: offrire uno spazio e ritirare l'offerta.

## Limiti di oggi

- **Ciò che fa chi ha ricevuto dei documenti arriva agli altri dopo un giro del
  proprietario.** Una scena o un commento nuovi di Bruno, una sua richiesta di condividere con
  Carla: le chiavi per le altre persone le ha solo il proprietario (vengono dalla chiave dello
  spazio), quindi è la sua app, al suo giro, a metterle nei loro file. Se l'app del
  proprietario è spenta o senza rete, aspettano. Non si può togliere senza dare a chi riceve
  la chiave dello spazio (cioè senza farne un membro dello spazio intero).
- Si ricondividono i documenti, non gli spazi interi: chi è membro di uno spazio non lo
  condivide a sua volta.
- Chi riceve uno spazio non verifica *chi* gliel'ha mandato: il server sa già chi è il
  proprietario. Il registro dello spazio (19 novembre, `docs/sincronizzazione.md`) scopre
  file tolti, versioni vecchie, eliminazioni inventate e chiavi vecchie rimandate dal
  server; dal 21 novembre le firme dicono chi ha scritto cosa (`docs/sincronizzazione.md`,
  «Firme»).

## Prove

- `crates/cs-web/tests/condivisione.rs`: un server vero, Anna con due computer, Bruno.
  Condividere uno spazio in chiaro (persona inesistente, prima volta, impronta, Bruno che
  non può condividere a sua volta), Bruno che lo vede con il nome, lo scarica e scrive (le
  modifiche arrivano sui due computer di Anna); uno spazio cifrato in lettura (cifrato anche
  sul disco di Bruno, si riapre con il suo slot, le sue modifiche non partono); niente testo
  in chiaro sul server; da lettore lo spazio in sola lettura (né modifiche né commenti), da
  commentatore un commento che arriva ad Anna mentre il testo resta in sola lettura; la
  chiave di Bruno cambiata sul server (elenco «cambiata», condividere
  rifiutato con le due impronte, accettare con l'impronta giusta); togliere Bruno (chiave
  nuova, adottata dal secondo computer di Anna, nessun file in più al giro dopo, Bruno che
  vede lo spazio tolto e non lo riscarica, il file nuovo che non si apre con la chiave
  vecchia); togliere dallo spazio cifrato (ricifrato, si riapre).
- `web/e2e/condivisione.cjs`: nel browser, due app e due account: «Condividi…», l'impronta,
  Bruno che vede «condiviso da anna» e scarica, Bruno lettore in sola lettura, un'offerta
  dello spazio ritirata, «Togli», Bruno avvisato con la copia eliminata.

## File di condivisione firmati (30 novembre 2026)

Dalla revisione di sicurezza del 30 novembre (`reports/Revisione sicurezza cs-crypto.md`, A2).
Chi riceve dei documenti non ha il registro dello spazio (non ha la chiave dello spazio): il
suo file di condivisione arrivava e si applicava **senza guardare la firma**. Un server ostile
poteva mettere una chiave della condivisione e delle chiavi degli oggetti sue (X-Wing non dice
chi ha chiuso la busta): avrebbe letto ciò che la persona scrive, modifiche ai documenti del
proprietario comprese, e le avrebbe potuto mostrare documenti inventati.

- **Chi riceve** (`documenti::trusted_share`, nel giro, allo «Scarica» e per il nome nel
  dialogo): il file vale solo se è firmato dal proprietario (`DocState::proprietario`), con la
  sua chiave di firma ricordata. Se no: allarme («il proprietario non ha firmato»), il file non
  si applica, si resta con le chiavi che si hanno e il resto del giro va avanti; allo
  «Scarica», 409 `unsigned_space`.
- **Versioni vecchie.** La firma copre i byte, non la versione: il server potrebbe rimandare un
  file vecchio firmato (di prima di una chiave nuova, o con un documento poi tolto). Il file
  ha ora `"versione"`, che cresce a ogni riscrittura (`update_shares`); chi riceve ricorda la
  più alta vista (`DocState::versione`) e rifiuta una più bassa (allarme «versione vecchia»).
  I file di prima non la hanno (0). Il server la accetta (`cs_sync::controlli::leggi_condivisione`):
  **va aggiornato anche il server**, altrimenti rifiuta i file nuovi.
- **Il proprietario.** I file di condivisione li scrive solo lui: un file che il registro non
  conferma, per una persona che conosce, è stato cambiato dal server, e lo riscrive com'è qui
  (`riscrivi_condivisioni`); uno arrivato e non firmato da lui non entra tra i suoi. Un file
  per una persona che non conosce (inventata dal server) si ignora con un allarme: altrimenti,
  alla prima chiave nuova dello spazio, la chiave della condivisione sarebbe stata incapsulata
  per una chiave pubblica scelta dal server.

Prova: `crates/cs-web/tests/documenti.rs` (`server_ostile_non_inventa_la_condivisione`: file
falso non preso e il server che non legge ciò che Bruno scrive, Anna che rimette il suo, un
file vecchio firmato rimandato, primo download rifiutato e poi riuscito).

## L'impronta della firma del proprietario (30 novembre 2026)

Dalla revisione di sicurezza (B8). Dopo le correzioni di A1 e A2 una chiave nuova dello spazio
e i file di condivisione valgono solo se firmati dal proprietario, ma la sua chiave di firma
l'app la impara dal server la prima volta che lo incontra (`firme.json`): un server ostile al
primo contatto potrebbe darne una sua, e con quella firmare come lui.

Nel dialogo «Sincronizzazione», per ogni spazio (o documenti) ricevuto, sul server o già qui,
c'è l'impronta della chiave di firma del proprietario (10 gruppi di 4 caratteri) con **Ho
confrontato l'impronta**: si confronta con lui di persona o al telefono, come l'impronta X-Wing
in «Condividi…». Confermata, la riga dice «firma di anna confrontata ✓»; prima, «firma di anna
da confrontare». Non si blocca niente: senza conferma lo spazio si scarica e si sincronizza
come prima, ma lo si dice.

- `GET /api/sincro`: per gli spazi ricevuti `proprietario` e
  `firma_proprietario: {impronta, confermata}` (la chiave si chiede al server se non la si ha).
- `POST /api/sincro/firme/{utente}/conferma` `{impronta}`: conferma la chiave ricordata, se
  l'impronta è quella (altrimenti 409 `fingerprint_mismatch`: nel frattempo è cambiata).
- Accettare una chiave nuova («Chiave di firma cambiata», dopo averla confrontata) la conferma.
- In `firme.json` ogni chiave ha `confermata`.

Prova: `tests/condivisione.rs`, `server_ostile_non_cambia_la_chiave_dello_spazio` (impronta
mostrata a Bruno e non ad Anna, impronta sbagliata rifiutata, conferma).

## Il proprietario non lo cambia il server (30 novembre 2026)

Dopo la revisione di sicurezza, una chiave nuova di uno spazio ricevuto vale solo se
`space.json` è firmato dal proprietario. Ma chi era il proprietario l'app lo prendeva, a ogni
giro, da `GET /api/sync/stato`: un server ostile poteva dire che lo spazio ora era di un
account suo, firmare con quello un `space.json` con una chiave scelta da lui, e l'app lo
adottava (provato in `tests/condivisione.rs`, `il_server_non_cambia_il_proprietario`, prima
della correzione: la chiave del server adottata senza nessun allarme).

Ora per uno spazio intero ricevuto il proprietario si fissa al download (`SpaceState::proprietario`).
Se il server ne dice un altro (una cessione vera, «Cedere uno spazio», o un server che bara):

- non lo si prende: resta quello di prima, e una chiave nuova firmata dal «nuovo» si rifiuta;
- allarme («il server dice che ora lo spazio è di …»), e nel dialogo «Sincronizzazione» il
  nuovo proprietario con l'impronta della sua chiave di firma e **Ho confrontato l'impronta:
  accetta il proprietario nuovo** (`POST /api/sincro/spazi/{id}/proprietario/accetta`
  `{impronta}`; 409 `fingerprint_mismatch` se non è quella). Accettato, la sua chiave di firma
  è confermata, lo spazio rilegge `space.json` dal server e una chiave nuova firmata da lui vale;
- se il server torna a dire quello di prima, non c'è più niente da accettare.

Per i documenti ricevuti il proprietario era già fissato al download (`DocState::proprietario`).
Chi riceve lo spazio ceduto a sé diventa proprietario e non ha niente da accettare.

## Togliere un membro toglie anche i documenti (30 novembre 2026)

Dalla verifica generale (`reports/Correzioni verifica generale.md`, 2.1). Chi aveva ricevuto dei
documenti e poi tutto lo spazio, tolto dallo spazio, teneva i documenti: sul server restavano le
righe `condivisi` e `visibili` (e `accesso` ripiegava su quelle), e l'app del proprietario gli
rifaceva la chiave della condivisione insieme a quella nuova dello spazio. Ora:

- condividere tutto lo spazio con una persona elimina la sua condivisione di documenti (il file
  di condivisione, con chiavi nuove agli oggetti): vede già tutto;
- toglierla dallo spazio elimina anche quella, prima di fare la chiave nuova;
- sul server `togli_membro` cancella anche `condivisi`, `visibili` e le cessioni di documenti
  verso di lei.

Prove: `cs-sync` `togliere_un_membro_toglie_i_documenti`, `tests/documenti.rs`
`togliere_un_membro_toglie_anche_i_documenti`.

## Versioni degli oggetti confermate dal proprietario (30 novembre 2026)

Dalla verifica generale (`reports/Correzioni verifica generale.md`, 2.6). Chi riceve dei
documenti non ha il registro dello spazio: il server gli poteva rimandare una **versione
vecchia** di un oggetto, firmata dal proprietario (la firma era valida, la versione no), o
un'**eliminazione inventata**, e l'app la applicava. Peggio: se poi la persona modificava il
testo vecchio, l'unione dalla parte del proprietario poteva riportare indietro il suo testo,
senza avvisi.

Ora nel file di condivisione (firmato, con la sua `versione` che cresce) ogni oggetto porta
`"v": {"rev", "i"}`: la versione sul server e l'impronta dei suoi byte che il **registro del
proprietario** conferma (`documenti::confirmed_version`, dal registro o da ciò che si è appena
mandato). Il proprietario riscrive i file di condivisione quando una versione cambia, anche
dopo aver mandato, nello stesso giro: chi riceve trova insieme l'oggetto e la conferma. Chi
riceve (`DocState::versioni`), per un oggetto che il file elenca:

| Arriva | Cosa succede |
|---|---|
| la versione confermata (stesso numero, stessa impronta) | si applica |
| una più nuova del file | aspetta il file nuovo (il giro del proprietario, come per le chiavi) |
| una più vecchia, o la stessa con un contenuto diverso | non si applica, allarme |
| un'eliminazione | si ignora: quelle vere arrivano togliendo l'oggetto dal file |
| (un elenco completo che non lo nomina) | resta: non sparisce perché il server non lo elenca |

Il server accetta il campo `v` (`cs_sync::controlli::leggi_condivisione`): **va aggiornato
insieme all'app**. I file di prima non hanno `v`, e per loro vale ancora il comportamento di
prima.

**Da sapere.** Dalla parte del proprietario, un oggetto che il server ha cambiato aspetta il
suo registro e ne blocca gli invii finché non si risolve: è il limite già scritto in
`docs/sincronizzazione.md` («Registro dello spazio», «Da sapere»).

Prove: `tests/documenti.rs` `chi_riceve_non_torna_a_una_versione_vecchia` (falliva prima: Bruno
tornava alla versione vecchia senza avvisi), `cs-sync` `versione_degli_oggetti_nel_file_di_condivisione`.

## Limiti accettati (30 novembre 2026)

Dalla verifica generale, decisi con l'utente:

- **Un commentatore può creare oggetti qualsiasi** (2.4): il server non distingue un commento
  da un documento (il contenuto è cifrato). Al più compare un elemento in più; è una persona
  invitata dal proprietario.
- **Un membro dello spazio può riscrivere il registro** (2.5): chi ha la chiave dello spazio
  può causare allarmi falsi e bloccare dei file. È una questione tra collaboratori, non di
  riservatezza.

## Permessi che non si allargano da soli (20 dicembre 2026)

Esportare e condividere sono permessi **della persona**, per tutto ciò che ha ricevuto in uno
spazio (stanno nel suo file di condivisione), non del singolo documento. In due casi si
allargavano senza che il proprietario lo decidesse:

- **cedendo un documento**, chi riceveva aveva il permesso di esportare anche sugli altri
  documenti, e lo teneva se l'offerta veniva ritirata. Ora l'offerta non tocca i permessi:
  accettando, l'app sposta proprio quel documento (`Core::move_handed_over`) perché il server
  ha l'offerta per lei. Chi cede riceve il documento di ritorno con il permesso di esportare
  solo se non ha già altro di quello spazio. Serve l'app aggiornata da **tutte e due** le
  parti: una vecchia, senza il permesso, non accetta;
- **con una richiesta di chi può condividere** (`richieste.rs`, `grant`), i permessi chiesti
  valevano anche per documenti che chi chiede non ha. Ora si danno solo se chi chiede ha tutto
  ciò che ha la persona; altrimenti il documento si condivide senza, e l'esito lo dice
  (`ok_senza_permessi`). Il proprietario può sempre darli dal suo dialogo.

Altre correzioni dello stesso giorno:

- togliendo i documenti a una persona, se il server non dà un esito per il suo file si ferma con
  un errore: prima diceva «tolto» senza saperlo;
- `persone.json` e `firme.json` (le chiavi ricordate alla prima vista) hanno accanto una copia
  (`….copia`). Prima un file rovinato valeva come vuoto: tutte le chiavi si sarebbero ricordate
  di nuovo, senza l'avviso di una chiave cambiata. Se si rovina anche la copia succede ancora, e
  resta scritto nel log;
- la propria chiave di firma non si chiede mai al server: viene solo dal portachiavi.

Prove: `tests/documenti.rs` `anna_cede_un_documento_a_bruno` e
`bruno_chiede_di_condividere_con_carla`, `cs-core`
`un_documento_ceduto_si_sposta_senza_il_permesso_di_esportare`, `cs-web`
`un_libro_rovinato_si_legge_dalla_copia` e `la_propria_chiave_non_arriva_dal_server`. Per il
server che non dà un esito non c'è una prova.
