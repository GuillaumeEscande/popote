# 🍲 Popote

> Une base de recettes de cuisine **libre, structurée et en français**, et une application mobile qui te dit quoi cuisiner… en lançant les dés.

« J'ai des œufs, du jambon et des carottes » → 🎲 → *Galette complète et carottes râpées*.

---

## Sommaire

1. [Le projet](#1-le-projet)
2. [Architecture](#2-architecture)
3. [Choix technologiques](#3-choix-technologiques)
4. [Service 1 — Collecteur (CLI)](#4-service-1--collecteur-cli)
5. [Service 2 — API web](#5-service-2--api-web)
6. [Service 3 — Application mobile](#6-service-3--application-mobile)
7. [Modèle de données](#7-modèle-de-données)
8. [Sources de recettes et licences](#8-sources-de-recettes-et-licences)
9. [Démarrer](#9-démarrer)
10. [Plan d'implémentation](#10-plan-dimplémentation)
11. [Décisions à prendre](#11-décisions-à-prendre)
12. [Glossaire](#12-glossaire)

---

## 1. Le projet

### Le problème

Il n'existe pas de catalogue de recettes **ouvert, structuré et en français** prêt à l'emploi. Les grands sites (Marmiton, 750g…) sont propriétaires ; les jeux de données ouverts sont en anglais, peu structurés ou sous licence floue.

### La réponse : trois briques

| Brique | Rôle | Où ça tourne |
|---|---|---|
| **Collecteur** (CLI Rust) | Aspire des recettes depuis des sources ouvertes, les traduit, les rationalise avec un LLM local et les enregistre au format Cooklang dans une base SQLite. | En local, sur un Mac M5 64 Go. Lent mais gratuit et privé. |
| **API** (serveur web Rust) | Sert la base : recherche, tirage au sort, synchronisation. | Un petit serveur. |
| **Application mobile** | Saisie des ingrédients, lancer de dé, affichage de la recette. Fonctionne **hors ligne** avec une copie locale de la base, mise à jour depuis l'API. | Le téléphone. |

### Le concept de l'application

- L'utilisateur saisit quelques ingrédients principaux qu'il a sous la main.
- Il a configuré une fois son **placard de base** (sel, poivre, huile, beurre, farine, lait…).
- L'application **lance le dé** : elle tire **une seule recette** parmi celles qui correspondent le mieux, avec une part de hasard.
- Il peut **relancer**, **verrouiller** un ingrédient, filtrer par temps ou difficulté.
- Les ingrédients manquants (à acheter) sont mis en évidence.

### Principes directeurs

- **Qualité plutôt que quantité** : 500 recettes fiables valent mieux que 2 millions douteuses.
- **Tout en local** pour le traitement : aucun coût d'API, aucune donnée envoyée à l'extérieur.
- **Rejouable** : on garde toujours le brut, pour pouvoir retraiter avec un meilleur modèle ou un meilleur prompt.
- **Traçabilité** : chaque recette connaît sa source, son auteur et sa licence.
- **Un seul algorithme de tirage**, partagé entre le serveur et le mobile.

---

## 2. Architecture

```
                     ┌───────────────────────── Mac M5 (local) ─────────────────────────┐
                     │                                                                  │
  Sources ouvertes   │   ┌──────────────┐    ┌─────────────┐    ┌──────────────────┐    │
  ─────────────────  │   │  Collecteur  │───▶│ Traduction  │    │  LLM local       │    │
  Wikibooks          │──▶│  (CLI Rust)  │    │ (LibreTrans.│    │  (Ollama / MLX)  │    │
  TheMealDB          │   │              │◀───│  / Argos)   │    │  sortie JSON     │    │
  Cooklang Fed.      │   │              │◀───────────────────────│  structurée      │    │
  Cuisine-libre      │   └──────┬───────┘                        └──────────────────┘    │
  …                  │          │                                                        │
                     │          ▼                                                        │
                     │   ┌──────────────┐                                                │
                     │   │ popote.db    │  SQLite : brut + recettes .cook + index        │
                     │   └──────┬───────┘                                                │
                     └──────────┼────────────────────────────────────────────────────────┘
                                │ publication (export d'un snapshot versionné)
                                ▼
                         ┌──────────────┐        HTTPS / JSON
                         │  API (axum)  │◀──────────────────────┐
                         └──────────────┘                       │
                                                         ┌──────┴───────┐
                                                         │ App mobile   │
                                                         │ SQLite local │
                                                         │ + popote-core│
                                                         └──────────────┘
```

### Organisation du dépôt (cible)

```
Popote/
├── Cargo.toml                 # workspace Rust
├── README.md
├── popote.example.toml        # configuration d'exemple du collecteur
├── crates/
│   ├── popote-core/           # modèle, Cooklang, normalisation des ingrédients, algorithme de tirage
│   ├── popote-db/             # schéma SQLite, migrations, requêtes
│   ├── popote-collector/      # binaire `popote` : la CLI de collecte
│   ├── popote-api/            # serveur web
│   └── popote-ffi/            # liaison de popote-core vers le mobile
├── sources/                   # configurations d'adaptateurs par source (TOML)
├── prompts/                   # prompts LLM versionnés
├── data/
│   ├── ingredients/           # dictionnaire d'ingrédients canoniques (versionné à la main)
│   └── pantry.default.toml    # placard de base par défaut
├── app/                       # application mobile
└── docs/
    └── decisions/             # ADR : une fiche par choix structurant
```

---

## 3. Choix technologiques

| Domaine | Choix | Pourquoi | Alternatives écartées |
|---|---|---|---|
| Langage back | **Rust** | Performance, un seul langage pour la CLI, l'API et le cœur partagé avec le mobile. | Python (plus rapide à prototyper, mais pas de partage avec le mobile) |
| Format de recette | **Cooklang** (`.cook`) | Texte brut, lisible, ingrédients balisés (`@œufs{3}`), donc indexables sans ambiguïté. Parseur Rust mature. | JSON maison, schema.org/Recipe (pas de liaison ingrédients ↔ étapes) |
| Parseur Cooklang | crate [`cooklang`](https://crates.io/crates/cooklang) (cooklang-rs) | Parseur officiel de l'écosystème, avec conversion d'unités et mise à l'échelle. | Écrire un parseur maison |
| Base de données | **SQLite** | Un seul fichier, embarquable tel quel sur mobile, parfait pour la synchro par snapshot. FTS5 pour la recherche plein texte. | PostgreSQL (inutile à cette échelle, non embarquable) |
| Accès DB | `sqlx` (SQLite) ou `rusqlite` | `sqlx` : requêtes vérifiées à la compilation et async ; `rusqlite` : plus simple, synchrone (cf. [décisions](#11-décisions-à-prendre)). | ORM lourd (Diesel, SeaORM) |
| CLI | `clap` (derive) | Standard de facto. | — |
| HTTP client | `reqwest` + `tokio` | Standard. Limitation de débit avec `governor`. | — |
| Extraction HTML | `scraper` + lecture du JSON-LD | La plupart des sites publient un bloc `schema.org/Recipe` en JSON-LD. | Analyse du HTML par LLM (lente, fragile) |
| LLM local | **Ollama** (backend MLX sur Apple Silicon) ou **LM Studio**, via une API **compatible OpenAI** | Changer de moteur ou de modèle sans toucher au code. | Appeler llama.cpp en lib (couplage fort) |
| Modèle LLM | **Qwen 3.6 35B-A3B** (MoE, rapide) par défaut ; **Qwen 3.6 27B** dense si la qualité l'exige | Meilleurs compromis qualité/vitesse sur 64 Go fin 2026, bonne maîtrise du français, sortie JSON fiable. À reconfirmer par un banc d'essai (phase 1). | Modèles 70B (≈ 6 tok/s, trop lents pour du volume) |
| Sortie LLM | **JSON contraint par un schéma** (`schemars` → JSON Schema) | Le LLM ne produit jamais de syntaxe Cooklang : Rust la génère. Zéro erreur de syntaxe. | Demander directement du Cooklang au LLM |
| Traduction | **LibreTranslate** (Argos Translate) en local, derrière un trait `Translator` | Hors ligne, gratuit, API HTTP simple. Interchangeable avec une traduction par le LLM. | DeepL / Google (payant, en ligne) |
| API web | **axum** + `tower-http` | Écosystème tokio, ergonomique, performant. | actix-web |
| Documentation API | **OpenAPI** via `utoipa` | Contrat clair pour l'appli et génération de clients. | — |
| Mobile | **À décider** — recommandation : **Flutter + flutter_rust_bridge** | Une seule appli iOS + Android, appelle directement `popote-core`. | Natif Swift/Kotlin + UniFFI ; React Native |
| Logs | `tracing` | Standard, structuré. | — |

---

## 4. Service 1 — Collecteur (CLI)

### Commandes envisagées

```bash
popote source add wikibooks --adapter mediawiki --url https://en.wikibooks.org
popote source analyze https://exemple.org/recette/123   # le LLM propose une config d'adaptateur
popote source list

popote collect [--source <nom>] [--limit 100]   # découvre et aspire (reprend là où il s'était arrêté)
popote process [--stage translate|structure|validate] [--limit 100]
popote process --reprocess --since-prompt v3    # rejoue l'étape LLM avec un nouveau prompt
popote run                                      # collect + process en continu (mode nuit)

popote status                                   # combien de recettes à chaque étape, erreurs
popote review                                   # revue interactive : ingrédients ambigus, recettes douteuses
popote ingredients merge "jambon blanc" jambon  # gestion du dictionnaire
popote export --out popote-v42.db               # snapshot publiable pour l'API
```

### Adaptateurs de source

Plutôt qu'un LLM qui analyse chaque page, chaque famille de source a un **adaptateur** (trait `Source`) :

| Adaptateur | Sources typiques | Découverte | Curseur |
|---|---|---|---|
| `jsonld` | Sites qui publient `schema.org/Recipe` | Sitemap XML | Dernière URL / date du sitemap |
| `mediawiki` | Wikibooks Cookbook, Wikilivres | API MediaWiki (catégories) | `continue` token |
| `themealdb` | TheMealDB | Liste par lettre / catégorie | Dernier `idMeal` |
| `cooklang-git` | Dépôts GitHub de `.cook`, Cooklang Federation | API de recherche / feeds | SHA du dernier commit |
| `huggingface` | Jeux de données (ex. `gossminn/wikibooks-cookbook`) | Fichier JSON | Index de ligne |

`popote source analyze` utilise le LLM **une seule fois par source** pour proposer la correspondance des champs ; tu valides le TOML généré dans `sources/`.

### Pipeline de traitement

Chaque recette avance dans une machine à états stockée en base. Chaque étape est **idempotente** : on peut interrompre et reprendre à tout moment.

```
discovered ─▶ fetched ─▶ extracted ─▶ translated ─▶ structured ─▶ validated ─▶ published
                │            │             │              │             │
                └────────────┴─────────────┴──────────────┴─────────────┴──▶ failed (avec raison, rejouable)
                                                                         └──▶ rejected (qualité insuffisante, doublon)
```

| Étape | Ce qu'elle fait | Outil |
|---|---|---|
| `fetched` | Télécharge et stocke le **brut** (+ hash SHA-256 pour détecter les changements). | `reqwest` |
| `extracted` | Extrait titre, ingrédients, étapes, temps, portions dans la langue source. | Adaptateur |
| `translated` | Traduit vers le français (si la source n'est pas en français). | `Translator` |
| `structured` | Le LLM nettoie, corrige, normalise : nom canonique des ingrédients, quantités, unités, étapes reformulées, tags, difficulté. **Sortie JSON** validée par schéma. | LLM local |
| `validated` | Rust génère le `.cook`, le **reparse** avec `cooklang`, vérifie la cohérence (chaque ingrédient est utilisé dans une étape, unités converties en métrique…). En cas d'échec : retour au LLM avec l'erreur (3 essais max). | `cooklang` |
| `published` | Indexe les ingrédients, détecte les doublons, calcule un score de qualité. | `popote-core` |

### Schéma de sortie du LLM (simplifié)

```json
{
  "titre": "Galette complète",
  "portions": 2,
  "temps_preparation_min": 10,
  "temps_cuisson_min": 10,
  "difficulte": "facile",
  "tags": ["crêpe", "salé", "bretagne"],
  "ingredients": [
    { "id": "i1", "canonique": "farine de sarrasin", "texte": "farine de sarrasin", "quantite": 125, "unite": "g" },
    { "id": "i2", "canonique": "oeuf", "texte": "œufs", "quantite": 3, "unite": null },
    { "id": "i3", "canonique": "jambon", "texte": "tranches de jambon", "quantite": 2, "unite": null }
  ],
  "etapes": [
    { "texte": "Mélanger {i1} avec 25 cl d'eau et une pincée de sel.", "minuteur_min": null },
    { "texte": "Cuire la galette, casser {i2} au centre et ajouter {i3}.", "minuteur_min": 3 }
  ]
}
```

Rust transforme `{i1}` en `@farine de sarrasin{125%g}`, ce qui donne un `.cook` valide par construction.

### Configuration (`popote.toml`)

```toml
[database]
path = "data/popote.db"

[llm]
# n'importe quel serveur compatible OpenAI
base_url   = "http://localhost:11434/v1"   # Ollama ; LM Studio : http://localhost:1234/v1
model      = "qwen3.6:35b-a3b"
temperature = 0.2
max_retries = 3
prompt_version = "v1"

[translation]
provider = "libretranslate"                 # "libretranslate" | "llm" | "none"
base_url = "http://localhost:5000"

[collect]
user_agent = "PopoteBot/0.1 (+contact@exemple.fr)"
requests_per_second = 1
respect_robots_txt = true

[[sources]]
name    = "wikibooks-cookbook"
adapter = "mediawiki"
url     = "https://en.wikibooks.org/w/api.php"
category = "Category:Recipes"
lang    = "en"
license = "CC BY-SA 4.0"

[[sources]]
name    = "themealdb"
adapter = "themealdb"
url     = "https://www.themealdb.com/api/json/v1/1"
lang    = "en"
license = "TheMealDB — usage dev uniquement (voir §8)"
enabled = false
```

### Normalisation des ingrédients

Il s'agit du point le plus délicat du projet, car la correspondance « j'ai des œufs » ↔ recette en dépend.

- `data/ingredients/*.toml` : dictionnaire **canonique** versionné (id, nom, catégorie, synonymes, parent, indication `placard`).
- Exemple : `oeuf` ← « œufs », « oeuf », « œuf entier » ; `jaune-oeuf` a pour parent `oeuf`.
- Le LLM propose un nom canonique ; s'il est inconnu, il est mis en **file de revue** (`popote review`) plutôt que créé automatiquement.

### Performance attendue

Ordre de grandeur sur le M5 64 Go : ~1 000 tokens générés par recette.
- Qwen 3.6 27B dense (~25 tok/s) : ~40 s/recette, soit ~2 000 recettes/jour.
- Qwen 3.6 35B-A3B (MoE) : nettement plus rapide.

À mesurer en phase 1.

---

## 5. Service 2 — API web

Inspirée de TheMealDB (filtre par ingrédient, endpoint aléatoire), de Spoonacular (ingrédients utilisés / manquants) et de la Cooklang Federation (requêtes par champ). Le contrat OpenAPI est exposé sur `/openapi.json`.

```
GET  /v1/recipes?q=&ingredients=&tags=&max_time=&difficulty=&page=&per_page=
GET  /v1/recipes/{id}                 # JSON structuré + .cook + attribution
GET  /v1/recipes/{id}.cook            # texte Cooklang brut
POST /v1/roll                         # le lancer de dé
GET  /v1/ingredients?q=               # autocomplétion (synonymes inclus)
GET  /v1/ingredients/{id}
GET  /v1/tags
GET  /v1/pantry/default               # placard de base proposé

GET  /v1/sync/manifest                # { version, checksum, taille, date }
GET  /v1/sync/snapshot                # base SQLite complète (gzip)
GET  /v1/sync/delta?since=<version>   # ajouts / modifications / suppressions
```

Exemple de lancer de dé :

```json
POST /v1/roll
{
  "have":   ["oeuf", "jambon", "carotte"],
  "pantry": ["sel", "poivre", "huile", "beurre", "farine", "lait"],
  "max_missing": 1,
  "locked": ["carotte"],
  "filters": { "max_time": 30, "difficulty": ["facile"] },
  "seed": 1234
}
```

```json
{
  "recipe": { "id": "galette-complete", "title": "Galette complète", "...": "..." },
  "match": {
    "used":    ["oeuf", "jambon"],
    "unused":  ["carotte"],
    "from_pantry": ["farine", "sel"],
    "missing": ["farine de sarrasin"],
    "score": 0.74
  },
  "rolls_pool_size": 37
}
```

---

## 6. Service 3 — Application mobile

- **Hors ligne d'abord** : la base SQLite est embarquée et synchronisée (snapshot au premier lancement, puis deltas).
- Le tirage est exécuté **en local** par `popote-core` via `popote-ffi`, avec exactement le même algorithme que l'API.
- Écrans du MVP :
  1. **Mes ingrédients** : saisie avec autocomplétion.
  2. **Le dé** : animation, secouer pour lancer.
  3. **La recette** : ingrédients (utilisés, placard, manquants), étapes, minuteurs.
  4. **Mon placard** : réglages.
- Plus tard : favoris, historique, relances limitées, mode défi, liste de courses.

### Algorithme de tirage (dans `popote-core`)

1. **Filtrer** : recettes dont tous les ingrédients sont dans `have ∪ pantry`, à `max_missing` près, qui respectent les ingrédients verrouillés et les filtres.
2. **Noter** chaque candidate, par exemple :
   `score = 0,6 × (part des ingrédients saisis utilisés) − 0,3 × (nb manquants) + 0,1 × qualité`
3. **Tirer** au hasard parmi les candidates, avec une probabilité proportionnelle à `score^k` (k règle le dosage entre surprise et pertinence).
4. Renvoyer la recette et le détail de la correspondance.

---

## 7. Modèle de données

Schéma SQLite indicatif (les migrations vivront dans `crates/popote-db/migrations/`) :

```sql
-- Sources configurées
CREATE TABLE sources (
  id            INTEGER PRIMARY KEY,
  name          TEXT UNIQUE NOT NULL,
  adapter       TEXT NOT NULL,
  config_json   TEXT NOT NULL,
  lang          TEXT NOT NULL,
  license       TEXT NOT NULL,
  attribution   TEXT,
  cursor        TEXT,                 -- position de reprise propre à l'adaptateur
  updated_at    TEXT NOT NULL
);

-- Éléments bruts et état du pipeline
CREATE TABLE raw_items (
  id            INTEGER PRIMARY KEY,
  source_id     INTEGER NOT NULL REFERENCES sources(id),
  external_id   TEXT NOT NULL,
  url           TEXT,
  content       BLOB NOT NULL,        -- brut (HTML / JSON / .cook)
  content_hash  TEXT NOT NULL,
  extracted_json   TEXT,
  translated_json  TEXT,
  structured_json  TEXT,
  stage         TEXT NOT NULL,        -- discovered | fetched | extracted | ... | failed | rejected
  error         TEXT,
  attempts      INTEGER NOT NULL DEFAULT 0,
  prompt_version TEXT,
  model         TEXT,
  updated_at    TEXT NOT NULL,
  UNIQUE (source_id, external_id)
);

-- Recettes publiées
CREATE TABLE recipes (
  id            TEXT PRIMARY KEY,     -- slug
  raw_item_id   INTEGER REFERENCES raw_items(id),
  title         TEXT NOT NULL,
  cook          TEXT NOT NULL,        -- source de vérité, format Cooklang
  servings      INTEGER,
  prep_min      INTEGER,
  cook_min      INTEGER,
  difficulty    TEXT,
  quality       REAL,
  author        TEXT,
  source_url    TEXT,
  license       TEXT NOT NULL,
  version       INTEGER NOT NULL,     -- version de la base à laquelle la recette a changé
  deleted       INTEGER NOT NULL DEFAULT 0
);

-- Dictionnaire d'ingrédients
CREATE TABLE ingredients (
  id            TEXT PRIMARY KEY,     -- ex. "oeuf"
  name          TEXT NOT NULL,        -- ex. "œuf"
  category      TEXT,
  parent_id     TEXT REFERENCES ingredients(id),
  is_pantry     INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE ingredient_aliases (
  alias         TEXT PRIMARY KEY,     -- normalisé (minuscules, sans accents)
  ingredient_id TEXT NOT NULL REFERENCES ingredients(id)
);

-- Index de correspondance
CREATE TABLE recipe_ingredients (
  recipe_id     TEXT NOT NULL REFERENCES recipes(id),
  ingredient_id TEXT NOT NULL REFERENCES ingredients(id),
  quantity      REAL,
  unit          TEXT,
  optional      INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (recipe_id, ingredient_id)
);
CREATE INDEX idx_ri_ingredient ON recipe_ingredients(ingredient_id);

CREATE TABLE recipe_tags (recipe_id TEXT, tag TEXT, PRIMARY KEY (recipe_id, tag));

-- Recherche plein texte
CREATE VIRTUAL TABLE recipes_fts USING fts5(title, cook, content='recipes', tokenize='unicode61 remove_diacritics 2');
```

La base **publiée** (snapshot vers l'API et le mobile) ne contient que `recipes`, `ingredients`, `ingredient_aliases`, `recipe_ingredients`, `recipe_tags` et la FTS, sans le brut.

---

## 8. Sources de recettes et licences

| Source | Langue | Licence | Usage prévu |
|---|---|---|---|
| [Wikibooks Cookbook](https://en.wikibooks.org/wiki/Cookbook:Table_of_Contents) (+ dump [HF `gossminn/wikibooks-cookbook`](https://huggingface.co/datasets/gossminn/wikibooks-cookbook)) | EN | CC BY-SA 4.0 | ✅ Source principale de départ |
| [Wikilivres — Livre de cuisine](https://fr.wikibooks.org/) | FR | CC BY-SA | ✅ À évaluer (volume) |
| Cuisine-libre.fr | FR | CC BY-SA (à vérifier) | 🔍 Vérifier l'existence et les conditions |
| [Cooklang Federation](https://recipes.cooklang.org) | surtout EN | variable selon le dépôt | ⚠️ Seulement les dépôts avec licence explicite |
| [TheMealDB](https://www.themealdb.com) | EN | clé de test gratuite pour le développement ; devenir supporter pour publier | 🧪 Prototypage uniquement |
| Wikisource (livres anciens, domaine public) | FR | Domaine public | 🔍 Style daté, à moderniser par le LLM |
| RecipeNLG, Recipe1M+ | EN | inconnue / recherche | ❌ Exclus |
| Marmiton, 750g, etc. | FR | propriétaire | ❌ Exclus |

**Obligations CC BY-SA** : chaque recette garde l'auteur, l'URL source et la licence, affichés dans l'appli ; la base dérivée est elle-même diffusée sous **CC BY-SA 4.0**.

**Bonnes pratiques de collecte** : respecter `robots.txt`, limiter le débit (1 requête par seconde par défaut), utiliser un User-Agent identifiable, mettre en cache.

> ⚠️ Ceci n'est pas un avis juridique. Vérifier les conditions de chaque source avant de publier la base ou l'application.

---

## 9. Démarrer

### Prérequis (macOS, Apple Silicon)

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup default stable

# SQLite CLI (pratique pour inspecter la base)
brew install sqlite

# LLM local : Ollama (ou LM Studio, au choix)
brew install ollama
ollama serve &                       # API sur http://localhost:11434
ollama pull qwen3.6:35b-a3b          # modèle par défaut (MoE, rapide)
ollama pull qwen3.6:27b              # modèle dense, pour comparaison

# Traduction locale : LibreTranslate (Python ≥ 3.10)
pipx install libretranslate
libretranslate --load-only en,fr     # API sur http://localhost:5000
#   ou : docker run -p 5000:5000 libretranslate/libretranslate --load-only en,fr
```

> Les noms exacts des modèles évoluent vite : vérifier avec `ollama list` / le catalogue Ollama, et **tester la sortie JSON structurée** avant de lancer un gros traitement (certaines builds MLX l'ont eue cassée).

### Vérifications rapides

```bash
# Le LLM répond-il en JSON contraint ?
curl -s http://localhost:11434/v1/chat/completions -H 'Content-Type: application/json' -d '{
  "model": "qwen3.6:35b-a3b",
  "messages": [{"role":"user","content":"Donne 2 ingrédients d une crêpe"}],
  "response_format": {"type":"json_schema","json_schema":{"name":"x","schema":{
    "type":"object","properties":{"ingredients":{"type":"array","items":{"type":"string"}}},
    "required":["ingredients"]}}}
}' | jq .choices[0].message.content

# La traduction fonctionne-t-elle ?
curl -s -X POST http://localhost:5000/translate -H 'Content-Type: application/json' \
  -d '{"q":"Whisk the eggs and fold in the flour.","source":"en","target":"fr"}'
```

### Initialiser le workspace (phase 0)

```bash
cargo new --lib crates/popote-core
cargo new --lib crates/popote-db
cargo new --bin crates/popote-collector
cargo new --bin crates/popote-api
cp popote.example.toml popote.toml
cargo run -p popote-collector -- --help
```

---

## 10. Plan d'implémentation

Chaque phase se termine par un **livrable démontrable**. Les cases ⚖️ signalent une décision à prendre (détaillée au §11 et à consigner dans `docs/decisions/`).

### Phase 0 — Fondations (≈ 1 semaine)
- [ ] Workspace Cargo, CI locale (`cargo fmt`, `clippy`, `test`), `.gitignore`, licences.
- [ ] ⚖️ D1 `sqlx` ou `rusqlite`.
- [ ] `popote-db` : migrations du schéma §7.
- [ ] `popote-core` : types `Recipe`, `Ingredient`, intégration du crate `cooklang` (parse et génération).
- [ ] Squelette de la CLI `popote` avec `clap` et chargement de `popote.toml`.
- **Livrable** : `popote status` lit une base vide et affiche les compteurs.

### Phase 1 — Banc d'essai LLM et traduction (≈ 1 semaine) — *la plus importante*
- [ ] 50 recettes de référence (EN) choisies à la main dans Wikibooks, avec le résultat attendu en français.
- [ ] Client LLM compatible OpenAI avec `response_format` JSON Schema (`schemars`).
- [ ] Trait `Translator` + implémentations `libretranslate`, `llm`, `none`.
- [ ] Comparer : (a) LibreTranslate puis LLM, (b) LLM seul ; modèle 27B dense vs 35B-A3B. Mesurer qualité, vitesse et taux de JSON valide.
- [ ] ⚖️ D2 Stratégie de traduction. ⚖️ D3 Modèle par défaut.
- **Livrable** : rapport `docs/decisions/0002-llm-benchmark.md` avec des chiffres.

### Phase 2 — Pipeline de collecte de bout en bout (≈ 2 semaines)
- [ ] Trait `Source` + adaptateur `huggingface` (dump Wikibooks, le plus simple), puis `mediawiki`.
- [ ] Machine à états, curseurs, reprise après interruption, nouvelles tentatives.
- [ ] Étapes `extract`, `translate`, `structure`, `validate` (génération du `.cook` et reparse).
- [ ] `popote run` en tâche de fond (mode nuit) + journal `tracing`.
- **Livrable** : 100 recettes Wikibooks en français, au format `.cook` valide, dans `popote.db`.

### Phase 3 — Ingrédients et qualité (≈ 2 semaines)
- [ ] Dictionnaire canonique initial (~300 ingrédients courants) dans `data/ingredients/`.
- [ ] Résolution des alias + file de revue + commande `popote review` (TUI simple).
- [ ] Détection des doublons (titre normalisé + similarité des ensembles d'ingrédients).
- [ ] Score de qualité (complétude, cohérence, longueur, ingrédients inconnus).
- [ ] ⚖️ D4 Liste par défaut du placard de base.
- **Livrable** : 500 recettes publiées, 0 ingrédient non résolu.

### Phase 4 — Algorithme de tirage (≈ 1 semaine)
- [ ] `popote-core::roll` : filtrage, score, tirage pondéré, graine reproductible.
- [ ] Commande `popote roll oeuf jambon carotte` pour jouer depuis le terminal.
- [ ] Ajuster les pondérations à la main sur des cas réels.
- **Livrable** : le dé fonctionne dans le terminal et les résultats sont jugés « sympas ».

### Phase 5 — API (≈ 1 à 2 semaines)
- [ ] `popote export` : snapshot versionné et allégé.
- [ ] `popote-api` (axum) : endpoints §5, OpenAPI avec `utoipa`, CORS, compression.
- [ ] Synchronisation : manifeste, snapshot, delta.
- [ ] ⚖️ D5 Hébergement (VPS, Fly.io, Raspberry Pi…).
- **Livrable** : API déployée, documentation OpenAPI consultable.

### Phase 6 — Application mobile, MVP (≈ 3 à 4 semaines)
- [ ] ⚖️ D6 Framework mobile ; ⚖️ D7 iOS, Android ou les deux.
- [ ] `popote-ffi` + liaison avec l'appli.
- [ ] Base locale + synchronisation au démarrage.
- [ ] Les 4 écrans du §6, animation du dé.
- **Livrable** : appli installable sur ton téléphone (TestFlight / APK).

### Phase 7 — Enrichissement continu
- [ ] Nouvelles sources (Wikilivres FR, Cooklang Federation filtrée, Wikisource).
- [ ] Adaptateur `jsonld` générique + `popote source analyze`.
- [ ] Fonctionnalités fun : verrouillage, relances limitées, mode défi, favoris.
- [ ] Publication de la base (CC BY-SA) et de l'appli sur les stores.

---

## 11. Décisions à prendre

| # | Décision | Options | Recommandation actuelle | Quand |
|---|---|---|---|---|
| D1 | Accès SQLite | `sqlx` / `rusqlite` | `rusqlite` pour la CLI et le mobile (synchrone, simple, compile partout) ; `sqlx` acceptable côté API | Phase 0 |
| D2 | Traduction | Outil dédié puis LLM / LLM seul | Trancher par le banc d'essai | Phase 1 |
| D3 | Modèle LLM | Qwen 3.6 35B-A3B / 27B dense / autre | 35B-A3B si la qualité suit | Phase 1 |
| D4 | Placard par défaut | — | sel, poivre, huile, beurre, farine, sucre, lait, ail, oignon | Phase 3 |
| D5 | Hébergement de l'API | VPS / PaaS / auto-hébergé | Le plus simple possible : la base est en lecture seule | Phase 5 |
| D6 | Framework mobile | Flutter + flutter_rust_bridge / natif + UniFFI / React Native | Flutter | Phase 6 |
| D7 | Plateformes | iOS / Android / les deux | — | Phase 6 |
| D8 | Licence du code | MIT / Apache-2.0 / AGPL | MIT ou Apache-2.0 (code), CC BY-SA 4.0 (données) | Phase 0 |
| D9 | Langue des identifiants | Code et schéma en anglais, contenu en français | Code en anglais, données en français | Phase 0 |

Format conseillé pour les ADR (`docs/decisions/NNNN-titre.md`) : **Contexte → Options → Décision → Conséquences**.

---

## 12. Glossaire

- **Cooklang** : langage de balisage texte pour recettes ([cooklang.org](https://cooklang.org)). `@ingrédient{qté%unité}`, `#ustensile{}`, `~{durée%unité}`.
- **Placard de base** : ingrédients supposés toujours disponibles, ignorés dans la correspondance.
- **Ingrédient canonique** : identifiant unique d'un ingrédient (`oeuf`) auquel se rattachent tous ses alias.
- **Snapshot / delta** : copie complète de la base publiée / différences depuis une version donnée.
- **MoE** (*Mixture of Experts*) : architecture de LLM qui n'active qu'une partie de ses paramètres à chaque token, d'où une génération plus rapide.
