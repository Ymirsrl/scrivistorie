# Scrivistorie

Scrivistorie is a writing app for novels, stories and any text potentially made of connected parts: chapters, scenes, characters, places and notes are objects with their own fields, linked to each other by references and relations.


I took inspiration from SiYuan for the JSON format of the files and from Tolaria. 

This app was born as a presonal project (and it still is, in some way) becasue I felt the need for a writing app and note taking app different form all those I already tried.

The great majority of writing apps are made for plotters. You need to define a structure for your novel, locations and characters are way too detailed, you have parts, chapters, scenes, beats, for everyone you have to describe the purpose etc. They are not mandatory, of course, but you feel compelled to accomplish.

My writing style is completely different. I just get on with writing. But sometimes I need to take notes on news items, articles, websites, quotes from other authors and anything else that might serve as a source of inspiration.

And I like to be able to connect things together.

I started with a simple writing app that gradually evolved in something more flexible.

At first, I wrote the code in Rust by hand, but as it was a side project, I didn’t have much time to devote to it and, in the end, I preferred to write stories rather than code in my spare time, so I started using Vibe Code.

- **Your files, on your computer.** Every object is a JSON file on disk, the source of truth. The databases are caches that can be rebuilt at any time.
- **Works offline, without an account.** The server is optional: it synchronizes several computers and lets you share with other people.
- **End-to-end encrypted synchronization.** The server only ever sees encrypted envelopes.
- **Interface in Italian and English**, extensible with language packs.

Written in Rust, with a web interface (Tiptap and htmx) served by a local Axum server and shown in a native window (Tauri) or in the browser.

## Available versions

