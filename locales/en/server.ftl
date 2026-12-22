# server

## Nucleo (cs-core)

core-proprietario-non-va-tra-membri = the owner is not one of the members
core-spazio = space { $space }
core-oggetto = item { $object }
core-proprietario-puo-gia-tutto = the owner can already do everything
core-spazio-ha-gia-proprietario = the space already has an owner
core-utente-compare-due-volte = a user appears twice
core-cestino-non-importa = the trash is not imported
core-copia-dello-spazio = copy of the space: { $e }
core-mese = month { $month }
core-ha-mesi = “{ $v0 }” has { $v1 } months
core-ha-giorni = { $v0 } has { $v1 } days
core-giorno-ha-ore = a day of “{ $v0 }” has { $v1 } hours
core-comincia-nell-anno = “{ $v0 }” starts in year { $v1 }
core-finisce-nell-anno = “{ $v0 }” ends in year { $v1 }
core-ore = , at { $hh }
core-ore-2 = , at { $hh }:{ $mm }
core-non-ora = “{ $w }” is not a time
core-non-capisco = in “{ $original }” I do not understand “{ $s }”
core-non-ora-2 = “{ $h }” is not a time
core-non-data = “{ $original }” is not a date
core-manca-anno = the year is missing in “{ $original }”
core-non-capisco-data-scrivi-esempio = I do not understand the date “{ $original }”: write for example “3 { $v1 } { $v2 }”
core-mesi-giorni-contano-1 = months and days are counted from 1
core-nello-spazio-non-c-calendario = there is no calendar in the space
core-calendario-questa-data-non-c = the calendar of this date no longer exists
core-copre-fino-all-anno = “{ $v0 }” covers up to year { $end } of “{ $v2 }”
core-nello-spazio-non-c-ancora = there is no calendar in the space yet: create one (New → Calendar)
core-calendario-sconosciuto = unknown calendar
core-data-storia-non-valida = invalid story date
core-manca-numero-giorni-contati-30 = “{ $line }”: the number of days is missing (counted 30)
core-ha-zero-giorni-non-conta = “{ $name }” has zero days: it does not count
core-manca-anno-cui-comincia-era = “{ $line }”: the year the era starts in is missing
core-calendario-senza-nome = Unnamed calendar
core-manca-anno-cui-comincia-contato = the year in which “{ $v0 }” starts is missing: counted { $v1 }
core-qui-non-c-ancora-calendario = there is no calendar here yet: create one (New → Calendar) in the space or in the project
core-campo-questo-tipo-non-data = the field “{ $v0 }” of this type is not a story date
core-paragrafo = paragraph { $block }
core-data-non-valida = invalid date
core-dall-anno = from year { $v0 } to { $v1 }
core-dal = from { $v0 } to { $e } of “{ $v2 }”
core-dal-2 = from { $v0 } of “{ $v1 }”
core-nome-categoria-vuoto = the category name is empty
core-nome-categoria-troppo-lungo-massimo = the category name is too long (at most { $NOME_MAX } characters)
core-categoria-madre-non-esiste = the parent category does not exist
core-categoria-pubblica-non-puo-stare = a public category cannot be inside a personal one
core-categoria-personale-puo-stare-solo = a personal category can only be inside your own
core-c-gia-categoria-qui = there is already a category “{ $nome }” here
core-categorie-sistema-vengono-scrivistorie = system categories come with Scrivistorie
core-categoria = category { $id }
core-categoria-non-puo-stare-dentro = a category cannot be inside itself
core-sposta-giu = move: “su” or “giu”
core-dentro-c-non-puoi-eliminare = it contains “{ $v0 }”, which you cannot delete
core-categoria-non-esiste = the category does not exist
core-tag-vuoto = the tag is empty
core-password-sbagliata = wrong password
core-spazio-non-cifrato = the space is not encrypted
core-nome-dello-spazio-vuoto = the space name is empty
core-cestino-non-cifra-parte = the trash is not encrypted separately
core-spazio-condiviso-non-cifra-prima = a shared space cannot be encrypted: remove the sharing first
core-spazio-gia-cifrato = the space is already encrypted
core-intervallo-commento-non-valido = the comment range is not valid
core-non-commenta-testo-commento = the text of a comment cannot be commented on
core-commento-va-ancorato-blocco-non = the comment must be anchored to a block, not to an item
core-risposta-va-sullo-stesso-blocco = the reply must be on the same block as the comment it answers
core-commento = comment { $parent }
core-stato-non-valido = invalid status: { $status }
core-commento-2 = comment { $comment }
core-blocco-cronologia = history block { $v0 }
core-questo-elemento-non-ha-testo = this item has no text, so it has no history either
core-revisione = revision { $rev }
core-dai-nome-versione = give the version a name
core-versione = version { $rev }
core-oggetto-nello-spazio = item { $id } in space { $space }
core-id-blocco-duplicato = duplicate block id: { $id }
core-livello-titolo-non-valido = invalid heading level: { $level }
core-file-dell-oggetto = file of item { $id }
core-cartella-dello-spazio = folder of space { $space }
core-riferimento = reference { $id }
core-tipo-dell-oggetto-vuoto = the item type is empty
core-oggetto-esiste-gia = the item { $v0 } already exists
core-oggetto-non-questo-spazio = the item { $target } is not in this space
core-titolo-vuoto = the title is empty
core-oggetto-non-puo-stare-dentro = an item cannot be inside itself
core-non-lingua-esempio-it-en = “{ $v0 }” is not a language (for example it, en-GB, “English”)
core-lingua-testo-esempio-it-en = the language is a text (for example it, en-GB)
core-immagine-troppo-grande-mb-massimo = the image is too large ({ $v0 } MB, at most { $v1 } MB)
core-formato-non-supportato-esporta-immagine = the { $kind } format is not supported: export the image as JPEG or PNG
core-file-non-immagine-supportata-jpeg = the file is not a supported image (JPEG, PNG, GIF, WebP or SVG)
core-immagine = image { $name }
core-nome-relazione-vuoto = the relation name is empty
core-relazione-dell-albero-cambia-spostando = the tree relation is changed by moving items
core-oggetto-non-collega-se-stesso = an item cannot be linked to itself
core-segnalibro-non-trovato = the bookmark "{ $id }" is not in the text
core-capi-nell-albero = tree links ("{ $v0 }") have no bookmark ends
core-questo-oggetto-non-ha-corpo = this item has no body
core-blocco-non-esiste = block { $a } does not exist
core-blocco-non-esiste-2 = block { $id } does not exist
core-esiste-gia-blocco-id = a block with id { $v0 } already exists
core-id-blocco-non-corrisponde-all = the block id does not match the operation
core-blocco-non-puo-spostare-dopo = a block cannot be moved after itself
core-non-pacchetto-scrivistorie = this is not a Scrivistorie package
core-pacchetto-versione-serve-versione-piu = package of version { $v0 }: a newer version of Scrivistorie is needed
core-oggetto-non-valido = invalid item: { $e }
core-immagine-non-valida = invalid image { $name }
core-pacchetto-vuoto = the package is empty
core-albero-troppo-profondo = the tree is too deep: the maximum is { $max } levels
core-numero-fuori-scala = the number is out of range: at most { $max }
core-ora-non-valida = the hour is not a valid number
core-qualsiasi-tipo = any type
core-relazione-archiviata-collegamenti-restano-ma = Archived relation: the links stay, but no new ones are added
core-relazione-prevista = The relation is meant for { $v0 }
core-relazione-ammette-solo-elemento-ce = The relation allows a single item: there are { $live }
core-relazione-arriva = The relation leads to { $v0 }
core-ammette-solo-elemento-collegato-ce = It allows a single linked item: there are { $live }
core-elemento-nello-spazio = item { $root } in the space
core-relazione-archiviata = the relation “{ $v0 }” is archived
core-elemento-non-collega-se-stesso = an item cannot be linked to itself
core-senza-titolo = untitled
core-passa = { $owner_t }: “{ $v1 }” changes from { $v2 } to { $target_t }
core-ha-gia-collegamenti-ne-ammette = “{ $owner_t }” already has { $v1 } “{ $v2 }” links, which allows only one: remove some first
core-passa-2 = { $target_t }: “{ $inverse }” changes from { $v2 } to { $owner_t }
core-ha-gia-collegamenti-ne-ammette-2 = “{ $target_t }” already has { $v1 } “{ $inverse }” links, which allows only one: remove some first
core-cambia-spostando-elementi-nell-albero = “{ $v0 }” is changed by moving items in the tree
core-ammette-solo-elemento = “{ $v0 }” allows a single item
core-oggetto-non-questo-spazio-2 = the item { $t } is not in this space
core-gia-collegato-altro-elemento = “{ $v0 }” is already linked with “{ $v1 }” by another item
core-rispettare-limiti = To respect the limits of “{ $v0 }”: { $v1 }.
core-manca-nome-relazione = the relation name is missing
core-elementi-devono-essere-questo-spazio = the items must be in this space
core-mette-dentro = “{ $v0 }” puts { $v1 } inside { $v2 }
core-collegamenti-dell-albero-cambiano-spostando = tree links are changed by moving items
core-relazione-non-dichiarata-non-ha = the relation “{ $rel }” is not declared: it has no attributes
core-non-ha-attributo = “{ $v0 }” has no attribute “{ $attr }”
core-collegamento = link with { $target }
core-ordine-figli-cambia-nell-albero = the order of the children is changed in the tree
core-testo-lungo = Long text
core-si-no = Yes/no
core-data-storia = Story date
core-scelta-multipla = Multiple choice
core-indirizzo-web = Web address
core-cartella-dello-schema = schema folder: { $e }
core-scrittura-dello-schema = writing the schema: { $e }
core-schema-non-ripristinato = schema rejected ({ $motivo }), and the previous file could not be put back: { $e }
core-manca-nome-tipo = the type name is missing
core-c-gia-tipo = there is already a type “{ $label }”
core-tipo-non-creato = type not created
core-non-tipo-tuo-schema-puo = “{ $type_key }” is not a type of your schema: it can only be extended with fields
core-tipo = type { $type_key }
core-manca-nome-campo = the field name is missing
core-tipo-ha-gia-campo = the type already has a field “{ $v0 }”
core-campo-c-gia = the field “{ $k }” already exists
core-file-tipo-non-trovato = file of the type “{ $type_key }” not found
core-non-campo-tuo-schema-campi = “{ $field_key }” is not a field of your schema: core and standard fields cannot be changed
core-campo-titolo-non-archivia = the title field cannot be archived
core-perderebbero-dati-crea-campo-nuovo = from { $v0 } to { $t } data would be lost: create a new field
core-solo-campi-scelta-hanno-opzioni = only choice fields have options
core-c-gia-relazione = there is already a relation “{ $label }”
core-relazione-simmetrica-ha-stessi-tipi = a symmetric relation has the same types at both ends
core-manca-nome-visto-dall-altro = the name seen from the other side is missing
core-relazione-non-creata = relation not created
core-solo-relazioni-tue-modificano = only your own relations can be changed
core-relazione = relation “{ $key }”
core-nome-non-puo-essere-vuoto = the name cannot be empty
core-nome-visto-dall-altro-lato = the name seen from the other side cannot be empty
core-relazione-vale-gia-qualsiasi-tipo = the relation already applies to any type
core-manca-nome-dell-attributo = the attribute name is missing
core-relazione-ha-gia-attributo = the relation already has an attribute “{ $label }”
core-attributo-non-puo-essere-immagine = an attribute cannot be an image
core-relazione-non-trovata = relation not found
core-genere-campo-sconosciuto = unknown field kind “{ $other }”
core-spazio-c-gia-questo-computer = the space is already on this computer
core-nome-d-immagine-non-valido = invalid image name: { $name }
core-tuo-file = your file
core-file = the file { $user }/
core-non-caricherebbe-piu = { $whose }{ $v1 } would no longer load: { $v2 }
core-questo-elemento-non-ha-testo-2 = this item has no text
core-manca-blocco-proposta = the block of the proposal is missing
core-blocco = block { $id }
core-manca-testo-proposto = the proposed text is missing
core-blocco-proposto-ha-altro-id = the proposed block has a different id
core-niente-inserire = nothing to insert
core-blocco-inserire-c-gia = a block to insert already exists
core-testo-vuoto-non-c-dove = the text is empty: there is nowhere to anchor the proposal
core-niente-spostare = nothing to move
core-blocco-spostare-ripetuto = a block to move is repeated
core-intervallo-non-consecutivo = the blocks to delete must be consecutive, in the order of the text
core-scena-n = Scene { $n }
core-nessuno-stacco = no break of this kind in the text
core-divisione-figli-rimasti = { $errore } ({ $n ->
    [one] a child already created could not go to the trash: delete it from the tree
   *[other] { $n } children already created could not go to the trash: delete them from the tree
})
core-tipo-figli-non-valido = «{ $tipo }» is not a type with a text: choose another one for the children
core-intervallo-cambiato = { $n ->
    [one] a block changed after the split: delete it anyway?
   *[other] { $n } blocks changed after the split: delete them anyway?
}
core-blocco-non-sposta-dopo-se = a block is not moved after itself
core-blocchi-sono-gia-quel-punto = the blocks are already at that point
core-questa-proposta-non-riguarda-testo = this proposal does not concern the text
core-tipo-non-ha-campo = the type “{ $type_key }” has no field “{ $k }”
core-manca-campo = the field is missing
core-campo-ha-gia-questo-valore = the field “{ $campo }” already has this value
core-manca-tipo = the type is missing
core-tipo-non-esiste = the type “{ $tipo }” does not exist
core-elemento-nuovo-non-ha-nessun = the new item has no fields (at least the title)
core-questa-proposta-riguarda-testo = this proposal concerns the text
core-suggerimento = suggestion { $id }
core-questo-commento-non-suggerimento = this comment is not a suggestion
core-suggerimento-gia = the suggestion is already { $v0 }
core-documento-suggerimento = document of the suggestion
core-proposta-senza-testo = proposal without text
core-proposta-senza-base = proposal without a base
core-blocco-unito-ha-altro-id = the merged block has a different id
core-blocchi-proposti-sono-gia-testo = the proposed blocks are already in the text
core-blocchi-spostare-non-ci-sono = the blocks to move are no longer there
core-punto-cui-spostarli-non-c = the point where to move them is no longer there: reject the proposal and move them by hand
core-proposta-senza-campo = proposal without a field
core-campo-cambiato-dopo-proposta = the field “{ $campo }” changed after the proposal
core-proposta-senza-tipo = proposal without a type
core-cestino-non-modifica-nulla-ripristina = nothing can be changed in the trash: restore the item first
core-oggetto-nello-spazio-arrivo = item { $np } in the destination space
core-cestino-non-puo-eliminare = the trash cannot be deleted
core-oggetto-cestino = item { $id } in the trash

