#!/usr/bin/env bash
# Remplit le catalogue pour la démo. Reprenable : relancer le script continue
# là où il s'était arrêté.
#
# Durée : la découverte et l'extraction sont rapides (APIs, archives) ; le LLM
# ne traite que les recettes retenues par `select` ([select]
# max_recipes_per_source dans popote.toml, ex. 150 pour une démo ≈ 1 h 30 sur
# un Mac M5 avec qwen3.6:35b-a3b).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release -q
POPOTE=./target/release/popote
[ -f popote.toml ] || cp popote.example.toml popote.toml
$POPOTE init

# 1. Étapes peu coûteuses sur toute la base (ou une large part).
$POPOTE collect --source wikilivres --limit "${WIKILIVRES:-2000}"
$POPOTE collect --source wikisource-350-recettes --limit "${WIKISOURCE:-400}"
$POPOTE collect --source metro --limit "${METRO:-500}"
$POPOTE collect --source cuisine-libre --limit "${CUISINE_LIBRE:-400}"
for s in wikibooks-en wikibooks-de wikibooks-it wikibooks-es wikibooks-pt wikibooks-pl hf-thai-food; do
  $POPOTE collect --source "$s" --limit "${WORLD:-5000}"
done

# 2. Extraction → sélection des meilleures → LLM → Cooklang → publication.
$POPOTE run --limit 0
$POPOTE ingredients prune
$POPOTE ingredients classify --limit 2000
$POPOTE status
