# Categorie e tag

Servono a raggruppare e ritrovare gli elementi, anche tra spazi diversi. Valgono per tutta la
cartella (tutti gli spazi), non per un solo spazio. Fatto il 13 novembre 2026.

## Categorie

Un albero di categorie, in `categorie.json` nella radice della cartella. Ogni categoria ha
`id`, `nome`, `genitore` (facoltativo), `tipo`, `autore` (solo per le personali) e
`descrizione` (facoltativa). L'ordine tra sorelle è quello del file.

| Genere | Chi la vede | Chi la gestisce |
|---|---|---|
| `sistema` | tutti | un amministratore |
| `pubblica` | tutti | un amministratore |
| `personale` | l'autore e chi accede ai suoi spazi (editor, commentatori, lettori) | l'autore |

- Le categorie di **sistema** vengono con Scrivistorie (`crates/cs-core/data/categorie-sistema.json`:
  Stato del lavoro, Genere, Ruolo nella storia). Finché `categorie.json` non dice
  `"sistema_caricate": true`, si leggono da lì; alla prima modifica vengono copiate nel file,
  e da quel momento un amministratore può rinominarle, spostarle o eliminarle (non tornano).
- In modalità locale l'utente è amministratore: gestisce tutto.
- Regole: nome non vuoto (al massimo 80 caratteri), unico tra le sorelle visibili; niente
  cicli; una categoria pubblica o di sistema non sta dentro una personale; una personale sta
  dentro una pubblica, di sistema o un'altra personale dello stesso autore. Eliminare una
  categoria elimina quelle dentro (se si possono gestire tutte).
- Un elemento tiene le sue categorie nel suo file: `"categorie": [id, …]`. Si aggiungono con
  le operazioni `add_category` e `remove_category` (chi può modificare l'elemento), solo tra
  quelle che si vedono. Le categorie che chi guarda non vede (personali di un altro autore,
  eliminate) non gli si mostrano e non si perdono quando lui cambia le altre.

## Tag

Liberi e **personali**: ogni utente ha i suoi, in `tag/<id utente>.json`
(`{"format": 1, "oggetti": {"<id elemento>": ["neve", "montagna"]}}`). Gli altri non li vedono.

I tag degli elementi degli **spazi cifrati** non stanno in `oggetti` ma in `cifrati`: una
busta per spazio (`{"<id spazio>": {"n", "c"}}`) con la chiave del testo dello spazio e dati
associati `aad(spazio, None, "tag/<id utente>")`, perché i nomi dei tag dicono molto del
contenuto. Si aprono quando lo spazio è aperto; da bloccato, i suoi tag non si vedono (né nei
conteggi né nella ricerca). Cifrando o decifrando uno spazio, i suoi tag passano nella busta
o tornano in chiaro.

- Si mettono su ogni elemento che si può leggere (anche da lettore o commentatore).
- Un tag si normalizza: spazi ridotti, senza `#` iniziale né virgole, al massimo 60
  caratteri; due tag che differiscono solo per maiuscole sono lo stesso.
- La ricerca trova anche i propri tag (in testa ai risultati, come «#neve»).

## Interfaccia

- **Menu Categorie** → «Gestisci le categorie…»: l'albero con genere e conteggio; nuova
  categoria (nome, dentro, genere: personale, o pubblica per gli amministratori); rinomina,
  su e giù tra le sorelle, sposta dentro un'altra, elimina.
- **Scheda «Categorie»** nella colonna sinistra (anche dal menu «Sfoglia per categorie e
  tag»): l'albero con il numero di elementi (comprese le categorie dentro) e i propri tag con il
  numero di elementi; un clic elenca gli elementi, di tutti gli spazi.
- **Dettagli di un elemento**, nelle proprietà, tra «Alias» e «Categorie»: «Tag» (con i
  suggerimenti dei tag già usati; Invio per aggiungere, più tag separati da virgole) e
  «Categorie» (menu con i percorsi, per esempio «Luoghi › Montagna»).

## API

- `GET /api/categorie` → `{categorie: [{…, oggetti, modificabile}], amministratore}`;
  `POST /api/categorie` `{nome, genitore?, tipo?, descrizione?}`;
  `PATCH /api/categorie/{id}` `{nome?, descrizione?, genitore?, sposta?: "su"|"giu"}`;
  `DELETE /api/categorie/{id}`; `GET /api/categorie/{id}/oggetti?sotto=true`.
- `GET /api/tag` (i propri, con i conteggi); `GET /api/tag/oggetti?tag=…`;
  `GET|POST /api/spaces/{s}/objects/{id}/tag` (`{aggiungi: [], togli: []}`).
- Evento `categories_changed` (per tutti) quando cambia l'albero.

## AI

Nella finestra del dialogo: «L'AI può: … assegnare tag e categorie». Lo strumento `etichetta
{oggetto, aggiungi_tag, togli_tag, aggiungi_categorie, togli_categorie}` cambia subito i tag
(personali di chi usa l'AI) e le categorie (per percorso, «Luoghi › Montagna», o per nome se
unico). Il prompt elenca le categorie visibili e i tag già usati. Nel dialogo una scheda «🏷»
mostra che cosa è cambiato, con «Annulla».
