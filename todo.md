# Plan de travail : API, application web, montée en volume

Objectif : servir la base Popote depuis le NAS, l'utiliser dans un navigateur, puis vérifier que tout tient avec beaucoup plus de recettes. L'application mobile vient après.

## Ordre des étapes

| # | Étape | Résultat visible |
|---|---|---|
| 0 | Préparation | PR fusionnée, données sauvegardées |
| 1 | API Rust | `curl` renvoie des recettes, des recherches et des lancers de dé |
| 2 | Docker et NAS | L'API tourne sur le NAS avec la base copiée à la main |
| 3 | Application web | Recherche, parcours et dé dans le navigateur |
| 4 | Test de charge | Limites connues à 10 000, 100 000 et 1 million de recettes |
| 5 | Grosse ingestion | Environ 9 000 vraies recettes |
| 6 | Bilan | Décision sur l'application mobile |

L'étape 4 utilise des recettes **dupliquées** : elle ne demande aucun calcul LLM et n'attend pas l'étape 5. L'étape 5 occupe le Mac plusieurs jours ; dès que le prompt v4 (5.1) est validé, elle peut tourner pendant le développement des étapes 1 à 3.

## Ce que disent les mesures

Mesuré le 16/12/2026 sur le Mac (M5 Pro), avec la CLI actuelle et des bases gonflées en dupliquant le catalogue :

| Recettes | Taille de la base | Recherche | Dé (`oeufs jambon fromage`) | RAM pendant le dé |
|---|---|---|---|---|
| 1 426 | 8 Mo | < 10 ms | 50 ms | 19 Mo |
| 9 982 | 51 Mo | < 10 ms | 130 ms | 33 Mo |
| 99 820 | 496 Mo | 10 ms | **850 ms** | **173 Mo** |

- La taille n'est pas un problème : environ 5 Ko par recette.
- La recherche plein texte tient déjà.
- **Le dé est le point faible** : il charge toutes les recettes qui partagent un ingrédient avec la saisie, avec une requête SQL par recette. Un NAS sera plus lent que le Mac. À corriger à l'étape 1.

## Décisions prises

| # | Question | Choix |
|---|---|---|
| W1 | NAS | Intel, 2 cœurs, 4 Go de RAM : image `amd64` |
| W2 | Accès | Ouvert sur le web, sans compte. Le NAS gère le HTTPS et transmet à l'API |
| W3 | Livraison de l'image | Publiée sur GitHub (`ghcr.io`) |
| W4 | Framework web | Vue 3 + Vite + TypeScript, sans bibliothèque d'interface, servi par l'API (un seul conteneur) |

**Protection contre les abus.** L'API limite le nombre de requêtes par adresse IP, le nombre de requêtes traitées en même temps et la durée de chacune. Cela arrête les robots et les usages excessifs. Une vraie attaque DDoS, elle, sature la connexion internet avant d'atteindre l'API : seul un service placé devant (Cloudflare, par exemple) peut l'absorber. À envisager seulement si le problème se présente.

---

## Étape 0 — Préparation

- [ ] Fusionner la [PR n° 1](https://github.com/GuillaumeEscande/popote/pull/1).
- [ ] Sauvegarder `data/` hors du Mac. Les corrections du dictionnaire d'ingrédients n'existent que là.
- [x] Répondre à W1, W2 et W3.

## Étape 1 — API Rust (`crates/popote-api`) ✅

Mesuré le 16/12/2026 sur le Mac, par HTTP, fichiers déjà en cache disque (médiane / p95 en ms, 50 requêtes par ligne) :

| | 1 426 recettes | 100 000 | 1 million |
|---|---|---|---|
| Liste filtrée | 0,3 / 0,3 | 0,4 / 0,5 | 0,3 / 0,4 |
| Recherche sur un mot courant | 0,4 / 0,6 | 7,6 / 15 | 76 / 134 |
| Filtre par deux ingrédients | 0,7 / 2,0 | 15 / 27 | 141 / 267 |
| Fiche recette | 0,4 / 0,7 | 0,7 / 1,1 | 0,4 / 0,5 |
| **Dé** | 4,2 / 5,2 | **13 / 19** | 27 / 29 |
| RAM au repos | 10 Mo | 10 Mo | 10 Mo |
| RAM après 800 dés, 16 clients | 28 Mo | 84 Mo | 127 Mo |
| Taille de l'export | 8,5 Mo | 540 Mo | 5,3 Go |

Reste à mesurer sur le NAS, surtout base froide (étape 4). À un million de recettes, la recherche par ingrédients courants est ce qui coûte le plus.

### 1.1 Partager la logique avec la CLI
- [x] Créer `crates/popote-query` et y déplacer la logique du dé et de l'adaptation, aujourd'hui dans `popote-collector` (`dice`, `show`, `subst.rs`).
- [x] La CLI utilise cette crate, avec les mêmes résultats qu'avant à graine égale.

### 1.2 Lire la base sans la charger en RAM
- [x] `Catalog::open_snapshot` : ni écriture, ni migration, ni mode WAL. L'ouverture actuelle écrit dans la base et échouerait sur un volume en lecture seule.
- [x] Petit pool de connexions en lecture, avec un cache SQLite plafonné (environ 8 Mo par connexion). SQLite ne lit que les pages utiles sur le disque.
- [x] Ne garder en mémoire que le dictionnaire d'ingrédients et les règles de remplacement (2 381 ingrédients et 126 règles aujourd'hui).
- [x] Inscrire une version de schéma dans la base ; refuser une base incompatible avec un message clair.
- [x] Détecter le remplacement du fichier et rouvrir la base sans redémarrer.

