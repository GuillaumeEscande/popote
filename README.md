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

- **Qualité plutôt que quantité** : 500 recettes fiables valent mieux que 2 millions douteuses. On ne garde donc **que les 2 000 recettes les mieux notées de chaque base** (voir [§4](#sélection--2-000-recettes-au-plus-par-base)).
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
│   ├── popote-store/          # base du pipeline : étapes, artefacts
│   ├── popote-catalog/        # catalogue publié et export en lecture seule
│   ├── popote-sources/        # adaptateurs de sources
│   ├── popote-llm/            # appels au LLM local
│   ├── popote-pipeline/       # étapes de traitement
│   ├── popote-query/          # dé et adaptation de recettes, partagés par la CLI et l'API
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
| Modèle LLM | **Qwen 4 35B-A3B** (MoE, rapide) par défaut, voir l'[ADR 0002](docs/decisions/0002-traduction-et-modele.md) ; Qwen 3.6 35B-A3B auparavant | Meilleurs compromis qualité/vitesse sur 64 Go fin 2026, bonne maîtrise du français, sortie JSON fiable. À reconfirmer par un banc d'essai (phase 1). | Modèles 70B (≈ 6 tok/s, trop lents pour du volume) |
| Sortie LLM | **JSON contraint par un schéma** (`schemars` → JSON Schema) | Le LLM ne produit jamais de syntaxe Cooklang : Rust la génère. Zéro erreur de syntaxe. | Demander directement du Cooklang au LLM |
| Traduction | **LibreTranslate** (Argos Translate) en local, derrière un trait `Translator` | Hors ligne, gratuit, API HTTP simple. Interchangeable avec une traduction par le LLM. | DeepL / Google (payant, en ligne) |
| API web | **axum** + `tower-http` | Écosystème tokio, ergonomique, performant. | actix-web |
| Documentation API | **OpenAPI** via `utoipa` | Contrat clair pour l'appli et génération de clients. | — |
| Mobile | **À décider** — recommandation : **Flutter + flutter_rust_bridge** | Une seule appli iOS + Android, appelle directement `popote-core`. | Natif Swift/Kotlin + UniFFI ; React Native |
| Logs | `tracing` | Standard, structuré. | — |

---

## 4. Service 1 — Collecteur (CLI)

> **Architecture détaillée** : [ADR 0001 — étapes découplées, artefacts versionnés](docs/decisions/0001-architecture-pipeline.md).

### Commandes (implémentées)

```bash
popote init                                     # crée les bases, enregistre les sources et le placard
popote sources                                  # sources configurées et avancement de la découverte
popote collect [-s <source>…] [-l 50]           # découvre de nouveaux items (reprend au curseur)
popote select [-s <source>] [--max 2000]        # classe les recettes extraites et retient les N mieux notées par base
popote run [-s <source>…] [-l 20]               # découverte + toutes les étapes jusqu'à épuisement (mode nuit)
popote stage list                               # étapes et version courante (empreinte du prompt + modèle)
popote stage run structure [-l 100]             # vide la file d'une seule étape
popote stage requeue structure                  # rejoue ce qui est obsolète pour la version courante
popote stage requeue structure --failed         # ne rejoue que les échecs (--rejected : les rejets)
popote status                                   # ok / rejetés ou hors quota / échecs, par source × étape
popote list | search tarte | show <id> --trace  # catalogue publié ; historique du pipeline d'un item
popote roll oeufs jambon fromage [--seed 42]    # 🎲 le dé
popote ingredients [--review] | ingredients merge <de> <vers> | ingredients ok <id>
popote ingredients classify [-l 400]          # LLM : catégorie + parent générique (emmental → fromage)
popote ingredients rebuild | ingredients prune  # re-rattache toutes les recettes (sans LLM) / purge les orphelins
popote ingredients set fromage-blanc produit_laitier --root   # correction manuelle (ou --parent <id>)
popote ingredients allergens                    # LLM : allergènes majeurs (en plus de ceux déduits du nom)
popote export --out popote-v42.db               # snapshot publiable pour l'API (règles validées seulement)

# Alternatives d'ingrédients (Phase 8)
popote show <id> --without glucose,oeufs        # recette adaptée à l'affichage, jamais enregistrée
popote show <id> --diet vegan [--have compote]  # régimes : sans-oeuf, sans-gluten, sans-lactose, vegetarien…
popote roll oeufs farine --diet sans-lactose    # le dé remplace ce que le régime interdit
popote roll chocolat oeufs --no-substitutes     # dé sans adaptations
popote substitutes load                         # charge data/substitutions/*.toml (règles relues, versionnées)
popote substitutes list [--from beurre] [--status proposed]
popote substitutes add glucose sucre --roles sucrant --exclude caramel --confidence 0.85
popote substitutes propose [-l 200]             # le LLM propose des règles pour les ingrédients fréquents
popote substitutes review --open                # page web locale de relecture (valider / corriger / rejeter)
popote substitutes stats                        # couverture des rôles, règles par statut
```

Pas encore implémenté : `source analyze` (le LLM propose une config d'adaptateur) et `review` (TUI de revue). Démo : [`demo/prepare.sh`](demo/prepare.sh) puis [`demo/demo.sh`](demo/demo.sh).

### Adaptateurs de source

Plutôt qu'un LLM qui analyse chaque page, chaque famille de source a un **adaptateur** (trait `Source`) :

| Adaptateur | Sources typiques | Découverte | Curseur | Signal de classement |
|---|---|---|---|---|
| `jsonld` | Sites qui publient `schema.org/Recipe` | Sitemap XML | Dernière URL / date du sitemap | `aggregateRating` (`ratingValue`, `ratingCount`) |
| `mediawiki` | Wikibooks Cookbook, Wikilivres | API MediaWiki (catégories) | `continue` token | Pages vues sur 12 mois (API Wikimedia Pageviews) |
| `themealdb` | TheMealDB | Liste par lettre / catégorie | Dernier `idMeal` | Aucun (base de quelques centaines : tout est pris) |
| `cooklang-git` | Dépôts GitHub de `.cook`, Cooklang Federation | API de recherche / feeds | SHA du dernier commit | Étoiles du dépôt, puis pré-score |
| `huggingface` | Jeux de données (ex. `gossminn/wikibooks-cookbook`) | Fichier JSON | Index de ligne | Colonnes de note / d'avis déclarées dans la config de la source, sinon pré-score |

`popote source analyze` utilise le LLM **une seule fois par source** pour proposer la correspondance des champs (y compris les champs de note) ; tu valides le TOML généré dans `sources/`.

### Sélection : 2 000 recettes au plus par base

Pour limiter le volume (et le temps de calcul du LLM), on ne traite que **les 2 000 recettes les mieux notées de chaque base**. Les étapes peu coûteuses (`fetched`, `extracted`) portent sur toute la base ; les étapes coûteuses (traduction, LLM) ne portent que sur les recettes retenues.

- **Unité du plafond** : une base, au sens du [recensement](docs/bases-de-recettes-par-pays.md). Une base multi-pays compte comme **une base par pays** (ex. un fichier CulturalGround par pays, une cuisine nationale du Wikibooks Cookbook), pour qu'un pays ne mange pas le quota des autres.
- **Petites bases** : si une base compte 2 000 recettes ou moins, elle est prise en entier et le classement ne sert qu'à l'ordre de traitement.
- **Classement**, du signal le plus fiable au moins fiable (le premier disponible est utilisé) :
  1. **Note moyenne des utilisateurs**, corrigée par le nombre d'avis (moyenne bayésienne, pour qu'une seule note de 5/5 ne passe pas devant 4,7/5 sur 800 avis) :
     `score = (v / (v + m)) × R + (m / (v + m)) × C`
     avec `R` la note de la recette ramenée sur [0, 1], `v` son nombre d'avis, `C` la note moyenne de la base et `m` le nombre médian d'avis par recette de la base.
  2. **Signal de popularité** sans note : « j'aime », favoris, pages vues, étoiles du dépôt (classement sur `log(1 + n)`).
  3. **Pré-score de qualité** calculé par Rust sur l'extraction, sans LLM : présence des quantités, des temps, des portions, nombre d'étapes et d'ingrédients raisonnable. C'est le seul critère pour les livres anciens et les wikis sans statistiques.
- **Remplacement** : le quota compte les recettes **publiées**. Si une recette retenue est rejetée (doublon, qualité insuffisante) ou échoue définitivement, la suivante dans le classement prend sa place.
- **Rien n'est jeté** : les recettes hors quota passent à l'état `skipped` avec leur brut. Relever le plafond (`popote select --max 3000`) les reprend sans recollecter.

### Pipeline de traitement

Chaque recette avance dans une machine à états stockée en base. Chaque étape est **idempotente** : on peut interrompre et reprendre à tout moment.

```
discovered ─▶ fetched ─▶ extracted ─▶ selected ─▶ translated ─▶ structured ─▶ validated ─▶ published
                │            │            │             │              │             │
                │            │            └──▶ skipped (hors quota, repêchable)       │
                └────────────┴─────────────────────────┴──────────────┴─────────────┴──▶ failed (avec raison, rejouable)
                                                                                      └──▶ rejected (qualité insuffisante, doublon)
```

| Étape | Ce qu'elle fait | Outil |
|---|---|---|
| `fetched` | Télécharge et stocke le **brut** (+ hash SHA-256 pour détecter les changements). | `reqwest` |
| `extracted` | Extrait titre, ingrédients, étapes, temps, portions dans la langue source, ainsi que la **note, le nombre d'avis ou la popularité** quand la source les fournit. | Adaptateur |
| `selected` | Classe les recettes extraites de chaque base et retient les **2 000 premières** ; les autres passent en `skipped`. Remplace les recettes `rejected` ou `failed` par les suivantes du classement. | `popote-core` |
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

Fichier complet et commenté : [`popote.example.toml`](popote.example.toml), à copier en `popote.toml` (non versionné). Extrait :

```toml
[paths]
pipeline_db = "data/pipeline.db"   # état du pipeline : items, artefacts, file de tâches
blobs       = "data/blobs"         # bruts et sorties d'étapes (zstd, adressés par contenu)
catalog     = "data/popote.db"     # base publiée

[llm]
dialect     = "ollama"             # "ollama" (API native, mode réflexion désactivé) | "openai"
base_url    = "http://localhost:11434"
model       = "qwen4:35b-a3b"
constrained = false                # sortie JSON contrainte (non supportée par les runners MLX d'Ollama)
parallel    = 2
structure_prompt = "v2"            # prompts/structure.v2.md ; l'empreinte du fichier entre dans la version d'étape

[translation]
provider = "llm"                   # "none" | "llm" (LibreTranslate : à venir)

[collect]
user_agent = "PopoteBot/0.1 (+https://github.com/GuillaumeEscande/popote)"
requests_per_second = 1.0          # par hôte

[select]
max_recipes_per_source = 2000      # décision D10
split_by = "country"

[[sources]]
name    = "wikilivres"
adapter = "mediawiki"              # metro | mediawiki | sitemap (+ schema.org, option Wayback)
api     = "https://fr.wikibooks.org/w/api.php"
prefix  = "Livre de cuisine/"
rank_by = "pageviews"              # auto | rating | popularity | pageviews | prescore
lang    = "fr"
license = "CC BY-SA 4.0"
```

Adaptateurs prévus mais pas encore écrits : `huggingface` (avec `rating_field`, `rating_count_field`, `rating_scale`), `themealdb` et `cooklang-git`.

### Normalisation des ingrédients

Il s'agit du point le plus délicat du projet, car la correspondance « j'ai des œufs » ↔ recette en dépend.

- `data/ingredients/*.toml` : dictionnaire **canonique** versionné (id, nom, catégorie, synonymes, parent, indication `placard`).
- Exemple : `oeuf` ← « œufs », « oeuf », « œuf entier » ; `jaune-oeuf` a pour parent `oeuf`.
- Le LLM propose un nom canonique ; s'il est inconnu, il est mis en **file de revue** (`popote review`) plutôt que créé automatiquement.

### Performance attendue

Ordre de grandeur sur le M5 64 Go : ~1 000 tokens générés par recette.
- Qwen 3.6 27B dense (~25 tok/s) : ~40 s/recette, soit ~2 000 recettes/jour.
- Qwen 3.6 35B-A3B (MoE) : nettement plus rapide.

Avec le plafond de 2 000 recettes par base, une base pleine représente donc **environ une nuit et une journée** de traitement avec le modèle dense, moins avec le MoE. Une vingtaine de bases retenues donnent quelques dizaines de milliers de recettes, soit quelques semaines de calcul.

À mesurer en phase 1.

---

## 5. Service 2 — API web

`popote-api` sert un **export** du catalogue (`popote export`) en lecture seule. SQLite lit sur le disque les seules pages utiles : environ 10 Mo de RAM au repos, quelle que soit la taille de la base.

```bash
popote export --out popote.db                   # la base à servir (pas data/popote.db, qui est refusée)
cargo run --release -p popote-api -- --db popote.db --listen 127.0.0.1:8080
curl 'http://127.0.0.1:8080/v1/recipes?q=gateau&diets=sans-gluten&max_minutes=60'
curl -H 'content-type: application/json' -d '{"have":["oeufs","jambon","fromage"]}' http://127.0.0.1:8080/v1/roll
```

```
GET  /v1/recipes?q=&ingredients=&course=&difficulty=&tag=&source=&max_minutes=&diets=&sort=&cursor=&limit=
GET  /v1/recipes/{id}                 # ingrédients, étapes, minuteurs, source, auteur et licence
GET  /v1/recipes/{id}?without=&diets=&have=&pantry=   # la même, adaptée
GET  /v1/recipes/{id}.cook            # texte Cooklang
POST /v1/roll                         # le dé : { have, pantry?, diets?, seed?, substitutes? }
GET  /v1/ingredients?q=               # autocomplétion, synonymes inclus
GET  /v1/pantry                       # placard proposé par défaut
GET  /v1/facets                       # types de plats, tags, régimes et sources, avec leurs compteurs
GET  /v1/stats
GET  /healthz
GET  /openapi.json                    # le contrat complet
```

- **Pagination** : renvoyer dans `cursor` la valeur `next` de la page précédente, avec les mêmes filtres.
- **Dé partageable** : même saisie, même `seed` et même base donnent le même résultat.
- **Erreurs** : `{"error": {"code": "introuvable", "message": "…"}}`.
- **Mise à jour** : copier la nouvelle base sous un autre nom dans le même dossier, puis la renommer. L'API la charge en quelques secondes, sans redémarrage ; un fichier invalide est ignoré et l'ancienne base reste en service.
- **Régimes** : les allergènes sont estimés automatiquement. Une recette dont un ingrédient n'a pas été vérifié ne passe aucun filtre de régime, mais cela ne remplace pas une vérification en cas d'allergie.

Chaque option de la ligne de commande existe en variable d'environnement (`popote-api --help`) :

| Variable | Défaut | Rôle |
|---|---|---|
| `POPOTE_DB` | `/data/popote.db` | Base à servir |
| `POPOTE_LISTEN` | `0.0.0.0:8080` | Adresse d'écoute |
| `POPOTE_WORKERS` | 4 | Requêtes traitées en même temps |
| `POPOTE_CACHE_KIB` | 8192 | Cache SQLite de chaque connexion |
| `POPOTE_RATE_PER_MINUTE` | 240 | Jetons rendus par minute à chaque adresse IP (0 : pas de limite). Une liste en coûte 2, un dé 5, le reste 1 |
| `POPOTE_RATE_BURST` | 120 | Jetons disponibles d'un coup |
| `POPOTE_WEB` | aucun (`/web` dans l'image) | Application web compilée, servie à la racine |
| `POPOTE_TRUSTED_PROXIES` | réseaux privés | Proxys dont l'en-tête `X-Forwarded-For` est cru |

### Application web

Le dé, la recherche, la recette (portions, minuteurs, remplacement d'un ingrédient) et le placard, dans le navigateur, sans compte : les réglages restent dans le navigateur. Vue 3 + Vite + TypeScript, dans [`web/`](web/). L'API la sert à la racine avec `--web web/dist` (déjà fait dans l'image Docker).

```bash
cd web && npm ci
npm run dev                 # http://localhost:5173, relaie l'API lancée sur le port 8080
npm run build               # web/dist
npm run test:e2e            # compile, puis teste avec Playwright contre la vraie API et une base de test
npm run api:types           # régénère src/schema.d.ts depuis /openapi.json (API lancée)
```

Déploiement sur un NAS avec Docker : [docs/deploiement-nas.md](docs/deploiement-nas.md). Image : `ghcr.io/guillaumeescande/popote-api`.

Prévu avec l'application mobile : les routes de synchronisation (`/v1/sync/manifest`, `/snapshot`, `/delta`).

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
  country       TEXT,                 -- pays (ISO 3166-1), pour le plafond des bases multi-pays
  rating        REAL,                 -- note moyenne ramenée sur [0, 1], si la source en a une
  rating_count  INTEGER,              -- nombre d'avis
  popularity    INTEGER,              -- « j'aime », favoris, pages vues… si pas de note
  rank_score    REAL,                 -- score de classement calculé par `popote select`
  rank          INTEGER,              -- rang dans sa base (1 = meilleure)
  stage         TEXT NOT NULL,        -- discovered | fetched | extracted | selected | skipped | ... | failed | rejected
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
  source_rating REAL,                 -- note d'origine sur [0, 1] (peut entrer dans le score de tirage)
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

**Sources configurées** (`popote.example.toml`) : METRO (data.gouv), Wikilivres, Wikisource « 350 recettes », Cuisine Libre (Internet Archive), Wikibooks en/de/it/es/pt/pl, PyThaiNLP thai_food (CC0). Le jeu Hugging Face RecetasSomosNLP est configuré mais **désactivé** : licence des contenus d'origine à vérifier. Recensement complet : [docs/bases-de-recettes-par-pays.md](docs/bases-de-recettes-par-pays.md).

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

Le [recensement par pays](docs/bases-de-recettes-par-pays.md) liste toutes les bases connues et, pour les principales, le critère utilisé pour retenir leurs 2 000 meilleures recettes.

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
ollama pull qwen4:35b-a3b            # modèle par défaut (MoE, rapide)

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
  "model": "qwen4:35b-a3b",
  "messages": [{"role":"user","content":"Donne 2 ingrédients d une crêpe"}],
  "response_format": {"type":"json_schema","json_schema":{"name":"x","schema":{
    "type":"object","properties":{"ingredients":{"type":"array","items":{"type":"string"}}},
    "required":["ingredients"]}}}
}' | jq .choices[0].message.content

# La traduction fonctionne-t-elle ?
curl -s -X POST http://localhost:5000/translate -H 'Content-Type: application/json' \
  -d '{"q":"Whisk the eggs and fold in the flour.","source":"en","target":"fr"}'
```

### Lancer le collecteur

```bash
cargo build --release
cp popote.example.toml popote.toml        # puis ajuster (modèle, plafond de sélection…)
./target/release/popote init               # bases + sources + placard
./target/release/popote run -s metro -l 5  # premier essai de bout en bout (~1 min)
./target/release/popote status
./target/release/popote roll oeufs jambon fromage
```

Pour une démo complète : `./demo/prepare.sh` (remplit le catalogue, reprenable) puis `./demo/demo.sh` (`--live` pour traiter 2 recettes en direct, `--auto` sans pauses).

Tests : `cargo test --workspace`. Ils incluent un test de bout en bout du pipeline avec une source et un LLM simulés : quota, remplacement d'un doublon, idempotence et rejeu après un changement de prompt.

---

## 10. Plan d'implémentation

Chaque phase se termine par un **livrable démontrable**. Les cases ⚖️ signalent une décision à prendre (détaillée au §11 et à consigner dans `docs/decisions/`).

### Phase 0 — Fondations (≈ 1 semaine)
- [x] Workspace Cargo, CI locale (`cargo fmt`, `clippy`, `test`), `.gitignore`, licences.
- [x] ⚖️ D1 `sqlx` ou `rusqlite`.
- [x] ~~`popote-db`~~ → `popote-store` (état du pipeline) + `popote-catalog` (base publiée), voir l'[ADR 0001](docs/decisions/0001-architecture-pipeline.md).
- [x] `popote-core` : contrats, intégration du crate `cooklang` (génération + relecture), réparation des sorties LLM.
- [x] Squelette de la CLI `popote` avec `clap` et chargement de `popote.toml`.
- **Livrable** : `popote status` lit une base vide et affiche les compteurs.

### Phase 1 — Banc d'essai LLM et traduction (≈ 1 semaine) — *la plus importante*
- [ ] 50 recettes de référence (EN) choisies à la main dans Wikibooks, avec le résultat attendu en français.
- [x] Client LLM (dialectes `ollama` et `openai`, schéma `schemars`, sortie contrainte optionnelle : indisponible sur les runners MLX).
- [x] Stratégies de traduction `none`, `llm` et `structure` (fusionnée, retenue). `libretranslate` : non nécessaire.
- [ ] Comparer : (a) LibreTranslate puis LLM, (b) LLM seul ; modèle 27B dense vs 35B-A3B. Mesurer qualité, vitesse et taux de JSON valide.
- [x] ⚖️ D2 et D3 tranchées : voir l'[ADR 0002](docs/decisions/0002-traduction-et-modele.md).
- **Livrable** : rapport `docs/decisions/0002-llm-benchmark.md` avec des chiffres.

### Phase 2 — Pipeline de collecte de bout en bout (≈ 2 semaines)
- [x] Trait `Source` + adaptateurs `mediawiki`, `metro`, `sitemap` (schema.org, option Wayback). `huggingface` : à faire.
- [x] Machine à états, curseurs, reprise après interruption, nouvelles tentatives.
- [x] Étapes `extract`, `translate`, `structure`, `validate` (génération du `.cook` et reparse).
- [x] Étape `select` : lecture des notes, pré-score, classement, plafond de 2 000 par base, remplacement des rejetées.
- [x] `popote run` en tâche de fond (mode nuit) + journal `tracing`.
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
- [x] Nouvelles sources : Wikilivres FR, Wikisource, Cuisine Libre (Internet Archive), METRO, Wikibooks en/de/it/es/pt/pl, Hugging Face (thai_food). Cooklang Federation : à faire.
- [x] Adaptateur générique schema.org (`sitemap`, JSON-LD et microdonnées). `popote source analyze` : à faire.
- [ ] Fonctionnalités fun : verrouillage, relances limitées, mode défi, favoris.
- [ ] Publication de la base (CC BY-SA) et de l'appli sur les stores.

### Phase 8 — Alternatives d'ingrédients (après une base d'ingrédients solide)
Proposer des remplacements quand il manque un ingrédient (glucose → sucre, farine → courgette dans un gâteau…), dans le tirage comme sur la fiche recette. Spécification : [docs/features/alternatives-ingredients.md](docs/features/alternatives-ingredients.md).
- [x] Rôle de chaque ingrédient dans la recette : étape `annotate` dédiée (prompt court, ne relance pas `structure`).
- [x] Table `substitutions` (ratio, rôles, plats, techniques exclues, confiance, conséquence) + 124 règles manuelles (`data/substitutions/base.toml`).
- [x] `popote-core::substitute` (`alternatives`, `adapt`) + intégration au dé.
- [x] Règles proposées par le LLM puis relues dans une page web locale (`popote substitutes propose/review`).
- [x] Allergènes (14 allergènes majeurs : déduits du nom + LLM) et régimes (`--diet`).
- [ ] Appli mobile : écran de remplacement, réglages (8.6) ; adaptation complète par le LLM (8.7).
- **Livrable** : `popote roll` et l'appli proposent des adaptations fiables, affichées avec leurs conséquences.

---

## 11. Décisions à prendre

| # | Décision | Options | Recommandation actuelle | Quand |
|---|---|---|---|---|
| D1 | Accès SQLite | `sqlx` / `rusqlite` | `rusqlite` pour la CLI et le mobile (synchrone, simple, compile partout) ; `sqlx` acceptable côté API | Phase 0 |
| D2 | Traduction | Outil dédié puis LLM / LLM seul | ✅ **Décidé** : traduction fusionnée dans `structure` (un seul appel LLM), voir l'[ADR 0002](docs/decisions/0002-traduction-et-modele.md) | — |
| D3 | Modèle LLM | Qwen 4 35B-A3B / Qwen 3.6 35B-A3B / autre | ✅ **Décidé** : Qwen 4 35B-A3B (12/2026), `think: false`, sortie validée et relancée (pas de JSON contraint sur MLX) | — |
| D4 | Placard par défaut | — | sel, poivre, huile, beurre, farine, sucre, lait, ail, oignon | Phase 3 |
| D5 | Hébergement de l'API | VPS / PaaS / auto-hébergé | Le plus simple possible : la base est en lecture seule | Phase 5 |
| D6 | Framework mobile | Flutter + flutter_rust_bridge / natif + UniFFI / React Native | Flutter | Phase 6 |
| D7 | Plateformes | iOS / Android / les deux | — | Phase 6 |
| D8 | Licence du code | MIT / Apache-2.0 / AGPL | MIT ou Apache-2.0 (code), CC BY-SA 4.0 (données) | Phase 0 |
| D9 | Langue des identifiants | Code et schéma en anglais, contenu en français | Code en anglais, données en français | Phase 0 |
| D10 | Volume par base | Tout prendre / plafond | ✅ **Décidé** : 2 000 recettes au plus par base (par pays pour une base multi-pays), les mieux notées | — |
| D11 | Classement des bases sans note | Popularité / pré-score / tirage aléatoire | Popularité si disponible, sinon pré-score de qualité | Phase 2 |
| D12 | Origine des règles d'alternatives | Manuelles / LLM + relecture / LLM seul | ✅ **Décidé** : règles manuelles versionnées + propositions du LLM relues dans une page web locale ; rien n'est publié sans validation | — |
| D13 | Contexte d'une alternative | Rôle seul / + type de plat / + technique | ✅ **Décidé** : rôle (étape `annotate`) + type de plat ; techniques exclues | — |
| D14 | Affichage d'une recette adaptée | Suggestion / recette réécrite | ✅ **Décidé** : réécrite à l'affichage (`adapt`), jamais stockée | — |
| D15 | Alternatives dans le tirage | Par défaut / sur demande | ✅ **Décidé** : par défaut, confiance ≥ 0,6, 2 remplacements au maximum (`[substitutes]`) | — |

Format conseillé pour les ADR (`docs/decisions/NNNN-titre.md`) : **Contexte → Options → Décision → Conséquences**.

---

## 12. Glossaire

- **Cooklang** : langage de balisage texte pour recettes ([cooklang.org](https://cooklang.org)). `@ingrédient{qté%unité}`, `#ustensile{}`, `~{durée%unité}`.
- **Placard de base** : ingrédients supposés toujours disponibles, ignorés dans la correspondance.
- **Ingrédient canonique** : identifiant unique d'un ingrédient (`oeuf`) auquel se rattachent tous ses alias.
- **Plafond par base** : nombre maximal de recettes retenues dans une base (2 000), choisies par note puis popularité puis pré-score.
- **Moyenne bayésienne** : note moyenne tirée vers la moyenne de la base quand une recette a peu d'avis.
- **Pré-score** : note de complétude calculée sans LLM sur la recette extraite, utilisée pour classer les bases sans note.
- **Snapshot / delta** : copie complète de la base publiée / différences depuis une version donnée.
- **MoE** (*Mixture of Experts*) : architecture de LLM qui n'active qu'une partie de ses paramètres à chaque token, d'où une génération plus rapide.
