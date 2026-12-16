#!/usr/bin/env bash
# Enrichissement pour les alternatives d'ingrédients (Phase 8) : rôles des
# ingrédients (étape `annotate`), allergènes, propositions de règles par le LLM.
# Reprenable : relancer le script continue là où il s'était arrêté.
#
#   caffeinate -i ./demo/enrich.sh     # sur Mac, empêche la mise en veille
set -uo pipefail
cd "$(dirname "$0")/.."
cargo build --release -q
P=./target/release/popote
echo "== début $(date)"
$P substitutes load
$P stage requeue annotate
$P run -l 0
echo "== rôles finis $(date)"
$P ingredients allergens --limit 3000
echo "== allergènes finis $(date)"
$P substitutes propose --limit 200
echo "== propositions finies $(date)"
$P ingredients classify --limit 500
$P substitutes stats
$P status --errors 8
echo "== fin $(date)"
