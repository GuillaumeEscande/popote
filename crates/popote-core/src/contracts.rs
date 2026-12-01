//! Versioned data contracts exchanged between pipeline stages.
//!
//! ```text
//! fetch      → RawDocument
//! extract    → Extraction (ExtractedRecipe | NotARecipe)
//! translate  → ExtractedRecipe (in the target language)
//! structure  → StructuredArtifact (LLM output, validated)
//! annotate   → AnnotatedArtifact (role of each ingredient, techniques)
//! render     → RenderedRecipe (Cooklang text, reparsed)
//! resolve    → ResolvedRecipe (ingredients linked to the dictionary)
//! publish    → PublishReceipt (row written in the catalog)
//! ```
//!
//! Bump [`CONTRACT_VERSION`] when a breaking change is made, so that stages
//! depending on it are re-run.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const CONTRACT_VERSION: u32 = 1;

/// Language every recipe is published in.
pub const TARGET_LANG: &str = "fr";

// ---------------------------------------------------------------- provenance

/// Where a recipe comes from. Travels unchanged through every stage so that
/// attribution and licence are never lost.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Provenance {
    pub source: String,
    pub external_id: String,
    pub url: Option<String>,
    pub license: String,
    pub attribution: Option<String>,
    pub author: Option<String>,
    /// Language of the original document (ISO 639-1).
    pub original_lang: String,
}

// ---------------------------------------------------------------- fetch

/// Raw document as returned by a source (HTML, JSON, wikitext…).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawDocument {
    pub content_type: String,
    pub url: Option<String>,
    pub body: String,
}

// ---------------------------------------------------------------- extract

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Extraction {
    Recipe(ExtractedRecipe),
    NotARecipe { reason: String },
}

/// Recipe extracted deterministically from a raw document, still in the
/// source language and wording. Fields are best effort: the LLM stage fills
/// the gaps from `raw_text`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExtractedRecipe {
    pub provenance: Option<Provenance>,
    pub lang: String,
    pub title: String,
    pub description: Option<String>,
    pub servings: Option<String>,
    pub prep_min: Option<u32>,
    pub cook_min: Option<u32>,
    pub total_min: Option<u32>,
    pub difficulty: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub ingredients: Vec<ExtractedIngredient>,
    #[serde(default)]
    pub steps: Vec<ExtractedStep>,
    /// Unstructured text, used when the source has no clear structure
    /// (old books, free-form pages).
    pub raw_text: Option<String>,
    pub notes: Option<String>,
    /// Country / cuisine, used to split multi-country sources for selection.
    #[serde(default)]
    pub country: Option<String>,
    /// Ranking signals provided by the source (ratings, popularity…).
    #[serde(default)]
    pub signals: RankSignals,
}

