# ADR 0002 — Traduction fusionnée dans la structuration, modèle local 35B-A3B

- **Statut** : accepté (30/11/2026), D3 révisée en décembre 2026 (`qwen4:35b-a3b`, voir la fin)
- **Décisions** : D2 (stratégie de traduction) et D3 (modèle par défaut) du README.

## Contexte

Les sources mondiales sont en anglais, allemand, italien, espagnol, portugais, polonais, thaï… Le pipeline prévoyait une étape `translate` (LibreTranslate ou LLM) avant `structure`. Avec le LLM local, chaque appel coûte environ 10 s par recette : traduire puis structurer double le temps de calcul, alors que l'étape `structure` réécrit déjà entièrement la recette (titre, ingrédients, étapes).

LibreTranslate n'est pas installé sur la machine, et il traduirait mot à mot sans normaliser les unités ni les noms d'ingrédients.

## Mesures (Mac M5 64 Go, Ollama 0.40, runner MLX)

| Mesure | Valeur |
|---|---|
| Débit `qwen3.6:35b-a3b`, mode réflexion désactivé (`think: false`) | ~130 tokens/s |
| Sortie JSON contrainte (`format` / `response_format`) sur les runners MLX | **indisponible** (qwen3.6 27B et 35B, gemma4) : on valide la sortie et on relance avec les erreurs |
| Recettes françaises structurées (prompt v2) | 327 essais, 323 réussis (2 échecs, 2 « pas une recette ») ; ~10 s par recette avec 2 requêtes en parallèle |
| Recettes étrangères structurées **et traduites** en un appel (prompt v3) | 24 sur 24 (en, de, it, es, pt, pl, th, es-MX) ; même durée que les recettes françaises |
| Réparation déterministe (`cook::repair`) | avant : 2 recettes METRO sur 5 en échec après 3 essais ; après : 0 échec, la plupart en 1 essai |

## Décision

1. **D2 — Traduction fusionnée** : `translation.provider = "structure"`. L'étape `translate` laisse passer la recette, et le prompt `structure` v3 reçoit `langue_source` et rédige directement en français. Les noms canoniques sont toujours des noms français courants, les unités impériales sont converties, et un plat connu garde son nom d'origine.
   - Le mode `llm` (traduction séparée) reste disponible, pour les langues où la qualité du mode fusionné décevrait.
   - L'étape `translate` reste dans le pipeline : changer de stratégie ne touche aucune autre étape.
2. **D3 — Modèle** : `qwen3.6:35b-a3b` (MoE), API native Ollama avec `think: false`, `constrained = false`. Le 27B dense n'a pas été nécessaire à ce stade.

## Conséquences

- ✅ Une recette étrangère coûte le même temps qu'une recette française : environ 10 000 recettes par jour et par machine.
- ✅ La provenance garde `original_lang`, et la licence et l'attribution d'origine sont affichées avec la recette traduite.
- ⚠️ Pas encore de banc d'essai qualitatif sur 50 recettes de référence (Phase 1). Les contrôles ont été faits à la main sur un échantillon par langue. Défauts observés : impératif au lieu de l'infinitif sur les longues étapes d'un seul bloc, et coquilles rares.
- ⚠️ Si Ollama ajoute la sortie contrainte aux runners MLX, il faudra passer `llm.constrained = true` et mesurer.

## Révision de D3 — `qwen4:35b-a3b` (décembre 2026)

Tout le catalogue a été refait avec `qwen4:35b-a3b`, avec les mêmes prompts et les mêmes réglages (`think: false`, `constrained = false`).

| Mesure (`structure` v3) | qwen3.6 | qwen4 |
|---|---|---|
| Durée moyenne d'un appel, sur les 1 099 recettes communes | 29,1 s | 38,3 s |
| Échecs définitifs | 0 | 0 |
| Rejets « pas une recette » | 25 sur 1 099 | 46 sur 1 493 |

Les durées sont indicatives : les appels se partagent le serveur Ollama et les deux passes n'ont pas tourné dans les mêmes conditions.

- ✅ Les rejets relus sont justifiés : modèles de page vides, recettes de savon, pages qui compilent plusieurs variantes.
- ⚠️ Des noms canoniques restent dans la langue d'origine (`garbanzo`, `bacalhau`, `funcho`, `cayenne`…), malgré la consigne du prompt. Le passage a créé 557 ingrédients, dont une soixantaine fusionnés à la main. À traiter dans un prompt `structure` v4.
- ⚠️ Après un changement de modèle, il faut relancer `popote ingredients classify` puis `popote ingredients allergens` : un ingrédient non vérifié n'a que les allergènes déduits de son nom, et peut donc passer à tort un filtre `--diet`.
