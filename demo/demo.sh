#!/usr/bin/env bash
# Démo du collecteur Popote.
#
#   ./demo/demo.sh            # démo sur le catalogue déjà collecté
#   ./demo/demo.sh --live     # + traite en direct 2 nouvelles recettes Wikilivres (LLM local)
#   ./demo/demo.sh --auto     # sans pause entre les étapes
#
# Prérequis : `cargo build --release`, Ollama lancé, `popote.toml`, catalogue
# rempli par ./demo/prepare.sh.
set -euo pipefail
cd "$(dirname "$0")/.."

POPOTE=./target/release/popote
LIVE=0
AUTO=0
for a in "$@"; do
  case "$a" in
    --live) LIVE=1 ;;
    --auto) AUTO=1 ;;
  esac
done

bold=$'\e[1m'; dim=$'\e[2m'; cyan=$'\e[36m'; reset=$'\e[0m'

step() {
  echo
  echo "${bold}${cyan}━━ $1 ━━${reset}"
  if [ -n "${2:-}" ]; then echo "${dim}$2${reset}"; fi
}

run() {
  echo "${bold}\$ popote $*${reset}"
  "$POPOTE" "$@"
  if [ "$AUTO" = 0 ]; then
    read -r -p "${dim}↵ suite…${reset}" _ </dev/tty
  fi
}

[ -x "$POPOTE" ] || cargo build --release -q

step "1. Les sources" "Françaises (open data, wikis, site disparu lu dans l'Internet Archive) et mondiales (Wikibooks en/de/it/es/pt/pl, Hugging Face) : traduites par le LLM pendant la structuration."
run sources

step "2. Le pipeline" "8 étapes indépendantes reliées par une file de tâches, dont 2 au LLM (structuration, rôles des ingrédients). La version inclut l'empreinte du prompt et le modèle."
run stage list

if [ "$LIVE" = 1 ]; then
  step "2 bis. En direct" "Découverte de 2 pages Wikilivres, puis extraction → LLM → Cooklang → publication."
  run run --source wikilivres --limit 2
fi

step "3. Où en est-on ?" "Artefacts ok/rejetés/échecs par source et par étape, plus les dernières raisons de rejet."
run status --errors 6

step "3 bis. La sélection (décision D10)" "Toute la base est extraite (peu coûteux), puis seules les N meilleures passent au LLM : classement par pages vues pour Wikilivres, pré-score pour les livres anciens."
run select

step "4. Le catalogue publié"
run list --limit 15

step "5. Recherche plein texte (FTS5, insensible aux accents)"
run search tarte
run search strudel

step "6. 🎲 Le dé" "« J'ai des œufs, du jambon et du fromage » : le placard (sel, beurre, farine…) est toujours supposé disponible."
run roll oeufs jambon fromage --seed 42 --explain
run roll poireau pomme-de-terre
run roll chocolat oeufs
run roll fromage tomate --explain

step "7. Une recette" "Cooklang généré par Rust à partir du JSON du LLM, puis relu par le parseur officiel. Trace complète du pipeline."
ID=$("$POPOTE" search croque monsieur --limit 1 | awk '{print $1}')
[ -n "$ID" ] && [ "$ID" != "Aucun" ] || ID=$("$POPOTE" list --limit 50 | awk '$3 ~ /wikilivres/ {print $1; exit}')
ID=${ID:-$("$POPOTE" list --limit 1 | awk '{print $1}')}
run show "$ID" --trace

step "7 bis. Les alternatives d'ingrédients (Phase 8)" "Rôle de chaque ingrédient (LLM), règles relues, régimes : la recette est adaptée à l'affichage, jamais modifiée en base."
run substitutes stats
GLU=$("$POPOTE" search glucose --limit 1 | awk '{print $1}')
if [ -n "$GLU" ] && [ "$GLU" != "Aucun" ]; then
  run show "$GLU" --without glucose
fi
run roll oeufs jambon fromage --seed 1
run roll chocolat farine --diet sans-oeuf --seed 5

step "8. Le dictionnaire d'ingrédients" "Créés par le LLM, classés (catégorie + parent générique : emmental → fromage) ; le placard est ignoré lors du tirage."
run ingredients --limit 15

step "9. Snapshot publiable" "Copie compacte du catalogue, prête pour l'API et l'appli mobile."
run export --out demo/out/popote-snapshot.db

echo
echo "${bold}Fin de la démo.${reset} Rejouer une étape après un changement de prompt :"
echo "  popote stage requeue structure && popote stage run structure"
