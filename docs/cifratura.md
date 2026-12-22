# Cifratura degli spazi: formato e codice (fasi 10.4, 10.4 bis e 10.5)

Il crate `cs-crypto` (15 novembre 2026). Il *perché* delle scelte è in `docs/fase10-piano.md`
§6. Qui c'è *com'è fatto*: i formati sul disco e le funzioni da usare nella 10.5 (spazi
cifrati nell'app) e nella 10.6–10.7 (sincronizzazione). Il crate non sa nulla di oggetti,
file degli spazi e cache: dà i mattoni.

## Algoritmi

| Uso | Algoritmo | Crate |
|---|---|---|
| Cifratura autenticata | XChaCha20-Poly1305, nonce casuale di 24 byte, tag di 16 | `chacha20poly1305` 0.10 |
| Dalla password alla chiave | Argon2id v1.3: 64 MiB, 3 passaggi, 1 thread, sale di 16 byte | `argon2` 0.5 |
| Sottochiavi | HKDF-SHA256 | `hkdf` 0.13, `sha2` 0.11 |
| Nomi e impronte con chiave | BLAKE3 con chiave | `blake3` |
| Casualità | sistema operativo | `getrandom` 0.3 |
| Pulizia della memoria | chiavi e testi in chiaro azzerati quando si buttano | `zeroize` |
| Condivisione (chiave pubblica) | **X-Wing**: ML-KEM-768 (FIPS 203) + X25519, combinatore SHA3-256 (draft-connolly-cfrg-xwing-kem-11) | `x-wing` 0.1.1 (`ml-kem` 0.3, `x25519-dalek` 3) |
| Firme (chi ha scritto cosa) | **ML-DSA-65** (FIPS 204, variante deterministica, contesto `scrivistorie`) + **Ed25519** (`verify_strict`): valgono solo insieme | `ml-dsa` 0.1.2, `ed25519-dalek` 3 |

Misure (versione ottimizzata, un core, 15 novembre): sblocco con Argon2id **~140 ms**;
XChaCha20-Poly1305 **~400 MB/s** in cifratura, **~650 MB/s** in decifratura; X-Wing **0,2 ms**
per una busta per una persona, **0,4 ms** per aprirla; una firma ibrida **~0,9 ms**, una verifica **~0,26 ms** (`misura_firme`). Nella versione
di sviluppo `argon2`, `blake2`, `chacha20` e `poly1305` sono compilati ottimizzati
(`Cargo.toml`), e così `ml-kem`, `curve25519-dalek` e `keccak`. Per rifare le misure: `cargo test --release -p cs-crypto misura -- --ignored
--nocapture`.

## Chiavi

```text
password ──Argon2id(sale)──▶ KEK ──┐
chiave di recupero ──HKDF──▶ RK ───┼─ cifrano ▶ chiave principale MK      (Keyring)
                                    │
MK ─cifra▶ chiave dello spazio DEK                                       (slot «portachiavi»)
password dello spazio ─Argon2id▶ ─cifra▶ DEK                             (slot «password»)
DEK ─HKDF(sale = id dello spazio)▶ testo · media · nomi · impronte · indice   (SpaceKeys)
DEK ─HKDF("scrivistorie 1 oggetto" ‖ id ‖ generazione)▶ chiave dell'oggetto    (ObjectKey)
DEK ─HKDF("scrivistorie 1 immagine" ‖ nome)▶ chiave dell'immagine
DEK ─HKDF("scrivistorie 1 condivisione" ‖ id)▶ chiave della condivisione   (ShareKey, 10.8b)
    ShareKey ─HKDF(come la DEK)▶ chiavi di oggetti, immagini e nomi creati da chi la riceve
coppia X-Wing (privata cifrata con la MK, nel portachiavi) ─▶ buste per una persona
```

**Post-quantistica.** La parte simmetrica (chiavi di 256 bit) resiste già: un computer
quantistico la riduce al più a 128 bit di sicurezza. La parte a chiave pubblica, cioè la
condivisione, usa X-Wing, che è ibrido. Resta sicuro finché tiene ML-KEM-768 (contro i
computer quantistici) **o** X25519 (se in ML-KEM, giovane, si trovasse un difetto). La crate
dichiara la bozza 06, ma dà esattamente il vettore della bozza 11: lo verifica la prova
`vettore_x_wing`. Il perché è nel piano, §6.12.1.

| Tipo Rust | Cos'è |
|---|---|
| `Key` | 256 bit; `Debug` stampa `Key(***)`; azzerata al drop |
| `MasterKey` | la MK del portachiavi |
| `SpaceKey` | la DEK di uno spazio; `subkeys(space)` dà le `SpaceKeys` |
| `SpaceKeys` | `testo` (blocchi, campi, titolo, relazioni, commenti, proposte, nome dello spazio), `media` (immagini), `nomi` (`media_name`: nome del file di un'immagine), `impronte` (`fingerprint`: cronologia, deduplicazione), `indice` (istantanea della cache) |
| `KdfParams` | Argon2id: `alg`, `memoria_kib`, `passaggi`, `thread`, `sale` |
| `RecoveryKey` | chiave di recupero |
| `ObjectKey` | la chiave di un oggetto (`SpaceKey::object_key(spazio, oggetto, generazione)`): derivata, non conservata; `seal_for` / `open_shared` per darla a una persona |
| `ShareKey` | la chiave di una condivisione di documenti (`SpaceKey::share_key(spazio, condivisione)`, fase 10.8b): `object_key`, `image_key`, `names_key` per ciò che crea chi la riceve; `seal_for` / `open_shared` per la persona; `wrap_object_key` / `unwrap_object_key` per le chiavi degli oggetti nel file di condivisione |
| `UserKeys` | la coppia X-Wing di una persona (seme di 32 byte e chiave pubblica); `open` apre una busta mandata a lei |
| `PublicKey` | chiave pubblica X-Wing (1216 byte, base64 nel JSON); `fingerprint()` la impronta da confrontare: BLAKE3, 10 gruppi di 4 caratteri Crockford |
| `SharedEnvelope` | busta per una persona: `{"kem": <1120 byte, base64>, "busta": {"n", "c"}}` |

Etichette HKDF: `scrivistorie 1 testo`, `… media`, `… nomi`, `… impronte`, `… indice`; per
la chiave di recupero `scrivistorie 1 recupero` con sale `scrivistorie/recupero/1`.

**Limiti di Argon2id** letti da un file (`KdfParams::check`): memoria tra 19 MiB (minimo
OWASP) e 256 MiB, passaggi tra 1 e 8, thread tra 1 e 4, sale tra 16 e 64 byte (fino al 30
novembre 2026: 1 GiB, 16 e 16; i parametri arrivano anche dal server, che li potrebbe
gonfiare per bloccare l'app). Un file con parametri indeboliti si rifiuta.

## Buste

Una busta è XChaCha20-Poly1305 con un nonce nuovo ogni volta e dei **dati associati** che
dicono dove sta. Una busta copiata in un altro blocco, oggetto o spazio non si apre.

```rust
let at = cs_crypto::aad(space, Some(object), &block_id.to_string()); // o "meta", "nome", …
let e = Envelope::seal(&keys.testo, &at, text.as_bytes());
let text = e.open_string(&keys.testo, &at)?;     // Zeroizing<String>
let fp = e.fingerprint();                          // BLAKE3 di nonce e testo cifrato
```

**Dati associati** (`aad`), in byte:

```text
"scrivistorie/busta/1\0" · id dello spazio (16) · 0 | 1 + id dell'oggetto (16) · lunghezza della parte (u32 BE) · parte (UTF-8)
```

Nel JSON una busta è `{"n": "<nonce base64>", "c": "<testo cifrato e tag, base64>"}`.
`seal_json` e `open_json` cifrano e decifrano un valore serializzabile.

**Blob binari** (immagini, istantanea della cache): `seal_blob` / `open_blob`.

```text
"SCB1" · nonce (24) · testo cifrato · tag (16)
```

**Impronte e conflitti**: `fingerprint()` cambia solo quando la busta si riscrive. Nella
10.5 un blocco si ricifra solo se il suo testo cambia, altrimenti un nonce nuovo
creerebbe falsi conflitti.

**Errori**: `CryptoError::Tampered` vale per tutti i casi: chiave sbagliata, dati cambiati,
busta spostata, troppo corta. Volutamente non dice quale. `WrongPassword` vale per password
e chiave di recupero, `Format` per un formato sconosciuto o parametri fuori dai limiti.

## Portachiavi (`portachiavi.json`)

Ce n'è uno per utente, nella cartella dei dati dell'app. Si scrive con file temporaneo e
rinomina, con permessi 0600. Viaggia con la sincronizzazione: il server lo conserva senza
poterlo aprire.

```json
{
  "formato": 1,
  "id": "019a…",
  "kdf": { "alg": "argon2id", "memoria_kib": 65536, "passaggi": 3, "thread": 1, "sale": "…" },
  "password": { "n": "…", "c": "…" },
  "recupero": { "n": "…", "c": "…" },
  "coppia": { "alg": "x-wing", "pubblica": "<1216 byte, base64>", "privata": { "n": "…", "c": "…" } }
}
```

- `mac` (30 novembre 2026): BLAKE3 con una chiave ricavata dalla MK
  (`"scrivistorie 1 portachiavi mac"`, sale l'id) sul file senza questo campo. Le buste
  proteggono ognuna sé stessa ma non il file intero: senza `mac` il server poteva mandare un
  portachiavi con lo stesso id e buste illeggibili, e l'app lo installava al posto del suo
  (revisione di sicurezza, N1). `Keyring::verify(&mk)` / `Keyring::seal(&mk)`; `create`,
  `change_password` e `new_recovery` lo rifanno da sé, un portachiavi di prima lo prende alla
  prima apertura. Si legge al più 1 MiB (`MAX_KEYRING_BYTES`), e la chiave pubblica si
  controlla già alla lettura.
- `versione` (30 novembre 2026, dopo la verifica generale): cresce di uno a ogni cambio di
  password o di chiave di recupero ed è coperta dal `mac`. Un portachiavi autentico ma più
  vecchio di quello di qui (il server che rimanda quello con la password di prima) non si
  installa. I file di prima non lo hanno (0).
- `coppia`: la chiave pubblica in chiaro (si pubblica sul server); il seme privato cifrato
  con la MK, `aad(id, None, "portachiavi/coppia")`. Aprendola, `user_keys(&mk)` controlla che
  il seme dia proprio la chiave pubblica scritta nel file.

- `password`: la MK cifrata con Argon2id(password), dati associati `aad(id, None,
  "portachiavi/password")`;
- `recupero`: la MK cifrata con la chiave dalla chiave di recupero, `aad(id, None,
  "portachiavi/recupero")`.

| Funzione | Cosa fa |
|---|---|
| `Keyring::create(password)` | portachiavi nuovo, MK e chiave di recupero (da mostrare una volta) |
| `unlock(password)` | apre: `MasterKey`, o `WrongPassword` |
| `unlock_with_recovery(&RecoveryKey)` | apre con la chiave di recupero |
| `change_password(&mk, nuova)` / `change_password_from(vecchia, nuova)` | password nuova con un sale nuovo; **gli spazi non si toccano** |
| `new_recovery(&mk)` | chiave di recupero nuova; la vecchia smette di valere |
| `public_key()` / `user_keys(&mk)` | la chiave pubblica; la coppia (serve la MK) |
| `load(path)` / `save(path)` / `from_json` / `to_json` | file, con i controlli di formato e parametri |

**Chiave di recupero**: 256 bit, mostrati come 13 gruppi di 4 caratteri in base32 Crockford
(`0-9 A-Z` senza I, L, O, U), per esempio `7K3M-Q9TD-…`. I 52 caratteri portano 260 bit:
gli ultimi 4 sono un controllo (BLAKE3), così quasi ogni errore di battitura diventa «c'è un
errore di battitura» e non «password sbagliata». In lettura si accettano minuscole, spazi
o niente separatori; I e L valgono 1, O vale 0.

## Slot di uno spazio (`space.json`, campo `cifratura`)

```json
"cifratura": {
  "formato": 1,
  "alg": "xchacha20poly1305",
  "slot": [
    { "tipo": "portachiavi", "portachiavi": "<id del portachiavi>", "busta": { "n": "…", "c": "…" } },
    { "tipo": "password", "kdf": { … }, "busta": { … } },
    { "tipo": "utente", "utente": "<id della persona>", "kem": "…", "busta": { … } }
  ]
}
```

- **portachiavi**: la DEK cifrata con la MK, `aad(spazio, Some(id del portachiavi),
  "slot/portachiavi")`. Possono essercene più d'uno, per esempio un secondo portachiavi.
- **password** (facoltativo, uno solo): la DEK cifrata con Argon2id(password dello spazio),
  `aad(spazio, None, "slot/password")`.
- **utente**: la DEK in una busta per la persona (X-Wing), `aad(spazio, Some(persona),
  "slot/utente")`. Per togliere l'accesso si toglie lo slot **e** si fa una DEK nuova (fase
  10.8), perché la persona può aver conservato quella vecchia.
- Gli slot di tipi sconosciuti, con i loro campi, si conservano come sono quando si riscrive
  il file.
- **Slot doppi** (30 novembre 2026): `check()` rifiuta due slot per lo stesso portachiavi, per la
  stessa persona, o due password; le funzioni `open_*` provano tutti gli slot che
  corrispondono, non solo il primo (uno guasto messo davanti non nasconde quello vero).
- **Uno slot «utente» non dice chi l'ha scritto**: chiunque conosca la chiave pubblica della
  persona ne può fare uno, con una chiave qualunque. Nell'app vale solo se `space.json` è
  firmato dal proprietario, e negli spazi propri non vale mai (`docs/sincronizzazione.md`,
  «Chiavi firmate dal proprietario»).

| Funzione | Cosa fa |
|---|---|
| `SpaceSlots::create(space, &mk, keyring_id)` | DEK nuova e slot del portachiavi |
| `open_with_keyring(space, &mk, keyring_id)` | apre: `SpaceKey` |
| `add_keyring(space, &dek, &mk, keyring_id)` | aggiunge o sostituisce lo slot di un portachiavi |
| `set_password` / `remove_password` / `has_password` / `open_with_password` | password dello spazio |
| `add_user` / `remove_user` / `users` / `open_as_user` | spazio condiviso con una persona |
| `check()` | formato, algoritmo e parametri |

## Chiavi per oggetto e documenti condivisi

`SpaceKey::object_key(spazio, oggetto, generazione)` dà la chiave di un oggetto. Con quella
chiave si cifrano blocchi, le tre buste di `meta` (`meta/campi`, `meta/relazioni`,
`meta/figli`), commenti e proposte. Per condividere un documento, per ogni oggetto
`ObjectKey::seal_for(chiave pubblica, spazio, oggetto, generazione, persona)` produce una
busta legata a `aad(spazio, Some(oggetto), "chiave/<generazione>/<persona>")`. Una busta di
una generazione vecchia non apre i testi della nuova.

**Come si condivide davvero (fase 10.8b, 27 novembre).** Invece di una busta X-Wing per ogni
oggetto (1,1 kB l'una), una sola per persona: la **chiave della condivisione**
(`SpaceKey::share_key`), incapsulata con `ShareKey::seal_for` e legata a
`aad(spazio, None, "condivisione/<id>/<persona>")`. Le chiavi degli oggetti vanno in buste
piccole con quella (`ShareKey::wrap_object_key`, `aad(spazio, Some(oggetto),
"chiave/<generazione>")`). Un oggetto creato da chi ha ricevuto i documenti è cifrato con
`ShareKey::object_key` e lo dice nell'intestazione (`"cifrato": {"spazio", "generazione",
"condivisione"}`): chi ha la DEK ricalcola la chiave della condivisione e lo apre. Il file di
condivisione è in `docs/condivisione.md`.

## Firme (`firma.rs`, 21 novembre 2026)

- **Chiave di firma** di una persona: dalla chiave principale del portachiavi, con HKDF
  (`derive("", "scrivistorie 1 firma ml-dsa-65")` e `… firma ed25519"`): 32 byte di seme
  per ML-DSA-65 e 32 per Ed25519. Non si conserva nel portachiavi: ogni computer che lo apre
  la ricava uguale, e cambia con lui (portachiavi rifatto, o quello del server adottato).
- **Chiave pubblica**: Ed25519 (32 byte) ‖ ML-DSA-65 (1952) = 1984 byte, alg
  `ml-dsa-65+ed25519`. Impronta da confrontare a voce: BLAKE3 con il dominio
  `scrivistorie/impronta-firma/1`, 10 gruppi di 4 caratteri (come quella X-Wing).
- **Firma**: Ed25519 (64 byte) ‖ ML-DSA-65 (3309) = 3373 byte, sul messaggio
  `"scrivistorie 1 firma\0" ‖ contesto ‖ "\0" ‖ dati`. Vale solo se valgono tutte e due
  (ibrida: resta sicura finché ne tiene una).
- L'uso nella sincronizzazione è in `docs/sincronizzazione.md`, «Firme».

## Prove (`crates/cs-crypto/src/tests.rs`)

- **Vettori noti**:
  - XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha-03, A.3.1);
  - HKDF-SHA256 (RFC 5869, caso 1);
  - Argon2id (RFC 9106 §5.3);
  - BLAKE3 con chiave (vettore ufficiale).
- **Buste**:
  - spostate in un altro blocco, oggetto o spazio, o con un byte cambiato, non si aprono;
  - lo stesso vale per un'altra chiave o un nonce corto;
  - forma JSON, impronta, blob.
- **Sottochiavi**: indipendenti tra loro e per spazio. I nomi delle immagini sono stabili e
  diversi dall'impronta semplice.
- **Argon2id**: stessi parametri danno la stessa chiave, un sale nuovo una chiave diversa.
  I parametri indeboliti o eccessivi si rifiutano.
- **Chiave di recupero**:
  - andata e ritorno;
  - lettura tollerante;
  - errori di battitura trovati dal controllo.
- **Portachiavi**:
  - permessi 0600, la MK non compare nel file;
  - password giusta e sbagliata, recupero;
  - **cambio password senza toccare gli spazi**;
  - chiave di recupero nuova (la vecchia smette di valere);
  - buste legate all'id, formato e parametri controllati.
- **Slot**:
  - copiati in un altro spazio non si aprono;
  - un secondo portachiavi;
  - password dello spazio;
  - slot sconosciuti conservati.
- **X-Wing**: il vettore della bozza 11, confrontato byte per byte (chiave pubblica, testo
  incapsulato, segreto).
- **Buste per una persona**:
  - un'altra persona non le apre;
  - non si aprono in un altro posto né con un byte cambiato nel testo incapsulato o nella
    busta;
  - forma JSON e impronta.
- **Coppia nel portachiavi**:
  - si riapre anche con la chiave di recupero;
  - il seme non compare nel file;
  - una chiave pubblica sostituita nel file viene scoperta.
- **Chiavi per oggetto**:
  - diverse per oggetto, spazio e generazione;
  - un documento condiviso si apre solo con la sua busta (oggetto, generazione e persona
    giusti);
  - la generazione nuova esclude chi aveva la vecchia.
- **Spazio condiviso**: lo slot di una persona non lo apre un'altra, né in un altro spazio.

Nelle prove Argon2id usa 1 MiB, perché siano rapide. I parametri veri si misurano con la
prova `misura_argon2_vero`, che è ignorata di default.

## Decisioni della 10.5 (prese)

- **Granularità di `meta`**: tre buste (`campi` con titolo e tipo, `relazioni`, `figli`);
  dati associati `aad(spazio, Some(oggetto), "meta/campi")`, `"meta/relazioni"`,
  `"meta/figli"`. L'AAD di `campi` include anche un'impronta dell'ordine dei blocchi, così
  nessuno può riordinarli senza che ce ne si accorga.
- **Portachiavi**: nella cartella di configurazione dell'app (`portachiavi.json`), non in una
  cartella di lavoro: è dell'utente e apre gli spazi di tutte le sue cartelle. Nasce al primo
  spazio cifrato (alternativa A).
- **Cache**: istantanea cifrata (`cache.cifrata` nella cartella dello spazio) con
  `SpaceKeys::indice` e `aad(spazio, None, "indice/<versione della cache>")`. Misurata su
  5000 oggetti e 900 000 parole: ricostruire da zero 1,6 s, dall'istantanea 0,1 s
  (istantanea di 15 MB).

## Spazi cifrati nell'app (fase 10.5)

Fatta il 15 novembre 2026. Tre strati, ciascuno con un compito solo.

### Store (`crates/cs-store/src/sigillo.rs`)

Lo store cifra quando scrive e decifra quando legge, per gli spazi cifrati **aperti**;
`cs-core` e `cs-index` vedono oggetti in chiaro come sempre. Uno spazio bloccato risponde
`StoreError::Locked`.

```text
objects/<id>.json   {"cifrato": {"spazio", "generazione", "condivisione"?}, "format", "id",
                     "meta": {"campi", "relazioni", "figli"}, "body": [{"id", "n", "c"}, …]}
media/<nome>        "SCM1" · spazio d'origine (16 byte) · blob cifrato (SCB1 …)
history/<id>/       revisions.jsonl e blocks.jsonl: una busta per riga (chiave `testo`)
space.json          nome e istruzioni dell'AI in buste ("cifratura": {slot…, "nome", "ai"})
cache.cifrata       istantanea della cache dello spazio (blob SCB1, chiave `indice`)
```

- Ogni blocco ha la sua busta, con l'id del blocco nei dati associati; le buste si
  **riusano** finché la parte non cambia (un salvataggio non riscrive ogni byte del file, e
  la sincronizzazione non vede conflitti finti).
- Ogni file ricorda lo **spazio d'origine** (quello delle chiavi): un oggetto spostato nel
  cestino resta cifrato con le chiavi del suo spazio e torna a casa così com'è.
- In una cartella cifrata un file in chiaro si rifiuta (`StoreError::Sealed`): nessuno può
  infilare un oggetto senza la chiave.
- Il nome dello spazio bloccato si mostra come «Spazio cifrato»; la nota «da …» degli
  elementi nel cestino non porta il nome vero.
- **Nomi delle immagini**: sul computer sono l'impronta del contenuto in chiaro (chi legge
  il disco vede che due spazi hanno la stessa immagine). Verso il server viaggiano con un nome
  con chiave e la busta del nome vero (fase 10.7, `docs/sincronizzazione.md`).

### Cache (`crates/cs-index`)

`cache.db` resta per gli spazi in chiaro; ogni spazio cifrato aperto ha la sua cache SQLite
**in memoria** (`Index::attach_sealed`), che si salva cifrata come istantanea
(`sealed_snapshot`) e si butta al blocco (`detach_sealed`). Le ricerche uniscono i risultati
delle connessioni. Cifrando uno spazio esistente, `scrub()` toglie le sue righe da `cache.db`
(`secure_delete` acceso, FTS `optimize`, `VACUUM`), così nel file non restano parole vecchie.

### Nucleo (`crates/cs-core/src/cifratura.rs`)

Il nucleo non vede password né portachiavi: riceve la chiave principale già aperta.

| Funzione | Cosa fa |
|---|---|
| `unlock_space(actor, spazio, mk, portachiavi)` | apre con lo slot del portachiavi; cache dall'istantanea, poi solo i file cambiati |
| `unlock_space_with_password` | apre con la password dello spazio (slot «password») |
| `adopt_space` | mette uno spazio aperto nel portachiavi (slot in più) |
| `lock_space`, `lock_all` | istantanea cifrata, cache buttata, chiavi azzerate; evento `SpaceLocked` |
| `create_encrypted_space` | spazio nuovo già cifrato |
| `encrypt_space` | cifra uno spazio esistente: oggetti, cronologia, immagini, ciò che ha nel cestino; pulisce `cache.db` |
| `decrypt_space` | il contrario (solo il proprietario) |
| `set_space_password` | aggiunge, cambia o toglie la password dello spazio |

### App (`crates/cs-web/src/cifratura.rs`, `web/src/cifratura.js`)

Solo nell'app: il server non le ha (dal 3 dicembre 2026 non ha spazi).

| API | |
|---|---|
| `GET /api/portachiavi` | `{esiste, aperto, min_password}` |
| `POST /api/portachiavi` | crea (password due volte, almeno 10 caratteri); risponde con la chiave di recupero, mostrata una volta sola |
| `POST /api/portachiavi/apri` | apre con la password |
| `POST /api/portachiavi/recupera` | apre con la chiave di recupero e mette una password nuova |
| `POST /api/portachiavi/password`, `/nuovo-recupero` | cambia la password; nuova chiave di recupero |
| `POST /api/portachiavi/blocca` | blocca tutti gli spazi e dimentica la chiave principale |
| `POST /api/spaces/{id}/apri` | apre con il portachiavi; con `{"password"}` apre con la password dello spazio (409 `space_password` se lo spazio non è nel portachiavi) e lo aggiunge al portachiavi |
| `POST /api/spaces/{id}/blocca`, `/cifra`, `/decifra`, `/password` | |
| `POST /api/spaces` con `"cifrato": true` | spazio nuovo cifrato (423 `keyring_locked` se il portachiavi è chiuso) |

- **Blocco automatico**: dopo 10 minuti senza usare uno spazio cifrato si blocca; ogni 10
  minuti si salva l'istantanea della cache; quando non resta nessuno spazio aperto la chiave
  principale si dimentica (serve di nuovo la password). Alla chiusura dell'app si blocca tutto.
- Una richiesta su uno spazio bloccato risponde **423** `locked` con lo spazio in
  `details[0]`; il browser propone di aprirlo.
- Mentre uno spazio cifrato è aperto le risposte hanno `Cache-Control: no-store`; i titoli
  delle schede degli spazi cifrati non si salvano nel `localStorage`.
- **L'AI negli spazi cifrati** (18 novembre; prima era spenta):
  - **Consenso.** L'AI lavora in uno spazio cifrato solo se chi la usa acconsente: la prima
    richiesta risponde 409 `ai_cifrato` e l'app spiega che il testo letto va al servizio o al
    programma scelto (in chiaro a un servizio online; un agente come Claude Code o Codex può
    tenerne copia nelle sue cartelle; un modello locale non lo manda fuori). Il consenso sta
    su questo computer (`<cartella>/ai/consensi-cifrati.json`, `GET`/`PUT
    /api/spaces/{id}/ai/consenso`), non nello spazio e non sul server; si toglie dal menu ⋮
    dello spazio, «L'AI in questo spazio…». Senza consenso gli strumenti dell'AI non leggono
    lo spazio nemmeno da un dialogo di un altro spazio.
  - **Dialoghi cifrati.** Ogni riga di un dialogo di uno spazio cifrato è una busta
    (`{"seq":…,"busta":"…"}`; chiave derivata da quella dello spazio e dal dialogo, AAD con
    spazio, dialogo e numero della riga, che si ricontrolla aperta la busta). Il file resta
    «solo in coda». Con lo spazio bloccato i dialoghi non si leggono (423) e escono dalla
    memoria, le risposte in corso si fermano; si rileggono all'apertura.
  - **Cambi di cifratura.** Cifrando uno spazio i dialoghi che c'erano si chiudono in buste;
    togliendo la cifratura tornano in chiaro; con una chiave nuova (si è tolto l'accesso a
    qualcuno, o la chiave nuova arriva da un altro computer) si ricifrano.
  - Il registro dei consumi (`ai/registro/`) non ha testo: motore, modello, token, costo.
  - Prove: `cs-ai` (`dialoghi_cifrati_negli_spazi_cifrati`), `cs-web`
    (`l_ai_negli_spazi_cifrati`), e2e `ai-cifrato.cjs`.

Interfaccia: casella «Cifrato» in «Nuovo spazio» (pagina iniziale e dialogo); 🔒/🔓 accanto
al nome nel pannello; clic su uno spazio bloccato per aprirlo; nel menu ⋮ dello spazio «Cifra
lo spazio…», «Blocca lo spazio», «Password dello spazio…», «Togli la cifratura…», «Apri lo
spazio…»; nel menu «Scrivistorie» «Portachiavi…» e «Blocca gli spazi cifrati». Quando uno
spazio si blocca, le sue schede si chiudono.

### Prove

- `crates/cs-store` (`sigillo`): formato, riuso delle buste, ordine dei blocchi, cestino,
  file in chiaro rifiutati, immagini, cronologia.
- `crates/cs-index`: `cache_degli_spazi_cifrati_in_memoria`; `misura_cache_cifrata`
  (ignorata, misura A e B).
- `crates/cs-core`: `spazio_cifrato_dal_nucleo`, `cifrare_e_decifrare_uno_spazio_esistente`.
- `crates/cs-web/tests/cifratura.rs`: API, risposte «bloccato», nessun testo in chiaro su
  disco; `spazio_da_un_altro_computer_con_la_sua_password`.
- `web/e2e/cifratura.cjs`: nel browser, dal portachiavi alla decifratura, con la ricerca di
  testo, titolo e nome dello spazio in tutti i file della cartella dei dati.

### Tag ed esportazione in chiaro (16 novembre)

- I **tag personali** degli elementi degli spazi cifrati stanno in una busta per spazio dentro
  `tag/<utente>.json` (vedi `docs/categorie.md`). Prima stavano in chiaro: un nome di tag
  rivelava il contenuto.
- Il **pacchetto Scrivistorie** (`docs/esportazione.md`) esporta in chiaro un elemento o uno
  spazio intero, per portarlo in uno spazio non cifrato. Per uno spazio intero l'interfaccia
  chiede conferma.

### Irrobustimento (30 novembre 2026)

Dalla revisione di sicurezza (passo 6 del piano, `reports/Piano correzioni sicurezza cs-crypto.md`):

- **Memoria azzerata** (M3): `chacha20poly1305`, `argon2` e `sha2` con la funzionalità
  `zeroize` (lo stato del cifrario, i blocchi di Argon2id); in `Key::derive_info` il buffer
  si azzera; il seme della coppia X-Wing aperto in `user_keys` è in `Zeroizing`. Nell'app
  password e chiave di recupero delle richieste e risposte del portachiavi sono in
  `Zeroizing<String>` (B4), e le risposte di `/api/portachiavi…` hanno sempre
  `Cache-Control: no-store`.
- **Confronti a tempo costante** (B2): `Key` (quindi anche `MasterKey`, `SpaceKey`,
  `ShareKey`, `ObjectKey`) e `RecoveryKey` si confrontano con `subtle`.
- **File dei segreti** (B3): `cs_crypto::write_secret` (temporaneo dal nome nuovo creato con
  `create_new` e i permessi 0600, `sync`, rinomina, `sync` della cartella) per il portachiavi,
  la chiave di sincronizzazione degli spazi in chiaro, la chiave del collegamento e il seme
  della chiave di firma. Prima alcuni si scrivevano con i permessi predefiniti e poi si
  restringevano.
- **Chiave pubblica** (B1): `PublicKey` si controlla già quando si legge dal JSON.
- **Password in NFC** (B5): la password del portachiavi e quella di uno spazio si
  normalizzano in NFC prima di Argon2id («è» composta o scomposta danno la stessa chiave);
  aprendo si prova anche la forma com'era scritta, così le password di prima valgono ancora.
  La lunghezza minima è `cs_crypto::MIN_PASSWORD` (10), che il crate **non impone** (le prove
  usano password corte): la controlla l'app.
- **Panic voluti** (B6): senza byte casuali dal sistema l'app si ferma (`random`), perché
  continuare con byte prevedibili sarebbe peggio; `aad` rifiuta una parte lunga più di 4 GiB
  invece di troncarne la lunghezza.
- **Cambiare la password non basta contro un portachiavi copiato** (B7): la password nuova
  cifra la stessa chiave principale, e una copia vecchia del file si apre ancora con la
  password vecchia (o con la chiave di recupero vecchia). Se si teme che il portachiavi sia
  stato copiato insieme alla password, serve un portachiavi nuovo e ricifrare gli spazi
  («Togli la cifratura…» e «Cifra lo spazio…»). Una rotazione della chiave principale è
  rimandata.

Prova: `crates/cs-crypto/src/tests.rs`, `irrobustimento`.

### Cestino, immagini e conversioni interrotte (3 dicembre 2026)

Da `reports/Correzioni revisione sicurezza EN.md`:

- **Eliminare uno spazio cifrato** toglie `space.json`, che era l'unica copia degli slot: il
  ripristino ricreava lo spazio in chiaro (e riscriveva in chiaro ciò che tornava), e dopo un
  riavvio il suo cestino non si apriva più. Ora le voci del cestino di quello spazio tengono il
  suo blocco `cifratura` (`TrashEntry::cifratura`, chiuso com'era in `space.json`). Ripristinando,
  lo spazio rinasce cifrato, con le stesse chiavi e lo stesso nome; se le chiavi non sono in
  memoria torna **chiuso** e il ripristino risponde «spazio chiuso»: lo si apre con il
  portachiavi (o la sua password) e si ripristina di nuovo.
- **Immagini nel cestino e copie ridotte**: cifrare, decifrare e cambiare chiave riscrivono
  anche le immagini che gli oggetti dello spazio hanno nel cestino (prima restavano in chiaro,
  o con la chiave vecchia e poi non si ripristinavano); cifrando, le copie ridotte di quelle
  immagini in `cache-immagini/` si tolgono (servendo si rifanno, senza copie sul disco).
- **Decifrare interrotto**: gli slot si tolgono da `space.json` solo quando tutti i file sono
  riscritti in chiaro. Durante la conversione lo spazio è «in chiaro» solo in memoria
  (`Store::begin_decrypt`/`end_decrypt`), così uno spazio rimasto a metà (file cifrati e in
  chiaro) si riapre e «Togli la cifratura…» lo finisce. Cifrare scriveva già gli slot per
  primi: un'interruzione lascia file in chiaro che lo spazio cifrato rifiuta, senza perderli;
  si recupera togliendo la cifratura e cifrando di nuovo.

Prove: `crates/cs-core/src/tests.rs`, `spazio_cifrato_eliminato_si_ripristina_cifrato`,
`cifrando_le_immagini_del_cestino_e_le_copie_ridotte_non_restano_in_chiaro`,
`decifrare_interrotto_a_meta_si_riprende`, `decifrare_toglie_gli_slot_solo_alla_fine`.

### Cosa non protegge

Mentre uno spazio è aperto, testo e cache stanno in memoria in chiaro e il sistema può
scriverli nello swap; chi vuole di più cifra il disco. Le esportazioni (Markdown, Word, PDF)
sono in chiaro, come chiede chi esporta. Le dimensioni dei file e il numero degli oggetti si
vedono.
