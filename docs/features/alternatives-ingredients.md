# Fonctionnalité : alternatives d'ingrédients

- **Statut** : étapes 8.1 à 8.5 réalisées dans le collecteur (CLI). L'appli mobile (8.6) et l'adaptation complète par le LLM (8.7) restent à faire. Voir [§10](#10-réalisation) pour les écarts avec ce plan.
- **Prérequis** : un dictionnaire d'ingrédients propre (Phase 3 : ingrédients dédoublonnés, catégories, hiérarchie `parent_id`).

## 1. Le besoin

> « La recette demande du glucose, je n'en ai pas : je peux mettre du sucre ? »
> « Je veux un gâteau mais je n'ai plus de farine… j'ai des courgettes. »

Aujourd'hui, le dé ne propose que les recettes dont on a les ingrédients principaux. Le reste apparaît dans « 🛒 à acheter ». Les alternatives transforment une partie de ces manques en **adaptations** :

- **Dans le tirage** : une recette à laquelle il manque un ingrédient *remplaçable* par quelque chose qu'on a remonte dans le classement.
- **Dans l'affichage d'une recette** : pour chaque ingrédient manquant, on propose un remplacement avec sa quantité convertie et ses conséquences (« le caramel risque de cristalliser »).
- **En mode exploration** : « Adapter cette recette sans œufs / sans gluten / sans lactose ». C'est le même mécanisme, piloté par un régime plutôt que par le placard.

## 2. Ce qu'est une bonne alternative

Un remplacement n'est jamais universel : il dépend du **rôle** de l'ingrédient dans la recette.

| Remplacé | Par | Valable quand… | Conversion | Conséquence à afficher |
|---|---|---|---|---|
| glucose | sucre | rôle *sucrant* (gâteau, biscuit) | 1 : 1 en poids | Dans un caramel, une confiserie ou un sorbet (rôle *anti-cristallisant*), le résultat sera moins lisse. |
| farine | courgette râpée | gâteau moelleux, rôle *structure* | jusqu'à 50 % de la farine, courgette égouttée, +20 % de poids | Texture plus humide ; ne marche pas pour une pâte brisée ni une pâte à pain. |
| beurre | huile neutre | rôle *matière grasse* d'une pâte à gâteau | 80 g d'huile pour 100 g de beurre | Ne convient pas à une pâte feuilletée ni à un beurre clarifié. |
| œuf | compote de pommes | rôle *liant* d'un gâteau | 1 œuf = 60 g | Gâteau plus dense ; inutile si l'œuf sert à faire lever (blancs montés). |
| crème fraîche | yaourt grec | sauce froide ou fin de cuisson | 1 : 1 | Tranche à l'ébullition. |
| lardons | jambon blanc | garniture (quiche, pâtes) | 1 : 1 | Moins fumé. |
| levure chimique | bicarbonate + jus de citron | rôle *levant* | 1 sachet (11 g) = 1/2 c. à café de bicarbonate + 1 c. à soupe de citron | — |

Il en découle quatre notions :

1. **Le rôle** de l'ingrédient dans *cette* recette : structure, liant, levant, sucrant, matière grasse, liquide, acidité, arôme, garniture, décoration…
2. **Le contexte** : le type de plat (dessert, plat…), la technique (cuisson au four, montée en neige, caramel, friture…) et éventuellement les tags (pâtisserie, sans cuisson).
3. **La conversion** : un ratio et parfois une unité différente. La règle peut aussi plafonner la part remplacée (« jusqu'à 50 % »).
4. **Une note de confiance** (0 à 1) et une **conséquence** lisible par l'utilisateur.

## 3. Sources des règles

Trois niveaux, du plus sûr au plus souple :

| Niveau | Contenu | Origine | Où ça tourne |
|---|---|---|---|
| **N1 — Équivalences directes** | Ingrédients interchangeables sans condition (ciboulette ↔ oignon vert, emmental ↔ comté râpé). | Dictionnaire versionné (`data/substitutions/*.toml`), rédigé et relu à la main. | Partout, y compris hors ligne sur mobile. |
| **N2 — Règles contextuelles** | Remplacement conditionné au rôle et au contexte, avec ratio et conséquence (les exemples du §2). | Proposées en lot par le LLM local à partir du dictionnaire d'ingrédients, puis **relues** (`popote substitutes review`) avant publication. | Partout : les règles validées sont dans le snapshot. |
| **N3 — Adaptation complète d'une recette** | Recette réécrite (quantités, temps, étapes) pour un ensemble de remplacements, par exemple « sans œufs ». | LLM, à la demande ou précalculée pour les recettes et régimes les plus fréquents. | Collecteur (précalcul) ou API. Pas sur mobile hors ligne. |

Le moteur de tirage et l'appli ne s'appuient que sur **N1 et N2**, qui sont déterministes, relus et embarqués. N3 est un bonus.

## 4. Intégration dans l'architecture

La fonctionnalité suit les principes de l'[ADR 0001](../decisions/0001-architecture-pipeline.md) : un contrat versionné, une étape découplée et une fonction pure dans `popote-core`.

### 4.1 Rôle des ingrédients (pipeline)

Le prompt `structure` passe en **v3**, et `StructuredIngredient` gagne un champ facultatif :

```json
{ "id": "i3", "canonique": "glucose", "texte": "sirop de glucose", "quantite": 50, "unite": "g",
  "role": "anti_cristallisant" }
```

- Le rôle est choisi dans une liste fermée (enum dans le schéma JSON), ce qui évite les synonymes.
- Grâce aux artefacts versionnés, `popote stage requeue structure` enrichit les recettes déjà publiées sans recollecter. Le coût est d'un appel LLM par recette, à faire de nuit.
- L'étape `publish` écrit le rôle dans `recipe_ingredients.role`.

### 4.2 Modèle de données (catalogue)

```sql
ALTER TABLE recipe_ingredients ADD COLUMN role TEXT;      -- structure, liant, sucrant…

CREATE TABLE substitutions (
  id            INTEGER PRIMARY KEY,
  from_id       TEXT NOT NULL REFERENCES ingredients(id),  -- glucose
  to_id         TEXT NOT NULL REFERENCES ingredients(id),  -- sucre
  level         INTEGER NOT NULL,          -- 1 = équivalence directe, 2 = contextuelle
  ratio         REAL NOT NULL DEFAULT 1,   -- quantité de `to` pour 1 de `from`
  unit_from     TEXT,                      -- unités si le ratio en dépend (ex. "pièce" → "g")
  unit_to       TEXT,
  max_share     REAL,                      -- part maximale remplaçable (0.5 = 50 %)
  roles         TEXT,                      -- JSON : rôles où la règle s'applique (null = tous)
  courses       TEXT,                      -- JSON : types de plat (null = tous)
  excluded_tags TEXT,                      -- JSON : contextes interdits (caramel, feuilletage…)
  confidence    REAL NOT NULL,             -- 0..1
  consequence   TEXT,                      -- texte affiché à l'utilisateur
  adjustments   TEXT,                      -- ex. « égoutter la courgette », « réduire le lait de 20 % »
  origin        TEXT NOT NULL,             -- manual | llm
  status        TEXT NOT NULL,             -- proposed | approved | rejected
  UNIQUE (from_id, to_id, roles, courses)
);
CREATE INDEX idx_subst_from ON substitutions(from_id) WHERE status = 'approved';
```

Seules les règles `approved` sont copiées dans le snapshot publié.

La **hiérarchie** des ingrédients (`parent_id`) sert de remplacement implicite de niveau 1 : « lardon fumé » peut remplacer « lardon », et un enfant peut remplacer son parent avec une confiance un peu plus faible.

### 4.3 Fonctions pures (`popote-core::substitute`)

```rust
/// Remplacements applicables pour un ingrédient manquant, triés par pertinence.
pub fn alternatives(
    missing: &RecipeIngredient,          // id, quantité, unité, rôle
    recipe: &RecipeContext,              // type de plat, tags, techniques
    have: &BTreeSet<IngredientId>,       // ce que l'utilisateur a (placard compris)
    rules: &[Substitution],
) -> Vec<Alternative>;                   // to_id, quantité convertie, confiance, conséquence

/// Recette Cooklang adaptée (ingrédient, quantité et note remplacés).
pub fn adapt(cook: &str, choices: &[Alternative]) -> String;
```

- `adapt` réécrit l'ingrédient dans le `.cook`, par exemple `@sucre{50%g}` au lieu de `@sirop de glucose{50%g}`, et ajoute une note `> Adapté : glucose remplacé par du sucre — …`. La recette d'origine n'est jamais modifiée en base : l'adaptation est calculée à l'affichage.
- Les deux fonctions sont pures, partagées par la CLI, l'API et l'appli via `popote-ffi`, et donc testables sur des cas réels.

### 4.4 Intégration au dé (`popote-core::roll`)

Le score de la Phase 4 distingue trois états pour un ingrédient requis :

| État | Effet sur le score |
|---|---|
| ✔ disponible | compte comme correspondance |
| 🔁 remplaçable par un ingrédient disponible | compte comme correspondance pondérée par `confidence` (ex. ×0,7), plus une petite pénalité |
| 🛒 manquant | pénalité actuelle |

Un réglage `allow_substitutes` (actif par défaut, désactivable) et un seuil de confiance minimal (0,6 par défaut) bornent le mécanisme. Le résultat affiche les remplacements retenus :

```
🎲 Le dé a choisi : Financiers aux amandes
   ✔ tu as : beurre, poudre d'amande, oeuf
   🔁 glucose → 50 g de sucre (le résultat sera un peu moins moelleux)
   🛒 à acheter : rien !
```

## 5. Commandes (CLI)

```bash
popote substitutes list [--from glucose]          # règles connues
popote substitutes add glucose sucre --ratio 1 --roles sucrant --confidence 0.9 \
       --consequence "Moins moelleux"             # règle manuelle (niveau 2)
popote substitutes propose [--limit 200]          # le LLM propose des règles pour les ingrédients fréquents
popote substitutes review                         # valider, corriger ou rejeter les propositions
popote show financiers --without glucose          # recette adaptée
popote roll farine-de-ble oeuf --no-substitutes   # dé sans adaptations
```

`substitutes propose` n'est pas une étape par recette mais un traitement par ingrédient, comme `select` est une barrière par base. Les propositions sont stockées `proposed` et n'ont aucun effet avant relecture.

## 6. Application mobile

- Sur la fiche recette, un ingrédient manquant affiche un bouton « 🔁 Remplacer », la liste des alternatives et leurs conséquences. Le choix met à jour la recette affichée (quantités, note).
- Dans les réglages, un interrupteur « Autoriser les adaptations dans le tirage » et des régimes (sans œufs, sans gluten, sans lactose) qui appliquent les règles en continu.
- Tout fonctionne hors ligne (niveaux 1 et 2) ; l'adaptation complète (niveau 3) est proposée seulement si l'API est joignable.

## 7. Garde-fous

- **Allergies** : une alternative ne doit jamais *introduire* un allergène majeur sans l'afficher (fruits à coque, arachide, lait, œuf, gluten, soja, sésame…). Les ingrédients portent une liste d'allergènes, et l'alternative le signale (« ⚠️ contient des fruits à coque »). Un régime déclaré exclut les règles qui l'enfreignent.
- **Sécurité alimentaire et chimie de cuisson** : pas de règle automatique sur les agents levants, la conservation (sel, sucre, vinaigre des conserves) ou la cuisson des viandes sans relecture humaine (niveau 2 obligatoire).
- **Honnêteté** : chaque remplacement affiche sa conséquence et sa confiance. Une recette adaptée est marquée « adaptée » et garde le lien vers l'originale (licence et attribution inchangées : on ne fait que l'afficher).
- **Pas d'avalanche** : 2 remplacements au plus par recette dans le tirage. Au-delà, ce n'est plus la même recette.

## 8. Découpage (Phase 8)

| Étape | Contenu | Livrable |
|---|---|---|
| 8.1 | Rôles d'ingrédients : prompt `structure` v3, colonne `role`, retraitement de nuit | Rôle renseigné sur plus de 90 % des ingrédients publiés |
| 8.2 | Table `substitutions` + ~100 règles manuelles (pâtisserie, produits laitiers, œufs, garnitures) + `substitutes list/add` | `popote show <id> --without <ingrédient>` |
| 8.3 | `popote-core::substitute` (`alternatives`, `adapt`) + intégration au dé | Le dé propose des adaptations ; tests sur 30 cas réels |
| 8.4 | `substitutes propose/review` (LLM + relecture) | 500 règles relues |
| 8.5 | Allergènes sur les ingrédients + régimes | « Sans œufs » fonctionne sur tout le catalogue |
| 8.6 | Appli mobile : écran de remplacement, réglages | Démo sur téléphone |
| 8.7 (option) | Adaptation complète par le LLM (niveau 3) | Variantes précalculées pour les 200 recettes les plus tirées |

## 9. Décisions à prendre

| # | Décision | Options | Recommandation |
|---|---|---|---|
| D12 | Origine des règles | Manuelles seulement / LLM + relecture / LLM sans relecture | LLM + relecture humaine : rien n'est publié sans validation |
| D13 | Granularité du contexte | Rôle seul / rôle + type de plat / rôle + plat + technique | Rôle + type de plat d'abord ; techniques (caramel, feuilletage…) via `excluded_tags` |
| D14 | Affichage | Simple suggestion / recette réécrite | Recette réécrite à l'affichage (fonction `adapt`), jamais stockée |
| D15 | Place dans le tirage | Activé par défaut / sur demande | Activé par défaut avec un seuil de confiance ≥ 0,6 et 2 remplacements au maximum |

## 10. Réalisation

Ce qui a été construit, et en quoi cela diffère du plan ci-dessus.

### Décisions prises

- **D12** : règles manuelles versionnées dans `data/substitutions/base.toml` (124 règles) et propositions du LLM relues dans une **page web locale** (`popote substitutes review`). Chaque décision est écrite dans le catalogue et dans `data/substitutions/llm-reviewed.toml`, lui aussi versionné : la relecture survit à une reconstruction du catalogue (`popote substitutes load`).
- **D13** : rôle + type de plat + techniques exclues.
- **D14** : recette réécrite à l'affichage par `adapt`, jamais stockée.
- **D15** : activé par défaut, confiance ≥ 0,6 et 2 remplacements au maximum, réglables dans `[substitutes]` de `popote.toml`.

### Écarts avec le plan

| Plan | Réalisé | Pourquoi |
|---|---|---|
| Rôle ajouté au prompt `structure` (v3 → v4) | Étape **`annotate`** dédiée, entre `structure` et `render`, avec un prompt court (`prompts/annotate.v1.md`) | Ajouter le rôle au schéma de `structure` aurait changé sa version et relancé toute la structuration (environ 8 h de LLM). L'étape dédiée coûte environ 4 s par recette, et un `ingredients rebuild` ne la relance pas. |
| `excluded_tags` | `excluded_techniques`, liste fermée de 14 techniques détectées par `annotate` | Les tags libres des recettes sont trop hétérogènes. |
| Une seule relecture | Les règles manuelles sont en lecture seule dans la page de relecture ; seules les propositions du LLM y sont modifiables | Une seule source de vérité par règle : le fichier TOML pour les manuelles, la page pour celles du LLM. |
| Allergènes saisis | Union des allergènes **déduits du nom et de la catégorie** (règles Rust, `obvious_allergens`) et de ceux donnés par le LLM (`popote ingredients allergens`, prompt v2 : ce que l'ingrédient contient, pas les traces possibles) | Les allergènes d'un parent valent pour ses enfants (emmental → fromage → lait). Le prompt v1 demandait d'inclure en cas de doute : le chocolat noir devenait « lait » et l'huile neutre « soja », ce qui excluait presque tout le chocolat d'un régime sans lactose. |

### Règles implicites de la hiérarchie

Elles ne s'appliquent que lorsqu'on sait ce que l'utilisateur a (le dé, ou `show --have`) :

- **variété** : la recette demande « lardon » et l'utilisateur a « lardon fumé », confiance 0,9 ;
- **générique** : la recette demande « emmental » et l'utilisateur a « fromage », confiance 0,75 ;
- **même famille** : la recette demande « emmental » et l'utilisateur a « comté », confiance 0,55, donc pas utilisée par le dé.

Une règle posée sur un parent vaut pour ses enfants, avec une confiance de ×0,95 par niveau : `beurre → huile` sert aussi pour « beurre doux ». Une règle conditionnée à des rôles s'applique avec une confiance de ×0,85 si le rôle est inconnu, et une règle conditionnée à des plats avec ×0,9 si le type de plat est inconnu.

### Modules

| Module | Rôle |
|---|---|
| `popote-core::substitute` | `Knowledge`, `alternatives`, `adapt`, allergènes, régimes (fonctions pures, testées) |
| `popote-core::roll` | Remplacements des ingrédients manquants, remplacements imposés par un régime, ingrédients facultatifs retirés |
| `popote-pipeline::stages::Annotate` | Rôles et techniques (LLM) |
| `popote-pipeline::{allergens, propose}` | Allergènes et propositions de règles, par lots d'ingrédients |
| `popote-catalog::substitutions` | Table `substitutions`, chargement de `Knowledge`, sujets de proposition, allergènes |
| `popote-collector::{subst, review}` | Commandes, fichiers TOML, page de relecture (axum, 127.0.0.1 seulement) |
