# ADR 0001 — Architecture du collecteur : étapes découplées, artefacts versionnés

- **Statut** : accepté (30/11/2026)
- **Contexte de décision** : premier prototype de bout en bout sur 4 sources françaises ; objectif à terme de quelques millions de recettes.

## Contexte

Le collecteur doit enchaîner des traitements très différents : découverte de pages, téléchargement poli, extraction propre à chaque source, traduction, structuration par LLM, génération Cooklang, rattachement des ingrédients à un dictionnaire, publication.

Contraintes :

1. **Volume.** Viser quelques millions de recettes. Le goulot est le LLM : environ 8 à 15 s par recette sur un Mac M5 avec `qwen3.6:35b-a3b`, soit environ 10 000 recettes par jour et par machine. Un million de recettes demande donc soit des mois sur une machine, soit plusieurs machines ou serveurs LLM en parallèle.
2. **Évolutivité des traitements.** Les prompts, les modèles et les extracteurs vont changer souvent. Il faut pouvoir rejouer *une* étape sur ce qui est concerné, sans tout recommencer, et comparer les versions.
3. **Robustesse.** Le traitement doit pouvoir être interrompu et repris n'importe quand (mode nuit). Les erreurs transitoires (réseau, LLM) sont relancées, et les rejets attendus (page qui n'est pas une recette, doublon) sont tracés.
4. **Licences.** La provenance (source, URL, licence, auteur) ne doit jamais se perdre entre deux étapes.

## Options étudiées

| Option | Pour | Contre |
|---|---|---|
| A. Une ligne par recette avec une colonne `stage` (schéma initial du README) | Simple | Ajouter une étape impose une migration ; rejouer une étape écrase l'historique ; les étapes sont couplées au schéma |
| B. Fichiers par étape sur disque (`data/<étape>/<id>.json`) | Lisible, diffable | Requêtes, statistiques et file de travail pénibles à grande échelle |
| **C. Étapes indépendantes + file de tâches + artefacts versionnés en ajout seul** | Découplage fort, reprise, rejeu ciblé, historique, parallélisme par étape | Un peu plus de code d'infrastructure |
| D. Broker de messages (Redis, NATS) dès maintenant | Distribution native | Infrastructure à opérer, inutile tant qu'une machine suffit |

## Décision

Option **C**, avec SQLite pour l'état et un stockage de blobs adressés par contenu, le tout derrière un trait pour pouvoir passer à PostgreSQL.

```
 discover ─▶ fetch ─▶ extract ─▶ select ─▶ translate ─▶ structure ─▶ annotate ─▶ render ─▶ resolve ─▶ publish
 (source)   (http)   (adapter)  (quota D10) (fr: no-op)    (LLM)    (LLM : rôles) (cooklang)  (dico)  (catalogue)
              │          │          │           │             │           │           │         │         │
              ▼          ▼          ▼           ▼             ▼           ▼           ▼         ▼         ▼
        RawDocument Extraction  (barrière) ExtractedRecipe Structured  Annotated   Rendered  Resolved  PublishReceipt
            └───── étapes peu coûteuses ─────┘└──────────────── étapes coûteuses (sélection seule) ─────────────────┘
                      (contrats versionnés de popote-core, sérialisés en JSON)
```

### Principes

1. **Une étape = un trait `Stage`** avec un nom, une **version**, une concurrence et une fonction `run(entrée) → Ok(sortie) | Reject(raison) | Err`. Une étape ne connaît que son contrat d'entrée et son contrat de sortie, définis dans `popote-core::contracts`. Aucune étape n'en appelle une autre.
2. **File de tâches** (`jobs`, une ligne par couple (étape, item)) avec bail (*lease*) : un worker réclame un lot, le traite, puis met en file l'étape suivante. Une interruption rend les tâches à la file après expiration du bail. Les erreurs sont relancées avec un délai exponentiel ; au-delà de `max_attempts`, l'item passe en `failed`.
3. **Artefacts en ajout seul**, clé `(item, étape, version)`, avec le hash de l'entrée et le hash de la sortie. L'entrée d'une étape est toujours *le dernier artefact `ok` de l'étape amont*.
   - **Idempotence** : même version et même hash d'entrée → résultat réutilisé, sans recalcul.
   - **Rejeu ciblé** : la version d'une étape inclut l'empreinte du prompt et le nom du modèle (`structure@v1-1f63ad88:qwen3.6:35b-a3b`). Changer un prompt revient à changer de version, et `popote stage requeue structure` ne remet en file que les items concernés. Les anciennes sorties restent consultables (comparaison A/B, retour arrière).
