#!/usr/bin/env bash
# Essais sur un vrai PipeWire, un fichier par processus : chaque essai a sa propre session, isolée.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --locked
journal=$(mktemp -d)
trap 'rm -rf "$journal"' EXIT
# Compile d'abord la carte simulée, une seule fois.
python3 -c 'import sys; sys.path.insert(0, "tests/e2e"); from conftest import build_card; build_card()'

declare -A essais
for fichier in tests/e2e/test_*.py; do
    nom=$(basename "$fichier" .py)
    python3 -m pytest -q --tb=short "$fichier" "$@" >"$journal/$nom" 2>&1 &
    essais[$nom]=$!
done
echec=0
for nom in "${!essais[@]}"; do
    # 5 : aucun essai ne correspond au filtre demandé.
    wait "${essais[$nom]}" || [[ $? -eq 5 ]] || echec=1
    cat "$journal/$nom"
done
exit "$echec"