### 1.3 Rendre le dé indépendant du volume
- [x] Présélectionner en SQL quelques centaines de candidates (ingrédients saisis couverts, puis qualité) et ne noter que celles-là.
- [x] Charger leurs ingrédients en une seule requête.
- [x] Comparer avec l'algorithme actuel sur une vingtaine de saisies : les meilleures recettes doivent rester les mêmes.
- [x] Script qui génère les bases gonflées (10 000, 100 000, 1 million), réutilisé à l'étape 4.

### 1.4 Routes
- [x] `GET /v1/recipes` : recherche, filtres (ingrédient, type de plat, tag, temps, difficulté, régime), tri, pagination par curseur.
- [x] `GET /v1/recipes/{id}` : recette structurée (ingrédients, étapes, minuteurs), **source, auteur et licence** ; options `without`, `diets` et `have` pour l'adapter.
- [x] `GET /v1/recipes/{id}.cook` : texte Cooklang.
- [x] `POST /v1/roll` : le dé, avec ingrédients, placard, régimes et graine.
- [x] `GET /v1/ingredients?q=` : autocomplétion, synonymes compris.
- [x] `GET /v1/facets` : types de plats, tags, régimes et sources, avec leurs compteurs.
- [x] `GET /v1/stats` et `GET /healthz`.
- [x] Documentation OpenAPI sur `/openapi.json`.

### 1.5 Robustesse
- [x] Compression, cache HTTP (`ETag` lié à la version du catalogue), délai maximal par requête, taille d'entrée limitée, nombre de requêtes simultanées plafonné.
- [x] Limite par adresse IP, avec un coût plus élevé pour le dé. L'adresse réelle vient de l'en-tête `X-Forwarded-For`, accepté seulement s'il vient du proxy du NAS.
- [x] Erreurs JSON homogènes, en français ; journal des requêtes lentes.
- [x] Tests d'intégration sur une petite base de test versionnée.

**Terminé quand** : toutes les routes sont testées et le dé répond en moins de 100 ms sur le Mac avec 100 000 recettes.

## Étape 2 — Docker et NAS

Image `scratch` de 4,5 Mo ([Dockerfile](Dockerfile)), [deploy/compose.yaml](deploy/compose.yaml), [CI](.github/workflows/ci.yml), [guide](docs/deploiement-nas.md). Essayée sur le Mac en `amd64` émulé, volume en lecture seule : 13 Mo de RAM, dé en 15 ms, base chargée à chaud 10 s après sa copie.

- [x] `Dockerfile` en plusieurs étapes : compilation, puis image finale minimale (binaire statique, utilisateur non root).
- [x] `compose.yaml` : volume `/data` en lecture seule, port, limite de mémoire, redémarrage automatique, contrôle de santé.
- [x] Monter le **dossier** et non le fichier, sinon Docker garde l'ancienne base après un remplacement.
- [x] Image `amd64`, construite et publiée par GitHub Actions, avec les tests à chaque PR.
- [x] `docs/deploiement-nas.md` :
  - créer la base à copier avec `popote export --out popote.db` ;
  - la copier sous un nom temporaire, puis la renommer (ne jamais écraser la base en service) ;
  - régler le reverse proxy du NAS pour qu'il transmette l'adresse du visiteur, sinon tous partagent la même limite ;
  - mettre à jour l'image, revenir en arrière.
- [ ] Essai réel sur le NAS : premier démarrage, remplacement de la base à chaud, redémarrage du NAS.

**Terminé quand** : l'API répond en HTTPS depuis l'extérieur, avec moins de 50 Mo de RAM au repos.

## Étape 3 — Application web (`web/`)

Une application de trois écrans (plus le placard), compilée en fichiers statiques que l'API sert à la racine (`POPOTE_WEB`, `/web` dans l'image). 47 Ko compressés. Code dans [web/](web/), 7 tests Playwright sur une petite base de test, lancés aussi par la CI.