4. **Blobs adressés par contenu** (SHA-256, compression zstd, répertoires `ab/cd/…`) : les documents bruts et les sorties d'étapes. Le stockage est dédoublonné : une traduction sans effet (source déjà en français) réutilise le même blob.
5. **Deux bases distinctes** :
   - `pipeline.db` : l'état de travail (sources, curseurs, items, artefacts, file).
   - `popote.db` : le **catalogue publié** (recettes Cooklang, dictionnaire d'ingrédients, index et FTS), le seul fichier servi par l'API et embarqué sur mobile. Seules les étapes `resolve` et `publish` y écrivent.
6. **La provenance voyage dans les contrats** (`Provenance` : source, identifiant externe, URL, licence, attribution, auteur, langue d'origine), de l'extraction jusqu'à la publication.
7. **`select` est une barrière, pas une étape par item** (décision D10) : elle classe toutes les recettes extraites d'une base (par pays pour une base multi-pays) avec le meilleur signal disponible (note bayésienne, popularité, pages vues, sinon pré-score Rust) et ne laisse passer que les 2 000 premières. La sélection est « collante » : une recette retenue le reste. Une recette rejetée ou en échec en aval libère sa place, et `popote run` relance `select` jusqu'à ce que plus rien ne bouge. Les recettes hors quota sont en `skipped` et restent repêchables (`popote select --max 3000`).
8. **Les adaptateurs de source n'appellent jamais le LLM.** Ils découvrent, téléchargent et extraient de façon déterministe, puis le LLM normalise. Un adaptateur sert une *famille* de sources (`mediawiki` multilingue, `sitemap` + schema.org avec option Wayback, `huggingface` via datasets-server, `metro`), configurée en TOML.
9. **`annotate` est une étape LLM courte et séparée** (Phase 8) : elle donne le rôle de chaque ingrédient (liant, sucrant, structure…) et les techniques de la recette (caramel, pâte feuilletée…). Séparée de `structure`, elle s'ajoute au catalogue existant sans relancer la structuration, et un `ingredients rebuild` (étape `resolve`) ne la relance pas.
10. **Le LLM ne produit jamais de Cooklang** : il renvoie un JSON (`StructuredRecipe`) dont les étapes référencent les ingrédients par id. `popote-core` valide ce JSON, applique des **réparations déterministes** (ingrédient cité par son nom → lien, oubli → étape de mise en place), génère le `.cook` puis le **relit avec le parseur officiel**. Les erreurs restantes sont renvoyées au LLM pour correction (3 essais).
11. **Un rejet retire la recette du catalogue.** Un nouveau prompt ou un nouveau modèle peut rejeter un item déjà publié : sa recette est alors dépubliée. La ligne reste avec `deleted = 1` et une nouvelle version, pour les deltas de synchronisation, et l'identifiant est conservé si la recette revient. Les recettes rejetées comme doublons de celle-ci repassent par `publish`. Un item rejeté est bloqué pour toutes les étapes suivantes, même si elles ont d'anciennes sorties `ok`. `popote run` rattrape au démarrage les recettes rejetées encore publiées.

### Découpage en crates

| Crate | Rôle | Dépend de |
|---|---|---|
| `popote-core` | Contrats, validation, réparation et rendu Cooklang, classement et quota (D10), normalisation, algorithme du dé | — |
| `popote-store` | Trait `PipelineStore` + implémentation SQLite + blobs zstd | — |
| `popote-catalog` | Base publiée : dictionnaire, recettes, FTS, doublons, export | core |
| `popote-sources` | Trait `Source` + adaptateurs + HTTP poli (User-Agent, débit par hôte, relances) | core |
| `popote-llm` | Client LLM JSON (dialectes `ollama` et `openai`) | — |
| `popote-pipeline` | Trait `Stage`, les 8 étapes par item, la barrière `select`, découverte, workers, traitements du dictionnaire (classement, allergènes, propositions de remplacements) | toutes les précédentes |
| `popote-collector` | Binaire `popote` (CLI) | toutes |

### Passage à l'échelle

| Volume | Configuration |
|---|---|
| < 100 000 recettes | Une machine, SQLite (WAL), workers dans un seul processus : la configuration actuelle. |
| 100 000 – quelques millions | Plusieurs serveurs LLM (`llm.parallel`, plusieurs Mac ou un GPU loué) ; `structure` reste le seul goulot. SQLite tient sans problème quelques dizaines de millions de lignes d'artefacts. |
| Multi-machines | Implémenter `PipelineStore` sur PostgreSQL (`SELECT … FOR UPDATE SKIP LOCKED` pour `claim`) et les blobs sur un stockage objet (S3, R2). Les étapes ne changent pas : chaque machine lance `popote stage run structure`. |

Réduire le coût LLM est le levier principal : les sources déjà structurées (schema.org, METRO) donnent des ingrédients et des étapes propres. Un futur prompt « léger » pourrait se contenter de normaliser les ingrédients et laisser les étapes telles quelles.

## Conséquences

- ✅ Chaque étape se lance seule (`popote stage run <étape>`), se rejoue sur une nouvelle version (`popote stage requeue`) et se trace par item (`popote show <id> --trace`).
- ✅ Ajouter une source revient à écrire une section TOML (ou un adaptateur si la famille est nouvelle) ; ajouter une étape revient à écrire un contrat et un `impl Stage`.
- ✅ La traduction est déjà une étape à part : les sources mondiales s'y brancheront sans rien changer d'autre.
- ⚠️ Le stockage grossit avec l'historique des versions : prévoir une commande de purge des artefacts obsolètes.
- ⚠️ Le pipeline est linéaire : une étape facultative (par exemple la détection d'allergènes) devra être insérée dans `STAGES` ou dériver un graphe. C'est acceptable à ce stade.
