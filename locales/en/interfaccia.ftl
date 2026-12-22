# Scrivistorie interface texts, in English. The reference is it.ftl: same identifiers.
# Fluent format (https://projectfluent.org), shared by the server and the frontend (docs/lingua.md).


## Menu

folder-badge-title = Working folder: { $path } — click to change it
empty-link-hint = In the text, type <kbd>[[</kbd> to link a character, a place or any other item.
lang-ui = Interface language
lang-unofficial = (unofficial)
menu-home = Home (all spaces)
menu-folders = Working folders…
menu-schema = Types and fields…
menu-sync = Synchronization…
menu-sync-search-title = Try the sync server now (on its own it retries every two minutes if it did not answer at startup)
menu-sync-search = Look for the server
menu-keyring = Keyring…
menu-lock-all = Lock the encrypted spaces
menu-users = Users…
menu-shutdown = Quit Scrivistorie…
menu-file = File
menu-new-object = New item…
menu-new-space = New space…
menu-import-markdown = Import a Markdown folder…
menu-import-package-title = A .scst file exported from another space
menu-import-package = Import a Scrivistorie package…
menu-export = Export the active document…
menu-git-title = All spaces in a git repository, with their history; or the spaces of an archive brought back here
menu-git = Git archive…
menu-templates-title = How the PDF looks: create and edit templates with a preview, and add fonts
menu-templates = Page layout templates…
menu-save-version = Save a version of the active document…
menu-history = History and versions of the active document…
menu-edit = Edit
menu-undo = Undo
menu-redo = Redo
menu-find = Find in document
menu-replace = Find and replace
menu-view = View
menu-toggle-left = Show or hide the left column
menu-toggle-right = Show or hide the details
menu-split-right = Split right
menu-split-down = Split down
menu-graph = Item graph
menu-graph-space = Space graph
menu-timeline-title = Scenes and paragraphs with a story date, in calendar order
menu-timeline = Timeline
menu-cartella-title = How many characters (with spaces) a standard page counts for in the text statistics
menu-cartella = Characters per page…
menu-authors-title = Colour the blocks by who wrote them (in documents you can edit)
menu-authors = Show authors
menu-width-narrow = Narrow page
menu-width-medium = Medium page
menu-width-full = Full page (the whole pane)
menu-theme-auto = Automatic theme (like the system)
menu-theme-light = Light theme
menu-theme-dark = Dark theme
menu-ai-new-title = A conversation with the AI next to the open text
menu-ai-new = New conversation
menu-ai-list = Conversations in this space…
menu-ai-instructions-title = Instructions that apply to every conversation in the space
menu-ai-instructions = Space instructions…
menu-ai-usage-title = Calls, tokens and costs, per space and per day
menu-ai-usage = Usage…
menu-ai-settings = AI settings…
menu-categories = Categories
menu-categories-manage-title = Build the category tree: your own, and the public ones if you are an administrator
menu-categories-manage = Manage categories…
menu-categories-browse = Browse by categories and tags
menu-spaces = Spaces
menu-spaces-list = List of spaces
menu-search = Search
theme-toggle-title = Change theme
logout = Log out
user-title = User
tab-tree = Tree
tab-types = Types
tab-search = Search
new-space-button = + New space
search-placeholder = Search texts and titles…
empty-open = Open an item from the tree, or create a new one.
details-empty = No active document.

## Finestre

schema-title = Types and fields
close = Close
new-object-title = New item
inside = Inside:
type = Type
other-type = Other…
type-name = Type name
type-name-placeholder = for example: faction
title = Title
cancel = Cancel
create = Create
export-title = Export
export-item = Item:
export-what = What to export
export-scope-tree = The item with all its children (for example a whole novel)
export-scope-single = Only this item
export-with-children = With children
export-toc = Table of contents of the chapters and sections with a title
export-one-file = A single file
export-split = One file per child, collected in a .zip archive
export-split-hint = With one file per child, each is a document of its own (for example one short story per file); the item's own text, if any, gets a file of its own.
export-format = Format
export-fmt-docx = Word (.docx), for InDesign and Word: text, structure and styles
export-fmt-odt = OpenDocument (ODT)
export-fmt-epub = EPUB (.epub), e-book
export-fmt-html = HTML (.html), a web page
export-fmt-tex = LaTeX (.tex), to compile with pdfLaTeX, XeLaTeX or LuaLaTeX
export-fmt-typ = Typst (.typ), the source of the PDF
export-fmt-scst = Scrivistorie package (.scst), to import into another space
export-package-note = The items in Scrivistorie's format, with fields, relations and images, <strong>not encrypted</strong>: import them into another space with “Import a Scrivistorie package…” (the space's ⋮ menu). Any text editor can read the file: if the space is encrypted, keep it safe and delete it after use.
export-template = Page template
export-templates-title = Create or edit the templates, with a preview
export-templates = Templates…
export-contents = Contents to export
export-contents-hint = Unticked, items of that type are not exported, together with everything they contain.
export-titles = Titles to print
export-titles-hint = For unticked types only the text is printed; two items in a row are separated by a scene break.
export-metadata = Metadata at the top (title and fields, useful for Pandoc)
import-title = Import
import-hint = A folder of Markdown files, for example an export from SiYuan, Obsidian or Tolaria. Each folder becomes an item and the files and folders inside it its children; <code>Name.md</code> next to the folder <code>Name</code> is its text.
import-pick-folder = Choose a folder…
import-pick-files = or some .md files…
import-untick = Untick what you do not want to import.
import-folders = Folders
import-split = Splitting the files
import-split-at = Split every file
import-split-no = No
import-split-heading = at every heading { $n }
import-split-scene = at every scene break
import-split-type = Type of the pieces
import-split-type-auto = The first child type of the files
import-split-hint = Every piece becomes a child of its file; the text before the first break stays in the file.
import-fields = Fields from the file headers
import-fields-hint = A field of the type chosen for the files receives the values converted to its kind (dates and numbers also in Italian style, choices by name); those that cannot be converted stay as text, to be fixed. “New field” adds it to the type with the kind guessed from the values. Dates generated by the original program are usually not needed.
import-where = Where
import-new-space = In a new space
import-space-name = Space name
import-existing = In an existing space
import-space = Space
import-inside = Inside (optional)
import-inside-placeholder = at the top level, or search for an item…
import-wrap = Create an item for the folder
import-report = What was converted
new-space-title = New space
name = Name
new-space-placeholder = For example: Novels
new-space-encrypted = Encrypted
new-space-encrypted-note = (opened with the keyring password)
comment-title = Comment
comment-text = Text
comment-placeholder = Write the comment…
comment-submit = Comment

## Dettagli

det-readonly = Read only: here you are { $role ->
        [proprietario] the owner
        [editor] an editor
        [commentatore] a commenter
        [lettore] a reader
       *[other] { $role }
    }.
det-readonly-comment = Read only: here you are { $role ->
        [proprietario] the owner
        [editor] an editor
        [commentatore] a commenter
        [lettore] a reader
       *[other] { $role }
    }; you can comment.
det-image-replace = Replace…
det-image-choose = Choose…
det-invalid-title = The value in the file does not match the field's kind ({ $kind }): fix it here
det-proposal = Proposal
det-proposes = proposes
det-with-ai = with the AI
det-clear-field = clearing the field
det-id-title = The item's identifier: it is also the name of its file ({ $id }.json)
det-tag-remove-named = Remove the tag { $tag }
det-category-remove-named = Remove from the category { $category }
det-adopt-title = Add “{ $field }” to the fields of the type { $type } (as text; you can rename it later from the Types and fields menu)
det-modified = Modified { $when }
det-modified-by = by { $who }
det-link-target-named = Item to link: { $relation }
det-confirm-limits = To respect the limits of “{ $relation }”:
det-missing = missing
det-download-images = { $n ->
        [one] Download the external image
       *[other] Download the { $n } external images
    }
det-open-suggestions = { $n ->
        [one] 1 suggestion to decide
       *[other] { $n } suggestions to decide
    }
det-sugg-proposal = Proposal: { $action }
det-sugg-proposes = proposes to { $action }
det-sugg-accepted = Accepted
det-sugg-rejected = Rejected
det-sugg-was-proposal = proposal to { $action }
det-sugg-proposed = proposed to { $action }
det-with-ai-model = with the AI ({ $model })
det-reopen = Reopen
det-note-resolved = ✓ { $who } marked this as resolved
det-note-reopened = ↺ { $who } reopened this
det-note-resolved-you = ✓ You marked this as resolved
det-note-reopened-you = ↺ You reopened this
det-resolve = Resolve
untitled = untitled
det-in-trash = In the trash: it can be read, but it must be restored (⋮ menu in the tree) before editing.
det-export = Export…
det-graph-title = The graph of this item: what it contains and its links, including outgoing ones
det-graph = Graph
det-in-tree = In the tree
det-in-tree-title = Show where it is in the tree: opens the space and the parents and selects it
det-properties = Properties
det-type-title = Change the type: fields, relations and text stay as they were
det-custom-type-placeholder = type name, then Enter
det-date-calendar = Calendar of the date
det-date-calendar-title = Which calendar the date is written in
det-open-timeline = Open the timeline
det-image-remove = Remove
det-open-link = Open the link
det-invalid = invalid value
det-accept = Accept
det-reject = Reject
det-withdraw-title = Delete the proposal
det-withdraw = Withdraw
det-timeline = Timeline
det-copy-id = Copy the id
det-alias = Aliases
det-alias-placeholder = other names, separated by commas
det-alias-title = Names under which the item is found in the [[ menu and linked: John, Smith, Mr Smith
det-tags-title = Your tags: only you can see them
det-tags = Tags
det-tag-remove = Remove the tag
det-tag-add = add a tag
det-tag-new = New tag
det-tag-add-title = Enter to add; several tags separated by commas
det-categories = Categories
det-category-remove = Remove from the category
det-category-add = Add a category
det-category-option = ＋ category…
det-free-fields-title = Fields the type's schema does not declare: they stay as text
det-free-fields = Other fields
det-new-field = new field
det-value = value
det-add = Add
det-stats = Text statistics
det-chars = Characters (with spaces)
det-chars-no-spaces = Characters (without spaces)
det-words = Words
det-pages = Standard pages
det-pages-title = Characters with spaces divided by characters per page (View → Characters per page…)
det-signed-title = Verified signature: this person really sent it
det-unsigned-title = This version has no verified signature: it is not certain who wrote it
det-unsigned = (signature not verified)
det-history-title = Saved versions and changes over time: compare and restore
det-history = History and versions…
det-move-here = Move here
det-change = Change
det-link = Link
det-new = New…
det-relations = Relations
det-confirm = Confirm
det-replace = Replace
det-rel-free-title = Relation not declared in the schema
det-rel-free = free
det-broken-title = The item no longer exists
det-broken = broken reference
det-in-trash-note = in the trash
det-wrong-type-title = The relation does not expect this type
det-wrong-type = unexpected type
det-move-up = Move up
det-move-down = Move down
det-unlink = Remove the link
det-add-more = + Add to “{ $rel }”
det-other-relation = + Relation
det-free-relation-option = Custom name…
det-relation-name = relation name
det-relation-name-optional = relation name (empty: link)
det-relation-name-label = Relation name
det-link-search = search for the item to link…
det-link-target = Item to link
det-backlinks = Backlinks
det-no-mentions = No text mentions it.
det-outline = Outline
det-no-headings = No headings in the text.
det-drag-heading = Drag to move the chapter
det-images = Images
det-image-missing = Missing image
det-download-images-title = Download the missing external images from the internet
det-comments = Comments and suggestions
det-accept-all = Accept all
det-reject-all = Reject all
det-no-comments = No comments on this document: select some text and press 💬.
det-detached-title = The commented paragraph was deleted or moved: the comment stays here with the quoted text
det-detached = Detached: the commented text is gone
det-open-created = Open the created item
det-reply = Reply
det-withdraw-change = Withdraw the change
det-open-dialog = Open the conversation
det-redo = Ask to redo it
det-delete = Delete
det-delete-confirm = Delete the comment and all its replies?

## Prove

words-count = { $n ->
        [one] { $n } word
       *[other] { $n } words
    }

## Barra degli strumenti

tb-toolbar = Formatting
tb-block = Paragraph type
tb-paragraph = Paragraph
tb-heading-1 = Heading 1
tb-heading-2 = Heading 2
tb-heading-3 = Heading 3
tb-undo = Undo ({ $key })
tb-redo = Redo ({ $key })
tb-bold-label = B
tb-bold = Bold ({ $key })
tb-italic-label = I
tb-italic = Italic ({ $key })
tb-underline-label = U
tb-underline = Underline ({ $key })
tb-shift = Shift+
tb-strike = Strikethrough ({ $key })
tb-highlight = Highlight
tb-code = Code ({ $key })
tb-superscript = Superscript
tb-subscript = Subscript
tb-bullet-list = Bulleted list
tb-ordered-list = Numbered list
tb-blockquote = Quote
tb-scene-break = Scene break
tb-table = Table: insert one; inside a table, rows, columns and header
tb-image = Image: choose one or more files (you can also drag or paste them into the text)
tb-link = Web link
tb-ref = Reference to another item: links the selected text, or type [[ in the text
tb-date = Story date of the paragraph: puts it on the timeline
tb-comment = Comment on the selected text
tb-ai = Quick AI actions on the selection: correct, rewrite, translate…
tb-suggest = Review mode: changes become suggestions to accept or reject
tb-find = Find in document ({ $key })
tb-width = Page width (click to change it)
tb-width-current = Page width: { $width } (click to change it)
width-narrow = narrow
width-medium = medium
width-full = full (the whole pane)
theme-to-light = Switch to the light theme
theme-to-dark = Switch to the dark theme
tb-row-above = Row above
tb-row-below = Row below
tb-col-left = Column on the left
tb-col-right = Column on the right
tb-header-row = First row as header on/off
tb-delete-row = Delete the row
tb-delete-col = Delete the column
tb-delete-table = Delete the table

## Dettagli

sugg-withdrawn = Change withdrawn.
sugg-rejected = Suggestion rejected.
sugg-accepted = Suggestion accepted.
sugg-field-changed = The field has changed
sugg-field-changed-question = { $message }. Accept the proposed value anyway?
sugg-accept-anyway = Accept anyway
field-proposal-sent = Proposal sent: the author decides.
copied = Copied: { $text }
not-copied = Not copied: { $error }
field-when = When
field-when-help = The date in the story's calendar: it appears on the timeline
field-lang = Language
field-lang-help = The language of the text: it also applies to the items inside, until one sets another. Used by the spell checker and by exports
field-lang-inherit-from = Inherits: { $lang } (from “{ $from }”)
field-lang-inherit = Inherits: { $lang }
field-lang-none = Not set (Italian)

## Date

month-1 = January
month-2 = February
month-3 = March
month-4 = April
month-5 = May
month-6 = June
month-7 = July
month-8 = August
month-9 = September
month-10 = October
month-11 = November
month-12 = December
date-dmy = { $d } { $month } { $y }
date-my = { $month } { $y }

## Albero

tree-trash-empty-space-title = Delete forever the items that come from “{ $space }”
tree-trash-space-deleted-title = Deleted space: restoring an item brings the space back
tree-trash-space-title = Space these items come from
tree-expand = Expand
tree-new-inside = New item inside this
tree-more-actions = More actions
tree-trash-empty = The trash is empty.
tree-trash-expiry = Items in the trash are deleted after 30 days.
tree-trash-empty-all = Empty trash
tree-space-deleted = space deleted
tree-trash-empty-short = Empty
tree-no-items = No items yet: create one with “+ New”.

## Albero

nav-locked-title = Locked encrypted space: click to open it
nav-toggle-title = Open or close the space
nav-no-spaces = No spaces: create one with “+ New space”.
nav-locked = encrypted, locked
nav-unlocked = encrypted, open
nav-unlocked-title = Encrypted space, open
nav-new-in-space = New item in this space
nav-more-actions-space = More actions on the space
nav-trash-title = Open or close the trash: deleted items end up here

## Viste

types-type-title = Type: { $key }
types-group-by-label = Group { $plural } by
types-by = by { $field }
types-table-of = Table of { $plural }
types-no-items = No items yet.
types-group-by-title = Group by option
types-group-by = group…
types-table-title = Open as a table: one column per field, with sorting and filters

## Viste

types-no-spaces = No spaces.

## Viste

search-type = Type to search.
search-none = No results for “{ $query }”.
search-docs = { $n ->
        [one] 1 document
       *[other] { $n } documents
    }
search-capped = : there are more, add a word to narrow down
search-other-points = { $n ->
        [one] one more place
       *[other] { $n } more places
    }
search-rest = … and { $n } more: find them in the document
search-count-title = Paragraphs where it appears

## Viste

cat-manage-title = Create, rename and move the categories
cat-manage = Manage…
cat-no-tags = No tags: they are added in an item's details.

## Viste

cat-no-items = No items.

## Accesso

captcha-js = JavaScript is needed for the automatic check.

## Pagina iniziale

home-title = spaces
home-folder = Working folder:
home-trash-note = ({ $n ->
        [one] 1 item
       *[other] { $n } items
    }: they can be restored from there for 30 days)
home-app-only = On this server you do not write in the browser: you write with the <strong>Scrivistorie app</strong> on your computer, and here the texts are synchronized encrypted (the server keeps them without being able to read them). Spaces other people share with you arrive in the app.
home-step-1 = <strong>Install and open the</strong> Scrivistorie <strong>app</strong> on your computer (ask whoever invited you). Once open, the app opens the browser at the right address by itself: no need to look for it.
home-step-2-before = In the app, menu <strong>Scrivistorie → Synchronization…</strong>: type the address of this server,
home-step-2-after = , and a name for the computer.
home-step-3 = This page opens with a code: log in with your account and confirm. From then on the app synchronizes, and in <strong>Synchronization…</strong> you find the spaces shared with you (“Download”).
home-shutdown = Quit Scrivistorie
home-account = Account
home-lead = Choose a space or create a new one.
home-change = Change…
home-no-spaces = There are no spaces yet.
home-trash = 🗑 Trash
space-syncing = Synchronizing…
home-sync = Synchronization…
home-sync-note = to get the spaces of another device here
home-new-space-placeholder = For example: The refuge
home-account-ready = Your account is ready.
menu-account-short = My account
home-shutdown-title = Shuts down the server: to reopen Scrivistorie, start the program again

## Pagina iniziale

setup-title = choose the folder
setup-lead = Choose the folder to work in: Scrivistorie will keep your spaces there, one file per item. You can add other folders and switch between them from the <strong>File</strong> menu.
setup-no-folder = No working folder open. Start the server with <code>--data</code> and the path of a folder.

## Pagina iniziale

profile-title = my account
loading = Loading…

## Accesso

login-title = log in
login-lead = Log in with your username (or email) and password.
login-user = Username or email
password = Password
login-submit = Log in
login-register = No account? Register
login-ask-invite = No account? Ask whoever runs the server for an invitation.
login-forgot = Forgot your password?
login-forgot-admin = Forgot your password? Ask an administrator for a link.
login-link-again = To link an app you always log in with your password: this way the app cannot end up on the account of whoever left the browser open.

## Accesso

register-title = registration
register-lead = We will send you an email to confirm the address.
register-approval = After the confirmation an administrator will approve the account.
password-rules = At least { $n } characters. A sentence of several words is perfect; the most common passwords are not accepted.
register-accept-1 = I have read, understand and fully accept the
register-terms = Terms and Conditions of Use
register-accept-2 = and the
register-privacy = Privacy Policy
register-required = (required)
register-clauses = Pursuant to arts. 1341 and 1342 of the Italian Civil Code, I specifically approve the clauses concerning: { $clauses }.
register-mail-service = I agree to receive technical communications about the service
register-mail-commercial = I agree to receive commercial communications
register-optional = (optional)
register-have-account = Already have an account?
register-heading = Register
register-trap = Website
email = Email
username = Username
username-title = 2 to 32 characters: letters without accents, digits, dot, hyphens
register-name-placeholder = How others will see you (optional)
password-repeat = Repeat the password
register-consents = Consents

## Accesso

forgot-title = forgotten password
forgot-heading = Forgotten password
forgot-lead = Type the account's username or email: we will send you a link to choose a new one.
forgot-submit = Send me the link
forgot-back = Back to login

## Accesso

invite-title-reset = new password
invite-title = invitation
invite-reset-lead-1 = Choose a new password for
invite-reset-lead-2 = Open sessions will be closed.
invite-lead = You have been invited. Choose a username and password: you will need them to log in.
invite-lead-admin = You have been invited as an administrator. Choose a username and password: you will need them to log in.
invite-save-password = Save the password
invite-create-account = Create the account
invite-invalid = The link is not valid or has expired. Ask whoever runs the server for a new one.
invite-go-login = Go to login
invite-name-placeholder = How others will see you
invite-email-placeholder = To log in and to recover the password

## Accesso

message-resend = It did not arrive: send the email again

## Accesso

link-title = connect the app
link-lead = Type the code you see in the Scrivistorie app (<em>Synchronization → Connect a server</em>).
link-not-you = You are not { $user }, or the app belongs to someone else?
link-heading = Connect the app
link-code = Code
link-next = Next
link-other-account = Log in with another account
link-check-code = Check that the code is the same one you see in the app:
link-note = The app will be able to synchronize your spaces with this server (always encrypted: the server does not read them). You can remove it whenever you want from the profile, in “API keys and devices”.
link-refuse = Do not connect
link-accept = Connect
link-profile = Your profile

## Accesso

legal-back = Back to registration

## Accesso

link-confirm-1 = Connect
link-confirm-2 = to your account
legal-unpublished-1 = The text has not been published yet. Whoever runs the server writes it in
legal-unpublished-2 = (Markdown) or gives its address in the configuration file.

## Tipi e campi

schema-type-locked-title = Type { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: it can be extended with your own fields
schema-rel-locked-title = Relation { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }
schema-rel-context = of { $type }
schema-type-yours = your type
schema-level = { $level ->
        [nucleo] core
       *[other] standard
    }
schema-rel-yours = your relation
schema-type-uses = { $n ->
        [one] One item uses this type.
       *[other] { $n } items use this type.
    }
schema-type-locked = Type { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: the name and existing fields cannot be changed, but you can add your own fields.
schema-field-locked-title = Field { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }
schema-items = { $n ->
        [one] 1 item
       *[other] { $n } items
    }
schema-options-placeholder =
    Protagonist
    Supporting
    Extra
schema-card = each links { $card }
schema-inverse-card = each is linked by { $card }
schema-symmetric-same = the same in both directions (symmetric)
schema-all-tree = (all those of the tree)
schema-add-type = Add a type
schema-add-from = Add a source type
schema-rel-locked = Relation { $level ->
        [nucleo] of the core
       *[other] of the standard package
    }: it cannot be changed.
schema-version = version { $v }
schema-none = none
schema-rejected-v = The package file (version { $v }) was rejected:
schema-rejected = The package file was rejected:
schema-in-use-v = version { $v } is in use.
schema-in-use-core = only the core is in use.
schema-fields-incl = (including those added to the core types)
schema-upload = Upload a package…
schema-type-uses-title = Items of this type
schema-new-type-button = + New type
schema-tree-rel-title = Tree relation: the links are the children
schema-tree = tree
schema-new-rel-button = + New relation
schema-shared = Shared
schema-standard = Standard package
schema-warnings = Schema files not loaded:
schema-key-title = Key in the item files (it does not change if you change the name)
schema-plural = Plural
schema-has-text = Has a text
schema-archived = Archived: not offered for new items; existing ones stay.
schema-restore-type = Restore the type
schema-archive-type-title = No longer offered for new items; existing ones stay
schema-archive-type = Archive the type
schema-fields = Fields
schema-field-name = Field name
schema-title-badge-title = Works as the title in the tree and in references
schema-title-badge = title
schema-field-uses-title = Items that have a value in this field
schema-widen-title = Change the kind without losing the values
schema-restore = Restore
schema-archive-field-title = Hidden if empty; the values stay in the files
schema-archive = Archive
schema-option = Option
schema-restore-option = Restore the option
schema-archive-option = Archive the option (the values stay)
schema-new-option = new option
schema-new-option-label = New option
schema-add-field = Add a field
schema-field-placeholder = for example: Date of birth
schema-kind = Kind
schema-decimals = Decimals
schema-any = any
schema-unit = Unit
schema-unit-placeholder = for example: years
schema-options = Options, one per line
schema-help = Help (optional)
schema-help-placeholder = hint shown on the field
schema-add-field-submit = Add the field
schema-from = From
schema-to = To
schema-how = How
schema-tree-how = tree relation: the links are the children in the tree, in order
schema-how-many = How many
schema-other-side = From the other side
schema-links = Links
schema-seen-other-side = Seen from the other side
schema-ordered = In order
schema-add-to = Add a target type
schema-widen-rel-title = It can be widened, not narrowed: existing links stay valid
schema-widen-rel = Allow more links
schema-widen-inverse-title = It can be widened, not narrowed
schema-widen-inverse = Allow more links from the other side
schema-restore-rel = Restore the relation
schema-archive-rel-title = No longer offered; existing links stay
schema-archive-rel = Archive the relation
schema-rel-hint = Types are added and limits are widened; to narrow, create a new relation, so the links already written stay valid.
schema-attributes = Attributes of each link
schema-no-attributes = None. An attribute says something about the link itself: for example the role of a character in a scene.
schema-attr-placeholder = for example: Role
schema-add-attr = Add the attribute
schema-standard-hint = Types, fields and relations shared by all users, between the core and yours. A new package is accepted only if it adds: the version grows, and the types, fields, options and relations of the one in use stay (they are archived, not removed), so the data already written stays valid.
schema-download = Download the one in use
schema-upload-rejected = Package rejected, nothing has changed:
schema-new-rel = New relation
schema-new-rel-hint = A relation of yours applies to all your spaces. The link is written in the file of the source item and is also seen from the other side.
schema-rel-placeholder = for example: Mother
schema-inverse-placeholder = for example: Children
schema-symmetric = The same in both directions (for example: Spouse, Friends)
schema-from-any = From (none: any type)
schema-to-any = To (none: any type)
schema-each-links = Each links
schema-each-linked = Each is linked by
schema-create-rel = Create the relation
schema-new-type = New type
schema-new-type-hint = A type of yours applies to all your spaces. After creating it you can add fields.
schema-type-placeholder = for example: Faction
schema-plural-placeholder = for example: Factions
schema-title-field = Title field
schema-title-field-title = The field that works as the title in the tree and in references
schema-create-type = Create the type

## Frontend

you = You

## Conflitti di sincronizzazione (cs-core unione.rs, web/src/conflitti.js)
sync-conflict-mark = ⚠ Sync conflict: the paragraph above is this computer's version, the one below the version that came from another one. Keep the right one and delete the other (and this note).

## Bookmarks (details.html)
det-bookmarks = Bookmarks
det-no-bookmarks = No bookmarks.
det-no-bookmarks-hint = No bookmarks: select a word or put the cursor somewhere, then 🔖 in the toolbar.
det-bookmark-point = Bookmark
det-bookmark-edit = Title and color
det-bookmark-remove = Remove the bookmark
det-bookmark-missing = missing bookmark
det-bookmark-link = Link…
det-bookmark-link-title = Link the bookmark
det-bookmark-link-relation = Relation
det-bookmark-link-target = Document to link
det-bookmark-link-other = Bookmark in the other document
det-bookmark-link-none = No bookmark (the whole document)

## Spell checking (app.html)
menu-spell = Spell checking
menu-spell-title = Underline misspelled words in the document's language (LibreOffice dictionaries)
menu-dictionaries = Dictionaries…
menu-languages = Languages…
det-shared-with = Shared with
det-shared-space = the whole space
det-shared-doc = this document
det-shared-from = from «{ $title }»
det-shared-you = you
det-shared-offline = The server does not answer: who sees the whole space is not known right now.

home-lingue = Languages
home-lingue-gestisci = Manage languages…
