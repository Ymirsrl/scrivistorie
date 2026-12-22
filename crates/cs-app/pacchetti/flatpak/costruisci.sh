#!/bin/sh
# Costruisce il flatpak di Scrivistorie (la finestra, cs-app) da sorgente. Vedi docs/app.md,
# «Flatpak».
#
#   crates/cs-app/pacchetti/flatpak/costruisci.sh            # costruisce e fa il file .flatpak
#   crates/cs-app/pacchetti/flatpak/costruisci.sh --installa # in più lo installa per l'utente
#
# Serve: flatpak, e da Flathub (per l'utente) org.flatpak.Builder, org.gnome.Sdk//51,
# org.freedesktop.Sdk.Extension.rust-stable//26.08; per cargo-sources.json, uv.
#
# Il risultato: target/flatpak/Scrivistorie-<versione>-<arch>.flatpak, da installare con
#   flatpak install --user target/flatpak/Scrivistorie-….flatpak
# La compilazione sta in target/flatpak/ (cartella di build, repository, cache di
# flatpak-builder): il secondo giro ricompila solo ciò che è cambiato.
set -eu
QUI=$(cd "$(dirname "$0")" && pwd)
RADICE=$(cd "$QUI/../../../.." && pwd)
ID=eu.scrivistorie.Scrivistorie
USCITA="$RADICE/target/flatpak"
# Il generatore delle dipendenze Cargo di flatpak-builder-tools, a una versione fissa.
GENERATORE_COMMIT=9d86d336a39b9af38b86f114b6ce5820fe260f91
GENERATORE_URL="https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$GENERATORE_COMMIT/cargo/flatpak-cargo-generator.py"

versione() {
    sed -n 's/^version = "\(.*\)"/\1/p' "$RADICE/Cargo.toml" | head -n 1
}

for p in flatpak uv; do
    command -v "$p" >/dev/null || { echo "manca $p" >&2; exit 1; }
done
flatpak info --user org.flatpak.Builder >/dev/null 2>&1 || flatpak info org.flatpak.Builder >/dev/null 2>&1 || {
    echo "manca flatpak-builder: flatpak install --user flathub org.flatpak.Builder org.gnome.Sdk//51 org.freedesktop.Sdk.Extension.rust-stable//26.08" >&2
    exit 1
}
mkdir -p "$USCITA/strumenti"

# 1. Le dipendenze di Cargo.lock come sorgenti di flatpak-builder (rifatte solo se Cargo.lock
#    è più nuovo).
SORGENTI="$QUI/cargo-sources.json"
if [ ! -f "$SORGENTI" ] || [ "$RADICE/Cargo.lock" -nt "$SORGENTI" ]; then
    GEN="$USCITA/strumenti/flatpak-cargo-generator.py"
    [ -f "$GEN" ] || curl -fsSL -o "$GEN" "$GENERATORE_URL"
    uv run --quiet --no-project --with aiohttp --with tomlkit python -I "$GEN" "$RADICE/Cargo.lock" -o "$SORGENTI"
fi

# 2. La compilazione, in un repository locale.
cd "$USCITA"
# FLATPAK_USER_DIR: flatpak-builder chiede al sistema i runtime installati con la variabile
# XDG_DATA_HOME della sua sandbox, e non troverebbe quelli installati per l'utente.
flatpak run --env=FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-$HOME/.local/share/flatpak}" \
    --command=flatpak-builder org.flatpak.Builder \
    --force-clean --disable-rofiles-fuse \
    --state-dir="$USCITA/stato" --repo="$USCITA/repo" \
    "$USCITA/build" "$QUI/$ID.yml"

# 3. Il file da distribuire.
FILE="$USCITA/Scrivistorie-$(versione)-$(uname -m).flatpak"
flatpak build-bundle --runtime-repo=https://flathub.org/repo/flathub.flatpakrepo "$USCITA/repo" "$FILE" "$ID"
echo "Flatpak: target/flatpak/$(basename "$FILE")"

if [ "${1:-}" = "--installa" ]; then
    flatpak install --user -y --noninteractive --reinstall "$FILE"
    echo "Installato: flatpak run $ID"
fi
