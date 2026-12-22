#!/usr/bin/env bash
#
# Deploy di scrivistorie-server sullo swarm locale.
#
# Lo chiama il job `deploy` di `.gitlab-ci.yml`, ed è lo stesso comando da lanciare a mano
# sul server se la pipeline non è disponibile:
#
#     cd /srv/scrivistorie && git pull && ./ci/deploy.sh
#
# Come per subtracker, lo script NON tocca il compose di produzione (sta sul server, fuori
# da git, con l'indirizzo pubblico e i segreti): costruisce l'immagine e la sostituisce nel
# servizio già in esecuzione con `docker service update --image`. Rete, variabili, volumi,
# file di configurazione ed etichette restano quelli del compose; una modifica al compose si
# applica a mano con `docker stack deploy`. Il primo avvio anche: vedi
# `docker-compose.yml`.
#
# Passi:
#  1. controlla che il servizio esista e tenga i dati in un volume;
#  2. ricostruisce l'immagine solo se il contenuto da cui nasce è cambiato;
#  3. aggiorna il servizio solo se gira un'immagine diversa;
#  4. elimina le immagini vecchie.

set -euo pipefail

# Nome del servizio swarm: `<stack>_<servizio del compose>`.
STACK=${STACK:-scrivistorie}
SERVICE=${SERVICE:-${STACK}_scrivistorie}

# Senza registry l'immagine vive solo su questo nodo: lo swarm deve restare a un nodo solo.
IMAGE=${IMAGE:-scrivistorie}

REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"

# --- 1. Il servizio esiste, e i dati stanno in un volume? ----------------------
#
# Si controlla prima di costruire: il primo avvio dello stack (e ogni modifica al compose)
# si fa a mano con `docker stack deploy`, non da qui.
immagine_in_corso=$(
  docker service inspect --format '{{.Spec.TaskTemplate.ContainerSpec.Image}}' \
    "$SERVICE" 2>/dev/null || true
)
if [ -z "$immagine_in_corso" ]; then
  echo "✗ il servizio $SERVICE non esiste." >&2
  echo "  Va creato a mano con il compose di produzione (copia di docker-compose.yml" >&2
  echo "  del repository, con accanto server.toml e produzione.env):" >&2
  echo "    docker stack deploy --resolve-image never -c /docker/scrivistorie/docker-compose.yml $STACK" >&2
  echo "  Se ha un altro nome, rilancia con SERVICE=<nome>." >&2
  exit 1
fi
echo "▸ in esecuzione adesso: $immagine_in_corso"

# Account, spazi e buste della sincronizzazione stanno tutti in /data. Senza un volume lì
# vivono solo nel container, e sostituire l'immagine li cancellerebbe: tutti gli account e
# tutte le copie sul server, senza rimedio.
DATI=/data
if ! docker service inspect --format '{{range .Spec.TaskTemplate.ContainerSpec.Mounts}}{{println .Target}}{{end}}' \
     "$SERVICE" | grep -qx "$DATI"; then
  echo "✗ $SERVICE non ha un volume su $DATI:" >&2
  echo "  aggiornare l'immagine cancellerebbe account e spazi." >&2
  echo "  Copia i dati fuori dal container, aggiungi il volume al compose e rifai" >&2
  echo "  \`docker stack deploy\` a mano prima di riprovare." >&2
  exit 1
fi

# --- 2. Serve ricostruire l'immagine? ------------------------------------------
#
# Il tag è un'impronta dei file che finiscono nell'immagine, ricavata dagli identificatori
# che git calcola dal contenuto: due commit che non li toccano danno lo stesso tag, e se
# l'immagine con quel tag esiste già non c'è niente da costruire.
#
# Sono gli stessi percorsi che `.dockerignore` lascia entrare (più i due file che decidono
# come si costruisce). `crates` comprende anche l'app desktop e i test: un cambiamento lì
# ricostruisce l'immagine anche quando il server non cambia, e va bene così — meglio una
# costruzione in più che un server vecchio con un tag nuovo.
#
# Il tag descrive il commit, `docker build` la copia di lavoro: con modifiche non committate
# il tag mentirebbe, e la modifica non arriverebbe mai in produzione.
PERCORSI="Dockerfile .dockerignore Cargo.toml Cargo.lock crates locales web/dist web/logo.svg"

sporco=$(git status --porcelain -- $PERCORSI)
if [ -n "$sporco" ]; then
  echo "✗ ci sono modifiche non committate in: $PERCORSI" >&2
  printf '%s\n' "$sporco" >&2
  echo "  Committa, oppure riparti con FORZA=1 sapendo che il tag mentirà." >&2
  [ "${FORZA:-0}" = "1" ] || exit 1
fi

tag=$(
  for p in $PERCORSI; do git rev-parse "HEAD:$p"; done \
  | sha256sum | cut -c1-12
)

echo "▸ tag dell'immagine: $IMAGE:$tag"

if docker image inspect "$IMAGE:$tag" >/dev/null 2>&1; then
  echo "  già presente: niente da ricostruire"
else
  echo "  non c'è: costruisco"
  docker build -t "$IMAGE:$tag" .
fi

# `latest` è quello che usa il compose: un `docker stack deploy` lanciato a mano riparte
# così dall'ultima immagine messa in produzione.
docker tag "$IMAGE:$tag" "$IMAGE:latest"

# --- 3. Serve aggiornare il servizio? ------------------------------------------
#
# La specifica può riportare l'immagine con il digest (`scrivistorie:abc@sha256:…`): si
# confronta solo nome e tag.
if [ "${immagine_in_corso%@*}" = "$IMAGE:$tag" ]; then
  echo "▸ il servizio usa già $IMAGE:$tag: niente da aggiornare"
else
  # `--no-resolve-image`: non c'è un registry da interrogare.
  # `--detach=false`: aspetta che il task nuovo sia in esecuzione, così un container che
  # non parte (un file di configurazione sbagliato, per esempio: il server si ferma su una
  # chiave sconosciuta) fa fallire il job invece di passare in silenzio.
  echo "▸ aggiorno $SERVICE a $IMAGE:$tag"
  docker service update \
    --no-resolve-image \
    --detach=false \
    --image "$IMAGE:$tag" \
    "$SERVICE"
fi

echo "▸ stato del servizio"
docker service ps --no-trunc --filter desired-state=running "$SERVICE"

# --- 4. Le immagini vecchie ----------------------------------------------------
#
# Si tengono le cinque più recenti, per poter tornare indietro a mano
# (`docker service update --image scrivistorie:<tag> $SERVICE`, oppure
# `docker service rollback $SERVICE` per la precedente). Quella in uso non si lascia
# cancellare dal demone, quindi l'errore si ignora.
echo "▸ pulizia delle immagini vecchie"
docker images --format '{{.Tag}} {{.CreatedAt}}' "$IMAGE" \
  | grep -v '^latest ' \
  | grep -v '^<none> ' \
  | sort -k2 -r \
  | tail -n +6 \
  | awk '{print $1}' \
  | while read -r vecchio; do
      echo "  rimuovo $IMAGE:$vecchio"
      docker rmi "$IMAGE:$vecchio" >/dev/null 2>&1 || true
    done

echo "✓ fatto: $IMAGE:$tag"
