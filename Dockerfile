# Immagine di `scrivistorie-server` (il server per più persone e per la sincronizzazione).
#
# Si costruisce dalla radice del repository:
#
#     docker build -t scrivistorie .
#
# Cosa entra nel contesto lo decide `.dockerignore` (un elenco di ciò che entra, non di ciò
# che resta fuori). La pubblicazione automatica è in `ci/deploy.sh` e `.gitlab-ci.yml`; il
# compose di esempio e il file di configurazione in `deploy/`.

# Niente BuildKit (`RUN --mount=type=cache`): il Docker del nodo, come quello di sviluppo,
# può avere solo il costruttore classico. La cache delle dipendenze si ottiene con i soli
# manifest, come per contastorie (stadio 1), e funziona con tutti e due i costruttori.
#
# `rust-version` del workspace è 1.92 (lo chiedono typst e tauri): la 1.97 è quella già sul
# nodo per contastorie, e l'immagine serve a tutti e due.

# --- STAGE 1: I soli manifest -------------------------------------------------
#
# Dei crate restano i `Cargo.toml`, con sorgenti vuoti al posto del codice: cargo ha tutto
# ciò che serve per compilare le dipendenze (typst, axum, rusqlite…), che sono la parte
# lunga. Lo stadio 2 copia da qui con `COPY --from`, che la cache di Docker riconosce dal
# contenuto: finché manifest e `Cargo.lock` non cambiano, le dipendenze non si ricompilano,
# qualunque cosa cambi nel codice. Un crate nuovo arriva da solo, senza toccare questo file.
FROM rust:1.97-slim-trixie AS manifesti

WORKDIR /app
COPY crates ./crates
# Ogni crate con una libreria e un binario vuoti (quelli che non li hanno non danno
# fastidio); più i binari dichiarati altrove (`cs-ai`).
RUN find crates -type f ! -name Cargo.toml -delete \
    && find crates -mindepth 1 -type d -empty -delete \
    && for d in crates/*/; do \
         mkdir -p "$d/src/bin" \
         && : > "$d/src/lib.rs" \
         && echo 'fn main() {}' > "$d/src/main.rs"; \
       done \
    && echo 'fn main() {}' > crates/cs-ai/src/bin/agente_finto.rs

# --- STAGE 2: Builder ---------------------------------------------------------
FROM rust:1.97-slim-trixie AS builder

WORKDIR /app

# Niente dipendenze di sistema: la catena TLS è rustls con ring (niente OpenSSL né cmake),
# SQLite è compilato dentro rusqlite; basta il compilatore C che l'immagine ha già.

# Le dipendenze, dai soli manifest. Tutto il workspace e non solo cs-server: cargo legge i
# manifest di ogni membro (anche quello di cs-app, che non si compila).
COPY Cargo.toml Cargo.lock ./
COPY --from=manifesti /app/crates ./crates
RUN cargo build --release --locked -p cs-server \
    && rm -rf crates

# Il codice vero.
COPY crates ./crates
# Incorporati nel binario: i testi dell'interfaccia (cs-i18n) e il frontend già compilato
# (cs-web/src/assets.rs). `web/dist/` sta nel repository: qui non serve Node.
COPY locales ./locales
COPY web/dist ./web/dist
COPY web/logo.svg ./web/logo.svg

# `touch`: cargo decide se ricompilare un crate del workspace dalle date dei file, e `COPY`
# tiene quelle del repository, che possono essere più vecchie dei sorgenti vuoti compilati
# sopra. Senza, cargo terrebbe per buoni i crate vuoti e il binario non conterrebbe niente.
RUN find crates -name '*.rs' -exec touch {} + \
    && cargo build --release --locked -p cs-server \
    && install -D target/release/scrivistorie-server /out/scrivistorie-server

# La cartella dei dati, creata qui perché nell'immagine finale (distroless) non c'è né shell
# né `mkdir`; intestata all'utente del container con il `COPY --chown` più sotto.
RUN mkdir -p /out/data

# --- STAGE 3: Runtime ---------------------------------------------------------
#
# distroless/cc per glibc e i certificati di sistema (le mail in uscita, il captcha). Il tag
# `:nonroot` fa girare il processo come uid 65532: un'evasione dal processo non si trova
# root nel container, né sui bind mount scrivibili.
FROM gcr.io/distroless/cc-debian13:nonroot AS runtime

WORKDIR /app

# Il binario resta di root, in sola lettura per il processo: non può riscrivere se stesso.
COPY --from=builder /out/scrivistorie-server /app/scrivistorie-server

# Account, spazi, buste della sincronizzazione, pagine dei termini, dizionari: tutto sotto
# una cartella sola, l'unica su cui il processo scrive.
#
# Va montata come volume, o si perde tutto a ogni aggiornamento dell'immagine:
#   docker run -v scrivistorie-dati:/data ...
# Un volume nominato eredita proprietario e permessi da qui al primo avvio; un bind mount
# no, e va intestato a mano una volta:
#   chown -R 65532:65532 /var/lib/scrivistorie
COPY --from=builder --chown=65532:65532 /out/data /data
VOLUME ["/data"]

# Le opzioni di base dall'ambiente (vedi `crates/cs-server/src/main.rs`): valgono anche per
# i comandi lanciati con `docker exec`, che così non hanno bisogno di `--data`.
#
# `SCRIVISTORIE_URL` non ha un valore qui: è l'indirizzo pubblico (https://…), va dato dal
# compose o nel file di configurazione. Senza, il link del primo invito parla di 0.0.0.0.
#
# Il file di configurazione (iscrizioni, mail, captcha, limiti) si monta in
# /etc/scrivistorie/server.toml, il posto dove il server lo cerca da solo: vedi
# `deploy/server.toml.example`.
#
# In ascolto su tutte le interfacce *del container*: davanti ci va un proxy HTTPS (Traefik)
# sulla stessa rete, e la porta non si pubblica sul nodo. Il server lo ricorda nei log.
ENV RUST_LOG=info \
    SCRIVISTORIE_DATA=/data \
    SCRIVISTORIE_BIND=0.0.0.0:4321

# Deve combaciare con SCRIVISTORIE_BIND: è solo un'annotazione, ma i proxy che scoprono la
# porta da soli la leggono da qui.
EXPOSE 4321

# ENTRYPOINT e non CMD: gli argomenti di `docker run` vanno al server, quindi
#   docker run --rm -v scrivistorie-dati:/data scrivistorie utenti elenco
# funziona, e `docker exec <container> /app/scrivistorie-server utenti invito --admin`
# (distroless non ha shell, ma un binario si esegue lo stesso).
ENTRYPOINT ["/app/scrivistorie-server"]