/// Signals used by the `select` stage to keep the best recipes of a source.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RankSignals {
    /// Average user rating normalized to [0, 1].
    pub rating: Option<f64>,
    /// Number of ratings / reviews.
    pub rating_count: Option<u64>,
    /// Likes, favourites, stars…
    pub popularity: Option<f64>,
    /// Page views over a recent period.
    pub pageviews: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExtractedIngredient {
    pub section: Option<String>,
    /// Ingredient line as written in the source: "250 g de cassis".
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExtractedStep {
    pub section: Option<String>,
    pub text: String,
}

// ---------------------------------------------------------------- structure (LLM)

/// Recette normalisée produite par le LLM. Les clés sont en français car
/// c'est le contrat présenté au modèle.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct StructuredRecipe {
    /// `false` si le document n'est pas une recette exploitable (sommaire,
    /// article, technique sans ingrédients…).
    pub est_une_recette: bool,
    /// Raison du rejet quand `est_une_recette` vaut `false`.
    #[serde(default)]
    pub raison_rejet: Option<String>,
    /// Titre court et naturel, en français, sans majuscules superflues.
    pub titre: String,
    /// Une phrase d'accroche, facultative.
    #[serde(default)]
    pub description: Option<String>,
    /// Nombre de portions (personnes). Estimer si absent.
    #[serde(default)]
    pub portions: Option<u32>,
    #[serde(default)]
    pub temps_preparation_min: Option<u32>,
    #[serde(default)]
    pub temps_cuisson_min: Option<u32>,
    pub difficulte: Difficulty,
    pub type_plat: DishType,
    /// 0 à 6 mots-clés en minuscules (origine, saison, régime, technique).
    #[serde(default)]
    pub tags: Vec<String>,
    pub ingredients: Vec<StructuredIngredient>,
    pub etapes: Vec<StructuredStep>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Difficulty {
    Facile,
    Moyen,
    Difficile,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DishType {
    Entree,
    Plat,
    Accompagnement,
    Dessert,
    Gouter,
    Boisson,
    Sauce,
    Autre,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct StructuredIngredient {
    /// Identifiant court unique dans la recette : i1, i2, i3…
    pub id: String,
    /// Nom canonique générique, au singulier, en minuscules, sans quantité ni
    /// préparation : "oeuf", "farine de blé", "beurre", "lardon".
    pub canonique: String,
    /// Nom tel qu'il doit apparaître dans la recette : "œufs", "beurre fondu".
    pub texte: String,
    /// Quantité numérique (0.5 pour un demi). null si non quantifiable.
    #[serde(default)]
    pub quantite: Option<f64>,
    /// Unité métrique ou culinaire : g, kg, ml, cl, l, c. à soupe, c. à café,
    /// pincée, tranche, gousse, feuille, botte, sachet… null pour une pièce.
    #[serde(default)]
    pub unite: Option<String>,
    /// Ingrédient facultatif (décoration, variante).
    #[serde(default)]
    pub optionnel: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct StructuredStep {
    /// Texte de l'étape. Chaque ingrédient utilisé est référencé par son id
    /// entre accolades, ex. "Battre {i2} avec {i1}.". Chaque ingrédient doit
    /// apparaître dans au moins une étape.
    pub texte: String,
    /// Durée d'attente ou de cuisson de l'étape en minutes, si explicite.
    #[serde(default)]
    pub minuteur_min: Option<f64>,
}

/// Output of the `structure` stage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructuredArtifact {
    pub provenance: Provenance,
    pub recipe: StructuredRecipe,
    pub llm: LlmTrace,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct LlmTrace {
    pub model: String,
    pub prompt_version: String,
    pub attempts: u32,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub duration_ms: u64,
    /// Deterministic fixes applied by `cook::repair`.
    #[serde(default)]
    pub repairs: u32,
}

// ---------------------------------------------------------------- annotate

/// What an ingredient does in *this* recipe: decides which substitutions
/// make sense (glucose as a sweetener can become sugar, not as an
/// anti-crystallizer in a caramel).
#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The heart of the dish (the leek of a leek soup, the chicken of a roast).
    Principal,
    /// Filling or topping (ham in a quiche, vegetables in a stir-fry).
    Garniture,
    /// Gives structure to a dough or batter (flour, starch).
    Structure,
    /// Binds (egg in a cake, egg in meatballs).
    Liant,
    /// Makes it rise (baking powder, yeast, whipped egg whites).
    Levant,
    /// Thickens a sauce or a cream (cornflour, flour in a roux).
    Epaississant,
    Sucrant,
    /// Prevents crystallization (glucose, invert sugar in a caramel, sorbet).
    AntiCristallisant,
    MatiereGrasse,
    Liquide,
    Acidite,
    /// Flavour: herbs, spices, aromatics, zest.
    Arome,
    /// Salt and pepper level.
    Assaisonnement,
    Decoration,
    /// Cooking medium: frying oil, poaching water, greasing the mould.
    Cuisson,
}

impl Role {
    pub const ALL: &[Role] = &[
        Role::Principal,
        Role::Garniture,
        Role::Structure,
        Role::Liant,
        Role::Levant,
        Role::Epaississant,
        Role::Sucrant,
        Role::AntiCristallisant,
        Role::MatiereGrasse,
        Role::Liquide,
        Role::Acidite,
        Role::Arome,
        Role::Assaisonnement,
        Role::Decoration,
        Role::Cuisson,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Principal => "principal",
            Role::Garniture => "garniture",
            Role::Structure => "structure",
            Role::Liant => "liant",
            Role::Levant => "levant",
            Role::Epaississant => "epaississant",
            Role::Sucrant => "sucrant",
            Role::AntiCristallisant => "anti_cristallisant",
            Role::MatiereGrasse => "matiere_grasse",
            Role::Liquide => "liquide",
            Role::Acidite => "acidite",
            Role::Arome => "arome",
            Role::Assaisonnement => "assaisonnement",
            Role::Decoration => "decoration",
            Role::Cuisson => "cuisson",
        }
    }

    /// Lenient parsing of what the model or a rule file writes.
    pub fn parse(s: &str) -> Option<Role> {
        let n = crate::text::normalize(s).replace([' ', '-'], "_");
        let n = n.trim_matches('_');
        Role::ALL.iter().copied().find(|r| r.as_str() == n).or(match n {
            "base" | "ingredient_principal" | "proteine" => Some(Role::Principal),
            "farce" | "accompagnement" | "topping" => Some(Role::Garniture),
            "liaison" => Some(Role::Liant),
            "levure" | "levee" | "agent_levant" => Some(Role::Levant),
            "epaississement" | "texture" => Some(Role::Epaississant),
            "sucre" | "edulcorant" => Some(Role::Sucrant),
            "anticristallisant" | "anti_cristallisation" => Some(Role::AntiCristallisant),
            "gras" | "graisse" | "corps_gras" => Some(Role::MatiereGrasse),
            "mouillage" | "hydratation" => Some(Role::Liquide),
            "acide" | "acidifiant" => Some(Role::Acidite),
            "aromate" | "aromatique" | "epice" | "parfum" | "saveur" => Some(Role::Arome),
            "assaisonner" | "sel" => Some(Role::Assaisonnement),
            "deco" | "finition" => Some(Role::Decoration),
            "friture" | "graissage" => Some(Role::Cuisson),
            _ => None,
        })
    }
}

/// Techniques that make some substitutions impossible (no oil in a puff
/// pastry, no sugar for glucose in a caramel).
#[derive(
    Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, PartialOrd, Ord, Hash,
)]
#[serde(rename_all = "snake_case")]
pub enum Technique {
    /// Cake, biscuit, baked batter.
    Patisserie,
    PateBriseeSablee,
    PateFeuilletee,
    /// Yeast dough: bread, brioche, pizza.
    PateLevee,
    Caramel,
    Confiserie,
    GlaceSorbet,
    MonteeEnNeige,
    /// Mayonnaise, hollandaise, vinaigrette.
    Emulsion,
    Friture,
    SansCuisson,
    Conserve,
    CuissonLongue,
    SauceChaude,
}

