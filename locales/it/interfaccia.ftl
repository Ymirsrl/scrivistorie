# Testi dell'interfaccia di Scrivistorie, in italiano: il riferimento per le altre lingue.
# Formato Fluent (https://projectfluent.org), comune al server e al frontend (docs/lingua.md).
# Un identificativo per messaggio; `{ $nome }` sono gli argomenti; i plurali con `{ $n -> … }`.
# Le prove (`cargo test -p cs-web i18n`) controllano che en.ftl abbia gli stessi messaggi e che
# quelli usati nei modelli e nel frontend esistano.


## Menu

folder-badge-title = Cartella di lavoro: { $path } — clic per cambiarla
empty-link-hint = Nel testo, scrivi <kbd>[[</kbd> per collegare un personaggio, un luogo o qualsiasi altro elemento.
lang-ui = Lingua dell'interfaccia
lang-unofficial = (non ufficiale)
menu-home = Pagina iniziale (tutti gli spazi)
menu-folders = Cartelle di lavoro…
menu-schema = Tipi e campi…
menu-sync = Sincronizzazione…
menu-sync-search-title = Prova subito il server di sincronizzazione (da solo riprova ogni due minuti, se all'avvio non rispondeva)
menu-sync-search = Cerca il server
menu-keyring = Portachiavi…
menu-lock-all = Blocca gli spazi cifrati
menu-users = Utenti…
menu-shutdown = Spegni Scrivistorie…
menu-file = File
menu-new-object = Nuovo elemento…
menu-new-space = Nuovo spazio…
menu-import-markdown = Importa una cartella Markdown…
menu-import-package-title = Un file .scst esportato da un altro spazio
menu-import-package = Importa un pacchetto Scrivistorie…
menu-export = Esporta il documento attivo…
menu-git-title = Tutti gli spazi in un repository git, con la cronologia; o gli spazi di un archivio rimessi qui
menu-git = Archivio git…
menu-templates-title = L'aspetto del PDF: crea e modifica i modelli, con l'anteprima, e aggiungi caratteri
menu-templates = Modelli di impaginazione…
menu-save-version = Salva una versione del documento attivo…
menu-history = Cronologia e versioni del documento attivo…
menu-edit = Modifica
menu-undo = Annulla
menu-redo = Ripeti
menu-find = Cerca nel documento
menu-replace = Cerca e sostituisci
menu-view = Vista
menu-toggle-left = Mostra o nascondi la colonna sinistra
menu-toggle-right = Mostra o nascondi i dettagli
menu-split-right = Dividi a destra
menu-split-down = Dividi sotto
menu-graph = Grafo dell'elemento
menu-graph-space = Grafo dello spazio
menu-timeline-title = Le scene e i paragrafi con una data della storia, in ordine sul calendario
menu-timeline = Linea del tempo
menu-cartella-title = Quanti caratteri (spazi inclusi) vale una cartella editoriale nei conteggi del testo
menu-cartella = Caratteri per cartella…
menu-authors-title = Colora i blocchi secondo chi li ha scritti (nei documenti che puoi modificare)
menu-authors = Mostra gli autori
menu-width-narrow = Pagina stretta
menu-width-medium = Pagina media
menu-width-full = Pagina piena (tutto il pannello)
menu-theme-auto = Tema automatico (come il sistema)
menu-theme-light = Tema chiaro
menu-theme-dark = Tema scuro
menu-ai-new-title = Un dialogo con l'AI accanto al testo aperto
menu-ai-new = Nuovo dialogo
menu-ai-list = Dialoghi dello spazio…
menu-ai-instructions-title = Istruzioni che valgono per tutti i dialoghi dello spazio
menu-ai-instructions = Istruzioni dello spazio…
menu-ai-usage-title = Chiamate, token e costi, per spazio e per giorno
menu-ai-usage = Consumi…
menu-ai-settings = Impostazioni dell'AI…
menu-categories = Categorie
menu-categories-manage-title = Crea l'albero delle categorie: le tue, e quelle pubbliche se amministri
menu-categories-manage = Gestisci le categorie…
menu-categories-browse = Sfoglia per categorie e tag
menu-spaces = Spazi
menu-spaces-list = Elenco degli spazi
menu-search = Cerca
theme-toggle-title = Cambia tema
logout = Esci
user-title = Utente
tab-tree = Albero
tab-types = Tipi
tab-search = Ricerca
new-space-button = + Nuovo spazio
search-placeholder = Cerca nei testi e nei titoli…
empty-open = Apri un elemento dall'albero, oppure creane uno nuovo.
details-empty = Nessun documento attivo.

## Finestre

schema-title = Tipi e campi
close = Chiudi
new-object-title = Nuovo elemento
inside = Dentro:
type = Tipo
other-type = Altro…
type-name = Nome del tipo
type-name-placeholder = per esempio: fazione
title = Titolo
cancel = Annulla
create = Crea
export-title = Esporta
export-item = Elemento:
export-what = Cosa esportare
export-scope-tree = L'elemento con tutti i figli (per esempio un romanzo intero)
export-scope-single = Solo questo elemento
export-with-children = Con i figli
export-toc = Indice dei capitoli e delle sezioni con un titolo
export-one-file = Un file unico
export-split = Un file per ogni figlio, raccolti in un archivio .zip
export-split-hint = Con un file per figlio, ognuno è un documento a sé (per esempio un racconto per file); il testo dell'elemento, se c'è, ha un file suo.
export-format = Formato
export-fmt-docx = Word (.docx), per InDesign e Word: testo, struttura e stili
export-fmt-odt = OpenDocument (ODT)
export-fmt-epub = EPUB (.epub), libro elettronico
export-fmt-html = HTML (.html), una pagina web
export-fmt-tex = LaTeX (.tex), da compilare con pdfLaTeX, XeLaTeX o LuaLaTeX
export-fmt-typ = Typst (.typ), il sorgente del PDF
export-fmt-scst = Pacchetto Scrivistorie (.scst), da importare in un altro spazio
export-package-note = Gli elementi nel formato di Scrivistorie, con campi, relazioni e immagini, <strong>non cifrati</strong>: si importano in un altro spazio con «Importa un pacchetto Scrivistorie…» (menu ⋮ dello spazio). Il file si legge con qualsiasi editor di testo: se lo spazio è cifrato, tienilo al sicuro e cancellalo dopo l'uso.
export-template = Modello di pagina
export-templates-title = Crea o modifica i modelli, con l'anteprima
export-templates = Modelli…
export-contents = Contenuti da esportare
export-contents-hint = Senza spunta, gli elementi di quel tipo non si esportano, con tutto ciò che contengono.
export-titles = Titoli da stampare
export-titles-hint = Per i tipi senza spunta si stampa solo il testo; tra due elementi di seguito c'è un cambio di scena.
export-metadata = Metadati in testa (titolo e campi, utile per Pandoc)
import-title = Importa
import-hint = Una cartella di file Markdown, per esempio l'esportazione di SiYuan, Obsidian o Tolaria. Ogni cartella diventa un elemento e i file e le cartelle al suo interno i suoi figli; <code>Nome.md</code> accanto alla cartella <code>Nome</code> ne è il testo.
import-pick-folder = Scegli una cartella…
import-pick-files = oppure dei file .md…
import-untick = Togli la spunta a ciò che non vuoi importare.
import-folders = Cartelle
import-split = Dividere i file
import-split-at = Dividi ogni file
import-split-no = No
import-split-heading = a ogni titolo { $n }
import-split-scene = a ogni cambio di scena
import-split-type = Tipo dei pezzi
import-split-type-auto = Il primo figlio previsto per i file
import-split-hint = Ogni pezzo diventa un figlio del suo file; il testo prima del primo stacco resta nel file.
import-fields = Campi dall'intestazione dei file
import-fields-hint = Un campo del tipo scelto per i file riceve i valori convertiti al suo genere (date e numeri anche all'italiana, le scelte per nome); quelli che non si convertono restano come testo, da correggere. «Campo nuovo» lo aggiunge al tipo con il genere indovinato dai valori. Le date generate dal programma di partenza di solito non servono.
import-where = Dove
import-new-space = In uno spazio nuovo
import-space-name = Nome dello spazio
import-existing = In uno spazio esistente
import-space = Spazio
import-inside = Dentro (facoltativo)
import-inside-placeholder = al primo livello, oppure cerca un elemento…
import-wrap = Crea un elemento per la cartella
import-report = Cosa è stato convertito
new-space-title = Nuovo spazio
name = Nome
new-space-placeholder = Per esempio: Romanzi
new-space-encrypted = Cifrato
new-space-encrypted-note = (si apre con la password del portachiavi)
comment-title = Commento
comment-text = Testo
comment-placeholder = Scrivi il commento…
comment-submit = Commenta

## Dettagli

det-readonly = Sola lettura: qui sei { $role ->
        [proprietario] proprietario
        [editor] editor
        [commentatore] commentatore
        [lettore] lettore
       *[other] { $role }
    }.
det-readonly-comment = Sola lettura: qui sei { $role ->
        [proprietario] proprietario
        [editor] editor
        [commentatore] commentatore
        [lettore] lettore
       *[other] { $role }
    }, puoi commentare.
det-image-replace = Sostituisci…
det-image-choose = Scegli…
det-invalid-title = Il valore nel file non rispetta il genere del campo ({ $kind }): correggilo qui
det-proposal = Proposta
det-proposes = propone
det-with-ai = con l'AI
det-clear-field = svuotare il campo
det-id-title = Identificativo dell'elemento: è anche il nome del suo file ({ $id }.json)
det-tag-remove-named = Togli il tag { $tag }
det-category-remove-named = Togli dalla categoria { $category }
det-adopt-title = Aggiungi «{ $field }» ai campi del tipo { $type } (come testo; poi puoi cambiarne il nome dal menu Tipi e campi)
det-modified = Modificato { $when }
det-modified-by = da { $who }
det-link-target-named = Elemento da collegare: { $relation }
det-confirm-limits = Per rispettare i limiti di «{ $relation }»:
det-missing = mancante
det-download-images = { $n ->
        [one] Scarica l'immagine esterna
       *[other] Scarica le { $n } immagini esterne
    }
det-open-suggestions = { $n ->
        [one] 1 suggerimento da decidere
       *[other] { $n } suggerimenti da decidere
    }
det-sugg-proposal = Proposta: { $action }
det-sugg-proposes = propone di { $action }
det-sugg-accepted = Accettato
det-sugg-rejected = Rifiutato
det-sugg-was-proposal = proposta di { $action }
det-sugg-proposed = proponeva di { $action }
det-with-ai-model = con l'AI ({ $model })
det-reopen = Riapri
det-note-resolved = ✓ { $who } ha segnato come risolto
det-note-reopened = ↺ { $who } ha riaperto
det-note-resolved-you = ✓ Hai segnato come risolto
det-note-reopened-you = ↺ Hai riaperto
det-resolve = Risolvi
untitled = senza titolo
det-in-trash = Nel cestino: si può leggere, ma per modificarlo va ripristinato (menu ⋮ nell'albero).
det-export = Esporta…
det-graph-title = Il grafo di questo elemento: ciò che contiene e i suoi collegamenti, anche verso fuori
det-graph = Grafo
det-in-tree = Nell'albero
det-in-tree-title = Mostra dove sta nell'albero: apre lo spazio e i genitori e lo seleziona
det-properties = Proprietà
det-type-title = Cambia il tipo: campi, relazioni e testo restano com'erano
det-custom-type-placeholder = nome del tipo, poi Invio
det-date-calendar = Calendario della data
det-date-calendar-title = In quale calendario è scritta la data
det-open-timeline = Apri la linea del tempo
det-image-remove = Togli
det-open-link = Apri il collegamento
det-invalid = valore non valido
det-accept = Accetta
det-reject = Rifiuta
det-withdraw-title = Cancella la proposta
det-withdraw = Ritira
det-timeline = Linea del tempo
det-copy-id = Copia l'id
det-alias = Alias
det-alias-placeholder = altri nomi, separati da virgole
det-alias-title = Nomi con cui l'elemento si trova nel menu [[ e si collega: John, Smith, il signor Smith
det-tags-title = I tuoi tag: li vedi solo tu
det-tags = Tag
det-tag-remove = Togli il tag
det-tag-add = aggiungi un tag
det-tag-new = Nuovo tag
det-tag-add-title = Invio per aggiungere; più tag separati da virgole
det-categories = Categorie
det-category-remove = Togli dalla categoria
det-category-add = Aggiungi una categoria
det-category-option = ＋ categoria…
det-free-fields-title = Campi che lo schema del tipo non dichiara: restano come testo
det-free-fields = Altri campi
det-new-field = nuovo campo
det-value = valore
det-add = Aggiungi
det-stats = Conteggi del testo
det-chars = Caratteri (spazi inclusi)
det-chars-no-spaces = Caratteri (spazi esclusi)
det-words = Parole
det-pages = Cartelle editoriali
det-pages-title = Caratteri spazi inclusi diviso caratteri per cartella (Vista → Caratteri per cartella…)
det-signed-title = Firma verificata: l'ha mandata davvero questa persona
det-unsigned-title = Questa versione non ha una firma verificata: non si può dire con certezza chi l'ha scritta
det-unsigned = (firma non verificata)
det-history-title = Versioni salvate e modifiche nel tempo: confronta e ripristina
det-history = Cronologia e versioni…
det-move-here = Sposta qui
det-change = Cambia
det-link = Collega
det-new = Nuovo…
det-relations = Relazioni
det-confirm = Conferma
det-replace = Sostituisci
det-rel-free-title = Relazione non dichiarata nello schema
det-rel-free = libera
det-broken-title = L'elemento non esiste più
det-broken = riferimento rotto
det-in-trash-note = nel cestino
det-wrong-type-title = La relazione non prevede questo tipo
det-wrong-type = tipo non previsto
det-move-up = Sposta su
det-move-down = Sposta giù
det-unlink = Togli il collegamento
det-add-more = + Aggiungi a «{ $rel }»
det-other-relation = + Relazione
det-free-relation-option = Nome libero…
det-relation-name = nome della relazione
det-relation-name-optional = nome della relazione (vuoto: collegamento)
det-relation-name-label = Nome della relazione
det-link-search = cerca l'elemento da collegare…
det-link-target = Elemento da collegare
det-backlinks = Backlink
det-no-mentions = Nessun testo lo menziona.
det-outline = Struttura
det-no-headings = Nessun titolo nel testo.
det-drag-heading = Trascina per spostare il capitolo
det-images = Immagini
det-image-missing = Immagine mancante
det-download-images-title = Scarica da internet le immagini esterne mancanti
det-comments = Commenti e suggerimenti
det-accept-all = Accetta tutti
det-reject-all = Rifiuta tutti
det-no-comments = Nessun commento su questo documento: seleziona il testo e premi 💬.
det-detached-title = Il paragrafo commentato è stato cancellato o spostato: il commento resta qui con la citazione del testo
det-detached = Staccato: il testo commentato non c'è più
det-open-created = Apri l'elemento creato
det-reply = Rispondi
det-withdraw-change = Ritira la modifica
det-open-dialog = Apri il dialogo
det-redo = Chiedi di rifarla
det-delete = Elimina
det-delete-confirm = Eliminare il commento e tutte le risposte?

## Prove

words-count = { $n ->
        [one] { $n } parola
       *[other] { $n } parole
    }

## Barra degli strumenti

tb-toolbar = Formattazione
tb-block = Tipo di paragrafo
tb-paragraph = Paragrafo
tb-heading-1 = Titolo 1
tb-heading-2 = Titolo 2
tb-heading-3 = Titolo 3
tb-undo = Annulla ({ $key })
tb-redo = Ripeti ({ $key })
tb-bold-label = G
tb-bold = Grassetto ({ $key })
tb-italic-label = C
tb-italic = Corsivo ({ $key })
tb-underline-label = S
tb-underline = Sottolineato ({ $key })
tb-shift = Maiusc+
tb-strike = Barrato ({ $key })
tb-highlight = Evidenziato
tb-code = Codice ({ $key })
tb-superscript = Apice
tb-subscript = Pedice
tb-bullet-list = Elenco puntato
tb-ordered-list = Elenco numerato
tb-blockquote = Citazione
tb-scene-break = Cambio di scena
tb-table = Tabella: inseriscila; dentro una tabella, righe, colonne e intestazione
tb-image = Immagine: scegli uno o più file (puoi anche trascinarli o incollarli nel testo)
tb-link = Collegamento web
tb-ref = Riferimento a un altro elemento: collega il testo selezionato, oppure scrivi [[ nel testo
tb-date = Data della storia del paragrafo: lo mette sulla linea del tempo
tb-comment = Commenta il testo selezionato
tb-ai = Azioni rapide dell'AI sulla selezione: correggi, riscrivi, traduci…
tb-suggest = Modalità revisione: le modifiche diventano suggerimenti da accettare o rifiutare
tb-find = Cerca nel documento ({ $key })
tb-width = Larghezza della pagina (clic per cambiarla)
tb-width-current = Larghezza della pagina: { $width } (clic per cambiarla)
width-narrow = stretta
width-medium = media
width-full = piena (tutto il pannello)
theme-to-light = Passa al tema chiaro
theme-to-dark = Passa al tema scuro
tb-row-above = Riga sopra
tb-row-below = Riga sotto
tb-col-left = Colonna a sinistra
tb-col-right = Colonna a destra
tb-header-row = Prima riga d'intestazione sì/no
tb-delete-row = Elimina la riga
tb-delete-col = Elimina la colonna
tb-delete-table = Elimina la tabella

## Dettagli

sugg-withdrawn = Modifica ritirata.
sugg-rejected = Suggerimento rifiutato.
sugg-accepted = Suggerimento accettato.
sugg-field-changed = Il campo è cambiato
sugg-field-changed-question = { $message }. Accettare comunque il valore proposto?
sugg-accept-anyway = Accetta comunque
field-proposal-sent = Proposta inviata: la decide l'autore.
copied = Copiato: { $text }
not-copied = Non copiato: { $error }
field-when = Quando
field-when-help = La data nel calendario della storia: compare nella linea del tempo
field-lang = Lingua
field-lang-help = La lingua del testo: vale anche per gli elementi dentro, finché uno non ne indica un'altra. Serve al controllo ortografico e alle esportazioni
field-lang-inherit-from = Eredita: { $lang } (da «{ $from }»)
field-lang-inherit = Eredita: { $lang }
field-lang-none = Non indicata (italiano)

## Date

month-1 = gennaio
month-2 = febbraio
month-3 = marzo
month-4 = aprile
month-5 = maggio
month-6 = giugno
month-7 = luglio
month-8 = agosto
month-9 = settembre
month-10 = ottobre
month-11 = novembre
month-12 = dicembre
date-dmy = { $d } { $month } { $y }
date-my = { $month } { $y }

## Albero

tree-trash-empty-space-title = Elimina per sempre gli elementi che vengono da «{ $space }»
tree-trash-space-deleted-title = Spazio eliminato: ripristinando un elemento lo spazio rinasce
tree-trash-space-title = Spazio da cui vengono questi elementi
tree-expand = Espandi
tree-new-inside = Nuovo elemento qui dentro
tree-more-actions = Altre azioni
tree-trash-empty = Il cestino è vuoto.
tree-trash-expiry = Gli elementi nel cestino si eliminano dopo 30 giorni.
tree-trash-empty-all = Svuota cestino
tree-space-deleted = spazio eliminato
tree-trash-empty-short = Svuota
tree-no-items = Ancora nessun elemento: creane uno con «+ Nuovo».

## Albero

nav-locked-title = Spazio cifrato bloccato: clic per aprirlo
nav-toggle-title = Apri o chiudi lo spazio
nav-no-spaces = Nessuno spazio: creane uno con «+ Nuovo spazio».
nav-locked = cifrato, bloccato
nav-unlocked = cifrato, aperto
nav-unlocked-title = Spazio cifrato, aperto
nav-new-in-space = Nuovo elemento in questo spazio
nav-more-actions-space = Altre azioni sullo spazio
nav-trash-title = Apri o chiudi il cestino: qui finiscono gli elementi eliminati

## Viste

types-type-title = Tipo: { $key }
types-group-by-label = Raggruppa { $plural } per
types-by = per { $field }
types-table-of = Tabella di { $plural }
types-no-items = Ancora nessun elemento.
types-group-by-title = Raggruppa per opzione
types-group-by = raggruppa…
types-table-title = Apri come tabella: una colonna per campo, con ordinamento e filtri

## Viste

types-no-spaces = Nessuno spazio.

## Viste

search-type = Scrivi per cercare.
search-none = Nessun risultato per «{ $query }».
search-docs = { $n ->
        [one] 1 documento
       *[other] { $n } documenti
    }
search-capped = : ce ne sono altri, aggiungi una parola per restringere
search-other-points = { $n ->
        [one] un altro punto
       *[other] altri { $n } punti
    }
search-rest = … e altri { $n }: cercali nel documento
search-count-title = Paragrafi in cui compare

## Viste

cat-manage-title = Crea, rinomina e sposta le categorie
cat-manage = Gestisci…
cat-no-tags = Nessun tag: si aggiungono nei dettagli di un elemento.

## Viste

cat-no-items = Nessun elemento.

## Accesso

captcha-js = Serve JavaScript per la verifica automatica.

## Pagina iniziale

home-title = spazi
home-folder = Cartella di lavoro:
home-trash-note = ({ $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }: si ripristinano da lì per 30 giorni)
home-app-only = Su questo server non si scrive nel browser: si scrive con l'<strong>app Scrivistorie</strong> sul tuo computer, e qui i testi si sincronizzano cifrati (il server li conserva senza poterli leggere). Gli spazi che altre persone condividono con te arrivano nell'app.
home-step-1 = <strong>Installa e apri l'app</strong> Scrivistorie sul tuo computer (chiedila a chi ti ha invitato). Aperta, l'app apre da sola il browser all'indirizzo giusto: non serve cercarlo.
home-step-2-before = Nell'app, menu <strong>Scrivistorie → Sincronizzazione…</strong>: scrivi l'indirizzo di questo server,
home-step-2-after = , e un nome per il computer.
home-step-3 = Si apre questa pagina con un codice: entra con il tuo account e conferma. Da lì l'app sincronizza, e nella <strong>Sincronizzazione…</strong> trovi gli spazi condivisi con te («Scarica»).
home-shutdown = Spegni Scrivistorie
home-account = Account
home-lead = Scegli uno spazio o creane uno nuovo.
home-change = Cambia…
home-no-spaces = Non c'è ancora nessuno spazio.
home-trash = 🗑 Cestino
space-syncing = Sincronizzazione in corso…
home-sync = Sincronizzazione…
home-sync-note = per ritrovare qui gli spazi di un altro dispositivo
home-new-space-placeholder = Per esempio: Il rifugio
home-account-ready = Il tuo account è pronto.
menu-account-short = Il mio account
home-shutdown-title = Spegne il server: per riaprire Scrivistorie si rilancia il programma

## Pagina iniziale

setup-title = scegli la cartella
setup-lead = Scegli la cartella in cui lavorare: lì Scrivistorie terrà i tuoi spazi, un file per ogni elemento. Potrai aggiungere altre cartelle e passare dall'una all'altra dal menu <strong>File</strong>.
setup-no-folder = Nessuna cartella di lavoro aperta. Avvia il server con <code>--data</code> e il percorso di una cartella.

## Pagina iniziale

profile-title = il mio account
loading = Caricamento…

## Accesso

login-title = accesso
login-lead = Entra con il tuo nome utente (o la mail) e la password.
login-user = Nome utente o mail
password = Password
login-submit = Entra
login-register = Non hai un account? Iscriviti
login-ask-invite = Non hai un account? Chiedi un invito a chi gestisce il server.
login-forgot = Password dimenticata?
login-forgot-admin = Password dimenticata? Chiedi un link a un amministratore.
login-link-again = Per collegare un'app si entra ogni volta con la password: così l'app non finisce, per sbaglio, sull'account di chi aveva lasciato aperto il browser.

## Accesso

register-title = iscrizione
register-lead = Ti manderemo una mail per confermare l'indirizzo.
register-approval = Dopo la conferma un amministratore approverà l'account.
password-rules = Almeno { $n } caratteri. Una frase di più parole va benissimo; le password più comuni non si accettano.
register-accept-1 = Ho letto, comprendo e accetto integralmente i
register-terms = Termini e Condizioni d'Uso
register-accept-2 = e la
register-privacy = Privacy Policy
register-required = (obbligatorio)
register-clauses = Ai sensi e per gli effetti degli artt. 1341 e 1342 c.c., approvo specificamente le clausole relative a: { $clauses }.
register-mail-service = Acconsento alla ricezione di comunicazioni tecniche sul servizio
register-mail-commercial = Acconsento alla ricezione di comunicazioni commerciali
register-optional = (facoltativo)
register-have-account = Hai già un account?
register-heading = Iscriviti
register-trap = Sito
email = Mail
username = Nome utente
username-title = Da 2 a 32 caratteri: lettere senza accenti, cifre, punto, trattini
register-name-placeholder = Come ti vedranno gli altri (facoltativo)
password-repeat = Ripeti la password
register-consents = Consensi

## Accesso

forgot-title = password dimenticata
forgot-heading = Password dimenticata
forgot-lead = Scrivi il nome utente o la mail dell'account: ti manderemo un link per sceglierne una nuova.
forgot-submit = Mandami il link
forgot-back = Torna all'accesso

## Accesso

invite-title-reset = nuova password
invite-title = invito
invite-reset-lead-1 = Scegli una password nuova per
invite-reset-lead-2 = Le sessioni aperte si chiuderanno.
invite-lead = Sei stato invitato. Scegli nome utente e password: ti serviranno per entrare.
invite-lead-admin = Sei stato invitato come amministratore. Scegli nome utente e password: ti serviranno per entrare.
invite-save-password = Salva la password
invite-create-account = Crea l'account
invite-invalid = Il link non è valido o è scaduto. Chiedine uno nuovo a chi gestisce il server.
invite-go-login = Vai all'accesso
invite-name-placeholder = Come ti vedranno gli altri
invite-email-placeholder = Per entrare e per ritrovare la password

## Accesso

message-resend = Non è arrivata: rimanda la mail

## Accesso

link-title = collega l'app
link-lead = Scrivi il codice che vedi nell'app Scrivistorie (<em>Sincronizzazione → Collega un server</em>).
link-not-you = Non sei { $user }, o l'app è di un'altra persona?
link-heading = Collega l'app
link-code = Codice
link-next = Avanti
link-other-account = Entra con un altro account
link-check-code = Controlla che il codice sia lo stesso che vedi nell'app:
link-note = L'app potrà sincronizzare i tuoi spazi con questo server (sempre cifrati: il server non li legge). La togli quando vuoi dal profilo, in «Chiavi API e dispositivi».
link-refuse = Non collegare
link-accept = Collega
link-profile = Il tuo profilo

## Accesso

legal-back = Torna all'iscrizione

## Accesso

link-confirm-1 = Collegare
link-confirm-2 = al tuo account
legal-unpublished-1 = Il testo non è ancora stato pubblicato. Chi gestisce il server lo scrive in
legal-unpublished-2 = (Markdown) o ne indica l'indirizzo nel file di configurazione.

## Tipi e campi

schema-type-locked-title = Tipo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: si può estendere con campi tuoi
schema-rel-locked-title = Relazione { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }
schema-rel-context = di { $type }
schema-type-yours = tipo tuo
schema-level = { $level ->
        [nucleo] nucleo
       *[other] standard
    }
schema-rel-yours = relazione tua
schema-type-uses = { $n ->
        [one] Un elemento usa questo tipo.
       *[other] { $n } elementi usano questo tipo.
    }
schema-type-locked = Tipo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: nome e campi esistenti non si cambiano, ma puoi aggiungere campi tuoi.
schema-field-locked-title = Campo { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }
schema-items = { $n ->
        [one] 1 elemento
       *[other] { $n } elementi
    }
schema-options-placeholder =
    Protagonista
    Comprimario
    Comparsa
schema-card = ognuno ne collega { $card }
schema-inverse-card = ognuno è collegato da { $card }
schema-symmetric-same = uguale nei due versi (simmetrica)
schema-all-tree = (tutti quelli dell'albero)
schema-add-type = Aggiungi un tipo
schema-add-from = Aggiungi un tipo di partenza
schema-rel-locked = Relazione { $level ->
        [nucleo] del nucleo
       *[other] dello standard
    }: non si modifica.
schema-version = versione { $v }
schema-none = nessuno
schema-rejected-v = Il file del pacchetto (versione { $v }) è stato rifiutato:
schema-rejected = Il file del pacchetto è stato rifiutato:
schema-in-use-v = è in uso la versione { $v }.
schema-in-use-core = è in uso solo il nucleo.
schema-fields-incl = (compresi quelli aggiunti ai tipi del nucleo)
schema-upload = Carica un pacchetto…
schema-type-uses-title = Elementi di questo tipo
schema-new-type-button = + Nuovo tipo
schema-tree-rel-title = Relazione dell'albero: i collegamenti sono i figli
schema-tree = albero
schema-new-rel-button = + Nuova relazione
schema-shared = Condiviso
schema-standard = Pacchetto standard
schema-warnings = File dello schema non caricati:
schema-key-title = Chiave nei file degli elementi (non cambia se cambi il nome)
schema-plural = Plurale
schema-has-text = Ha un testo
schema-archived = Archiviato: non si propone per elementi nuovi; quelli esistenti restano.
schema-restore-type = Ripristina il tipo
schema-archive-type-title = Non si propone più per elementi nuovi; quelli esistenti restano
schema-archive-type = Archivia il tipo
schema-fields = Campi
schema-field-name = Nome del campo
schema-title-badge-title = Fa da titolo nell'albero e nei riferimenti
schema-title-badge = titolo
schema-field-uses-title = Elementi che hanno un valore in questo campo
schema-widen-title = Cambia il genere senza perdere i valori
schema-restore = Ripristina
schema-archive-field-title = Nascosto se vuoto; i valori restano nei file
schema-archive = Archivia
schema-option = Opzione
schema-restore-option = Ripristina l'opzione
schema-archive-option = Archivia l'opzione (i valori restano)
schema-new-option = nuova opzione
schema-new-option-label = Nuova opzione
schema-add-field = Aggiungi un campo
schema-field-placeholder = per esempio: Data di nascita
schema-kind = Genere
schema-decimals = Decimali
schema-any = qualsiasi
schema-unit = Unità
schema-unit-placeholder = per esempio: anni
schema-options = Opzioni, una per riga
schema-help = Aiuto (facoltativo)
schema-help-placeholder = suggerimento mostrato sul campo
schema-add-field-submit = Aggiungi il campo
schema-from = Da
schema-to = A
schema-how = Come
schema-tree-how = relazione dell'albero: i collegamenti sono i figli nell'albero, in ordine
schema-how-many = Quanti
schema-other-side = Dall'altro lato
schema-links = Collegamenti
schema-seen-other-side = Visto dall'altro lato
schema-ordered = In ordine
schema-add-to = Aggiungi un tipo di arrivo
schema-widen-rel-title = Si può allargare, non restringere: i collegamenti esistenti restano validi
schema-widen-rel = Ammetti più collegamenti
schema-widen-inverse-title = Si può allargare, non restringere
schema-widen-inverse = Ammetti più collegamenti dall'altro lato
schema-restore-rel = Ripristina la relazione
schema-archive-rel-title = Non si propone più; i collegamenti esistenti restano
schema-archive-rel = Archivia la relazione
schema-rel-hint = I tipi si aggiungono e i limiti si allargano; per restringere si crea una relazione nuova, così i collegamenti già scritti restano validi.
schema-attributes = Attributi di ogni collegamento
schema-no-attributes = Nessuno. Un attributo dice qualcosa del collegamento stesso: per esempio il ruolo di un personaggio in una scena.
schema-attr-placeholder = per esempio: Ruolo
schema-add-attr = Aggiungi l'attributo
schema-standard-hint = Tipi, campi e relazioni condivisi da tutti gli utenti, tra il nucleo e i tuoi. Un pacchetto nuovo si accetta solo se aggiunge: la versione cresce, e tipi, campi, opzioni e relazioni di quello in uso restano (si archiviano, non si tolgono), così i dati già scritti restano validi.
schema-download = Scarica quello in uso
schema-upload-rejected = Pacchetto rifiutato, niente è cambiato:
schema-new-rel = Nuova relazione
schema-new-rel-hint = Una relazione tua vale in tutti i tuoi spazi. Il collegamento si scrive nel file dell'elemento di partenza e si vede anche dall'altro lato.
schema-rel-placeholder = per esempio: Madre
schema-inverse-placeholder = per esempio: Figli
schema-symmetric = Uguale nei due versi (per esempio: Coniuge, Amici)
schema-from-any = Da (nessuno: qualsiasi tipo)
schema-to-any = A (nessuno: qualsiasi tipo)
schema-each-links = Ognuno ne collega
schema-each-linked = Ognuno è collegato da
schema-create-rel = Crea la relazione
schema-new-type = Nuovo tipo
schema-new-type-hint = Un tipo tuo vale in tutti i tuoi spazi. Dopo averlo creato puoi aggiungere i campi.
schema-type-placeholder = per esempio: Fazione
schema-plural-placeholder = per esempio: Fazioni
schema-title-field = Campo del titolo
schema-title-field-title = Il campo che fa da titolo nell'albero e nei riferimenti
schema-create-type = Crea il tipo

## Frontend

you = Tu

## Conflitti di sincronizzazione (cs-core unione.rs, web/src/conflitti.js)
sync-conflict-mark = ⚠ Conflitto di sincronizzazione: il paragrafo sopra è la versione di questo computer, quello sotto la versione arrivata da un altro. Tieni quella giusta e cancella l'altra (e questa nota).

## Segnalibri (details.html)
det-bookmarks = Segnalibri
det-no-bookmarks = Nessun segnalibro.
det-no-bookmarks-hint = Nessun segnalibro: seleziona una parola o metti il cursore in un punto, poi 🔖 nella barra.
det-bookmark-point = Segnalibro
det-bookmark-edit = Titolo e colore
det-bookmark-remove = Togli il segnalibro
det-bookmark-missing = segnalibro mancante
det-bookmark-link = Collega…
det-bookmark-link-title = Collega il segnalibro
det-bookmark-link-relation = Relazione
det-bookmark-link-target = Documento da collegare
det-bookmark-link-other = Segnalibro nell'altro documento
det-bookmark-link-none = Nessun segnalibro (tutto il documento)

## Controllo ortografico (app.html)
menu-spell = Controllo ortografico
menu-spell-title = Sottolinea le parole sbagliate nella lingua del documento (dizionari di LibreOffice)
menu-dictionaries = Dizionari…
menu-languages = Lingue…
det-shared-with = Condiviso con
det-shared-space = tutto lo spazio
det-shared-doc = questo documento
det-shared-from = da «{ $title }»
det-shared-you = tu
det-shared-offline = Il server non risponde: chi vede tutto lo spazio non si sa adesso.

home-lingue = Lingue
home-lingue-gestisci = Gestisci le lingue…
