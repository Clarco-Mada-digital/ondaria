#!/usr/bin/env bash
# Ondaria — commandes de développement.
#   ./dev.sh            compile et lance Ondaria dans sa fenêtre (données dans .dev-data/)
#   ./dev.sh --navigateur           même chose, mais dans le navigateur
#   ./dev.sh --serveur --token      sans fenêtre, affiche le lien d'accès
#   ./dev.sh ui         interface avec rechargement à chaud (http://localhost:5173), à lancer en plus
#   ./dev.sh demo       crée une radio de démo 100 % libre (musique, jingles, pubs, journal…)
#   ./dev.sh icecast    lance un faux serveur Icecast sur le port 8000 (mot de passe : hackme)
#   ./dev.sh test       lance les tests
#   ./dev.sh reset      efface les données de développement
set -euo pipefail
cd "$(dirname "$0")"
DATA=.dev-data
PORT=${PORT:-7380}

# Sous Linux, on n'active que ce que le système permet de compiler
FEATURES=()
if [[ "$(uname)" == "Linux" ]]; then
  F=()
  if pkg-config --exists alsa 2>/dev/null; then F+=(sortie-locale)
  else echo "ℹ  libasound2-dev absent : pas de sortie carte son (sudo apt install libasound2-dev)"; fi
  if pkg-config --exists webkit2gtk-4.1 2>/dev/null; then F+=(bureau)
  else echo "ℹ  libwebkit2gtk-4.1-dev absent : interface dans le navigateur (sudo apt install libwebkit2gtk-4.1-dev)"; fi
  FEATURES=(--no-default-features)
  [[ ${#F[@]} -gt 0 ]] && FEATURES+=(--features "$(IFS=,; echo "${F[*]}")")
fi
# Machine modeste : on limite la compilation parallèle
export CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-2}

ui_build() {
  [[ -d ui/node_modules ]] || (cd ui && npm install --no-audit --no-fund)
  (cd ui && npm run build --silent)
}

# « ./dev.sh --token » ou « ./dev.sh --no-browser » = lancer avec ces options
if [[ -z "${1:-}" || "${1:-}" == -* ]]; then set -- run "$@"; fi

case "$1" in
  run)
    ui_build
    mkdir -p "$DATA"
    cargo run "${FEATURES[@]}" -- --data "$DATA" --port "$PORT" "${@:2}"
    ;;
  ui)
    [[ -d ui/node_modules ]] || (cd ui && npm install --no-audit --no-fund)
    echo "Interface de dev : http://localhost:5173  (le moteur doit tourner : ./dev.sh dans un autre terminal)"
    echo "Jeton : $(cat "$DATA/jeton-local.txt" 2>/dev/null || echo 'lancez d’abord ./dev.sh')"
    cd ui && npx vite
    ;;
  demo)
    python3 tools/sons_demo.py "$DATA/demo" "${2:-Ma Radio}"
    ;;
  icecast)
    echo "Faux Icecast sur 127.0.0.1:8000 — dans Diffusion : hôte 127.0.0.1, port 8000, montage /live, utilisateur source, mot de passe hackme"
    python3 tools/faux_icecast.py "$DATA/recu.mp3" 8000
    ;;
  test)
    cargo test "${FEATURES[@]}"
    ;;
  reset)
    read -r -p "Effacer $DATA ? [o/N] " r && [[ "$r" == o* ]] && rm -rf "$DATA" && echo "Effacé."
    ;;
  *)
    sed -n '2,11p' "$0"
    ;;
esac