## Generi dei campi

kind-text = Text
kind-long-text = Long text
kind-number = Number
kind-boolean = Yes/no
kind-date = Date
kind-story-date = Story date
kind-select = Choice
kind-multi-select = Multiple choice
kind-tags = Labels
kind-url = Web address
kind-image = Image
kind-aliases = Aliases

## Errori del nucleo

err-forbidden = permission denied
err-not-found = not found: { $what }
err-conflict = { $n ->
        [one] conflict on 1 block
       *[other] conflict on { $n } blocks
    }
err-invalid = invalid request: { $message }
err-contract = package rejected: { $reasons }
err-contract-short = package rejected
err-locked = the encrypted space is locked
err-not-exportable = whoever shared this with you does not allow exporting, copying or duplicating it

## Schema (cs-schema)

schema-json-non-valido = invalid JSON: { $e }
schema-pacchetto-standard-rifiutato = standard package rejected: { $v0 }
schema-file-dovrebbe-chiamarsi-json = the file should be called { $v0 }.json
schema-formato-non-supportato = format { $v0 } not supported
schema-solo-nucleo-puo-riservare-chiavi = only the core can reserve keys
schema-manca-chiave = the key is missing
schema-chiave-non-valida-solo-minuscole = invalid key “{ $key }”: only lowercase letters, digits and _, starting with a letter, at most 40 characters
schema-chiave-riservata-nucleo = the key “{ $key }” is reserved for the core
schema-manca-id = the id is missing
schema-id-gia-usato-altra-definizione = the id { $id } is already used by another definition
schema-campo-manca-chiave = field “{ $v0 }”: the key is missing
schema-campo-chiave-non-valida = field “{ $v0 }”: invalid key “{ $key }”
schema-campo-c-gia = the field “{ $key }” already exists
schema-campo-manca-nome = field “{ $key }”: the name is missing
schema-campo-massimo-6-decimali = field “{ $key }”: at most 6 decimals
schema-campo-genere-aliases-solo-nucleo = field “{ $key }”: the aliases kind is only for the core
schema-campo-opzione-senza-chiave-ripetuta = field “{ $key }”: option “{ $v1 }” without a key or repeated
schema-estende-tipo-non-c = it extends the type “{ $target }”, which does not exist
schema-estendono-solo-tipi-livelli-inferiori = only types of lower levels can be extended: “{ $target }” is of the same level
schema-estensione-aggiunge-solo-campi-key = an extension only adds fields (key, body, title_field, children, deprecated and hidden are not allowed)
schema-solo-pacchetto-standard-puo-cambiare = only the standard package can change the labels of a type
schema-nuova-etichetta-campo-non-c = new label for the field “{ $k }”, which does not exist
schema-tipo-c-gia = the type “{ $key }” already exists
schema-field-labels-vale-solo-nelle = field_labels only applies to extensions
schema-manca-nome-tipo = the type name is missing
schema-campo-titolo-deve-essere-testo = the title field “{ $k }” must be text
schema-campo-titolo-non-c = the title field “{ $k }” does not exist
schema-serve-campo-testo-titolo = a text field is needed for the title
schema-relazione-c-gia = the relation “{ $key }” already exists
schema-servono-nome-nome-inverso = the name and the inverse name are needed
schema-tipo-non-c = the type “{ $t }” does not exist
schema-relazione-strutturale-indica-tipi-ai = a structural relation states the types at both ends
schema-relazione-strutturale-non-simmetrica-non = a structural relation is not symmetric and has no attributes
schema-relazione-simmetrica-ha-stessi-tipi = a symmetric relation has the same types at both ends
schema-relazione-simmetrica-ha-stessa-cardinalita = a symmetric relation has the same cardinality at both ends
schema-versione-deve-crescere-uso-pacchetto = the version must increase: { $v0 } is in use, the new package is { $v1 }
schema-estensione = extension of { $e }
schema-manca-tipo-archivia-non-toglie = the type “{ $v0 }” ({ $v1 }) is missing: it is archived, not removed
schema-tipo-cambia-chiave = the type { $v0 } changes key: “{ $v1 }” → “{ $v2 }”
schema-manca-campo-archivia-non-toglie = the field “{ $v0 }” ({ $v1 }) is missing: it is archived, not removed
schema-campo-cambia-chiave = the field “{ $v0 }” changes key: “{ $v1 }” → “{ $v2 }”
schema-campo-cambia-genere = the field “{ $v0 }” changes kind: { $v1 } → { $v2 }
schema-campo-perde-opzione-archivia-non = the field “{ $v0 }” loses the option “{ $v1 }”: it is archived, not removed
schema-opzione-campo-cambia-chiave = the option “{ $v0 }” of the field “{ $v1 }” changes key: “{ $v2 }” → “{ $v3 }”
schema-manca-relazione-archivia-non-toglie = the relation “{ $v0 }” ({ $v1 }) is missing: it is archived, not removed
schema-relazione-cambia-chiave = the relation “{ $label }” changes key: “{ $v1 }” → “{ $v2 }”
schema-relazione-cambia-natura-simmetrica-dell = the relation “{ $label }” changes nature (symmetric or tree)
schema-relazione-ammette-meno-tipi-partenza = the relation “{ $label }” allows fewer source types
schema-relazione-ammette-meno-tipi-arrivo = the relation “{ $label }” allows fewer target types
schema-relazione-passa-molti = the relation “{ $label }” goes from many to one
schema-serve-testo = a text is needed
schema-serve-numero = a number is needed
schema-serve-si-no-true-false = yes or no is needed (true or false)
schema-serve-data-aaaa-mm-gg = a date is needed (YYYY-MM-DD, YYYY-MM or YYYY)
schema-serve-chiave-opzione = the key of an option is needed
schema-opzione-archiviata = the option “{ $v0 }” is archived
schema-non-tra-opzioni = “{ $s }” is not among the options
schema-serve-elenco-chiavi = a list of keys is needed
schema-non-tra-opzioni-2 = “{ $k }” is not among the options
schema-serve-elenco-etichette = a list of labels is needed
schema-serve-indirizzo = an address is needed
schema-serve-immagine-dello-spazio-media = an image of the space is needed (media/…)
schema-serve-immagine-cartella-media-dello = an image from the space's media/ folder is needed
schema-non-numero = “{ $first }” is not a number
schema-non-data-storia = “{ $first }” is not a story date
schema-si = yes
schema-serve-data-storia = a story date is needed ({"{"}"anno": …{"}"})
schema-non-parte-data-storia = “{ $k }” is not part of a story date
schema-dev-essere-numero-intero = “{ $k }” must be an integer
schema-fuori-dai-limiti = “{ $k }” out of range ({ $n })
schema-manca-anno = the year is missing
schema-ora-non-valida = invalid “ora”
schema-giorno-vuole-mese = the day needs the month
schema-ora-vuole-giorno = the time needs the day
schema-calendario-dev-essere-id-calendario = “calendario” must be the id of a calendar
schema-non-id-calendario = “{ $c }” is not the id of a calendar
schema-valore-minimo = the minimum value is { $v0 }
schema-valore-massimo = the maximum value is { $v0 }
schema-non-indirizzo-http-https-mailto = “{ $s }” is not an address (http://, https:// or mailto:)
schema-non-indirizzo = “{ $s }” is not an address
schema-non-data-aaaa-mm-gg = “{ $s }” is not a date (YYYY-MM-DD, YYYY-MM or YYYY)
schema-non-data-scrivi-esempio-3 = “{ $s }” is not a date: write for example 3/3/1952, March 1952 or 1952

## Account (cs-users)

users-troppi-collegamenti-attesa-riprova-tra = too many pending links: try again in a few minutes
users-nessun-codice-libero-riprova = no free code: try again
users-utente = user { $user }
users-codice-sconosciuto-scaduto-chiedine-nuovo = unknown or expired code: ask for a new one from the app
users-questo-codice-gia-stato-usato = this code has already been used
users-system-db-versione-piu-nuova = system.db is from a newer version ({ $version }) of this program ({ $v1 })
users-account-non-ha-mail = the account has no email
users-link-non-valido-scaduto = the link is not valid or has expired
users-link-mail-account-non-ha = the link is for an email the account no longer has
users-utente-2 = user { $id }
users-account-non-aspetta-approvazione = the account is not waiting for approval
users-rifiuta-solo-iscrizione-attesa-account = only a pending registration can be rejected: an active account can be disabled
users-account-attivo = active account
users-manca-conferma-mail-apri-link = the email is not confirmed yet: open the link we sent you
users-account-aspetta-approvazione-amministratore = the account is waiting for an administrator's approval
users-account-sta-essere-eliminato = the account is about to be deleted
users-nome-utente-va-2-32 = the username must be 2 to 32 characters long
users-nome-utente-ammette-solo-lettere = the username only allows letters without accents, digits, dot, hyphen and underscore
users-mail-non-sembra-valida = the email does not look valid
users-c-gia = { $v0 } already exists
users-percorso-non-valido = invalid path
users-nome-utente-gia-usato = the username “{ $username }” is already taken
users-questa-mail-gia-usata-altro = this email is already used by another account
users-nome-vuoto = the name is empty
users-password-attuale-non-giusta = the current password is not right
users-serve-almeno-amministratore = at least one administrator is needed
users-ultimo-amministratore-non-disattiva = the last administrator cannot be disabled
users-proprio-account-dal-profilo = you delete your own account from your profile
users-chiave = key { $key }
users-invito-non-valido-scaduto = the invitation is not valid or has expired
users-password-deve-avere-almeno-caratteri = the password must have at least { $MIN_PASSWORD } characters
users-questa-password-tra-piu-usate = this password is among the most used: choose another one
users-password-ha-troppi-caratteri-ripetuti = the password has too many repeated characters
users-password-non-deve-contenere-nome = the password must not contain the username, the name or the email
users-sessione = session { $id }
users-password-non-giusta = the password is not right
users-confermare-scrivi-tuo-nome-utente = to confirm, type your username, “{ $v0 }”
users-sei-ultimo-amministratore-prima-rendi = you are the last administrator: first make someone else an administrator
users-account-non-eliminazione = the account is not being deleted

## Account (cs-users)

users-nome-utente-password-non-validi = invalid username or password
users-non-trovato = not found: { $v0 }
users-database-degli-account = account database: { $v0 }

## Cifratura (cs-crypto)

crypto-password-sbagliata = wrong password
crypto-dati-cifrati-non-validi-manomessi = encrypted data invalid or tampered with
crypto-formato-non-valido = invalid format: { $v0 }
crypto-chiave-recupero-non-valida = invalid recovery key: { $v0 }

## Sincronizzazione (cs-sync)

sync-non-trovato = not found: { $v0 }
sync-file-cambiato-sul-server-versione = the file changed on the server (version { $v0 })
sync-spazio-esaurito-byte-usati = out of space: { $usato } bytes used of { $quota }
sync-file-troppo-grande-piu-byte = file too large: at most { $v0 } bytes
sync-archivio-sincronizzazione = sync archive: { $v0 }
sync-archivio-sincronizzazione-2 = sync archive: { $v0 }

## Archivio dei file (cs-store)

store-locked-space = Encrypted space
store-errore = I/O error on { $path }: { $source }
store-file-non-valido = invalid file { $path }: { $source }
store-file-contiene-oggetto-non = the file { $path } contains the item { $found }, not { $expected }
store-oggetto-non-trovato-nello-spazio = item { $id } not found in space { $space }
store-impossibile-osservare-cartella-dati = cannot watch the data folder: { $v0 }
store-spazio-cifrato-bloccato = the encrypted space { $space } is locked

## Modello dei dati (cs-model)

model-json-non-valido = invalid JSON: { $v0 }
model-campo-format-manca-non-intero = the `format` field is missing or is not a positive integer
model-formato-piu-recente-quello-supportato = format { $found } newer than the supported one ({ $supported }): update the app
model-id-blocco-duplicato-nello-stesso = duplicate block id in the same item: { $v0 }
model-capo-legame-vuoto = a relation has an empty end (bookmark): { $target }
model-livello-titolo-non-valido-blocco = invalid heading level ({ $level }) in block { $block }: it must be between 1 and 6

## Cache (cs-index)

index-errore-sqlite = SQLite error: { $v0 }

## Server web (cs-web)

web-modalita-locale-c-solo-utente = in local mode there is a single user: no accounts
web-pagina-non-trovata = page not found
web-troppi-tentativi-questo-indirizzo-riprova = Too many attempts from this address: try again in a minute.
web-troppi-tentativi-sbagliati-riprova-tra = Too many wrong attempts: try again in a quarter of an hour.
web-questo-account-serve-verifica-automatica = This account needs a longer automatic check: wait for it to finish and press “Log in” again.
web-verifica-anti-robot-non-riuscita = The anti-bot check failed: try again.
web-verifica-automatica-non-riuscita-riprova = The automatic check failed: try again (JavaScript is needed).
web-nome-utente-mail-password-non = Invalid username (or email) or password.
web-due-password-non-coincidono = The two passwords do not match.
web-account-non-trovato = account not found
web-serve-amministratore = an administrator is needed
web-server-non-spedisce-mail-copia = the server does not send emails: copy the link and send it yourself
web-utente-sconosciuto = (unknown user)
web-non-c-nessun-utente = there is no user “{ $v0 }”
web-questa-versione-compilata-senza-ai = this version is built without the AI
web-ai-non-attiva-questo-server = the AI is not active on this server
web-dialogo-non-trovato = conversation not found
web-ai-non-disponibile = AI not available
web-id-non-valido-lettere-cifre = invalid id: “{ $v0 }” (letters, digits, - and _)
web-due-fornitori-stesso-id = two providers with the same id: { $v0 }
web-indirizzo-deve-cominciare-http-https = the address of { $v0 } must start with http:// or https://
web-due-motori-stesso-id = two engines with the same id: { $v0 }
web-manca-comando = the command of { $v0 } is missing
web-nessuna-cartella-aperta = no folder open
web-spazio-non-piu-accessibile = (space no longer accessible)
web-chiave-vuota = the key is empty
web-fornitore-sconosciuto = unknown provider
web-motore-non-configurato = the engine “{ $id }” is not configured
web-aggiungila-nelle-impostazioni-dell-ai = { $v0 }: { $e }. Add it in the AI settings.
web-spazio-cifrato-ai-ci-lavora = the space is encrypted: the AI works on it only if you agree (the text it reads goes to the service or program you use)
web-spazio-non-cifrato = the space is not encrypted
web-nessun-motore-configurato-aggiungine-nelle = no engine configured: add one in the AI settings
web-nuovo-dialogo = New conversation
web-comando-non-esiste = the command “/{ $id }” does not exist
web-messaggio-vuoto = the message is empty
web-questo-dialogo-ha-gia-speso = This conversation has already spent { $spesa } (limit { $max }): open a new one, or raise the limit in the AI settings.
web-oggi-hai-gia-speso-limite = Today you have already spent { $spesa } (daily limit { $max }): try again tomorrow, or raise the limit in the AI settings.
web-comando-non-trova-installalo-indica = { $v0 }: the command “{ $v1 }” cannot be found. Install it, or give its full path in the AI settings.
web-ha-letto = read “{ $v0 }”
web-ha-guardato-elenco-documenti = looked at the list of documents
web-ha-cercato-risultati = searched for “{ $v0 }” ({ $n } results)
web-ha-guardato-collegamenti = looked at the links of { $v0 }
web-niente-cambiare = nothing to change in “{ $titolo }”
web-ha-cambiato-tag-categorie = changed tags and categories of “{ $titolo }”: { $v1 }
web-ha-creato-dentro = created “{ $creati }” inside “{ $titolo }”
web-ha-cambiato = changed { $cosa } in “{ $titolo }”
web-ha-proposto = proposed { $cosa } in “{ $titolo }”
web-ha-commentato = commented on { $breve } in “{ $titolo }”
web-1-modifica-applicata = 1 change applied
web-modifiche-applicate = { $n } changes applied
web-testo = { $quante } in “{ $titolo }”
web-1-proposta-creata = 1 proposal created
web-proposte-create = { $n } proposals created
web-ha-letto-tipi-dello-spazio = read the types of the space
web-accesso-non-autorizzato-titolo = Unauthorized access
web-accesso-non-autorizzato-1 = This is the Scrivistorie app of this computer. It opens with a secret address ending in ?token=…: close this page and start the Scrivistorie program again; it opens the browser at the right address by itself (if it is already running, it opens that one). After the first access this browser remembers it; another browser, or a private window, does not.
web-accesso-non-autorizzato-2 = Started from a terminal, the app prints the address at startup (“Apri: http://…?token=…”).
web-accesso-non-autorizzato-3 = Are you looking for your account on a sync server instead (after an invitation or a registration)? It is at another address: the one in the link in the email. The app on the computer connects to the server from the menu Scrivistorie → Synchronization…
web-solo-amministratore-spegne-server = only an administrator can shut down the server
web-serve-accesso-sessione-scaduta-chiave = access is needed: session expired or invalid key
web-richiesta-origine-non-ammessa = request from an origin that is not allowed ({ $origin })
web-token-mancante-non-valido = missing or invalid token
web-manca-verifica = the check is missing
web-verifica-malformata = malformed check
web-firma-sfida-non-valida = invalid challenge signature
web-sfida-altro-modulo = challenge of another form
web-sfida-scaduta = expired challenge
web-modulo-spedito-troppo-presto = form sent too early
web-soluzione-sbagliata = wrong solution
web-sfida-gia-usata = challenge already used
web-sfida-troppo-facile-questo-account = challenge too easy for this account
web-verifica-servizio-esterno-non-riuscita = the external service check failed
web-portachiavi-chiuso-serve-sua-password = the keyring is closed: its password is needed
web-password-sbagliata = wrong password
web-due-password-non-coincidono-2 = the two passwords do not match
web-password-portachiavi-deve-avere-almeno = the keyring password must have at least { $MIN_PASSWORD } characters (a sentence is perfect)
web-portachiavi-c-gia = the keyring already exists
web-non-c-ancora-portachiavi = there is no keyring yet
web-non-c-portachiavi = there is no keyring
web-chiave-recupero-non-apre-questo = the recovery key does not open this keyring
web-questo-spazio-non-tuo-portachiavi = this space is not in your keyring (does it come from another computer?): it opens with its own password
web-questo-spazio-non-tuo-portachiavi-2 = this space is not in your keyring and has no password of its own: it opens only from the keyring it was encrypted with
web-almeno-caratteri = at least { $MIN_PASSWORD } characters
web-questa-app-sul-computer-collega = this is the app on the computer: it connects to a server
web-serve-accesso = access is needed
web-questo-codice-gia-stato-usato = This code has already been used: ask for a new one from the app.
web-codice-sconosciuto-scaduto-vale-dieci = Unknown or expired code (it lasts ten minutes): check you typed it correctly, or ask for a new one from the app.
web-app-collegata = App connected
web-collegata-tuo-account-torna-all = “{ $v0 }” is connected to your account. Go back to the app: in a few seconds it will notice by itself.
web-tuo-profilo = Your profile
web-collegamento-rifiutato = Connection refused
web-app-non-stata-collegata = The app was not connected.
web-server-non-risponde-controlla-indirizzo = the server { $server } does not answer: check the address and the connection
web-server-non-riconosce-piu-questo = the server no longer recognizes this computer (connection removed from the profile?): connect it again
web-app-scrivistorie-non-server-sincronizzazione = { $v0 } is a Scrivistorie app, not a sync server
web-server-risponde = the server { $v0 } answers: { $msg }
web-scrivi-indirizzo-server = type the server address
web-non-sembra-indirizzo-server = “{ $input }” does not look like a server address
web-scrivistorie = Scrivistorie on { $h }
web-scrivistorie-questo-computer = Scrivistorie on this computer
web-non-risponde-server-sincronizzazione-scrivistorie = no Scrivistorie sync server answers at { $server }: check the address
web-non-sembra-server-scrivistorie = { $server } does not look like a Scrivistorie server
web-risposta-server-non-valida = invalid server response
web-chiave-mancante = missing key
web-chiave-senza-id = key without an id
web-portachiavi-non-allineato = Keyring out of sync: { $v0 }
web-app-non-collegata-server = the app is not connected to a server
web-chiave-collegamento-non-trova-piu = the connection key can no longer be found (system keyring?): connect again
web-portachiavi-sul-server-illeggibile = unreadable keyring on the server: { $e }
web-nessun-portachiavi-ancora-nascera-primo = No keyring yet: it will be created with the first encrypted space or the first sync.
web-portachiavi-questo-computer-conservato-cifrato = This computer's keyring is kept (encrypted) on the server.
web-portachiavi-arrivato-dal-server-apre = The keyring came from the server: it opens with the same password.
web-portachiavi-stesso-qui-sul-server = The keyring is the same here and on the server.
web-portachiavi-server-non-autenticato = The keyring on the server was not written with your master key (tampered with, or written by an old version of Scrivistorie): it was not taken, and this computer's keyring is back on the server.
web-portachiavi-server-in-attesa = The server has a keyring different from this computer's: it is checked when you open the keyring (with the old or the new password).
web-questo-computer-ha-portachiavi-diverso = This computer has a different keyring from the one on the server: below you can switch to the server's.
web-apri-prima-portachiavi-questo-computer = open this computer's keyring first
web-sul-server-non-c-portachiavi = there is no keyring on the server
web-chiave-recupero-non-apre-portachiavi = the recovery key does not open the server's keyring
web-password-portachiavi-server-sbagliata = wrong password for the server's keyring
web-questo-computer-usa-ora-portachiavi = This computer now uses the server's keyring, with the new password: the other computers will use it too (the previous one is in portachiavi.precedente.json).
web-questo-computer-usa-ora-portachiavi-2 = This computer now uses the server's keyring (the previous one is in portachiavi.precedente.json).
web-chiave-non-piu-quella-prima = { $username }'s key is no longer the same as before: if they did not change it themselves (new keyring), someone could be impersonating them. Compare the fingerprint by voice before accepting it
web-persona-non-trovata = person not found
web-risposta-server-senza-id = server response without an id
web-spazio-non-sincronizza-prima-sincronizza = the space is not synchronized: first “Synchronize”, then share
web-solo-chi-ha-creato-spazio = only the person who created the space chooses who to share it with
web-apri-spazio-cifrato-prima-condividerlo = open the encrypted space before sharing it
web-apri-portachiavi-serve-sua-password = open the keyring (its password is needed)
web-ruolo-sconosciuto = unknown role: { $v0 }
web-scrivi-nome-utente-persona = type the person's username
web-non-ha-ancora-collegato-app = { $v0 } has not connected an app to this server yet: without their key an encrypted space cannot be shared
web-spazio-senza-slot = space without slots
web-spazio-non-ha-password-sua = the space has no password of its own
web-password-dello-spazio-non-giusta = the space password is not right
web-questa-persona-non-ha-chiave = this person has no key on the server
web-chiave-sul-server-cambiata-ancora = the key on the server changed again: reopen the list
web-formato-sconosciuto = unknown format: { $f }
web-ambito-sconosciuto = unknown scope: { $s }
web-modello-sconosciuto = unknown template: { $key }
web-lettura-modello = reading the template
web-pdf-non-puo-comporre = The PDF cannot be composed: { $v0 }
web-modello-riga = in the template “{ $template_name }”, line { $n }: { $msg }
web-modello-deve-definire-documento-titolo = { $msg } (the template “{ $template_name }” must define documento(titolo:, tipo:, metadati:, body) and cambio-scena())
web-solo-nell-app-finestra = only in the app in a window
web-file-non-salvato = file not saved: { $e }
web-aprono-solo-indirizzi-web-http = only web addresses (http, https) and mailto are opened
web-mostrano-solo-file-salvati-dall = only files saved by the app are shown
web-file-non-tra-quelli-aperti = the file is not among those opened with the app
web-non-file-json = { $v0 } is not a JSON file
web-non-chiave-firma-scrivistorie = it is not a Scrivistorie signing key
web-file-chiave-non-base64 = the key file is not in base64
web-file-chiave-non-contiene-chiave = the key file does not contain a signing key
web-git-non-avvia-installato = git does not start ({ $e }): is it installed?
web-git-non-riuscito = git { $v0 } failed
web-remoto-non-ha-accettato-credenziali = the remote did not accept the credentials: type in the dialog the username and an access token with write permission ({ $v0 })
web-chiave-ssh-non-stata-accettata = the SSH key was not accepted (a key without a passphrase or a running ssh-agent is needed), or use the https:// address with a token ({ $v0 })
web-senza-titolo = untitled
web-scrivi-percorso-completo-cartella = type the full path of the folder
web-inviare-serve-indirizzo-repository-remoto = to push, the address of the remote repository is needed
web-serve-git-installato-sul-computer = git must be installed on the computer (https://git-scm.com)
web-cartella-contiene-gia-altri-file = the folder “{ $v0 }” already contains other files: choose an empty one, or a Scrivistorie archive
web-copia = copy of “{ $v0 }”: { $e }
web-ci-sono-spazi-cifrati-ma = There are encrypted spaces but no keyring on this computer.
web-esportazione-scrivistorie = Export from Scrivistorie ({ $v0 ->
    [one] 1 space
   *[other] { $v0 } spaces
})
web-commit-sono-pronti-ma-invio = the commits are ready, but pushing to the remote failed: { $v0 }
web-remoto-aveva-commit-qui-non = The remote had commits that were not here: they have been merged. Where the same file changed on both sides, this computer's version wins; spaces that come from another computer stay in the archive.
web-unione-remoto = Merge with the remote
web-unione-remoto-non-riuscita = merging with the remote failed: { $v0 }
web-elenco-degli-spazi-dopo-unione = List of spaces after merging with the remote
web-modifica-esterna = external change
web-prima-ripristino = before a restore
web-lavoro-giorno-parole = the day's work, { $v0 } words
web-archivio-scrivistorie-questo-repository-stato =
    # Scrivistorie archive
    {""}
    This repository was written by Scrivistorie. Every unencrypted space has a folder with the texts in Markdown, readable here too; the history of the texts is in the commits.
    {""}
    To reopen the spaces in Scrivistorie on another computer: menu File → **Git archive…** → “Import”, with the folder of this repository (or its address).
    {""}
    The `_scrivistorie/` folder contains the spaces as the app saves them, with history, comments and images: the import puts them back from there exactly as they were (encrypted spaces stay encrypted, and the keyring is closed by its password). Do not change it by hand.
    {""}
    ## Spaces
    {""}
    {""}
web-cifrato-elementi =
    - { $v0 } (encrypted), { $v1 } items
    {""}
web-scegli-cartella-scrivi-indirizzo-repository = choose a folder or type the address of the repository
web-repository-non-clona = the repository cannot be cloned: { $v0 }
web-non-archivio-scrivistorie-manca = “{ $v0 }” is not a Scrivistorie archive ({ $META_DIR }/{ $REPO_FILE } is missing)
web-scegli-almeno-spazio = choose at least one space
web-non-archivio-scrivistorie = it is not a Scrivistorie archive
web-spazi-cifrati-dell-archivio-sono = The encrypted spaces of the archive belong to another keyring: they stay closed until you use that one (menu Account → Keyring…), or the space password.
web-spazio-non-nell-archivio = the space { $id } is not in the archive
web-anteprima-scaduta-scegli-nuovo-cartella = preview expired: choose the folder again
web-caricamento-scaduto-scegli-nuovo-cartella = upload expired: choose the folder again
web-nessun-file-importare = no files to import
web-importazione-troppo-profonda = the folders are nested too deeply: the maximum is { $max } levels
web-manca-percorso-file-x-file = the file path is missing (X-File-Path)
web-scegli-tipi-cartelle-file = choose the types for folders and files
web-solo-proprietario-dello-spazio-aggiunge = only the owner of the space adds fields to their schema: choose an existing field
web-modifica-unilaterale-servizio = Unilateral change of the service
web-limitazione-responsabilita = Limitation of liability
web-sospensione-account = Account suspension
web-deroga-foro-competente = Derogation from the competent court
web-non-pubblicato = { $href } (not published)
web-termini-condizioni-d-uso = Terms and Conditions of Use
web-privacy-policy = Privacy Policy
web-conferma-mail = Confirm your email
web-controlla-posta = Check your mail
web-abbiamo-scritto-apri-link-mail = We wrote to { $email }. Open the link in the email to confirm the registration (it lasts 24 hours). If it does not arrive, look in the spam folder.
web-iscrizione-invito = Registration by invitation
web-questo-server-entra-solo-invito = On this server you can only join with an invitation: ask whoever runs it.
web-vai-all-accesso = Go to login
web-iscriverti-vanno-accettati-termini-condizioni = To register you must accept the Terms and Conditions of Use and the Privacy Policy.
web-iscriverti-vanno-approvate-specificamente-clausole = To register you must specifically approve the clauses indicated (arts. 1341 and 1342 of the Italian Civil Code).
web-serve-consenso-alle-comunicazioni-tecniche = Consent to technical communications is needed: without it, we cannot send you the confirmation.
web-questo-server-ci-iscrive-solo = On this server you can only register with an email from: { $v0 }.
web-se-aspetta-ancora-conferma-ti = If { $email } is still waiting for confirmation, we sent you a new link.
web-ultimo-passo-conferma-questa-mail = One last step: confirm that this email is yours.
web-mail-confermata = Email confirmed
web-grazie-ora-amministratore-deve-approvare = Thank you. Now an administrator must approve the account: you will get an email when you can log in.
web-mail-confermata-2 = The email is confirmed.
web-vai-scrivistorie = Go to Scrivistorie
web-link-non-valido = Invalid link
web-password-dimenticata = Forgotten password
web-questo-server-non-spedisce-mail = This server does not send emails: ask an administrator for a link to choose a new one.
web-se-c-account-quei-dati = If there is an account with those details and an email, we sent you a link to choose a new password (it lasts one hour).
web-torna-all-accesso = Back to login
web-modalita-fissata-file-configurazione-server = the mode is set in the server configuration file
web-senza-mail-non-ci-puo = registration is impossible without email: configure email sending in the server file ([mail])
web-scrivistorie-questa-mail-stata-mandata =
    {""}
    {""}
    --
    Scrivistorie · { $base }
    This email was sent automatically: no need to reply.
    {""}
web-dopo-conferma-amministratore-approvera-account = After the confirmation an administrator will approve the account: you will get an email when you can log in.
web-dopo-conferma-entri-subito = After the confirmation you can log in right away.
web-ciao-completare-iscrizione-scrivistorie-nome =
    Hello { $v0 },
    {""}
    to complete your registration to Scrivistorie with the username “{ $v1 }”, confirm your email by opening this link (it lasts 24 hours):
    {""}
    { $base }/conferma/{ $token }
    {""}
    { $dopo }
    {""}
    If you did not register, ignore this email: without confirmation the account deletes itself after a week.{ $v5 }
web-conferma-tua-iscrizione-scrivistorie = Confirm your registration to Scrivistorie
web-ciao-qualcuno-forse-tu-ha =
    Hello { $v0 },
    {""}
    someone (maybe you) tried to register to Scrivistorie with this email, which already has an account: the username is “{ $v1 }”.
    {""}
    To log in: { $base }/login
    If you do not remember the password: { $base }/password-dimenticata
    {""}
    If it was not you, you can ignore this email: nothing has changed.{ $v3 }
web-hai-gia-account-scrivistorie = You already have an account on Scrivistorie
web-ciao-hai-indicato-questa-mail =
    Hello { $v0 },
    {""}
    you gave this email for your Scrivistorie account (“{ $v1 }”). Confirm it by opening this link (it lasts 24 hours):
    {""}
    { $base }/conferma/{ $token }
    {""}
    If it was not you, ignore this email and check your account.{ $v4 }
web-conferma-nuova-mail-scrivistorie = Confirm the new email for Scrivistorie
web-ciao-scegliere-password-nuova-account =
    Hello { $v0 },
    {""}
    to choose a new password for the account “{ $v1 }”, open this link (it lasts one hour):
    {""}
    { $base }/invito/{ $token }
    {""}
    If you did not ask for it, ignore this email: the password stays the same.{ $v4 }
web-password-nuova-scrivistorie = New password for Scrivistorie
web-come-amministratore = {" "}as an administrator
web-ciao-ti-invita-scrivistorie-app =
    Hello,
    {""}
    { $from } invites you{ $come } to Scrivistorie, an app for writing stories, novels and essays.
    {""}
    To create your account open this link (it lasts { $days } days):
    {""}
    { $base }/invito/{ $token }
    {""}
    If you were not expecting this invitation, ignore this email.{ $v5 }
web-invito-scrivistorie = An invitation to Scrivistorie
web-ciao-iscritto-ha-confermato-mail =
    Hello { $v0 },
    {""}
    { $v1 } (“{ $v2 }”, { $v3 }) registered and confirmed the email: they are waiting for your approval.
    {""}
    Open Scrivistorie and choose Users… from the menu at the top right: { $base }/{ $v5 }
web-iscrizione-approvare-scrivistorie = A registration to approve on Scrivistorie
web-questo-server-non-scrive-browser =
    On this server you do not write in the browser: you write with the Scrivistorie app on your computer, and here the texts are synchronized encrypted (the server keeps them without being able to read them).
    {""}
    1. Install and open the Scrivistorie app on your computer (ask whoever invited you). Once open, the app opens the browser at the right address by itself, ending with “?token=…”: the token belongs to the app on your computer, it does not come by email. If the browser does not open, the address is in the “token” file in the Scrivistorie configuration folder (~/.config/scrivistorie on Linux, ~/Library/Application Support/Scrivistorie on macOS, %APPDATA%\Scrivistorie on Windows): http://127.0.0.1:4321/?token=<content of the file>.
    2. In the app, menu Scrivistorie → Synchronization…: type the address of this server, { $base }, and a name for the computer.
    3. A server page opens with a code: log in with your account and confirm. From then on the app synchronizes, and in Synchronization… you find the spaces shared with you (“Download”).
web-ciao-tuo-account-scrivistorie-pronto =
    Hello { $v0 },
    {""}
    your Scrivistorie account (“{ $v1 }”) is ready.
    {""}
    { $v2 }
    {""}
    Your account (password, connected devices, data): { $base }/profilo{ $v4 }
web-benvenuto-scrivistorie-come-cominciare = Welcome to Scrivistorie: how to start
web-ciao-tuo-account-scrivistorie-stato =
    Hello { $v0 },
    {""}
    your Scrivistorie account (“{ $v1 }”) has been approved: you can log in.
    {""}
    { $base }/login
    {""}
    { $v3 }{ $v4 }
web-tuo-account-scrivistorie-attivo = Your Scrivistorie account is active
web-ciao-abbiamo-ricevuto-richiesta-eliminare =
    Hello { $v0 },
    {""}
    we received the request to delete your Scrivistorie account (“{ $v1 }”). The account and your spaces will be deleted on { $date }; until then your spaces are not visible, not even to the people you shared them with.
    {""}
    If you changed your mind, or if you did not ask for it, cancel here:
    {""}
    { $base }/annulla-eliminazione/{ $token }
    {""}
    You can also log in with your password: you will be offered to cancel.{ $v5 }
web-tuo-account-scrivistorie-sara-eliminato = Your Scrivistorie account will be deleted
web-ciao-tuo-account-scrivistorie-tuoi =
    Hello,
    {""}
    your Scrivistorie account (“{ $username }”) and your spaces have been deleted, as you asked. The email and the username are free again.
    {""}
    Thank you for writing with us.
    {""}
    --
    Scrivistorie
    This email was sent automatically: no need to reply.
    {""}
web-tuo-account-scrivistorie-stato-eliminato = Your Scrivistorie account has been deleted
web-ciao-mail-tuo-account-scrivistorie =
    Hello { $v0 },
    {""}
    the email of your Scrivistorie account (“{ $v1 }”) has been changed to { $new }. The next emails will arrive there.
    {""}
    If it was not you, write to whoever runs the server and change your password right away.{ $v3 }
web-mail-tuo-account-scrivistorie-cambiata = The email of your Scrivistorie account has changed
web-non-puoi-aggiungere-immagini-questo = you cannot add images to this space
web-indirizzo-non-valido = invalid address
web-scaricano-solo-indirizzi-http-https = only http and https addresses are downloaded
web-immagine-indirizzo-locale = the image address is on this computer or the local network: it is not downloaded
web-non-ha-risposto-tempo = { $host } did not answer in time
web-non-risponde = { $host } does not answer
web-ha-risposto = { $host } answered { $v1 }
web-immagine-troppo-grande-massimo-mb = the image is too large (at most { $v0 } MB)
web-scaricamento-interrotto = { $host }: download interrupted
web-modelli-li-cambia-amministratore = templates are changed by an administrator
web-nome-modello-non-valido = invalid template name
web-dai-nome-modello = give the template a name
web-modello-sconosciuto-2 = unknown template: { $from }
web-senza-nome = unnamed
web-serve-file-caratteri-ttf-otf = a .ttf, .otf or .ttc font file is needed
web-file-vuoto-troppo-grande-massimo = the file is empty or too large (at most 40 MB)
web-non-sembra-file-caratteri = “{ $name }” does not look like a font file
web-nome-file-non-valido = invalid file name
web-altra-persona = another person
web-solo-modalita-server = only in server mode
web-serve-sessione-browser = a browser session is needed
web-tuoi-dati-scrivistorie-account-json =
    Your data on Scrivistorie
    ==========================
    {""}
    account.json      the account: name, email, data consents, API keys (without the secrets),
    open sessions, the log of what happened to the account, and the
    spaces you own on the sync server (only the identifier and how many
    people receive them).
    {""}
    The content of the spaces is not here: on the server it is encrypted and
    opens only with the Scrivistorie app, which keeps its copy on your computer.
    {""}
web-annulla-eliminazione = Cancel the deletion
web-account-eliminazione = Account being deleted
web-hai-chiesto-eliminare-account-sara = You asked to delete the account “{ $v0 }”: it will be deleted on { $date }, with its spaces. If you changed your mind you can still cancel.
web-account-sara-eliminato-vuoi-tenerlo = The account “{ $v0 }” will be deleted on { $v1 }. Do you want to keep it?
web-link-non-valido-scaduto = The link is not valid or has expired.
web-elimina-subito-solo-account-ha = only an account that asked for deletion can be deleted immediately
web-server-dice-ma-registro-dice = { $key }: the server says { $v1 } but the register says { $v2 }
web-contenuto-mandato-dal-server-non = { $key }: the content sent by the server is not the registered one
web-server-ha-mandato-registro-dello = the server sent an older space register (version { $v0 }, here already { $v1 }): ignored
web-server-ha-mandato-due-registri = the server sent two different registers with the same version ({ $v0 })
web-gestore-file-non-aperto = the file manager did not open
web-server-non-gira-questo-computer = the server does not run on this computer: the folder would open on the server. Use “Copy the file path”
web-ricerca-vuota = the search is empty
web-solo = only one
web-qualsiasi-tipo = any type
web-testo-lungo = Long text
web-scelta-multipla = Multiple choice
web-solo-proprietario-dello-spazio-aggiunge-2 = only the owner of the space adds fields to their schema
web-nessun-pacchetto-standard = no standard package
web-spazio-non-piu-sul-server = the space is no longer on the server, or no longer shared with you: the copy on this computer stays
web-spazio-cifrato-chiuso-sincronizza-quando = encrypted space closed: it synchronizes when you open it
web-apri-portachiavi-sincronizzare-questo-spazio = open the keyring to synchronize this space
web-spazio-non-piu-sul-server-2 = the space is no longer on the server for you
web-firma-attribuita-non-valida-file = { $key }: the signature attributed to { $v1 } is not valid (the file was changed, or that person did not send it): not applied
web-secondo-registro-dello-spazio-ha = { $key }: according to the space register it was signed by { $v1 }, but the signature is missing or belongs to someone else: not applied
web-registro-dello-spazio-sul-server = the space register on the server does not open (tampered with, or encrypted with a key that is not here)
web-server-manda-versione-piu-vecchia = { $key }: the server sends an older version than the registered one
web-server-non-manda-file-registro = { $key }: the server does not send a file the register says is present
web-modifica-arrivata-dal-server-non = { $k }: a change that came from the server has not been confirmed by the space register for more than a day (here it stays as it was)
web-space-json-non-valido = invalid space.json
web-server-ha-rimandato-versione-vecchia = the server sent back an old version of space.json, with a space key that is no longer valid: ignored
web-chiave-vecchia-dello-spazio-rifiutata = old space key, rejected
web-chiave-nuova-non-firmata = the server sent a new space key that the owner did not sign: it was not adopted, the space keeps its key
web-chiave-nuova-non-firmata-rifiutata = new space key not signed by the owner, rejected
web-space-json-non-firmato-proprietario = the server does not have the space key signed by the owner: you can download it once the owner has synced with an updated version of Scrivistorie
web-spazio-sparito = space gone
web-id-diverso-dal-nome-file = id different from the file name
web-file-non-scritto = file not written
web-revisione-non-apre = revision that does not open
web-immagine-non-apre = image that does not open
web-immagine-non-scritta = image not written
web-spazio-senza-slot-sincronizzazione = space without a sync slot
web-file-senza-percorso = file without a path
web-immagine-senza-nome = image without a name
web-file-sconosciuto = unknown file: { $key }
web-cestino-non-sincronizza = the trash is not synchronized
web-apri-spazio-cifrato-prima-sincronizzarlo = open the encrypted space before synchronizing it
web-spazio-c-gia-questo-computer = the space is already on this computer
web-spazio-sul-server-non-ha = the space on the server does not have its data yet: try again shortly
web-spazio-stato-cifrato-altro-portachiavi = the space was encrypted with another keyring (or is no longer shared with you): it does not open here
web-spazio-non-sincronizza = the space is not synchronized
web-nessuna-chiave-firma-nuova-questa = no new signing key for this person
web-impronta-firma-non-corrisponde = the fingerprint is not that of the signing key remembered for this person: reopen the dialog and compare it again
web-proprietario-cambiato-dal-server = the server says the space now belongs to { $who }: until you accept it (in the «Synchronization» dialog, comparing their signature fingerprint) the previous owner stays, and a new key signed by { $who } is not valid
web-nessun-proprietario-nuovo = no new owner to accept for this space
web-errore-dell-archivio-sincronizzazione = sync archive error
web-errore-interno = internal server error: the details are in the server log
web-host-non-locale = without a token the app answers only local addresses (127.0.0.1, localhost, [::1]), not “{ $host }”
web-questo-server-non-ha-sincronizzazione = this server has no synchronization
web-dati-non-base64 = data not in base64
web-dati-eliminato = { $v0 }: either “dati” or “eliminato”
web-lotto-troppo-grande-dividilo = batch too large: split it
web-nessun-portachiavi-sul-server = no keyring on the server
web-questa-persona-non-ha-chiave-2 = this person has no public key
web-questa-persona-non-ha-chiave-3 = this person has no signing key
web-nessuna-persona-questo-server = no person “{ $v0 }” on this server
web-sincronizzazione-controllo-sicurezza-sincronizzazione-dettagli = Synchronization with { $host }, security check: { $v1 } (Synchronization… for details)
web-sincronizzazione = Synchronization with { $host }: { $msg }
web-sincronizzato-sincronizza-quando-apri = Synchronized with { $host } (it synchronizes when you open it)
web-sincronizzato-conflitti-cerca-conflitto-testo = Synchronized with { $host }: { $v1 } conflicts, search for “⚠ Conflict” in the text
web-sincronizzazione-primo-giro = Synchronizing with { $host }: the space is on its way.
web-risposta-server-incompleta = The server sent an incomplete answer: trying again at the next round.
web-sincronizzato = Synchronized with { $host }
web-elimina-entro-giorno = deleted within a day
web-elimina-tra-giorni = deleted in { $d } days
web-figli = {" "}· with { $v0 } children
web-testo-2 = from { $v0 }{ $more } · { $when }
web-spazio-senza-nome = unnamed space
web-scegli-scrivi-tipo = choose or type a type
web-genitore-non-valido = invalid parent
web-blocchi = the blocks
web-blocco-segue = { $what } with the following block
web-blocchi-seguono = { $what } with the { $v1 } following blocks
web-all-inizio-testo = at the beginning of the text
web-piu-avanti-testo = further on in the text
web-spostare = move { $what } { $dove }
web-campo = change the field “{ $v1 }”
web-campo-svuotare = clear the field “{ $v1 }”
web-proposal-edit = change
web-proposal-delete = delete
web-proposal-delete-range = { $n ->
    [one] delete one block
   *[other] delete { $n } blocks
}
web-proposal-delete-range-copied = { $n ->
    [one] delete one block, copied into «{ $title }»
   *[other] delete { $n } blocks, copied into «{ $title }»
}
web-proposal-add = add
web-proposal-after = after “{ $label }”
web-proposal-quoted = “{ $label }”
web-creare-elemento-nuovo = create a new item ({ $label })
web-cerca-elemento-collegare = search for the item to link…
web-categoria-non-valida = invalid category
web-fuori-dalla-linea-tempo = Outside the timeline: { $e }
web-prima-crea-calendario-nuovo-calendario = first create a calendar (New → Calendar)
web-3-brumaio-312-brumaio-312 = 3 Brumaire 312, Brumaire 312 or 312
web-calendario-fondamentale-dello-spazio = Fundamental calendar of the space
web-calendario-fondamentale = Fundamental calendar of “{ $v0 }”
web-calendario-aggiuntivo = Additional calendar of “{ $v0 }”
web-mesi-giorni-anno = { $role }: { $v1 } months, { $len } days a year{ $v3 }
web-si = yes
web-separate-virgole = separated by commas
web-nome-campo-vuoto = the field name is empty
web-scegli-elemento-collegare = choose the item to link
web-collegamento-non-valido = invalid link
web-attributo-sconosciuto = unknown attribute “{ $attr }”
web-tipo-dell-oggetto-vuoto = the item type is empty
web-server-stato-avviato-data-cartella = the server was started with --data: the folder cannot be changed from the app
web-serve-percorso-completo-esempio-home = a full path is needed, for example /home/name/Scrivistorie
web-non-cartella = { $v0 } is not a folder
web-cartella-non-esiste = the folder { $v0 } does not exist
web-cartella-non-creata = folder not created: { $e }
web-contiene-gia-altri-file-scrivistorie = { $v0 } already contains other files: Scrivistorie would add its folders to it (spaces, modelli…). Choose an empty folder, create a new one, or confirm
web-cartella-non-aperta = folder not opened: { $e }
web-server-stato-avviato-data = the server was started with --data
web-cartella-aperta-apri-prima-altra = it is the open folder: open another folder first
web-server-non-gira-questo-computer-2 = the server does not run on this computer
web-cartella-non-leggibile = unreadable folder: { $e }

## Server web (cs-web)

web-molti = many
web-date-placeholder = 3/3/1952, March 1952 or 1952

## Server web (cs-web)

web-level-nucleo = core
web-level-standard = standard
web-level-tuo = yours

## Server web (cs-web)

web-uno-spazio = a space
web-calendar-eras = { $n ->
        [one] , 1 era
       *[other] , { $n } eras
    }

## Esportazione (cs-export)

export-immagine-manca-suo-posto-c = An image is missing: the alternative text is in its place.
export-immagine-manca-suo-posto-c-2 = The image “{ $nome }” is missing: the alternative text is in its place.
export-immagine-stampata-dpi-stampa-vedra = The image “{ $nome }” is printed at { $dpi_n } dpi: in print it will look grainy. Use a larger one (at least { $v2 } dpi at the chosen size) or make it smaller.
export-immagine-stampata-dpi-sotto-consigliati = The image “{ $nome }” is printed at { $dpi_n } dpi, below the { $v2 } recommended for print: fine for many printers, not for all.
export-nome-modello-non-valido = invalid template name
export-modello-fornito-app-non-elimina = a template supplied with the app cannot be deleted: it can be restored
export-non-modello-fornito-app = it is not a template supplied with the app

## Sincronizzazione (cs-sync)

sync-spazio = space { $spazio }
sync-spazio-esiste-gia-ed-altra = the space already exists and belongs to another person
sync-solo-proprietario-elimina-spazio = only the owner deletes the space
sync-solo-proprietario-sceglie-chi-entra = only the owner chooses who joins
sync-proprietario-non-cambia-cosi = the owner is not changed this way
sync-solo-proprietario-toglie-altri = only the owner removes the others
sync-firma-non-valida = invalid signature
sync-lettore-non-modifica-spazio = a reader does not change the space
sync-solo-proprietario-cambia-space-json = only the owner changes space.json
sync-commentatore-scrivono-solo-commenti-proposte = a commenter only writes their own comments and proposals
sync-portachiavi-non-oggetto-json = the keyring is not a JSON object
sync-chiave-pubblica-non-valida-serve = invalid public key: an x-wing key of { $XWING_PUBLIC_LEN } bytes is needed
sync-chiave-firma-non-valida-serve = invalid signing key: a { $FIRMA_ALG } key of { $FIRMA_PUBLIC_LEN } bytes is needed

## Cifratura (cs-crypto)

crypto-non-blob-cifrato-scrivistorie = it is not a Scrivistorie encrypted blob
crypto-parametri-argon2id = Argon2id parameters: { $m }
crypto-algoritmo-sconosciuto = unknown algorithm
crypto-memoria-fuori-dai-limiti = memory out of range
crypto-passaggi-thread-fuori-dai-limiti = passes or threads out of range
crypto-sale-lunghezza-sbagliata = salt of the wrong length
crypto-parametri-argon2id-2 = Argon2id parameters: { $e }
crypto-chiave-pubblica-lunghezza-sbagliata = public key of the wrong length
crypto-chiave-pubblica-non-valida = invalid public key
crypto-chiave-firma-lunghezza-sbagliata = signing key of the wrong length
crypto-chiave-firma-non-valida = invalid signing key
crypto-serve-password = a password is needed
crypto-portachiavi-formato-sconosciuto = keyring: unknown format { $v0 }
crypto-portachiavi-coppia-sconosciuta = keyring: unknown pair “{ $v0 }”
crypto-carattere-non-c-nelle-chiavi = the character “{ $c }” is not used in recovery keys
crypto-servono-caratteri-ce-ne-sono = { $CHARS } characters are needed, there are { $v1 }
crypto-c-errore-battitura-controllo-non = there is a typo (the check does not match)
crypto-cifratura-formato-sconosciuto = encryption: unknown format { $v0 } / { $v1 }
crypto-portachiavi-troppo-grande = the keyring file is too large: it is not a Scrivistorie keyring
crypto-spazio-non-tuo-portachiavi = the space is not in your keyring
crypto-spazio-non-condiviso-te = the space is not shared with you
crypto-slot-doppio = the space key has two «{ $tipo }» slots for the same place: tampered file

## AI (cs-ai)

ai-comando-non-trova-installalo-indica = { $v0 }: the command “{ $v1 }” cannot be found. Install it, or give its full path in the AI settings.
ai-agente-non-ascolta-piu = the agent no longer listens: { $e }
ai-server-mcp-scrivistorie-non-raggiungibile = the Scrivistorie MCP server cannot be reached by the agent
ai-non-avvia = { $v0 } does not start: { $e }
ai-agente-non-risponde = { $cosa }: the agent does not answer
ai-agente-chiuso = { $cosa }: the agent closed
ai-parla-versione-acp-scrivistorie-non = { $v0 } speaks a version of ACP that Scrivistorie does not know ({ $v1 })
ai-non-durante-caricamento = { $metodo }: not while loading
ai-sessione-senza-id = session without an id
ai-chiede-accedere-aprilo-volta-terminale = { $v0 } asks to log in ({ $m }): open it once in a terminal and log in, then try again.
ai-non-disponibile-scrivistorie = { $metodo }: not available in Scrivistorie
ai-turni-dell-agente = agent turns
ai-agente-chiuso-durante-risposta = the agent closed during the answer
ai-cartella-dell-agente = agent folder: { $e }
ai-riga-cifrata-fuori-posto = encrypted line out of place
ai-dialogo-cifrato-nessuna-chiave-aprirlo = an encrypted conversation and no key to open it
ai-risposta-non-puo-passare = the answer cannot go from { $v0 } to { $stato }
ai-variabile-d-ambiente = environment variable { $nome }
ai-comando-vuoto = empty command
ai-tempo-scaduto = time out
ai-uscito = { $prog } exited with { $v1 }
ai-comando-non-ha-stampato-nulla = the command { $prog } printed nothing
ai-portachiavi = keyring, { $SERVIZIO }/{ $nome }
ai-questa-versione-compilata-senza-portachiavi = this version is built without the keyring
ai-lingua = In which language?

## AI (cs-ai)

ai-token-mcp-mancante-sbagliato-scaduto = missing, wrong or expired MCP token
ai-richiesta-indirizzo-non-locale = request from a non-local address

## AI (cs-ai)

ai-errore-lettura-scrittura = read or write error: { $v0 }
ai-dato-non-valido = invalid data: { $v0 }
ai-dialogo-non-trovato = conversation not found
ai-risposta-gia-corso-questo-dialogo = an answer is already in progress in this conversation

## AI (cs-ai)

ai-chiave-non-c = the key is missing ({ $v0 })
ai-portachiavi-sistema-non-disponibile = system keyring not available: { $v0 }
ai-comando-chiave-non-riuscito = the command for the key failed: { $v0 }

## AI (cs-ai)

ai-servizio-non-risponde = the service does not answer: { $v0 }
ai-accesso-negato = access denied: { $v0 }
ai-servizio-ha-risposto-errore = the service answered with an error ({ $stato }): { $messaggio }
ai-risposta-non-valida = invalid answer: { $v0 }

# Messaggi tradotti in seguito (archivio, sincronizzazione, assistente).
model-block-type-string = the `type` field of a block must be a string
model-block-invalid = { $what } block { $id }: { $e }
model-block-hash-invalid = invalid block hash
store-sealed-header-invalid = invalid encrypted header
store-plain-in-encrypted = unencrypted file in an encrypted space
store-media-sealed = the encrypted image can't be opened
store-sealed-file-invalid = invalid encrypted file: { $e }
store-part-sealed = { $what } can't be opened (wrong key or tampered file)
store-object-other-space = object encrypted for another space
store-object-invalid = invalid object: { $e }
store-space-part-sealed = the space's { $what } can't be opened
store-a-block = a block
sync-keyring-other-account = this keyring already belongs to another account on this server: is this app using someone else's configuration? Each person has their own (on the same computer: scrivistorie --config-dir <folder>)
sync-chk-bad-name = file name not allowed: { $s }
sync-chk-not-json = { $what }: not a JSON object
sync-chk-field-not-allowed = { $what }: field “{ $k }” not allowed (only envelopes go to the server)
sync-chk-missing = { $what }: “{ $k }” is missing
sync-chk-bad-id = { $what }: invalid id
sync-chk-not-envelope = { $what }: not an envelope
sync-chk-bad-envelope = { $what }: invalid envelope
sync-chk-invalid = { $what }: invalid
sync-chk-bad-type = { $what }: invalid type
sync-chk-bad-kem = { $what }: invalid kem
sync-chk-bad-kdf = { $what }: invalid kdf
sync-chk-registry-format = registry: unknown format
sync-chk-obj-id = object: the id doesn't match the file name
sync-chk-obj-format = object: invalid format
sync-chk-obj-header = object: invalid header
sync-chk-obj-other-space = object: encrypted for another space
sync-chk-obj-generation = object: invalid generation
sync-chk-obj-meta = object: invalid meta
sync-chk-obj-body = object: invalid body
sync-chk-obj-block = object: invalid block
sync-chk-rev-mismatch = revision: space, object or revision don't match the file name
sync-chk-space-mode = space.json: invalid mode
sync-chk-space-other = space.json: belongs to another space
sync-chk-space-name = space.json: the name goes in the envelope (cifratura.nome)
sync-chk-space-root-order = space.json: invalid root_order
sync-chk-space-crypt = space.json: invalid cifratura
sync-chk-space-slots = space.json: invalid slots
sync-chk-space-no-slot = space.json: no slots
sync-chk-img-no-name = image: the name envelope (SCN1) is missing
sync-chk-img-bad-name = image: invalid name envelope
sync-chk-img-not-sealed = image: not an encrypted image
sync-chk-img-other-space = image: encrypted for another space
sync-chk-img-blob = image: invalid blob
sync-part-object = object
sync-part-revision = revision
sync-part-block = block
sync-part-image = image
sync-part-registry = registry
ai-tool-used = used: { $titolo }
ai-tool-failed = failed: { $titolo }
ai-an-action = an action
ai-permission-denied = permission denied: { $titolo } (the agent only uses Scrivistorie's tools)
ai-timeout = timed out
ai-connect-failed = connection failed (is the service running? is the address right?)
ai-response-cut = the response stopped before the end
ai-bad-chunk = invalid chunk: { $e }
ai-choose-model = choose a model for { $nome }
ai-tool-rounds = tool rounds
ai-bad-arguments = invalid arguments (JSON): { $e }
ai-wrote-in-text = I wrote the comments and proposals in the text.
web-no-workspace-open = no work folder open: choose one on the start page
ai-limit-time = time
ai-limit-spend = spending
core-copy-title = { $title } (copy)

# Spell checking (cs-web ortografia.rs)
web-spell-too-much = Too much text to check at once.
web-spell-bad-word = Invalid word: a single word, without spaces.
web-spell-unknown-dictionary = The dictionary “{ $name }” is not in the catalogue.
web-spell-download-failed = Dictionary not downloaded: { $e }

# Native window (cs-app)
app-dialog-save = Save
app-dialog-folder = Choose the working folder
app-not-started = Scrivistorie did not start: { $e }

# Shared documents (phase 10.8b)
sync-documenti-condivisi-non-permesso = with the documents shared with you, you cannot write this file
web-documenti-firma-mancante = { $key }: comes from a person with shared documents, but without their signature
web-documenti-condivisione-non-valida = invalid share file
web-documenti-condivisione-non-firmata = the server sent a share file that the owner did not sign: it was not applied, the previous keys stay
web-documenti-condivisione-vecchia = the server sent back an old version of the share file: ignored
web-documenti-versione-oggetto-vecchia = the server sent a version of { $key } older than (or different from) the one the owner confirmed: it was not applied
web-documenti-condivisione-non-firmata-scarica = the share file on the server is not signed by the owner: you can download it once the owner has synced with an updated version of Scrivistorie
web-documenti-condivisione-sconosciuta = the server has a share file ({ $key }) that you did not write: ignored
web-documenti-condivisi-nome = Shared documents
web-documenti-oggetto-sconosciuto = this document is not in this space
web-documenti-non-con-te = you cannot share a document with yourself
web-documenti-vede-gia-spazio = { $username } already sees the whole space
web-documenti-non-scritto = the share file was not written on the server
web-documenti-persona-senza = no document of this space is shared with this person
web-documenti-non-da-qui = this document reaches them through a document higher up: remove it there
web-chiave-collegamento-portachiavi = entry «{ $voce }» in the system keyring: { $e }
web-chiave-collegamento-file = file { $file }: { $e }
desktop-porta-del-server = At { $addr } there is scrivistorie-server (the multi-user version), not the app. Start the app on another port: in the app's config.toml set bind = "127.0.0.1:{ $port }" (or start it with --bind 127.0.0.1:{ $port }); the link to the server does not change.
web-spazio-condiviso-copia-scollegata = on the server this space belongs to { $who }, who shares it with you; the copy here is no longer linked to the server's. To sync it again: rename it (or set it aside) and download it again from “Synchronization”.
web-documenti-nessuna-risposta = the server gave no answer for this file
web-spazio-di-altro-account = on the server a space with the same id belongs to another account: this copy probably comes from another person's working folder (two instances with the same folder?). Each account needs its own working folder (--data) and configuration folder (--config-dir).

## Resharing received documents (29 November 2026)
web-richiesta-non-ancora-ricevuto = the shared documents have not arrived yet: sync and try again
web-richiesta-senza-permesso = whoever shared these documents with you did not allow you to share them
web-richiesta-ruolo-alto = you can give at most your own role: { $ruolo }
web-richiesta-esporta-no = you cannot allow exporting: you do not have that permission
web-richiesta-proprietario = { $username } shared these documents: they already have them
web-richiesta-troppe = too many pending requests: wait for the owner to apply them
web-ruolo-editor = can edit
web-ruolo-commentatore = can comment
web-ruolo-lettore = can read

## Handing over a space (29 November 2026)
sync-solo-proprietario-cede = only the owner hands over the space
sync-cessione-non-valida = invalid handover
sync-cessione-solo-membri = a space can only be handed to someone who already sees all of it: share it with them first
sync-cessione-nessuna = no handover of this space for you
web-cessione-scarica-prima = download the space to this computer first, then accept
web-cessione-nessuna = nobody is handing this space over to you
web-cessione-apri-prima = open the encrypted space on this computer, then accept
sync-cessione-doc-solo-condivisi = a document can only be handed to someone who already received it: share it with them first
web-cessione-doc-spazio = choose a synced space of your own
web-server-non-sincronizza = this server does not sync: there is no quota to set
web-quota-troppo-grande = quota too large
web-marcatore-non-valido = invalid break: «titolo:1»…«titolo:6» or «scena»
web-tipo-figli-mancante = the children's type is missing
web-capi-nell-albero = tree links have no bookmarks at their ends

## Language packs (13 December 2026)
lang-pack-err-troppo-grande = the language pack exceeds the maximum size
lang-pack-err-json = unreadable language pack: { $dettaglio }
lang-pack-err-formato = unsupported language pack format: { $formato }
lang-pack-err-tag = invalid language tag: "{ $tag }"
lang-pack-err-firma = the language pack signature is not valid
lang-pack-err-fluent = the file "{ $file }" of the language pack has { $errori } syntax errors
lang-pack-err-file = file not allowed in a language pack: "{ $file }"
lang-pack-err-io = disk error: { $dettaglio }
lang-pack-err-tag-ripetuto = the language tag "{ $tag }" is already used by another file in the folder
lang-pack-non-ufficiale = The "{ $nome }" pack is not signed by Scrivistorie: install it anyway?
lang-pack-err-catalogo-firma = the language catalogue is not signed by a known key: not using it
lang-pack-err-zip = unreadable zip file: { $dettaglio }
lang-pack-err-zip-troppo-grande = the pack's zip exceeds the maximum size (also when decompressed)
lang-pack-err-zip-troppe-voci = the pack's zip has too many entries (at most 16 files)
lang-pack-err-zip-ripetute = two entries have the same name
lang-pack-err-zip-voce = entry not allowed: { $voce }
lang-pack-err-zip-metodo = entry "{ $voce }": compression method not allowed
lang-pack-err-zip-utf8 = { $file }: the file is not UTF-8
lang-pack-err-zip-senza-toml = lingua.toml: the file is missing from the zip
lang-pack-err-toml = lingua.toml: { $dettaglio }
lang-pack-err-toml-manca = "{ $campo }" is missing
lang-pack-err-toml-tag = "lingua": invalid language tag "{ $tag }"
lang-pack-err-toml-versione = "versione" must be at least 1
lang-base-leggimi = HOW TO TRANSLATE SCRIVISTORIE

  Translate the texts in the .ftl files (interfaccia.ftl, web.ftl, server.ftl, schema.ftl):
  to the right of the "=" sign is the text to translate, to the left is the identifier.

  Do NOT translate the identifiers (the part before the "=") and do not touch the arguments
  in braces, like { "{" } $nome { "}" }: they must stay identical. In texts with formatting only the
  kbd, strong, em and code tags are used: any other tag is removed.

  In texts with variants (plurals) do not translate or remove the keys [one], *[other], [0]
  and the like, nor the asterisk: translate only the text that follows them.

  Fill in lingua.toml: lingua (for example "fr"), nome (the name of the language, written in
  that language), versione, direzione ("ltr" or "rtl"). Leave riferimento as it is.

  Then zip everything again and install it in Scrivistorie: View, Languages..., Install from file...

  To make it official, send it to the project: it will be signed with
  scrivistorie-server lingua pacchetto.

## Language catalogue (13 December 2026)
lang-cat-non-configurato = The language catalogue is not configured.
lang-cat-lingue-non-configurate = The languages folder is not configured.
lang-cat-url-non-ammesso = Address not allowed (https only): { $url }
lang-cat-rete = Download failed: { $dettaglio }
lang-cat-troppo-grande = The downloaded file exceeds the maximum size.
lang-cat-sha = The package's SHA-256 does not match the catalogue's: not installing it.
lang-cat-assente = The catalogue has no language «{ $tag }».
lang-cat-gia-installata = The language «{ $tag }» is already installed (version { $versione }).
lang-cat-vecchia = Not going back: «{ $tag }» is installed at version { $installata }, the catalogue offers { $offerta }.
lang-cat-incoerente = The downloaded package is not the one the catalogue promised.
lang-cat-non-ufficiale = The downloaded package has no official signature: only official packages are installed from the catalogue.
lang-cat-mancante-dopo = The language «{ $tag }» is not registered after installing.

# Review EN 1.1: too many requests with a large body at once.
web-troppe-richieste-grandi = Too many large requests in progress (imports, packages, synchronisations): try again shortly.

# Texts that used to be fixed in Italian (20 December 2026).
core-dall-anno-2 = from year { $v0 }
core-data-paragrafo = Paragraph
core-contiene = Contains
core-dentro = Inside
core-spazio-sincronizzato = Synced space
ai-formato-non-previsto = { $nome }: the “anthropic” format is not supported: use an OpenAI-compatible address
web-mail-nessuna = (none)
web-git-versione = version “{ $nome }”
web-git-inizio = start
web-git-parole = { $n ->
    [one] 1 word
   *[other] { $n } words
}
web-git-elementi = { $n ->
    [one] 1 item
   *[other] { $n } items
}
web-campo-intero = whole number
web-campo-decimali = { $n ->
    [one] 1 decimal place
   *[other] { $n } decimal places
}
web-file-eliminato = deleted
web-file-presente = present
web-file-rifiutato = refused
web-cerca-tipi = search: { $tipi }…
web-no = no
web-te = you
