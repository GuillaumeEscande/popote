# Bases de données de recettes de cuisine, par pays

> Recensement réalisé par recherche web le **30 novembre 2026**.
> Objectif : repérer, pour chaque pays, les bases de recettes existantes (jusqu'à 5 par pays, au moins 10 pour la France), en privilégiant celles dont la licence permet la réutilisation.
>
> **Plafond : Popote ne retient que les 2 000 recettes les mieux notées de chaque base.** La colonne « Taille » indique la taille totale de la base ; le volume réellement importé est au plus de 2 000. Voir la [section 11](#11-application-du-plafond-de-2-000-recettes).

## Comment lire ce document

**Type d'accès**

| Code | Signification |
|---|---|
| 🌐 Web | Consultation en ligne uniquement (pas d'export officiel) |
| 🔌 API | Interface programmatique |
| 📦 Archive | Téléchargement d'un fichier (CSV, JSON, Parquet, SQL…) |
| 📚 Dump wiki | Export MediaWiki (XML) ou pages wiki récupérables via l'API MediaWiki |
| 📄 PDF/OCR | Livres numérisés (PDF, EPUB, texte OCR) |
| 🔒 Sur demande | Accès restreint : formulaire, contrat ou usage recherche |
| 🛠️ Outil | Pas de base publiée, seulement un outil de collecte (scraper) |

**Licence**

| Symbole | Signification |
|---|---|
| ✅ | Licence libre ou domaine public : réutilisation possible (en respectant l'attribution ou le partage à l'identique s'ils sont exigés) |
| ⚠️ | Réutilisation limitée : non commercial, recherche uniquement, ou licence absente ou à vérifier |
| ❌ | Contenu propriétaire : consultation seulement |

> ⚠️ **Licences.** Quand une licence est marquée « à vérifier », elle n'a pas pu être confirmée lors de la recherche. Beaucoup de jeux Hugging Face ou Kaggle sont des aspirations (scraping) de sites propriétaires. Leur licence affichée ne couvre pas forcément le contenu d'origine. En droit français, une liste d'ingrédients n'est en général pas protégée, mais le texte rédigé et les photos le sont. Ceci n'est pas un avis juridique.

## Sommaire

1. [Sources multi-pays](#1-sources-multi-pays)
2. [France (≥ 10 bases)](#2-france)
3. [Europe](#3-europe)
4. [Amériques](#4-amériques)
5. [Asie](#5-asie)
6. [Moyen-Orient](#6-moyen-orient)
7. [Afrique](#7-afrique)
8. [Océanie](#8-océanie)
9. [Pays sans base identifiée](#9-pays-sans-base-identifiée)
10. [Compléments utiles (nutrition, environnement)](#10-compléments-utiles)
11. [Application du plafond de 2 000 recettes](#11-application-du-plafond-de-2-000-recettes)

---

## 1. Sources multi-pays

Ces bases couvrent de nombreux pays et compensent l'absence de base nationale pour la plupart des pays du monde. Pour le plafond de 2 000 recettes, chacune compte comme **une base par pays** (un fichier CulturalGround par pays, une cuisine nationale du Wikibooks Cookbook…).

| Base | Couverture | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Wikibooks Cookbook** (anglais) | Classement par cuisine nationale | Plusieurs milliers de pages | 📚 Dump wiki, 📦 Archive (dump HTML sur HF, 2024) | ✅ CC BY-SA 4.0 | [Wikibooks](https://en.wikibooks.org/wiki/Cookbook:Table_of_Contents) · [HF `gossminn/wikibooks-cookbook`](https://huggingface.co/datasets/gossminn/wikibooks-cookbook) |
| **RecipeDB** (CoSyLab, IIIT Delhi) | 26 régions, 74 pays | ~118 000 recettes | 🌐 Web (recherche par région) | ⚠️ Académique, pas d'export en masse documenté | [cosylab.iiitd.edu.in/recipedb](https://cosylab.iiitd.edu.in/recipedb) |
| **TheMealDB** | ~25 « areas » (cuisines) | Quelques centaines de recettes | 🔌 API (clé de test `1`) | ⚠️ Gratuit pour le développement, clé payante en production | [themealdb.com/api.php](https://www.themealdb.com/api.php) |
| **CulturalGround-Recipes** (neulab) | 42 pays (fichiers JSONL par pays : France, Allemagne, Royaume-Uni, Espagne, Japon, Vietnam, Malaisie, Pakistan, Bangladesh, Ukraine, Pologne…) | Variable selon le pays | 📦 Archive (HF) | ⚠️ Apache 2.0 pour le jeu principal, à vérifier pour le dossier Recipes | [HF `neulab/CulturalGround`](https://huggingface.co/datasets/neulab/CulturalGround) |
| **Kaggle « What's Cooking? » / Recipe Ingredients** | 20 cuisines | ~40 000 recettes (ingrédients seulement, sans étapes) | 📦 Archive | ⚠️ Règles de la compétition Kaggle | [Kaggle](https://www.kaggle.com/datasets/kaggle/recipe-ingredients-dataset) · [sous-ensembles par pays (RWTH)](https://ahorn.rwth-aachen.de/dataset/cooking-french) |
| **World Wide Dishes** (OxAI) | Dizaines de pays, 131 langues | 765 plats (noms, descriptions, images, pas de recettes complètes) | 📦 Archive (GitHub) | ⚠️ À vérifier | [GitHub `oxai/world-wide-dishes`](https://github.com/oxai/world-wide-dishes) · [article](https://arxiv.org/abs/2406.09496) |
| **WorldCuisines food-kb** | Plats rattachés à leurs pays | ~2 400 plats (base de connaissances, pas de recettes) | 📦 Archive (HF) | ⚠️ À vérifier | [HF `worldcuisines/food-kb`](https://huggingface.co/datasets/worldcuisines/food-kb) |
| **Cooklang Federation** | Surtout anglophone | Dépôts Git de recettes au format Cooklang | 🌐 Web, 📦 Git | ⚠️ Variable selon le dépôt | [recipes.cooklang.org](https://recipes.cooklang.org) |

---

## 2. France

| # | Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|---|
| 1 | **Marmiton** | Recettes communautaires grand public | 70 000+ recettes | 🌐 Web, 🛠️ outils non officiels ([python-marmiton](https://github.com/remaudcorentin-dev/python-marmiton), [mcp-marmiton](https://socket.dev/npm/package/mcp-marmiton)) | ❌ Propriétaire (CGU) | [marmiton.org](https://www.marmiton.org) |
| 2 | **Wikilivres — Livre de cuisine** | Recettes collaboratives en français | Quelques centaines à milliers de pages | 📚 Dump wiki (dumps.wikimedia.org, `frwikibooks`) | ✅ CC BY-SA 4.0 | [fr.wikibooks.org/wiki/Livre_de_cuisine](https://fr.wikibooks.org/wiki/Livre_de_cuisine) |
| 3 | **Cuisine Libre** | Recettes publiées sous licences libres, classées par thème, région, ingrédient | Plusieurs milliers (estimation) | 🌐 Web, 🛠️ scraper ([pkg](https://pkgstats.com/pkg:scraper_cuisine_libre.fr)) | ✅ Licences libres recette par recette (CC0, CC BY, CC BY-SA : à vérifier pour chaque recette) | [cuisine-libre.org](https://www.cuisine-libre.org) |
| 4 | **Fabrique à menus — mangerbouger.fr** (Santé publique France) | Recettes équilibrées conformes au PNNS | ~2 300 recettes (chiffre de 2013) | 🌐 Web | ⚠️ Non précisée (organisme public : demander la Licence Ouverte) | [mangerbouger.fr](https://www.mangerbouger.fr) |
| 5 | **Recettes de chefs pour professionnels — METRO France** | Recettes professionnelles structurées : ingrédients, étapes, durée, difficulté, résumés FR/EN | 411 recettes | 📦 Archive (CSV, JSON) | ✅ CC BY 4.0 | [data.gouv.fr](https://www.data.gouv.fr/datasets/recettes-de-chefs-pour-professionnels) · [HF](https://huggingface.co/datasets/METRO-France/recettes-de-chefs-pour-professionnels) |
| 6 | **Wikisource FR** : *350 recettes de cuisine*, *Grand dictionnaire de cuisine* (Dumas, 1873)… | Livres anciens transcrits | Centaines de recettes | 📚 Dump wiki (`frwikisource`) | ✅ Domaine public (transcriptions en CC BY-SA) | [350 recettes de cuisine](https://fr.wikisource.org/wiki/350_recettes_de_cuisine) · [Dumas](https://fr.wikisource.org/wiki/Livre:Dumas.-_Grand_dictionnaire_de_cuisine,_1873.djvu) |
| 7 | **Gallica (BnF) — « Patrimoine gourmand »** | Livres de cuisine et périodiques gastronomiques numérisés (Carême, *La Cuisinière des ménages*, *La Gastronomie*…) | Centaines de volumes | 📄 PDF/OCR, 🔌 API Gallica (IIIF, SRU) | ✅ Domaine public (usage non commercial libre ; usage commercial soumis à redevance BnF) | [gallica.bnf.fr](https://gallica.bnf.fr) · [page gastronomie BnF](https://www.bnf.fr/fr/gastronomie) |
| 8 | **Project Gutenberg — cuisine française** : *Le Viandier de Taillevent*, *Le Ménagier de Paris*, *Traité général de la cuisine maigre* (Hélie), *L'Art du cuisinier* (Beauvilliers), Escoffier (trad. anglaise) | Livres anciens en texte intégral | ~15 ouvrages | 📄 Téléchargement (TXT, EPUB, HTML) | ✅ Domaine public | [Cooking, French](https://www.gutenberg.org/ebooks/subject/3618) · [avant 1800](https://www.gutenberg.org/ebooks/subject/7324) · [Beauvilliers](https://www.gutenberg.org/ebooks/64976) · [Hélie](https://www.gutenberg.org/ebooks/6966) |
| 9 | **Wellcome Collection / Internet Archive** : *Le Livre de cuisine* (Gouffé, 1868), *La Cuisinière bourgeoise* (Menon), *La Cuisinière provençale* (Reboul)… | Livres anciens numérisés | Dizaines de volumes | 📄 PDF/OCR, 🔌 IIIF | ✅ Public Domain Mark | [Gouffé (Wellcome)](https://wellcomecollection.org/works/v4eyyfpz) · [Cuisinière provençale (IA)](https://archive.org/details/CuisiniereProvencaleReboul1900) |
| 10 | **Recettes des menus Easilys** (lycées d'Occitanie) | Composition des plats de la restauration scolaire | Milliers de plats (année en cours) | 📦 Archive (CSV, JSON) | ✅ Open data (licence à vérifier sur la fiche) | [data.gouv.fr](https://www.data.gouv.fr/datasets/recettes-des-menus-easilys-annee-en-cours) |
| 11 | **LinuxFr.org — « Le pas si grand livre des recettes »** | Recettes publiées par la communauté LinuxFr | Environ une centaine | 📄 PDF, 🌐 Web | ✅ CC BY-SA 4.0 (licence par défaut de LinuxFr) | [article](https://linuxfr.org/news/le-pas-si-grand-livre-des-recettes-de-linuxfr-org) · [PDF 2023](https://linuxfr.org/images/historique/recettes_2023/recettes-linuxfr-2023.pdf) |
| 12 | **RecipeDB — région « French »** | Recettes françaises (sources anglophones) avec valeurs nutritionnelles | Centaines | 🌐 Web | ⚠️ Académique | [RecipeDB French](https://cosylab.iiitd.edu.in/recipedb/search_region/French) |
| 13 | **Recettes hyperprotéinées pour le meal-prep sportif** | Recettes structurées issues d'un guide de nutrition sportive | Petit jeu | 📦 Archive (CSV) | ✅ Open data (licence à vérifier) | [data.gouv.fr](https://www.data.gouv.fr/datasets/6907a3bcc7361feeb392c7ac) |
| 14 | **Recettes Gourmandignes** (Gironde, datalocale) | Recettes des ateliers Gourmandignes | Dizaines | 📦 Git | ⚠️ À vérifier (open data départemental) | [GitHub `datalocale/recette-gourmandignes`](https://github.com/datalocale/recette-gourmandignes) |
| 15 | **CulturalGround-Recipes — fichier France** | Recettes françaises (jeu académique multilingue) | Variable | 📦 Archive (JSONL) | ⚠️ À vérifier | [HF `neulab/CulturalGround`](https://huggingface.co/datasets/neulab/CulturalGround) |

**Pour Popote :** les sources 2, 3, 5, 6, 8 et 9 sont directement réutilisables. Les sources 7 (usage commercial), 10 et 13 sont réutilisables après vérification de la licence. Pour la source 4, il faut demander à Santé publique France si les recettes sont sous Licence Ouverte. La source 1 est exclue.

**Effet du plafond en France :** parmi les sources réutilisables, seule Cuisine Libre (3) dépasse probablement 2 000 recettes et devra être classée. Les autres sont prises en entier. La source 4 (~2 300 recettes) serait tout juste au-dessus du plafond si elle devenait utilisable.

---

## 3. Europe

### Royaume-Uni

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Project Gutenberg — cuisine anglaise** (Mrs Beeton…) | Livres anciens | Dizaines d'ouvrages | 📄 Téléchargement | ✅ Domaine public | [gutenberg.org — recherche « cookery »](https://www.gutenberg.org/ebooks/search/?query=cookery) |
| **Wellcome Collection — livres de recettes** | Recettes manuscrites et imprimées numérisées | Centaines de volumes | 📄 PDF, 🔌 IIIF | ✅ Public Domain Mark | [wellcomecollection.org](https://wellcomecollection.org/search/works?query=cookery) |
| **EMROC** (Early Modern Recipes Online Collective) | Manuscrits de recettes 1550–1800 transcrits | 10+ manuscrits, 1 051 pages | 🌐 Web (Folger LUNA, base interrogeable) | ⚠️ À vérifier (Folger : souvent CC BY-SA) | [Folgerpedia EMROC](https://folgerpedia.folger.edu/EMROC) |
| **Three Thousand Dishes on a Georgian Table** | Menus de la cour royale, 1788–1813 | ~3 000 plats | 📦 Archive (tableur, Zenodo) | ✅ CC BY 4.0 | [Zenodo](https://zenodo.org/records/8070132) |
| **Archives Hub — Recipes through the ages** | Recettes dans les archives britanniques | Sélection | 🌐 Web | ⚠️ Variable selon l'archive | [archiveshub.ac.uk](https://archiveshub.ac.uk/features/recipesthroughtheages/index.html) |

### Allemagne

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Chefkoch.de** | Recettes communautaires | 300 000 à 380 000 recettes | 🌐 Web, 🛠️ [crawler open source](https://github.com/q-m/chefkoch-recipe-crawler) | ❌ Propriétaire | [chefkoch.de](https://www.chefkoch.de) |
| **Wikibooks — Kochbuch** | Recettes collaboratives | Centaines de recettes | 📚 Dump wiki (`dewikibooks`) | ✅ CC BY-SA 4.0 | [de.wikibooks.org/wiki/Kochbuch](https://de.wikibooks.org/wiki/Kochbuch) · [toutes les recettes](https://de.wikibooks.org/wiki/Kategorie:Kochbuch/_Alle_Rezepte) |
| **Wikisource DE — Kochbücher** | Livres de cuisine anciens transcrits | Dizaines d'ouvrages | 📚 Dump wiki | ✅ Domaine public | [de.wikisource.org/wiki/Kochbücher](https://de.wikisource.org/wiki/Kochb%C3%BCcher) |
| **Deutsche Digitale Bibliothek** | Livres de cuisine numérisés | Centaines | 📄 PDF, 🔌 API DDB | ✅ / ⚠️ Variable selon l'objet | [deutsche-digitale-bibliothek.de](https://www.deutsche-digitale-bibliothek.de) |
| **Adapting/German-Recipes** | Recettes en allemand | ~5 Mo | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/Adapting/German-Recipes) |

*Autre piste : le jeu Open Nutrition (LMU AIONA), sur la cuisine allemande et relié à la base nutritionnelle officielle, est [en préparation](https://www.ifi.lmu.de/mvs/en/research/aiona-lab/dataset/).*

### Italie

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **GialloZafferano** | Recettes éditoriales | Plusieurs milliers | 🌐 Web, 🛠️ [package R](https://giovanni-cutri.github.io/giallozafferanoRecipes/) | ❌ Propriétaire | [giallozafferano.it](https://www.giallozafferano.it) |
| **Italian gastronomic recipes dataset** (Univ. L'Aquila, Vérone…) | Recettes issues de GialloZafferano, enquête de préférences | Milliers | 📦 Archive (Zenodo) | ✅ CC BY 4.0 (contenu source propriétaire) | [Zenodo](https://zenodo.org/records/14068000) |
| **Wikibooks — Libro di cucina** | Recettes collaboratives | Centaines | 📚 Dump wiki (`itwikibooks`) | ✅ CC BY-SA | [it.wikibooks.org/wiki/Libro_di_cucina](https://it.wikibooks.org/wiki/Libro_di_cucina) |
| **Wikisource IT / Gutenberg** : Artusi, *La scienza in cucina* ; *LVII Ricette d'un libro di cucina* (1890) | Livres anciens | 790 recettes (Artusi) | 📚 Dump wiki, 📄 Téléchargement | ✅ Domaine public | [Wikisource IT](https://it.wikisource.org/wiki/Pagina:LVII_Ricette_d%27un_libro_di_cucina,_1890.djvu/1) · [Gutenberg (Artusi)](https://www.gutenberg.org/ebooks/search/?query=artusi) |
| **NeuralNovel/Italian-Recipes-Alpaca** | Recettes en italien (format instruction) | Petit jeu | 📦 Archive (JSONL, HF) | ✅ Apache 2.0 | [HF](https://huggingface.co/datasets/NeuralNovel/Italian-Recipes-Alpaca) |

### Espagne

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **somosnlp/RecetasDeLaAbuela** | Recettes en espagnol (Espagne et Amérique latine) | 10 000 à 100 000 | 📦 Archive (CSV, HF) | ⚠️ OpenRAIL | [HF](https://huggingface.co/datasets/somosnlp/RecetasDeLaAbuela) |
| **iXrst/RecetasSomosNLP** | Recettes en espagnol | 10 000 à 100 000 | 📦 Archive (CSV, HF) | ✅ Apache 2.0 | [HF](https://huggingface.co/datasets/iXrst/RecetasSomosNLP) |
| **somosnlp/recetas-cocina** | Titre, URL, ingrédients, étapes | Milliers | 📦 Archive (CSV, HF) | ✅ MIT | [HF](https://huggingface.co/datasets/somosnlp/recetas-cocina) |
| **Frorozcol/recetas-cocina** | Recettes en espagnol (train/test) | 1 000 à 10 000 | 📦 Archive (CSV, HF) | ✅ MIT | [HF](https://huggingface.co/datasets/Frorozcol/recetas-cocina) |
| **hacktoberfest-corpus-es/spanish_dish_instruction** | Plats espagnols (format instruction) | Petit jeu | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/hacktoberfest-corpus-es/spanish_dish_instruction) |

### Portugal

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Data Set of Portuguese Traditional Recipes Based on Published Cookery Books** (Univ. Évora) | Recettes traditionnelles (hors desserts), noms PT et EN | 1 382 recettes, 421 ingrédients | 📦 Archive | ✅ CC BY | [MDPI Data](https://www.mdpi.com/2306-5729/3/1/9) · [dépôt Évora](https://dspace.uevora.pt/rdpc/bitstream/10174/22969/1/%5b7732%5d%202018%20Data.pdf) |
| **Wikibooks — Livro de receitas** | Recettes collaboratives | Centaines | 📚 Dump wiki (`ptwikibooks`) | ✅ CC BY-SA | [pt.wikibooks.org](https://pt.wikibooks.org/wiki/Livro_de_receitas) |

### Pays-Bas

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Allerhande (Albert Heijn)** | Recettes éditoriales | Milliers (plan du site public) | 🌐 Web ([sitemap](https://www.ah.nl/sitemaps/entities/allerhande/recipes.xml)) | ❌ Propriétaire | [ah.nl/allerhande](https://www.ah.nl/allerhande) |
| **Historical Recipe Web** | Recettes extraites de 4 journaux néerlandais (1945–1995) | 27 411 recettes | 📦 Archive (à vérifier) | ⚠️ À vérifier | [article LDK 2025](https://preview.aclanthology.org/ldl-25-ingestion/2025.ldk-1.5.pdf) |
| **Projet Trifecta** | Recettes d'écoles ménagères et de journaux | Milliers | 📦 Git | ⚠️ À vérifier | [GitHub `trifecta-project`](https://github.com/trifecta-project) |
| **melvinwevers/Allerhande** | Aspiration d'Allerhande (contenu non documenté) | ? | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/melvinwevers/Allerhande) |
| **RecipeDB — Dutch** | Recettes néerlandaises | Centaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb/search_subregion/Dutch) |

### Russie

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **d0rj/povarenok_recipes_detail** | Recettes détaillées de povarenok.ru | 100 000 à 1 M | 📦 Archive (HF) | ✅ Apache 2.0 (contenu source propriétaire) | [HF](https://huggingface.co/datasets/d0rj/povarenok_recipes_detail) |
| **epishchik/RuRecipes-93k** | Recettes de RussianFood | 92 144 recettes | 📦 Archive (HF) | ⚠️ CC BY-NC 4.0 | [HF](https://huggingface.co/datasets/epishchik/RuRecipes-93k) |
| **dim/povarenok** | Recettes de povarenok.ru | Dizaines de milliers | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/dim/povarenok) |
| **dim/povarenok_10k** | Sous-ensemble | 10 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/dim/povarenok_10k) |
| **5digit/recipes** | Recettes en russe | < 1 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/5digit/recipes) |

### Pologne

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Wikibooks — Książka kucharska** | Recettes collaboratives | Centaines | 📚 Dump wiki (`plwikibooks`) | ✅ CC BY-SA | [pl.wikibooks.org](https://pl.wikibooks.org/wiki/Ksi%C4%85%C5%BCka_kucharska) |
| **Polish Food Dataset** (ELRC-SHARE) | Corpus alimentaire PL (plutôt terminologie et traduction) | ? | 📦 Archive | ⚠️ À vérifier | [ELRC-SHARE](https://elrc-share.eu/repository/browse/polish-food-dataset/8f382758905e11e6bfe700155d02050278973f2f283e4bfba7b386193ed9d66d) |
| **CulturalGround-Recipes — Poland** | Recettes polonaises | Variable | 📦 Archive (JSONL) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/neulab/CulturalGround) |
| **RecipeDB — Polish** | Recettes polonaises (sources anglophones) | Centaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb/search_subregion/Polish) |

### Ukraine

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **CulturalGround-Recipes — ukraine_refined.jsonl** | Recettes ukrainiennes | Variable | 📦 Archive | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/neulab/CulturalGround) |
| **RecipeDB — Ukrainian** | Recettes ukrainiennes | Dizaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb) |

### Grèce

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Depie/Recipes_Greek** | Recettes grecques | CSV de ~18,6 Mo | 📦 Archive (HF) | ✅ Apache 2.0 | [HF](https://huggingface.co/datasets/Depie/Recipes_Greek) |
| **RecipeDB — Greek** | Recettes grecques | Centaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb) |

### Macédoine du Nord

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Macedonian Recipe Dataset** | Recettes macédoniennes collectées et structurées | Milliers | 📦 Archive (voir article) | ⚠️ À vérifier | [arXiv 2510.14128](https://arxiv.org/html/2510.14128v2) |

### Finlande, Suède (données de composition)

| Base | Contenu | Accès | Licence | Lien |
|---|---|---|---|---|
| **Fineli** (THL, Finlande) | Plus de 5 000 aliments, dont des plats décrits par leur recette | 📦 Archive, 🔌 API | ✅ CC BY 4.0 | [fineli.fi](https://fineli.fi) · [export SQL non officiel](https://github.com/mafredri/fineli-sql) |
| **Livsmedelsverket** (Suède) | Composition des aliments, dont des plats | 📦 Archive, 🔌 API | ✅ Open data | [livsmedelsverket.se](https://www.livsmedelsverket.se/en/about-us/open-data/food-composition-data/) |

---

## 4. Amériques

### États-Unis

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **RecipeNLG** (Poznań Univ.) | Titre, ingrédients, étapes, entités alimentaires | 2 231 142 recettes | 🔒 Sur demande (formulaire), 📦 Archive | ⚠️ Recherche, non commercial | [recipenlg.cs.put.poznan.pl](https://recipenlg.cs.put.poznan.pl) · [HF](https://huggingface.co/datasets/recipe_nlg) |
| **Recipe1M+** (MIT CSAIL) | Recettes et images | 1 M de recettes, 13 M d'images | 🔒 Sur demande | ⚠️ Recherche | [im2recipe.csail.mit.edu](http://im2recipe.csail.mit.edu) · [article](https://arxiv.org/pdf/1810.06553) |
| **Food.com Recipes and Interactions** | Recettes et avis (18 ans) | 230 000 à 500 000 recettes, 1,1 à 1,4 M d'avis | 📦 Archive (Kaggle) | ⚠️ À vérifier | [Kaggle (irkaal)](https://www.kaggle.com/datasets/irkaal/foodcom-recipes-and-reviews) · [Papers with Code](https://paperswithcode.com/dataset/food-com-recipes-and-interactions) |
| **Epicurious — Food Ingredients and Recipes with Images** | Recettes et images | ~13 500 recettes | 📦 Archive (Kaggle, HF) | ⚠️ CC BY-SA 3.0 annoncée (contenu source propriétaire) | [HF `Hieu-Pham/kaggle_food_recipes`](https://huggingface.co/datasets/Hieu-Pham/kaggle_food_recipes) |
| **MyPlate Kitchen** (USDA) | Recettes santé, livres de cuisine USDA | Centaines | 🌐 Web | ✅ Attribution requise (certaines recettes de partenaires sont exclues) | [myplate.gov/myplate-kitchen](https://www.myplate.gov/myplate-kitchen) |

*Autres pistes : [Feeding America](https://lib.msu.edu/feedingamericadata) (76 livres de cuisine historiques encodés, MSU) ; [tastyR](https://stat.ethz.ch/CRAN/web/packages/tastyR/refman/tastyR.html) (Allrecipes, CC0).*

### Canada

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **ITHQ — collection numérique** (Québec) | Livres de cuisine québécois anciens numérisés | Centaines | 📄 PDF | ⚠️ À vérifier | [m3.ithq.qc.ca](https://m3.ithq.qc.ca/collection/00000546.pdf) |
| **Nova Scotia Archives — What's Cooking?** | Recettes manuscrites ou imprimées anciennes | ~1 000 | 🌐 Web | ⚠️ À vérifier | [archives.novascotia.ca/cooking](https://archives.novascotia.ca/cooking/) |
| **Wikisource FR — *Nouvelle cuisinière canadienne*** | Livre ancien transcrit | Centaines de recettes | 📚 Dump wiki | ✅ Domaine public | [Wikisource](https://fr.wikisource.org/wiki/Nouvelle_cuisini%C3%A8re_canadienne) |
| **Canadiana / Internet Archive (CIHM)** | Microfiches de livres canadiens anciens | Dizaines | 📄 PDF/OCR | ✅ Domaine public | [archive.org — cihm](https://archive.org/details/cihm_95315) |
| **BAnQ** (Bibliothèque et Archives nationales du Québec) | Livres de cuisine québécois numérisés | Dizaines | 📄 PDF | ⚠️ Variable | [collections.banq.qc.ca](https://collections.banq.qc.ca) |

### Mexique et Amérique latine hispanophone

| Pays | Base | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| Plusieurs pays | **somosnlp/RecetasDeLaAbuela** | 10 000 à 100 000 | 📦 Archive (HF) | ⚠️ OpenRAIL | [HF](https://huggingface.co/datasets/somosnlp/RecetasDeLaAbuela) |
| Mexique | **What's Cooking — Mexican** (ingrédients seulement) | Milliers | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-mexican) |
| Bolivie | **asoria/bolivian-recipes** (EN) | Petit jeu | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/asoria/bolivian-recipes) |
| Équateur | **pabloce/ecuador-recipes-qa** et **pabloce/ecuadorfood** | Petits jeux | 📦 Archive (HF) | ⚠️ À vérifier | [HF qa](https://huggingface.co/datasets/pabloce/ecuador-recipes-qa) · [HF food](https://huggingface.co/datasets/pabloce/ecuadorfood) |
| Pérou | **PeruFoodNet** (4 000 images de plats, sans recettes) | 4 000 images | 📦 Archive (Mendeley) | ⚠️ À vérifier | [Mendeley](https://data.mendeley.com/datasets/hxhbbm497d) |

### Brésil

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **TudoGostoso** | Recettes communautaires | 200 000+ | 🌐 Web | ❌ Propriétaire | [tudogostoso.com.br](https://www.tudogostoso.com.br) |
| **CulBras** | Recettes brésiliennes en portugais avec traduction anglaise | ~120 000 mots par langue | 📦 Archive (voir article) | ⚠️ À vérifier | [article](https://comum.rcaap.pt/entities/publication/35cfdba8-b7fc-4ddc-b699-fe76090279a2) |
| **Crawl TudoGostoso (UFMG)** | Recettes, commentaires et notes | Site complet | 🔒 Sur demande (auteurs) | ⚠️ Recherche | [article UFMG](https://homepages.dcc.ufmg.br/~fabricio/download/sbsc2013%20(1).pdf) |
| **What's Cooking — Brazilian** (ingrédients seulement) | Listes d'ingrédients | Centaines | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-brazilian) |
| **Classification de recettes brésiliennes** (ENIAC) | Recettes de sites brésiliens | Milliers | 📦 Voir article | ⚠️ À vérifier | [SBC](https://sol.sbc.org.br/index.php/eniac/article/download/9304/9206) |

---

## 5. Asie

### Chine

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **XiaChuFang Recipe Corpus** (下厨房, Baidu et Tsinghua) | Nom, description, ingrédients, étapes | 1 520 327 recettes (1,87 Go) | 📦 Archive (JSON, torrent) | ⚠️ Recherche | [page officielle](https://counterfactual-recipe-generation.github.io/dataset_en.html) · [hyper.ai](https://hyper.ai/en/datasets/28489) |
| **RecipeGen** (douguo) | Recettes étape par étape avec images | Dizaines de milliers | 📦 Git | ⚠️ À vérifier | [GitHub](https://github.com/zhangdaxia22/RecipeGen) |
| **CulturalRecipes** (Cao et al., TACL 2024) | Recettes chinoises et anglaises adaptées | Milliers | 📦 Archive | ⚠️ Article en CC BY 4.0, jeu à vérifier | [article](https://aclanthology.org/2024.tacl-1.5.pdf) |
| **Chinese Cookbook** (EPFL) | Livre historique numérisé (CSV ZH/EN) | Centaines | 📦 Projet étudiant | ⚠️ À vérifier | [fdh.epfl.ch](https://fdh.epfl.ch/index.php/Chinese_Cookbook) |
| **What's Cooking — Chinese** (ingrédients seulement) | Listes d'ingrédients | Milliers | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-chinese) |

### Japon

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Cookpad Recipe Dataset** (NII IDR) | Recettes et repas | ~1,7 M de recettes, 36 000 repas | 🔒 Sur demande (recherche) | ⚠️ Recherche | [NII IDR — Cookpad](https://www.nii.ac.jp/dsc/idr/cookpad/) |
| **Rakuten Recipe** (NII IDR) | Recettes et images | Centaines de milliers | 🔒 Sur demande (recherche) | ⚠️ Recherche | [NII IDR — Rakuten](https://www.nii.ac.jp/dsc/idr/en/rakuten) |
| **Our-Regional-Cuisines** (郷土料理) | Plats régionaux : histoire et recette | 1 355 entrées | 📦 Archive (HF) | ⚠️ À vérifier (source MAFF) | [HF](https://huggingface.co/datasets/JunichiroMorita/Our-Regional-Cuisines) |
| **JFC-Recipe** (LREC 2026) | Recettes d'utilisateurs avec estimation nutritionnelle | Milliers | 📦 Voir article | ⚠️ À vérifier | [ACL Anthology](https://aclanthology.org/2026.lrec-1.504/) |
| **nhkrecipe-100-anno** | Recettes NHK annotées (états des ingrédients) | 100 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/mashi6n/nhkrecipe-100-anno-1) |

### Corée du Sud

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **만개의레시피 (10000recipe)** | Recettes communautaires | 200 000+ | 🌐 Web | ❌ Propriétaire | [10000recipe.com](https://www.10000recipe.com) |
| **조리식품의 레시피 DB** (Ministère de la sécurité alimentaire, MFDS) | Recettes avec étapes, images et nutriments | Environ un millier (à vérifier) | 🔌 API (JSON/XML, clé gratuite) | ✅ Open data public (KOGL) | [foodsafetykorea.go.kr](https://www.foodsafetykorea.go.kr/api/openApiInfo.do?svc_no=COOKRCP01) |
| **Recettes du 농림수산식품교육문화정보원** (EPIS) | Recettes et ingrédients principaux (produits agricoles coréens) | Centaines | 🔌 API | ✅ Open data public | [data.go.kr 15056535](https://www.data.go.kr/data/15056535/openapi.do) |
| **한국전통 식품정보** (Office de la propriété intellectuelle) | Savoirs culinaires traditionnels | Milliers | 🔌 API | ✅ Open data public | [data.go.kr 15002149](https://www.data.go.kr/data/15002149/openapi.do) |
| **What's Cooking — Korean** (ingrédients seulement) | Listes d'ingrédients | Centaines | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-korean) |

### Inde

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **RecipeDB — Indian Subcontinent** | Recettes avec nutriments | Dizaines de milliers | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb/search_region/Indian%20Subcontinent) |
| **6000+ Indian Food Recipes** (Archana's Kitchen) | Recettes, ingrédients, temps, cuisine régionale | ~6 000 | 📦 Archive (Mendeley, Kaggle) | ⚠️ Mendeley (CC BY 4.0 probable, à vérifier ; contenu source propriétaire) | [Mendeley](https://data.mendeley.com/datasets/xsphgmmh7b) |
| **INDoRI** | Recettes indiennes et ingrédients | 5 187 | 📦 Voir article | ⚠️ À vérifier | [arXiv 2309.10403](https://arxiv.org/abs/2309.10403v1) |
| **Khana** | Base complète de la cuisine indienne | Milliers | 📦 Voir article | ⚠️ À vérifier | [arXiv 2509.06006](https://arxiv.org/html/2509.06006v1) |
| **Anupam007/Indian_recipe** | Recettes indiennes | Milliers | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/Anupam007/Indian_recipe) |

### Indonésie

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Indonesian Food Recipes** (aspiration Cookpad, 2018) | Titre, ingrédients, étapes, « loves » | ~14 000 | 📦 Archive (Kaggle) | ⚠️ À vérifier | [Kaggle (canggih)](https://www.kaggle.com/datasets/canggih/indonesian-food-recipes) |
| **Food Recipes Dataset** (albertnathaniel12) | Recettes indonésiennes classées par catégorie | ~15 000 | 📦 Archive (Kaggle) | ⚠️ À vérifier | [Baselight](https://baselight.app/u/kaggle/dataset/albertnathaniel12_food_recipes_dataset) |
| **Sultannn/id_recipe** | Copie HF du jeu canggih | 15 641 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/Sultannn/id_recipe) |
| **Nutritional Analysis of Indonesian Culinary Recipes** | Recettes avec profil nutritionnel | Centaines | 📦 Archive (Mendeley) | ✅ CC BY 4.0 probable | [Mendeley](https://data.mendeley.com/datasets/8b4ztns76h) |

### Vietnam

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **ViFoodRec** (PACLIC 2024) | Recettes traditionnelles et modernes avec notes d'utilisateurs | 5 000+ | 📦 Archive (recherche, gratuit) | ⚠️ Recherche | [ACL Anthology](https://aclanthology.org/2024.paclic-1.4) |
| **CulturalGround-Recipes — Vietnam** | Recettes vietnamiennes | Variable | 📦 Archive | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/neulab/CulturalGround) |
| **What's Cooking — Vietnamese** (ingrédients seulement) | Listes d'ingrédients | Centaines | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-vietnamese) |

### Thaïlande

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **pythainlp/thai_food_v1.0** | Recettes de livres anciens et réseaux sociaux | 159 recettes | 📦 Archive (HF) | ✅ CC0 | [HF](https://huggingface.co/datasets/pythainlp/thai_food_v1.0) |
| **What's Cooking — Thai** (ingrédients seulement) | Listes d'ingrédients | Centaines | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-thai) |

### Philippines

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **joackimagno/FILIPINO_RECIPES_2K_V2** | Nom, temps, portions, ingrédients, instructions | ~2 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/joackimagno/FILIPINO_RECIPES_2K_V2) |
| **joackimagno/FILIPINO_RECIPES_2K** | Idem (version 1) | ~2 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/joackimagno/FILIPINO_RECIPES_2K) |
| **joackimagno/FILIPINO_RECIPES_1K** | Idem | ~1 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/joackimagno/FILIPINO_RECIPES_1K) |
| **What's Cooking — Filipino** (ingrédients seulement) | Listes d'ingrédients | Centaines | 📦 Archive | ⚠️ Kaggle | [RWTH](https://ahorn.rwth-aachen.de/dataset/cooking-filipino) |

### Malaisie, Pakistan, Bangladesh

| Pays | Base | Accès | Licence | Lien |
|---|---|---|---|---|
| Malaisie, Pakistan, Bangladesh | **CulturalGround-Recipes** (un fichier par pays) | 📦 Archive (JSONL) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/neulab/CulturalGround) |
| Malaisie, Pakistan | **WorldCuisines food-kb** (plats, pas de recettes) | 📦 Archive | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/worldcuisines/food-kb) |

---

## 6. Moyen-Orient

### Turquie

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **mmkocak/turkish-recipes-175K** | Recettes turques | ~175 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/mmkocak/turkish-recipes-175K) |
| **mertbozkurt/turkish-recipe** | Recettes (questions-réponses, génération de texte) | 100 000 à 1 M | 📦 Archive (CSV, HF) | ✅ MIT | [HF](https://huggingface.co/datasets/mertbozkurt/turkish-recipe) |
| **SedatAl/Turkish_Recipe_v3** | Ingrédients et étapes | ~25 500 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/SedatAl/Turkish_Recipe_v3) |
| **habanoz/yemek_tarif_24k_text** | Recettes de yemek.com | ~24 000 | 📦 Archive (HF) | ⚠️ À vérifier (contenu source propriétaire) | [HF](https://huggingface.co/datasets/habanoz/yemek_tarif_24k_text) |
| **Uunan/turkish-cuisine-qa** | Plats : catégorie, ville d'origine, ingrédients, recettes (Kültür Portalı, yemek.com) | Milliers | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/Uunan/turkish-cuisine-qa) |

### Iran

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **dadashzadeh/Persian_Cooking** | Nom, temps, méthode, difficulté, catégorie | 1 000 à 10 000 | 📦 Archive (HF) | ✅ MIT | [HF](https://huggingface.co/datasets/dadashzadeh/Persian_Cooking) |
| **mainkilora/Persian_Cooking** | Recettes en persan | 1 000 à 10 000 | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/mainkilora/Persian_Cooking) |

### Monde arabe

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **RecipeDB — Middle Eastern** | Recettes (Égypte, Liban…) avec nutriments | Centaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb/search_region/Middle%20Eastern) |
| **ArSyra Food & Culture** | Plats, ingrédients, recettes en dialectes régionaux | Échantillon de 50 lignes, jeu complet payant | 🔒 Sur demande, payant | ❌ Commercial | [HF](https://huggingface.co/datasets/ArSyra/arsyra-food) |
| **ayajoharji/recipes_arabic** | Petit CSV de recettes | ~16 Ko | 📦 Archive (HF Space) | ⚠️ À vérifier | [HF](https://huggingface.co/spaces/ayajoharji/recipes_arabic) |

### Israël

| Base | Contenu | Taille | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Jewish Food Society** | Recettes et histoires familiales (collections israéliennes) | Centaines | 🌐 Web | ❌ Propriétaire | [jewishfoodsociety.org](https://www.jewishfoodsociety.org/collections/asif-culinary-institute-israel-recipes) |
| **RecipeDB — Israeli** | Recettes israéliennes | Dizaines | 🌐 Web | ⚠️ Académique | [RecipeDB](https://cosylab.iiitd.edu.in/recipedb/search_subregion/Israeli) |
| **AFKatz/Recipe-parser** | Recettes juives des montagnes (en russe) | 42 | 📦 Archive (HF) | ⚠️ CC BY-NC 4.0 | [HF](https://huggingface.co/datasets/AFKatz/Recipe-parser) |

---

## 7. Afrique

Aucune grande base de recettes ouverte n'a été trouvée pour un pays africain. Les jeux existants sont petits ou ne contiennent que des images.

| Pays | Base | Contenu | Accès | Licence | Lien |
|---|---|---|---|---|---|
| Nigeria | **Tinny-Robot/Nigerian-Foods** | Plats nigérians (texte, < 1 000 lignes) | 📦 Archive (HF) | ⚠️ Inconnue | [HF](https://huggingface.co/datasets/Tinny-Robot/Nigerian-Foods) |
| Éthiopie | **Tinsae/Ethiopian-foods** | Plats éthiopiens | 📦 Archive (Parquet, HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/Tinsae/Ethiopian-foods) |
| Cameroun, Ghana | **African Foods Datasets** (Data in Brief, 2024) | Images de plats | 📦 Archive (Mendeley) | ✅ CC BY (images) | [Mendeley](https://data.mendeley.com/datasets/rrzhwbg3kw) |
| Ghana | **devkyle/ghanaian-food-dataset** | Images de plats ghanéens | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/devkyle/ghanaian-food-dataset) |
| Maroc, Égypte, Afrique de l'Ouest… | **RecipeDB** (régions African, Middle Eastern), **TheMealDB** (areas Moroccan, Egyptian, Tunisian, Kenyan), **World Wide Dishes** | Voir [section 1](#1-sources-multi-pays) | 🌐 / 🔌 / 📦 | ⚠️ | — |

---

## 8. Océanie

| Pays | Base | Contenu | Accès | Licence | Lien |
|---|---|---|---|---|---|
| Australie | **State Library of Queensland — Food history: printed and manuscript recipe books 1669–1990** | Livres de recettes imprimés et manuscrits | 🌐 Web (ressource électronique) | ⚠️ Abonnement ou accès bibliothèque | [slq.qld.gov.au](https://www.slq.qld.gov.au/eresources/food-history-printed-and-manuscript-recipe-books-1669-1990) |
| Australie | **Trove** (Bibliothèque nationale d'Australie) | Recettes parues dans la presse numérisée | 🔌 API Trove (clé gratuite) | ✅ / ⚠️ Domaine public pour les articles anciens | [trove.nla.gov.au](https://trove.nla.gov.au) |

---

## 9. Pays sans base identifiée

Aucune base de recettes nationale n'a été trouvée pour les ~150 autres pays, en particulier :

- **Afrique** : presque tout le continent, en dehors des petits jeux de la [section 7](#7-afrique).
- **Asie centrale, Caucase, Asie du Sud-Est** (hors Indonésie, Vietnam, Thaïlande, Philippines, Malaisie).
- **Amérique centrale et Caraïbes**, et en Amérique du Sud : Argentine, Chili, Colombie, Venezuela.
- **Europe** : pays baltes, Balkans (hors Macédoine du Nord), Hongrie, Tchéquie, Slovaquie, Roumanie, Bulgarie, Scandinavie (hors données de composition).
- **Océanie** : en dehors de l'Australie.

Pour ces pays, les sources multi-pays de la [section 1](#1-sources-multi-pays) sont les seules options : RecipeDB, TheMealDB, Wikibooks Cookbook (classement par cuisine nationale), World Wide Dishes et WorldCuisines. Les **Wikibooks** dans d'autres langues (cs, hu, ro, sv…) peuvent aussi contenir des livres de cuisine : il faut le vérifier langue par langue sur [wikibooks.org](https://www.wikibooks.org).

---

## 10. Compléments utiles

Ces bases ne contiennent pas de recettes, mais elles enrichissent une base de recettes avec la nutrition, l'impact environnemental ou le vocabulaire.

| Base | Pays | Contenu | Accès | Licence | Lien |
|---|---|---|---|---|---|
| **Ciqual** (ANSES) | France | Composition nutritionnelle de 3 484 aliments | 📦 Archive | ✅ Réutilisation avec citation d'ANSES | [ciqual.anses.fr](https://ciqual.anses.fr) · [data.gouv.fr](https://www.data.gouv.fr/datasets/table-de-composition-nutritionnelle-des-aliments-ciqual-2020) |
| **Agribalyse** (ADEME, INRAE) | France | Impact environnemental de 2 500+ aliments, dont des plats composés (détail par ingrédient) | 📦 Archive, 🔌 API | ✅ Licence Ouverte Etalab | [data.gouv.fr — détail par ingrédient](https://www.data.gouv.fr/dataservices/agribalyse-detail-par-ingredient) |
| **Glossaire de la cuisine professionnelle** (METRO) | France | 152 termes FR/EN en 10 catégories | 📦 Archive | ✅ CC BY 4.0 | [data.gouv.fr](https://www.data.gouv.fr/datasets/glossaire-de-la-cuisine-professionnelle) |
| **Open Food Facts** | Monde | Produits alimentaires, ingrédients, nutrition | 📦 Archive, 🔌 API | ✅ ODbL 1.0 | [openfoodfacts.org](https://world.openfoodfacts.org/data) |
| **USDA FoodData Central** | États-Unis | Composition nutritionnelle | 📦 Archive, 🔌 API | ✅ CC0 | [fdc.nal.usda.gov](https://fdc.nal.usda.gov/api-guide) |
| **PaulineSanchez/Dataset_food_translation_fr_en** | France | Traductions alimentaires FR ↔ EN | 📦 Archive (HF) | ⚠️ À vérifier | [HF](https://huggingface.co/datasets/PaulineSanchez/Dataset_food_translation_fr_en) |

---

## 11. Application du plafond de 2 000 recettes

Pour chaque base, Popote ne traite que les **2 000 recettes les mieux notées**. Les bases plus petites sont prises en entier. La règle complète (moyenne bayésienne, remplacement des recettes rejetées, repêchage) est décrite dans le [README](../README.md#sélection--2-000-recettes-au-plus-par-base).

**Critère de classement**, du plus fiable au moins fiable (on prend le premier disponible) :

| Ordre | Critère | Exemple |
|---|---|---|
| 1 | Note moyenne des utilisateurs, corrigée par le nombre d'avis | Food.com, ViFoodRec |
| 2 | Popularité sans note : « j'aime », favoris, pages vues | Cookpad Indonésie (« loves »), Wikibooks (pages vues Wikimedia) |
| 3 | Pré-score de qualité calculé par Popote (quantités, temps, portions, étapes) | Livres anciens, wikis sans statistiques, jeux HF sans note |

### Bases dépassant 2 000 recettes

Ce sont les seules bases pour lesquelles le classement change le résultat. Les signaux marqués « à vérifier » n'ont pas été confirmés dans le jeu lui-même : il faut ouvrir le fichier avant de configurer la source.

| Pays | Base | Taille totale | Signal de classement | Licence |
|---|---|---|---|---|
| Multi-pays | Wikibooks Cookbook (par cuisine nationale) | Milliers (moins de 2 000 par cuisine en général) | Pages vues sur 12 mois | ✅ |
| France | Cuisine Libre | Plusieurs milliers | À vérifier (pas de note connue) → pré-score | ✅ |
| États-Unis | Food.com Recipes and Interactions | 230 000 à 500 000 | ✅ Note moyenne + nombre d'avis | ⚠️ |
| États-Unis | Epicurious | ~13 500 | À vérifier (le jeu Kaggle d'origine a une note) → pré-score | ⚠️ |
| Italie | Italian gastronomic recipes dataset | Milliers | Enquête de préférences des utilisateurs | ✅ / ⚠️ |
| Espagne, Amérique latine | RecetasDeLaAbuela, RecetasSomosNLP, recetas-cocina | 10 000 à 100 000 | À vérifier → pré-score | ✅ / ⚠️ |
| Russie | povarenok_recipes_detail, RuRecipes-93k | 92 000 à 1 M | À vérifier (likes ou vues probables sur les sites d'origine) → pré-score | ✅ / ⚠️ |
| Grèce | Depie/Recipes_Greek | ~18,6 Mo de CSV | À vérifier → pré-score | ✅ |
| Turquie | turkish-recipes-175K, turkish-recipe, Turkish_Recipe_v3, yemek_tarif_24k | 24 000 à 1 M | À vérifier → pré-score | ✅ / ⚠️ |
| Iran | Persian_Cooking | 1 000 à 10 000 | À vérifier → pré-score | ✅ |
| Chine | XiaChuFang Recipe Corpus | 1 520 327 | À vérifier → pré-score | ⚠️ |
| Inde | 6000+ Indian Food Recipes, INDoRI | 5 000 à 6 000 | À vérifier → pré-score | ⚠️ |
| Indonésie | Indonesian Food Recipes (Cookpad) | ~14 000 | ✅ Nombre de « loves » | ⚠️ |
| Vietnam | ViFoodRec | 5 000+ | ✅ Notes des utilisateurs | ⚠️ |
| Brésil | Crawl TudoGostoso (UFMG) | Site complet | ✅ Notes et commentaires | ⚠️ |
| Japon | Cookpad, Rakuten Recipe | Centaines de milliers à 1,7 M | À vérifier (accès sur demande) | ⚠️ |

### Bases prises en entier (2 000 recettes ou moins)

Wikilivres, METRO France (411), Wikisource et Gutenberg (livres anciens), Wellcome / Internet Archive, LinuxFr, TheMealDB, Data Set of Portuguese Traditional Recipes (1 382), Filipino Recipes (1 000 à 2 000), thai_food (159), Our-Regional-Cuisines (1 355), MFDS Corée (~1 000), Wikibooks dans les autres langues (centaines de recettes chacun). Pour ces bases, le classement ne sert qu'à choisir l'ordre de traitement.
