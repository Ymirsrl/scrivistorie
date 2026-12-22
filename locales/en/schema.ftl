# schema

## Tipi del nucleo

schema-type-appunto = Note
schema-type-appunto-plural = Notes
schema-type-progetto = Project
schema-type-progetto-plural = Projects
schema-type-libro = Book
schema-type-libro-plural = Books
schema-type-capitolo = Chapter
schema-type-capitolo-plural = Chapters
schema-type-scena = Scene
schema-type-scena-plural = Scenes
schema-type-racconto = Short story
schema-type-racconto-plural = Short stories
schema-type-articolo = Article
schema-type-articolo-plural = Articles
schema-type-personaggio = Character
schema-type-personaggio-plural = Characters
schema-type-luogo = Place
schema-type-luogo-plural = Places
schema-type-oggetto = Object
schema-type-oggetto-plural = Objects
schema-type-commento = Comment
schema-type-commento-plural = Comments
schema-type-calendario = Calendar
schema-type-calendario-plural = Calendars

## Campi del nucleo

schema-field-titolo = Title
schema-field-alias = Aliases
schema-field-quando = When
schema-field-autore = Author
schema-field-sottotitolo = Subtitle
schema-field-copertina = Cover
schema-field-nome = Name
schema-field-ritratto = Portrait
schema-field-mappa = Map
schema-field-immagine = Image
schema-field-blocco = Block
schema-field-oggetto = Item
schema-field-da = From
schema-field-a = To
schema-field-citazione = Quote
schema-field-stato = Status
schema-field-in_risposta_a = In reply to
schema-field-deciso_da = Decided by
schema-field-deciso_il = Decided on
schema-field-via_ai = Written by the AI
schema-field-dialogo_ai = Conversation with the AI
schema-field-fondamentale = Fundamental
schema-field-mesi = Months
schema-field-ere = Eras
schema-field-ore = Hours per day
schema-field-primo_anno = First year
schema-field-ultimo_anno = Last year
schema-field-inizio = Starts in year
schema-field-fine = Ends in year

## Opzioni del nucleo

schema-option-stato-aperto = Open
schema-option-stato-risolto = Resolved
schema-option-stato-accettato = Accepted
schema-option-stato-rifiutato = Rejected

## Relazioni del nucleo

schema-rel-progetto_libro = Books
schema-rel-progetto_libro-inverse = Project
schema-rel-progetto_racconto = Short stories
schema-rel-progetto_racconto-inverse = Project
schema-rel-progetto_articolo = Articles
schema-rel-progetto_articolo-inverse = Project
schema-rel-libro_capitolo = Chapters
schema-rel-libro_capitolo-inverse = Book
schema-rel-libro_racconto = Short stories
schema-rel-libro_racconto-inverse = Book
schema-rel-capitolo_scena = Scenes
schema-rel-capitolo_scena-inverse = Chapter
schema-rel-racconto_scena = Scenes
schema-rel-racconto_scena-inverse = Short story
schema-rel-luogo_luogo = Places inside
schema-rel-luogo_luogo-inverse = Located in
schema-rel-personaggi = Characters
schema-rel-personaggi-inverse = Appears in
schema-rel-luogo = Places
schema-rel-luogo-inverse = Set here
schema-rel-oggetti = Objects
schema-rel-oggetti-inverse = Appears in
schema-rel-possiede = Owns
schema-rel-possiede-inverse = Belongs to
schema-rel-collegamento = Links
schema-rel-collegamento-inverse = Links
