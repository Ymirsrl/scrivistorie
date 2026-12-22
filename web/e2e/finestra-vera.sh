#!/bin/bash
# Prova della finestra vera (`scrivistorie-app`, docs/app.md) su Linux, sotto un display
# virtuale: Xvfb con openbox, comandata con xdotool, wmctrl e curl.
#
#   bash web/e2e/finestra-vera.sh <cartella-temporanea> target/debug/scrivistorie-app
#
# Serve: xvfb-run, dbus-run-session, openbox, xdotool, wmctrl, curl, import (ImageMagick).
# Controlla: un pacchetto (.scst) dato all'avvio va in coda; un secondo avvio con un altro
# pacchetto (con l'estensione di prima, .scrivistorie.json) esce e passa il file alla prima
# istanza; «Salva» apre il dialogo del sistema su Scaricati e
# scrive il file; «Scegli una cartella» annullato; la X della finestra salva e spegne in fretta;
# la posizione della finestra si ricorda.
set -u
SP=${1:?cartella temporanea}; BIN=$(realpath "${2:?eseguibile}")
if [ -z "${FINESTRA_VERA_DENTRO:-}" ]; then
  export FINESTRA_VERA_DENTRO=1
  mkdir -p "$SP"
  # I messaggi del display virtuale e del D-Bus di prova vanno in un file.
  exec xvfb-run -a -s "-screen 0 1400x900x24" dbus-run-session -- bash "$0" "$SP" "$BIN" 2>"$SP/finestra-vera-stderr.txt"
fi
ROOT="$SP/finestra-vera"; rm -rf "$ROOT"; mkdir -p "$ROOT/home/Scaricati"
export HOME="$ROOT/home" XDG_CONFIG_HOME="$ROOT/home/.config" XDG_DATA_HOME="$ROOT/home/.local/share"
FALLITE=0
ok() { echo "• $*"; }
ko() { echo "✗ $*"; FALLITE=1; }
shot() { import -window root "$ROOT/$1.png" 2>/dev/null; }

openbox >/dev/null 2>&1 &
sleep 1
echo '{"formato":"scrivistorie-pacchetto","versione":1,"oggetti":[]}' > "$ROOT/Primo.scst"
echo '{"formato":"scrivistorie-pacchetto","versione":1,"oggetti":[]}' > "$ROOT/Secondo.scrivistorie.json"

cd "$ROOT"
"$BIN" Primo.scst > "$ROOT/log1.txt" 2>&1 &
APP=$!
for i in $(seq 1 100); do grep -q 'in ascolto su' "$ROOT/log1.txt" 2>/dev/null && break; sleep 0.2; done
URL=$(grep -o 'http://127.0.0.1:[0-9]*' "$ROOT/log1.txt" | head -1)
TOKEN=$(cat "$XDG_CONFIG_HOME/scrivistorie/token" 2>/dev/null)
api() { curl -s -H "Authorization: Bearer $TOKEN" -H "Origin: $URL" "$@"; }
sleep 3
WIN=$(xdotool search --name Scrivistorie 2>/dev/null | head -1)
[ -n "$WIN" ] && ok "finestra aperta su $URL" || ko "nessuna finestra"
shot 1-avvio

# Senza cartella di lavoro (prima apertura) le rotte della finestra rispondono lo stesso.
A=$(api "$URL/api/app/aperti")
echo "$A" | grep -q 'Primo.scst' && ok "pacchetto dato all'avvio in coda" || ko "pacchetto all'avvio: $A"

timeout 20 "$BIN" "$ROOT/Secondo.scrivistorie.json" > "$ROOT/log2.txt" 2>&1
R=$?
kill -0 $APP 2>/dev/null && [ $R -eq 0 ] && ok "il secondo avvio esce e lascia il primo" || ko "secondo avvio: uscita $R"
A=$(api "$URL/api/app/aperti")
echo "$A" | grep -q 'Secondo.scrivistorie.json' && ok "il pacchetto del secondo avvio arriva al primo" || ko "secondo pacchetto: $A"

(api -H 'Content-Type: application/octet-stream' --data-binary 'ciao dalla finestra' "$URL/api/app/salva?nome=Prova.md" > "$ROOT/salva.json") &
sleep 3; shot 2-salva; xdotool key Return; sleep 2
grep -q '"percorso"' "$ROOT/salva.json" && [ "$(cat "$HOME/Scaricati/Prova.md" 2>/dev/null)" = "ciao dalla finestra" ] \
  && ok "«Salva» con il dialogo del sistema, in Scaricati" || ko "salva: $(cat "$ROOT/salva.json")"

(api -H 'Content-Type: application/json' -d '{}' "$URL/api/app/scegli-cartella" > "$ROOT/cartella.json") &
sleep 3; shot 3-cartella; xdotool key Escape; sleep 2
grep -q '"annullato":true' "$ROOT/cartella.json" && ok "«Scegli una cartella» annullato" || ko "cartella: $(cat "$ROOT/cartella.json")"

T0=$(date +%s%N)
wmctrl -c Scrivistorie
for i in $(seq 1 100); do kill -0 $APP 2>/dev/null || break; sleep 0.1; done
T=$(( ($(date +%s%N) - T0) / 1000000 ))
if kill -0 $APP 2>/dev/null; then ko "la finestra non si chiude"; kill $APP; else
  grep -q 'la pagina non ha spento' "$ROOT/log1.txt" && ko "chiusa solo dopo l'attesa" || ok "chiusa dalla X in $T ms: testo salvato e server spento dalla pagina"
fi
ls "$XDG_CONFIG_HOME"/eu.scrivistorie.Scrivistorie/.window-state.json >/dev/null 2>&1 && ok "posizione della finestra ricordata" || ko "stato della finestra non salvato"

[ $FALLITE -eq 0 ] && echo OK || { echo ERRORE; sed 's/\x1b\[[0-9;]*m//g' "$ROOT/log1.txt" | grep -v '^ ' | tail -20; }
exit $FALLITE
