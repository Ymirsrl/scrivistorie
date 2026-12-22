#!/bin/sh
# Costruisce l'AppImage di Scrivistorie (la finestra, cs-app) in una cartella target sua,
# senza toccare target/release/ di `cargo build --release -p cs-app`. Vedi docs/app.md.
#
#   crates/cs-app/pacchetti/appimage/build.sh          # nel container Ubuntu 22.04 (Docker o Podman)
#   crates/cs-app/pacchetti/appimage/build.sh --qui    # su questo sistema (glibc di qui)
#
# Il risultato: target/appimage/Scrivistorie-<versione>-x86_64.AppImage.
# - Nel container la compilazione sta in target/appimage/ubuntu-22.04/ e il registro di Cargo
#   e gli strumenti scaricati da Tauri in volumi (scrivistorie-appimage-*): il secondo giro
#   ricompila solo ciò che è cambiato.
# - Con --qui sta in target/appimage/qui/: l'AppImage parte solo su sistemi con una glibc
#   uguale o più nuova di questo.
set -eu
QUI=$(cd "$(dirname "$0")" && pwd)
RADICE=$(cd "$QUI/../../../.." && pwd)
IMMAGINE=scrivistorie-appimage:ubuntu-22.04
USCITA="$RADICE/target/appimage"

versione() {
    sed -n 's/^version = "\(.*\)"/\1/p' "$RADICE/Cargo.toml" | head -n 1
}

# Compila e impacchetta: gira nel container o qui, con CARGO_TARGET_DIR già scelto.
impacchetta() {
    cd "$RADICE/crates/cs-app"
    # --locked: le dipendenze di Cargo.lock, senza aggiornarlo.
    cargo tauri build --bundles appimage -- --locked
    mkdir -p "$USCITA"
    file=$(ls -t "$CARGO_TARGET_DIR"/release/bundle/appimage/*.AppImage | head -n 1)
    dest="$USCITA/Scrivistorie-$(versione)-$(uname -m).AppImage"
    cp "$file" "$dest"
    chmod +x "$dest"
    echo "AppImage: target/appimage/$(basename "$dest")"
}

case "${1:-}" in
    --dentro)
        # Il giro nel container (lo lancia questo stesso script).
        export CARGO_TARGET_DIR="$USCITA/ubuntu-22.04"
        impacchetta
        ;;
    --qui)
        command -v cargo-tauri >/dev/null || {
            echo "manca tauri-cli: cargo install tauri-cli --version '^2' --locked" >&2
            exit 1
        }
        export CARGO_TARGET_DIR="$USCITA/qui"
        impacchetta
        ;;
    "")
        if command -v podman >/dev/null; then
            MOTORE=podman
            UTENTE="--userns=keep-id"
        elif command -v docker >/dev/null; then
            MOTORE=docker
            UTENTE="--user $(id -u):$(id -g)"
        else
            echo "serve Docker o Podman (oppure: $0 --qui)" >&2
            exit 1
        fi
        $MOTORE build -t "$IMMAGINE" "$QUI"
        # Utente di chi lancia lo script: i file in target/ restano suoi. HOME in un volume
        # (gli strumenti che Tauri scarica la prima volta: linuxdeploy e i suoi plugin).
        # shellcheck disable=SC2086
        $MOTORE run --rm $UTENTE \
            -v "$RADICE":/sorgenti \
            -v scrivistorie-appimage-cargo:/cargo \
            -v scrivistorie-appimage-home:/casa \
            -e CARGO_HOME=/cargo -e HOME=/casa \
            -e PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
            -w /sorgenti \
            "$IMMAGINE" sh crates/cs-app/pacchetti/appimage/build.sh --dentro
        ;;
    *)
        sed -n '2,15p' "$0"
        exit 1
        ;;
esac
