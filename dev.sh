#!/usr/bin/env bash
# Ondaria — commandes de développement.
#   ./dev.sh            compile et lance Ondaria dans sa fenêtre (données dans .dev-data/)
#   ./dev.sh --navigateur           même chose, mais dans le navigateur
#   ./dev.sh --serveur --token      sans fenêtre, affiche le lien d'accès
#   ./dev.sh ui         interface avec rechargement à chaud (http://localhost:5173), à lancer en plus
#   ./dev.sh demo       crée une radio de démo 100 % libre (musique, jingles, pubs, journal…)
#   ./dev.sh icecast    lance un faux serveur Icecast sur le port 8000 (mot de passe : hackme)
#   ./dev.sh test       lance les tests
#   ./dev.sh pack       fabrique les installateurs possibles sur cette machine
#   ./dev.sh reset      efface les données de développement
#   ./dev.sh release 0.2.0   publie une nouvelle version (installateurs Windows, Mac, Linux)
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
  release)
    V="${2:-}"
    if [[ ! "$V" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
      echo "Usage : ./dev.sh release 0.2.0   (version actuelle : $(grep -m1 '^version' Cargo.toml | cut -d'"' -f2))"; exit 1
    fi
    [[ -z "$(git status --porcelain)" ]] || { echo "✗ Il reste des modifications non commitées : commitez-les d'abord."; exit 1; }
    [[ "$(git branch --show-current)" == "main" ]] || { echo "✗ Placez-vous sur la branche main."; exit 1; }
    git rev-parse "v$V" >/dev/null 2>&1 && { echo "✗ La version v$V existe déjà."; exit 1; }
    git pull --ff-only -q
    echo "Version actuelle : $(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)  →  nouvelle : $V"
    echo "Les dernières modifications depuis la version précédente :"
    git log --oneline "$(git describe --tags --abbrev=0 2>/dev/null || git rev-list --max-parents=0 HEAD)"..HEAD | head -20
    if [[ -f "notes/v$V.md" ]]; then
      echo "Note de version : notes/v$V.md ✓"
    else
      echo "⚠ Pas de note de version (notes/v$V.md) : GitHub listera simplement les changements."
    fi
    read -r -p "Publier Ondaria $V ? GitHub va compiler et mettre en ligne les installateurs. [o/N] " r
    [[ "$r" == o* ]] || { echo "Annulé."; exit 0; }
    sed -i.bak "0,/^version = \".*\"/s//version = \"$V\"/" Cargo.toml && rm -f Cargo.toml.bak
    (cd ui && npm version "$V" --no-git-tag-version --allow-same-version >/dev/null)
    cargo update -p ondaria --offline -q 2>/dev/null || cargo generate-lockfile -q
    git add Cargo.toml Cargo.lock ui/package.json ui/package-lock.json
    # (première version : le numéro peut être déjà le bon, rien à valider)
    git diff --cached --quiet || git commit -q -m "Version $V"
    git tag -a "v$V" -m "Ondaria $V"
    git push -q origin main "v$V"
    echo "✓ Version $V envoyée. Suivi de la compilation : https://github.com/$(git remote get-url origin | sed -E 's#.*github.com[:/](.*)\.git#\1#')/actions"
    ;;
  pack)
    exec ./packaging/pack.sh "${@:2}"
    ;;
  reset)
    read -r -p "Effacer $DATA ? [o/N] " r && [[ "$r" == o* ]] && rm -rf "$DATA" && echo "Effacé."
    ;;
  *)
    sed -n '2,12p' "$0"
    ;;
esac