impl Technique {
    pub const ALL: &[Technique] = &[
        Technique::Patisserie,
        Technique::PateBriseeSablee,
        Technique::PateFeuilletee,
        Technique::PateLevee,
        Technique::Caramel,
        Technique::Confiserie,
        Technique::GlaceSorbet,
        Technique::MonteeEnNeige,
        Technique::Emulsion,
        Technique::Friture,
        Technique::SansCuisson,
        Technique::Conserve,
        Technique::CuissonLongue,
        Technique::SauceChaude,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Technique::Patisserie => "patisserie",
            Technique::PateBriseeSablee => "pate_brisee_sablee",
            Technique::PateFeuilletee => "pate_feuilletee",
            Technique::PateLevee => "pate_levee",
            Technique::Caramel => "caramel",
            Technique::Confiserie => "confiserie",
            Technique::GlaceSorbet => "glace_sorbet",
            Technique::MonteeEnNeige => "montee_en_neige",
            Technique::Emulsion => "emulsion",
            Technique::Friture => "friture",
            Technique::SansCuisson => "sans_cuisson",
            Technique::Conserve => "conserve",
            Technique::CuissonLongue => "cuisson_longue",
            Technique::SauceChaude => "sauce_chaude",
        }
    }

    pub fn parse(s: &str) -> Option<Technique> {
        let n = crate::text::normalize(s).replace([' ', '-'], "_");
        let n = n.trim_matches('_');
        Technique::ALL
            .iter()
            .copied()
            .find(|t| t.as_str() == n)
            .or(match n {
                "gateau" | "biscuit" | "cuisson_au_four" | "four" => Some(Technique::Patisserie),
                "pate_brisee" | "pate_sablee" | "pate_a_tarte" => Some(Technique::PateBriseeSablee),
                "feuilletage" => Some(Technique::PateFeuilletee),
                "pain" | "brioche" | "levee" | "pate_a_pain" => Some(Technique::PateLevee),
                "glace" | "sorbet" => Some(Technique::GlaceSorbet),
                "blancs_en_neige" | "meringue" => Some(Technique::MonteeEnNeige),
                "mayonnaise" => Some(Technique::Emulsion),
                "frit" | "beignet" => Some(Technique::Friture),
                "cru" => Some(Technique::SansCuisson),
                "confiture" | "bocal" | "conservation" => Some(Technique::Conserve),
                "mijote" | "braise" => Some(Technique::CuissonLongue),
                "sauce" => Some(Technique::SauceChaude),
                _ => None,
            })
    }
}

/// Output of the `annotate` stage (LLM), carried down to the catalog.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Annotation {
    pub techniques: Vec<Technique>,
    /// Local ingredient id (i1…) → role. Ingredients the model could not
    /// qualify are absent.
    pub roles: std::collections::BTreeMap<String, Role>,
    #[serde(default)]
    pub llm: LlmTrace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnnotatedArtifact {
    pub provenance: Provenance,
    pub recipe: StructuredRecipe,
    pub annotation: Annotation,
}

// ---------------------------------------------------------------- render

/// Output of the `render` stage: the Cooklang source of truth.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderedRecipe {
    pub provenance: Provenance,
    pub recipe: StructuredRecipe,
    pub cook: String,
    #[serde(default)]
    pub annotation: Option<Annotation>,
}

// ---------------------------------------------------------------- resolve

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedRecipe {
    pub provenance: Provenance,
    pub recipe: StructuredRecipe,
    pub cook: String,
    pub ingredients: Vec<ResolvedIngredient>,
    #[serde(default)]
    pub annotation: Option<Annotation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedIngredient {
    /// Local id in the recipe (i1…).
    pub local_id: String,
    /// Dictionary id ("oeuf").
    pub ingredient_id: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub optional: bool,
    /// The ingredient did not exist and was created (flagged for review).
    pub created: bool,
    #[serde(default)]
    pub role: Option<Role>,
}

// ---------------------------------------------------------------- publish

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishReceipt {
    pub recipe_id: Option<String>,
    pub duplicate_of: Option<String>,
    pub quality: f64,
    pub catalog_version: i64,
}