- [x] **Le dé** (accueil) : saisie des ingrédients avec autocomplétion, régimes, animation, relance. Affiche ce que tu as, ce qui est remplacé et ce qu'il faut acheter.
- [x] **Parcourir** : recherche instantanée, filtres par type de plat, temps, difficulté, régime et tag, défilement continu.
- [x] **La recette** : ingrédients, étapes, minuteurs, ajustement des portions, remplacement d'un ingrédient manquant, source et licence.
- [x] Mon placard, mes ingrédients et mes favoris enregistrés dans le navigateur, sans compte.
- [x] Adresse partageable pour chaque recherche, recette et lancer de dé.
- [x] Utilisable au téléphone dans la cuisine : gros boutons, thème sombre, écran qui reste allumé.
- [x] Avertissement près des filtres de régime : les allergènes sont estimés automatiquement, à vérifier en cas d'allergie.
- [x] Un test de bout en bout par écran.

**Reste** : l'essai réel au téléphone, une fois l'image sur le NAS.

**Terminé quand** : tu peux choisir et cuisiner une recette depuis ton téléphone, sans la ligne de commande.

## Étape 4 — Test de charge

- [ ] Générer les bases de 10 000, 100 000 et 1 million de recettes (environ 5 Go pour la dernière).
- [ ] Scénario réaliste : recherches, pages de liste, recettes, lancers de dé, avec 1, 10 et 50 utilisateurs simultanés.
- [ ] Mesurer sur le Mac **et sur le NAS** : temps de réponse médian et p95, RAM, processeur, lectures disque, base froide puis chaude.
- [ ] Corriger ce qui dépasse (index, requêtes, stockage séparé du texte des recettes), puis mesurer à nouveau.
- [ ] Consigner les résultats dans `docs/decisions/0003-performances-api.md`.

Objectifs sur le NAS avec 100 000 recettes, à ajuster après les premières mesures :

| Opération | p95 |
|---|---|
| Afficher une recette | < 50 ms |
| Rechercher, parcourir | < 100 ms |
| Lancer le dé | < 300 ms |
| RAM totale sous charge | < 150 Mo |

La duplication teste la vitesse, pas la variété : le dictionnaire d'ingrédients ne grossit pas. L'étape 5 complète cette mesure.

## Étape 5 — Grosse ingestion

### 5.1 Qualité d'abord
Un défaut du prompt se paierait sur des milliers de recettes.

- [ ] Prompt `structure` v4 : `qwen4` laisse des noms d'ingrédients non traduits (`garbanzo`, `bacalhau`, `funcho`).
- [ ] Comparer v3 et v4 sur 50 recettes, toutes langues confondues, avant de lancer.
- [ ] Enchaîner automatiquement classement et allergènes après chaque ingestion. Un ingrédient non vérifié peut passer à tort un filtre de régime.
- [ ] Signaler les ingrédients non vérifiés dans les résultats filtrés par régime.

### 5.2 Vague A : les sources déjà téléchargées
10 741 recettes sont déjà extraites. Le plafond de démonstration (150 par source) en retient environ 1 470.

- [ ] Passer `max_recipes_per_source` à 2 000 dans `popote.toml` : environ 8 900 recettes retenues, dont 7 500 nouvelles.
- [ ] Lancer avec `caffeinate -i ./target/release/popote run -l 0`, Mac branché.
- [ ] Contrôler un échantillon après 500 recettes, avant de laisser tourner.

**Durée de calcul : 1 à 2,5 jours**, au rythme observé avec qwen4 (130 à 300 recettes par heure). Le traitement s'interrompt et reprend sans perte.

### 5.3 Vague B : compléter les sources libres
- [ ] Terminer la découverte de Cuisine Libre (494 pages connues, plusieurs milliers estimées).
- [ ] Terminer METRO (33 recettes sur 411) et Wikisource.

### 5.4 Vague C : très gros jeux de données (facultatif)
- [ ] Vérifier la licence jeu par jeu. Beaucoup de grands jeux reprennent des sites propriétaires (Food.com, Cookpad) et ne peuvent pas être republiés.
- [ ] Estimer le temps avant de lancer : au rythme actuel, 100 000 recettes demandent 2 à 5 semaines de calcul continu.

### 5.5 Après chaque vague
- [ ] Relever la taille de la base, le nombre d'ingrédients, les rejets et les doublons.
- [ ] Exporter, copier sur le NAS, relancer les mesures de l'étape 4 avec les vraies données.
- [ ] Juger une vingtaine de lancers de dé à la main.

**Terminé quand** : la vague A est en ligne sur le NAS et respecte les objectifs de l'étape 4.

## Étape 6 — Bilan avant le mobile

- [ ] Après quelques semaines d'usage, noter ce qui manque vraiment à l'application web.
- [ ] Choisir : application native (hors ligne, secouer pour lancer) ou application web installable, plus simple.
- [ ] Mettre à jour le plan du [README](README.md).

---

## Hors de ce plan

- Comptes utilisateurs et favoris partagés entre appareils.
- Modification des recettes depuis l'application web.
- Synchronisation par deltas, prévue pour l'application mobile.
- Relecture des 498 règles de remplacement proposées par le LLM : utile, mais sans effet sur ce plan.
