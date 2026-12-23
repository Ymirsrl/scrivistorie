#!/bin/sh
# Costruisce l'APK di Scrivistorie per il telefono (arm64), piccolo: codice ottimizzato e senza
# simboli. Vedi docs/mobile.md, «APK piccolo».
#
#   crates/cs-app/pacchetti/android/costruisci.sh            # target/android/Scrivistorie-<versione>-arm64.apk
#   crates/cs-app/pacchetti/android/costruisci.sh --installa # in più lo installa sul telefono collegato
#
# Serve l'ambiente Android (JAVA_HOME, ANDROID_HOME, NDK_HOME): se manca si legge ~/Android/env.sh.
# La firma è quella di debug di questo computer: va bene per il proprio telefono, non per
# distribuire l'app.
set -eu
RADICE=$(cd "$(dirname "$0")/../../../.." && pwd)
if [ -z "${JAVA_HOME:-}" ] && [ -f "$HOME/Android/env.sh" ]; then . "$HOME/Android/env.sh"; fi
: "${JAVA_HOME:?manca: vedi docs/mobile.md}" "${ANDROID_HOME:?manca: vedi docs/mobile.md}" "${NDK_HOME:?manca: vedi docs/mobile.md}"
CHIAVE="$HOME/.android/debug.keystore"
[ -f "$CHIAVE" ] || { echo "manca $CHIAVE: la crea la prima compilazione con --debug" >&2; exit 1; }
STRUMENTI=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -n 1)
VERSIONE=$(sed -n 's/^version = "\(.*\)"/\1/p' "$RADICE/Cargo.toml" | head -n 1)
FILE="$RADICE/target/android/Scrivistorie-$VERSIONE-arm64.apk"

cd "$RADICE/crates/cs-app"
CARGO_PROFILE_RELEASE_STRIP=symbols cargo tauri android build --target aarch64 --apk
mkdir -p "$RADICE/target/android"
"$STRUMENTI/zipalign" -f -P 16 4 gen/android/app/build/outputs/apk/universal/release/app-universal-release-unsigned.apk "$FILE.tmp"
"$STRUMENTI/apksigner" sign --ks "$CHIAVE" --ks-pass pass:android --key-pass pass:android --out "$FILE" "$FILE.tmp"
rm -f "$FILE.tmp"
echo "APK: $FILE ($(du -h "$FILE" | cut -f1))"

if [ "${1:-}" = "--installa" ]; then
    "$ANDROID_HOME/platform-tools/adb" install -r "$FILE"
fi
