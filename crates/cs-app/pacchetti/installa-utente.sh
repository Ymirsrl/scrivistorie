#!/bin/sh
# Installa Scrivistorie (la finestra, compilata da sorgente) nel menu delle applicazioni
# dell'utente, senza pacchetti né permessi di amministratore: voce nel menu, icona e tipo
# «pacchetto Scrivistorie» (doppio clic su *.scst). Vedi docs/app.md.
#
#   crates/cs-app/pacchetti/installa-utente.sh                 # usa target/release/scrivistorie-app
#   crates/cs-app/pacchetti/installa-utente.sh /percorso/scrivistorie-app
#   crates/cs-app/pacchetti/installa-utente.sh --rimuovi
set -e
QUI=$(cd "$(dirname "$0")" && pwd)
RADICE=$(cd "$QUI/../../.." && pwd)
DATI=${XDG_DATA_HOME:-$HOME/.local/share}
DESKTOP="$DATI/applications/scrivistorie.desktop"
MIME="$DATI/mime/packages/scrivistorie.xml"

aggiorna() {
  command -v update-mime-database >/dev/null 2>&1 && update-mime-database "$DATI/mime" || true
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$DATI/applications" || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$DATI/icons/hicolor" 2>/dev/null || true
}

if [ "$1" = "--rimuovi" ]; then
  rm -f "$DESKTOP" "$MIME"
  for d in 32x32 128x128 256x256 1024x1024; do rm -f "$DATI/icons/hicolor/$d/apps/scrivistorie-app.png"; done
  aggiorna
  echo "Scrivistorie tolto dal menu delle applicazioni."
  exit 0
fi

BIN=${1:-$RADICE/target/release/scrivistorie-app}
if [ ! -x "$BIN" ]; then
  echo "Non trovo l'eseguibile $BIN: compila prima con «cargo build -p cs-app --release»," >&2
  echo "oppure dammi il percorso: $0 /percorso/scrivistorie-app" >&2
  exit 1
fi
BIN=$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")

mkdir -p "$DATI/applications" "$DATI/mime/packages"
cp "$QUI/scrivistorie-mime.xml" "$MIME"
for pair in "32x32:32x32.png" "128x128:128x128.png" "256x256:128x128@2x.png" "1024x1024:icon.png"; do
  d=${pair%%:*}; f=${pair#*:}
  mkdir -p "$DATI/icons/hicolor/$d/apps"
  cp "$QUI/../icons/$f" "$DATI/icons/hicolor/$d/apps/scrivistorie-app.png"
done
cat > "$DESKTOP" <<FINE
[Desktop Entry]
Categories=Office;
Comment=App di scrittura
Exec="$BIN" %F
StartupWMClass=scrivistorie-app
Icon=scrivistorie-app
Name=Scrivistorie
Terminal=false
Type=Application
MimeType=application/x-scrivistorie-pacchetto;
FINE
aggiorna
echo "Scrivistorie è nel menu delle applicazioni ($BIN)."
echo "Per toglierlo: $0 --rimuovi"
