# Controllo ortografico

Le parole sbagliate si sottolineano in rosso, nella lingua del documento (`docs/lingua.md`).
Il controllo lo fa l'app stessa, con i dizionari Hunspell (gli stessi di LibreOffice) letti con
la libreria [spellbook](https://crates.io/crates/spellbook): funziona allo stesso modo nel
browser e nella finestra dell'app, su Linux, Windows e macOS. Il controllo del browser o del
motore della finestra è spento (`spellcheck="false"` sull'editor).

## Nell'editor

- Le parole sbagliate hanno una sottolineatura ondulata rossa. Si controlla il paragrafo
  cambiato dopo mezzo secondo di pausa; la parola che si sta scrivendo (con il cursore subito
  dopo) si segna solo quando si va avanti.
- **Tasto destro** su una parola sottolineata: i suggerimenti (un clic sostituisce la parola),
  **Aggiungi «…» al dizionario** (il dizionario personale), **Ignora** (fino a quando si
  ricarica la pagina), **Dizionari…**.
- **Vista → Controllo ortografico** lo spegne e lo riaccende (la scelta resta nel browser).
- **Vista → Dizionari…**: i dizionari disponibili, il catalogo di LibreOffice da cui
  scaricarli, le parole aggiunte (con × per toglierle).
- Aprendo un testo in una lingua senza dizionario compare un avviso con **Dizionari…**, che
  apre il dialogo con quella lingua in evidenza.

Non si controllano il codice (blocchi e testo in `codice`), le sigle tutte maiuscole («ONU»,
anche «l'ONU»), le parole attaccate a cifre («3D», «h24»), gli indirizzi web e di posta. Gli
apostrofi tipografici (’) valgono come quelli dritti; «l'albero», «po'», «cos'è» sono parole
intere come le scrivono i dizionari; una parola con il trattino va bene se vanno bene i pezzi;
un apostrofo in fondo può essere una virgoletta («'Sera'»).

## I dizionari

Si cercano, per una lingua `it` → `it_IT`, poi `it`; `en-GB` → `en_GB`, `en_US`, `en`:

1. nella cartella dei dizionari dell'app, `dizionari/` nella cartella della configurazione
   (`~/.config/scrivistorie/dizionari` su Linux), o in quella data con `--config-dir`, o in
   quella dei dati con `--data`; sul server, `<dati>/dizionari`;
2. nelle cartelle del sistema dove li installano i pacchetti: `/usr/share/hunspell`,
   `/usr/share/myspell`… (Linux), `/Library/Spelling` e `~/Library/Spelling` (macOS).

Un dizionario sono due file, `<nome>.aff` e `<nome>.dic`, nella codifica dichiarata dalla riga
`SET` (UTF-8, ISO-8859-…: si convertono in lettura). Si possono copiare a mano nella cartella
dell'app; quelli del catalogo si scaricano dal dialogo **Dizionari…**, dal repository di
LibreOffice (<https://github.com/LibreOffice/dictionaries>): una quarantina di lingue
(`cs_spell::LIBREOFFICE`). Non sono dentro il programma perché hanno licenze diverse da quella
di Scrivistorie (l'italiano è GPL 3, l'inglese è in parte BSD, il tedesco GPL/OASIS…): le
licenze sono nei file `README` del repository.

Nell'app per una persona sola i dizionari li scarica e li toglie chi la usa; sul server chi lo
amministra (gli altri vedono quelli disponibili).

## Il dizionario personale

Le parole aggiunte stanno in `<cartella dei dizionari>/parole/<utente>.txt`, una per riga: ognuno
ha le sue. Una parola aggiunta in minuscolo vale anche con l'iniziale maiuscola; una con la
maiuscola solo così. Valgono per tutte le lingue.

## API

| Richiesta | |
|---|---|
| `POST /api/spell/check` `{lang, texts}` | `{dictionary, misses}`: il dizionario usato (`null`: nessuno per quella lingua) e, per ogni testo, le parole sbagliate come `{start, end}` in unità UTF-16 (come le conta JavaScript). Al massimo 2000 testi e 2 milioni di caratteri |
| `POST /api/spell/suggest` `{lang, word}` | `{suggestions}`, al massimo 8 |
| `GET /api/spell/words` | `{words}`: il dizionario personale |
| `POST /api/spell/words` `{word, add}` | aggiunge (`add` vero, il predefinito) o toglie una parola |
| `GET /api/spell/dictionaries` | `{available, catalogue, can_manage, dir}` |
| `POST /api/spell/dictionaries/{nome}/download` | scarica un dizionario del catalogo (`SCRIVISTORIE_DIZIONARI_URL` cambia l'indirizzo, per le prove) |
| `DELETE /api/spell/dictionaries/{nome}` | toglie un dizionario dalla cartella dell'app |

Il browser manda i testi dei paragrafi: i pezzi in codice diventano spazi, gli elementi senza
testo (riferimenti, immagini, segnalibri) un carattere segnaposto, così le posizioni sono quelle
dell'editor. I risultati restano in memoria per testo e lingua.

## Codice e prove

- `crates/cs-spell`: le parole di un testo (`parole.rs`), i dizionari, il controllo, i
  suggerimenti, il dizionario personale. `cargo test -p cs-spell` (con il dizionario italiano
  vero, se installato in `/usr/share/hunspell`).
- `crates/cs-web/src/ortografia.rs`: l'API; prova `controllo_ortografico` in
  `crates/cs-web/tests/api.rs`.
- `web/src/correttore.js`: le sottolineature (decorazioni di ProseMirror), il menu del tasto
  destro, il dialogo dei dizionari; `web/e2e/correttore.cjs` (con un piccolo server al posto di
  LibreOffice e `SCRIVISTORIE_SENZA_DIZIONARI_DI_SISTEMA=1`).