| Version | Executable | What it is | Status |
| --- | --- | --- | --- |
| Desktop app, native window | `scrivistorie-app` | The app in its own window. Linux, macOS, Windows | Developed and used on Linux; keychain and AI agents still to be tried by hand on macOS and Windows |
| Desktop app, in the browser | `scrivistorie` | The same app, with the interface in your browser | As above |
| Android app | – | The same app on the phone | Experimental: no signed release yet, see [Limitations](#limitations-and-plans) |
| Server | `scrivistorie-server` | Accounts, synchronization and sharing for several people | Runs directly or in a container |

There are no prebuilt downloads yet: you build from source (see [Building and running](#building-and-running)). On Linux you can also build your own `.deb`, `.rpm`, AppImage and flatpak packages.

## The app

### Writing

- **Editor**: headings, bold, italic, underline, strikethrough, highlight, code, superscript and subscript, lists, quotes, tables, scene breaks, web links and images. Saving is automatic. Blocks are moved by dragging their ⠿ handle.
- **Panes and tabs**: texts sit side by side, split to the right or below; tabs and selected text can be dragged from one pane to another. Layout, reading position and cursor are remembered.
- **Writing page**: narrow, medium or full width, light, dark or automatic theme.
- **Images**: upload, drag or paste, with caption, alternative text and size; covers for books, chapters and stories.
- **Find and replace** in the document, with whole word, case and regular expression options.
- **Spell checking** with LibreOffice's Hunspell dictionaries, in the language of each document, with a personal dictionary.
- **Text counts**: characters, words and editorial pages (1800 characters by default) for every object.
- **Bookmarks** with title and colour, which can also be the ends of a link between two documents.
- **Splitting** a document into children, at headings or scene breaks.

### Organizing

- **Spaces**: each project has its own tree of objects, reordered by dragging. Items can be duplicated, copied and moved between spaces, with everything they contain.
- **References**: typing `[[` links to any object, or creates a character, place or note on the fly. References follow renamed titles, accept aliases and custom text, and show up as backlinks.
- **Types, fields and relations**: a three-level schema (core, standard package, your own) with typed fields and relations that have an inverse, a cardinality and attributes. You can add your own from "Types and fields…".
- **Tables by type**, with sorting, filters and grouping.
- **Relations graph** of an item's group or of a whole space.
- **Invented calendars**, with story dates and a timeline.
- **Search** in texts, titles and aliases of all spaces, ignoring accents and case.
- **Trash** with restore and automatic deletion after 30 days, for spaces too.

### Reviewing

- **Comments** anchored to the text, with replies and status.
- **History and versions**: automatic revisions and named versions, to compare and restore; the authors of each block can be shown in colour.
- **Suggestions**: in review mode, changes to text, fields and block order become proposals to accept or reject.
- **Conflicts**: when two people change the same document, changes in different places are merged automatically and you choose only where they touch the same words.

### Exporting and importing

- **Export** to PDF, Word (DOCX, with named styles for InDesign), OpenDocument (ODT), EPUB 3, HTML, LaTeX, Markdown and Typst: a single object or a whole book, with table of contents, choice of contents and titles by type, one file or one per child.
- **Page layout templates** for PDF, written in Typst (built in, no installation needed), editable in the app with a preview.
- **Import** of Markdown folders (SiYuan, Obsidian, Tolaria…) with a preview, field mapping and a report.
- **Packages** (`.scst`) to pass an item or a space to someone else.
- **Git archive** of all spaces, with the texts in Markdown and the history in the commits; encrypted spaces stay encrypted.

### AI assistant

Optional, only in the app and never on the server. The **AI** menu opens dialogues next to the text, with:

- models of OpenAI-compatible services (OpenRouter, Ollama, llama.cpp, LM Studio, OpenAI…), with the keys in the system keychain;
- command-line agents through ACP (Claude Code, Codex, Gemini CLI).

The assistant never changes the text by itself: its changes are suggestions to accept. In encrypted spaces it works only after your explicit consent.

### Encryption

A space can be encrypted on disk, with a password and a recovery key; it locks itself after a period of inactivity. Encryption uses XChaCha20-Poly1305 and Argon2id; the format is described in `docs/cifratura.md`.

### Synchronization and sharing

With a server, the app is connected through a code confirmed in the browser. Then:

- **Synchronization** keeps your spaces, history included, the same on all your computers. Everything is encrypted before leaving the computer, including spaces that are not encrypted on disk.
- **Sharing** covers whole spaces or single documents with what they contain. The roles are editor, commenter and reader; whether the recipient may export and copy, or ask to share further, is a separate permission.
- **Transfer of ownership** is possible for both spaces and documents.
- **Removing access** changes the key and deletes the recipient's synchronized copy at their app's next synchronization.
- **Protection from the server**: every version is signed by its author, and each space has an authenticated register of its files, so the app raises an alarm if the server removes files, sends back old versions or forges signatures. Sharing and signatures use hybrid post-quantum cryptography (X-Wing: ML-KEM-768 + X25519; ML-DSA-65 + Ed25519).

What someone does in a document shared with them reaches the others after the owner's app has synchronized, because only that app holds the key of the space.

## The server

`scrivistorie-server` holds the accounts and the encrypted archive for synchronization. There is no editor in the browser: people write in the app, and the web pages are only for the account and administration.

- **Accounts**: by invitation, open registration, or registration with approval; confirmation by mail, profile, password reset, account deletion. Passwords are stored with Argon2id.
- **Administration**: users, invitations, registrations and languages, from the browser or the command line.
- **Protection of public forms**: proof of work solved by the browser, without external services; Turnstile or hCaptcha can be added. Sign-in attempts are throttled per address and per account.
- **Storage**: SQLite and files in a single data folder, with a quota per person.
- **Deployment**: a single executable, or the container built from the `Dockerfile`; it needs an HTTPS proxy in front.

## Building and running

You need Rust 1.92 or later. The native window on Linux also needs WebKitGTK 4.1 and GTK 3 (packages for each distribution in `docs/app.md`). Node.js is needed only to change the frontend: the compiled bundle is in the repository.

### Desktop app

```sh
cargo run -p cs-app --release       # scrivistorie-app, in its own window
cargo run -p cs-desktop --release   # scrivistorie, in the browser at http://127.0.0.1:4321/
```

On first launch the app asks for the **working folder** (`~/Scrivistorie` is proposed). You can have several and switch between them from **File → Working folders…**. To close the browser version, use **Scrivistorie → Quit Scrivistorie…** or Ctrl+C in the terminal.

Installable packages for Linux:

```sh
cargo install tauri-cli --version "^2" --locked    # once
cd crates/cs-app && cargo tauri build              # .deb, .rpm and AppImage in target/release/bundle/
```

For the flatpak use `crates/cs-app/pacchetti/flatpak/costruisci.sh`; to install for the current user only, `crates/cs-app/pacchetti/installa-utente.sh`. Details in `docs/app.md`.

The configuration is in `~/.config/scrivistorie/config.toml` on Linux, `~/Library/Application Support/Scrivistorie` on macOS and `%APPDATA%\Scrivistorie` on Windows. Main options:

| Option | Use |
| --- | --- |
| `--config <file>` | another configuration file |
| `--config-dir <folder>` | a separate configuration for this instance (token, server connection, keyring): two instances can use two accounts |
| `--data <folder>` | fixed working folder, without configuration; useful for development |
| `--bind <address>` | address and port, by default `127.0.0.1:4321` |
| `--no-browser` | does not open the browser |

### Android app

You need JDK 21, the Android SDK and NDK 28; requirements and steps are in `docs/mobile.md`.

```sh
cd crates/cs-app
cargo tauri android build --debug --target aarch64 --apk
```

### Server

```sh
cargo build -p cs-server --release      # build it on its own: with the whole workspace, Cargo would include the app's code
scrivistorie-server --data /srv/scrivistorie --bind 0.0.0.0:4321 --url https://stories.example.com
scrivistorie-server --config /etc/scrivistorie/server.toml    # the same options, in a file
```

On first launch it prints the invitation link for the first administrator. Registration that requires confirmation needs the `[mail]` section of the configuration file; an example is in `deploy/server.toml.example`.

```sh
scrivistorie-server --data <folder> utenti invito [--admin]    # new invitation
scrivistorie-server --data <folder> utenti elenco              # list of accounts
scrivistorie-server --data <folder> utenti reimposta <name>    # link for a new password
scrivistorie-server --data <folder> utenti copia <file>        # backup of the accounts, also while running
```

The backup must include the whole data folder. Behind a proxy, set its network in `SCRIVISTORIE_PROXY_FIDATI`, or the server sees everyone with the proxy's address. Containers, proxy and all the options are described in `docs/utenti.md`.

## Limitations and plans

- **Android**: exporting, importing and sharing files with the system pickers does not work yet, there is no background synchronization, and a signed release is missing. iOS will come later.
- **Distribution**: signed packages and automatic updates are planned.
- **macOS and Windows**: system keychain and AI agents still have to be tried by hand.
- **Language packs**: there is no official catalogue yet; packs are installed from a file.

## API

API requests carry the token in `Authorization: Bearer <token>`, in the `cs_token` cookie (set on first access to `/?token=…`) or, for the WebSocket, in the `token` parameter.

| Method and path | Use |
| --- | --- |
| `GET /api/me` | current user and mode (`standalone` or `server`) |
| `GET /api/account`, `/api/users`… | accounts and users (server only): full list in `docs/utenti.md` |
| `GET /api/spaces` · `POST /api/spaces` `{name}` | listing and creation of spaces |
| `GET /api/spaces/{s}` | metadata of the space |
| `GET /api/spaces/{s}/tree?parent={id}` | children of a node; without `parent`, the roots |
| `POST /api/spaces/{s}/objects` `{type, parent?, position?, fields?, body?, has_body?}` | new object |
| `GET /api/spaces/{s}/objects/{id}` | object with the hash of every block |
| `DELETE /api/spaces/{s}/objects/{id}` | deletion; the children become roots |
| `POST /api/spaces/{s}/objects/{id}/copy` `{spazio?, parent?, after?, figli}` | copy of the item (with its descendants if `figli`) inside `parent` (at the end) or right after `after`, in the space `spazio` (this one if missing); without `parent` or `after`, at the first level. Returns `{id, space, parent, count}`; next to the original the title gets «(copia)» |
| `POST /api/spaces/{s}/objects/{id}/move` `{parent?, position?, spazio?}` | move within the tree; with `spazio` (another space) it goes there with children, comments and history, under `parent` of that space |
| `POST /api/spaces/{s}/objects/{id}/rename` `{title}` | new title, in the field that holds it (`titolo`, `nome`…) |
| `GET /api/version` | `{app, build}`: version and fingerprint of the running executable |
| `POST /api/shutdown` | shuts down the server (answers 202, then closes as with Ctrl+C) |
| `GET /api/workspace` · `POST /api/workspace/open` `{path, create?, force?}` · `POST /api/workspace/forget` `{path}` · `GET /api/fs/dirs?path=` | working folders: the open one and the known ones; opens (and creates) a folder and makes it the working one (409 `not_empty` if it contains other files, without `force`); removes it from the list; subfolders for browsing (local server only). Without an open folder the other APIs answer 503 `no_workspace` |
| `GET …/path` · `POST …/reveal` (on `/api/spaces/{s}` and `/api/spaces/{s}/objects/{id}`) | full path of the folder or file; opening of the file manager (local server only, otherwise 403 `not_local`) |
| `POST /api/spaces/{s}/rename` · `DELETE /api/spaces/{s}` | renames the space; deletes it, moving its contents to the trash |
| `POST /api/spaces/{s}/objects/{id}/trash` | moves the object to the trash with its descendants |
| `GET /api/trash` · `POST /api/trash/{id}/restore` · `DELETE /api/trash/{id}` · `POST /api/trash/empty` `{spazio?}` | trash: entries, restore, permanent deletion, emptying (with `spazio`, only what comes from that space) |
| `POST /api/spaces/{s}/ops` `{object, ops}` | batch of operations; `409` with the current blocks in case of conflict |
| `GET /api/spaces/{s}/objects/{id}/backlinks` | incoming mentions and relations |
| `GET /api/spaces/{s}/objects/{id}/relations` | outgoing relations |
| `GET /api/spaces/{s}/search?q=&limit=` | full-text search: one result per document (`block` and `snippet` of the first point, `occorrenze`, `altri` with block and excerpt) |
| `GET /api/schema` | effective schema: types, fields, relations with the level of each, loading warnings |
| `POST /api/schema/types` | new user type: `{label, plural, body, title_label, fields}` |
| `POST /api/schema/types/{key}` | changes a user type: name, plural, text, archived |
| `POST /api/schema/types/{key}/fields` | new field (on a core or standard type it goes into an extension file) |
| `POST /api/schema/types/{key}/fields/{field}` | changes a user field: name, help, archived, options, position, widened kind |
| `POST /api/schema/relations` | new user relation: `{label, inverse_label, from, to, cardinality, inverse_cardinality, ordered, symmetric}` |
| `POST /api/schema/relations/{key}` | changes a user relation: names, additional types, from one to many, order, archived |
| `POST /api/spaces/{space}/link` | links `owner` to `target` with `rel`; 409 `cardinality` if a link must be removed from another item's file (confirmed with `replace: true`) |
| `POST /api/spaces/{space}/unlink` | removes the link between `a` and `b` |
| `GET /api/spaces/{space}/objects/{id}/relation-view` | relations by section, as in the panel |
| `GET /api/spaces/{space}/graph?root=` | graph of the group of `root` (the item, its descendants, the links towards the outside with the external items marked `external`); without `root`, the whole space |
| `GET /api/schema/standard` | status of the standard package (version in use, rejected file and reasons, counts) and package in use |
| `GET /api/schema/standard/file` | the file of the package in use, to download |
| `PUT /api/schema/standard` | (admin) replaces the standard package; 422 `contract` with the reasons in `details` if it does not respect the core, removes something compared with the one in use or would break a file of the user's schema |
| `GET /api/schema/usage` | how many items per type and how many links per relation (trash excluded) |
| `POST /api/spaces/{s}/media` (body = file, `X-File-Name`) | uploads an image to the `media/` folder of the space: `{src, width, height, name, type, bytes}`; `400` if it is not JPEG, PNG, GIF, WebP or SVG |
| `GET /api/spaces/{s}/media/{file}` · `GET …/path` · `POST …/reveal` | the image (cached forever: the name is the fingerprint); its path; show it in the folder |
| `POST /api/spaces/{s}/media/copy` `{from, file}` | copies an image from another space into this one |
| `GET /api/spaces/{s}/objects/{id}/export?format=md\|docx\|odt\|epub\|html\|tex\|typ\|pdf&template=&scope=tree\|single&metadata=&section_titles=&untitled=&exclude=&toc=&split=` | exported file to download (`exclude`: types not to export; with `split=1`, a zip with an index file and one file per child; `toc=0` without table of contents; with images, HTML, Markdown, LaTeX and Typst are a zip with the `images/` folder); `422` with Typst's message if the template has an error |
| `GET /api/spaces/{s}/objects/{id}/export/types` | types of the descendants with the number of objects (for the title checkboxes) |
| `GET /api/export/templates` | available page templates (key, name, description) |
| `GET /api/spaces/{s}/resolve/{id}` | object (and block) a reference points to, with the current title |
| `POST /api/spaces/{s}/comments` `{blocco, da?, a?, citazione?, in_risposta_a?, body}` | new comment anchored to a block (`da`/`a` in Unicode code points, the first character is 0; `citazione` is the quoted text; a reply goes on the same block as the comment it replies to) |
| `GET /api/spaces/{s}/objects/{id}/comments` · `GET /api/spaces/{s}/blocks/{b}/comments` | the comments of an object (in block order) or of a block |
| `POST /api/spaces/{s}/comments/{cid}/status` `{stato: aperto\|risolto}` · `DELETE /api/spaces/{s}/comments/{cid}` | status of the thread (open or resolved); permanent deletion of the comment and its replies |
| `POST /api/import/uploads` · `POST /api/import/uploads/{id}` `{files}` · `POST /api/import/uploads/{id}/analyze` | batch upload of a Markdown folder and analysis: plan id, preview, report (also in one go: `POST /api/import` `{files}`) |
| `POST /api/import/{id}/images` (body = file, `X-File-Path`) | an image cited by the texts of the plan (the analysis lists them in `images`) |
| `POST /api/import/{id}` `{target: new_space\|existing, name?, space?, parent?, wrap?, folder_type, file_type, exclude, drop_fields}` | creation of the objects of the plan; the images received go into the space |
| `GET /api/ws?spaces={id},{id}` | events in JSON |

Operations allowed in `ops`: `insert_block`, `update_block`, `delete_block`, `move_block`, `set_field`, `set_type` (`{"op":"set_type","type":"libro"}`), `add_relation` and `remove_relation` (`{"op":"add_relation","rel":"personaggi","target":"…"}`), `set_relation`. When relations change, the WebSocket sends `relations_changed` with the object and the linked ones; when the comments of an object change, `comments_changed` with the object. `update_block` and `delete_block` carry `base`, the hash of the block they started from.

## Development

### Structure

| Crate | Contents |
| --- | --- |
| `crates/cs-i18n` | The interface translations (Fluent): the texts of `locales/<language>/*.ftl`, shared by server and frontend, and the current language of each request. See `docs/lingua.md`. |
| `crates/cs-model` | Types of the format: object, blocks, inline segments, references. Canonical normalization, BLAKE3 hashes of the blocks, format migrations. No I/O. |
| `crates/cs-schema` | The three-level schema (core, standard package, user): types, fields and relations, with validation. See `docs/schema.md`. |
| `crates/cs-store` | Files on disk: layout of the spaces, `space.json`, reading with migration, atomic writing, watcher for external changes. |
| `crates/cs-index` | SQLite cache (`cache.db`): tree, backlinks, inverse relations, accent-insensitive FTS5 search, broken references; synchronization with the files through hashes. |
| `crates/cs-core` | Application service: user and permissions, creating/moving/deleting objects, operations on blocks with conflict detection, events. |
| `crates/cs-export` | Export: intermediate document (sections in reading order), common layout rules, output formats (Markdown, DOCX, ODT, HTML, EPUB, LaTeX, Typst; PDF with the `pdf` feature, which embeds the Typst library). Built-in page layout templates in `modelli/`. Depends only on `cs-model`, on `flate2` and `crc32fast` for zip archives (and on Typst). |
| `crates/cs-import` | Import: from a list of Markdown files with their paths to the object tree (SiYuan and Obsidian conventions, YAML headers, natural order) and from Markdown to blocks, with a report of the conversions. Depends on `cs-model` and `cs-schema` (guessed kind of the fields). |
| `crates/cs-users` | Server mode accounts in SQLite (`system.db`): Argon2id passwords, sessions, API keys, invitations, registrations, consents, mail queue, deletion with 30 days to change one's mind. |
| `crates/cs-spell` | Spell checking with LibreOffice's Hunspell dictionaries (`spellbook`): app and system dictionaries, personal dictionary. See `docs/ortografia.md`. |
| `crates/cs-crypto` | Encryption of spaces: XChaCha20-Poly1305 envelopes bound to their place, keyring (master key opened by the password or the recovery key, X-Wing pair for sharing), space slots (also for other people), per-object keys, HKDF subkeys, keyed BLAKE3. Pure Rust, no I/O other than the keyring file. Format in `docs/cifratura.md`. |
| `crates/cs-sync` | Server-side synchronization: archive of encrypted files with versions, cursor, deletions, roles on spaces, "envelopes only" checks. See `docs/sincronizzazione.md`. |
| `crates/cs-ai` | The assistant: dialogues, models via OpenAI-compatible APIs, command-line agents via ACP, tools, proposals. See `docs/ai.md`. |
| `crates/cs-web` | The HTTP server shared by the two executables (Axum): JSON API, HTML pages and fragments for htmx (askama templates in `templates/`), event WebSocket, startup token (local) or account sign-in (server), `Origin` check, embedded static files. The app (spaces, editor, export, encryption) is behind the `app` feature, AI behind `ai`: the server is built without them. |
| `crates/cs-desktop` | The app, `scrivistorie` executable: one user, working folders and configuration, browser, AI. The library (`prepara`) is the startup shared with `cs-app`. |
| `crates/cs-app` | The app in a native window, `scrivistorie-app` executable (Tauri 2): the same server as `scrivistorie`, in the window instead of the browser. Needs the WebKitGTK libraries on Linux; not among the `default-members` (`cargo build -p cs-app`). See `docs/app.md`. |
| `crates/cs-server` | The multi-user server, `scrivistorie-server` executable: accounts, `server.toml` file, `utenti` commands; without AI. |
| `web/` | Frontend without a framework: Tiptap editor in plain JavaScript, panes and tabs, `[[` reference menu. `web/dist/` is the prebuilt bundle that the server embeds. |

Dependencies go in one direction only: `cs-model` ← `cs-store` ← `cs-index` ← `cs-core` ← `cs-web` ← `cs-desktop` (← `cs-app`) and `cs-server`. `prototipi/` contains independent experiments, excluded from the workspace.

### Commands

```sh
cargo test                                  # all the Rust tests (cs-app excluded)
cargo clippy --workspace --tests            # lint (cs-app too)
cargo run -p cs-desktop -- --data /tmp/scrivistorie-dev --bind 127.0.0.1:4321
cargo run -p cs-server -- --data /tmp/scrivistorie-server

cd web
npm install                                 # once
npm run build                               # rebuilds web/dist/, then recompile: the files are embedded
npm test
```

The browser tests need Playwright with Chromium (`npm i -g playwright && npx playwright install chromium`). Every file in `web/e2e/*.cjs` is launched the same way and prints "OK" at the end; if it fails, the screenshots are in `/tmp/cs-e2e/<name>-shots/`.

```sh
cargo build -p cs-desktop -p cs-server
NODE_PATH=$(npm root -g) node web/e2e/documenti.cjs /tmp/cs-e2e target/debug/scrivistorie
```

### Documentation

The documents in `docs/` are in Italian, like most of the names in the code. `CLAUDE.md` contains the working rules for Claude Code.

| Topic | Documents |
| --- | --- |
| Data format and schema | `scrivistorie-formato.md`, `schema.md`, `calendari.md`, `categorie.md`, `segnalibri.md` |
| App | `app.md`, `mobile.md`, `immagini.md`, `ortografia.md`, `lingua.md`, `revisione.md` |
| Export and import | `esportazione.md`, `importazione.md`, `crates/cs-export/modelli/README.md` |
| Server, encryption, sharing | `utenti.md`, `cifratura.md`, `sincronizzazione.md`, `condivisione.md` |
| AI | `ai.md` |

## License

The Scrivistorie code may be used, at your option, under the [MIT](LICENSE-MIT) license or the
[Apache 2.0](LICENSE-APACHE) license.
