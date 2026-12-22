//! JSON exchanged with clients. Kept apart from the domain types, so that a
//! refactoring never changes the public contract by accident.

use popote_catalog::{Count, DictionaryEntry, RecipeCard, RecipeFull};
use popote_core::cook::{Body, StepItem};
use popote_core::roll::Scored;
use popote_core::substitute::{Alternative, Diet, Knowledge};
use popote_query::{Action, Adaptation};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

// ---------------------------------------------------------------- requests

/// Filtres de la liste des recettes.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Texte cherché dans le titre, les ingrédients et les tags.
    pub q: Option<String>,
    /// Ingrédients tous présents, séparés par des virgules (`oeuf,fromage`).
    pub ingredients: Option<String>,
    /// Type de plat (voir `/v1/facets`).
    pub course: Option<String>,
    pub difficulty: Option<String>,
    pub tag: Option<String>,
    pub source: Option<String>,
    /// Durée totale maximale, en minutes.
    pub max_minutes: Option<u32>,
    /// Régimes, séparés par des virgules (`sans-gluten,vegetarien`).
    pub diets: Option<String>,
    /// `best` (défaut) : pertinence ou qualité ; `duration` : les plus rapides.
    pub sort: Option<String>,
    /// Valeur `next` de la page précédente.
    pub cursor: Option<String>,
    /// Recettes par page (24 par défaut, 100 au plus).
    pub limit: Option<usize>,
}

/// Adaptation demandée pour une recette.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AdaptQuery {
    /// Ingrédients à remplacer, séparés par des virgules.
    pub without: Option<String>,
    /// Régimes à respecter, séparés par des virgules.
    pub diets: Option<String>,
    /// Ingrédients disponibles : les remplacements s'y limitent.
    pub have: Option<String>,
    /// Placard (celui par défaut sinon), séparé par des virgules.
    pub pantry: Option<String>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[serde(default, deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SuggestQuery {
    /// Début du nom de l'ingrédient, synonymes compris.
    pub q: String,
    /// 10 par défaut, 50 au plus.
    pub limit: Option<usize>,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RollBody {
    /// Ce que tu as, par identifiant ou en texte libre.
    #[schema(example = json!(["oeufs", "jambon", "fromage"]))]
    pub have: Vec<String>,
    /// Ce qui est toujours à la maison (placard par défaut si absent).
    pub pantry: Option<Vec<String>>,
    #[schema(example = json!(["sans-gluten"]))]
    pub diets: Vec<String>,
    /// Même graine, même résultat.
    pub seed: Option<u32>,
    /// Proposer des remplacements d'ingrédients (oui par défaut).
    pub substitutes: Option<bool>,
}

// ---------------------------------------------------------------- answers

#[derive(Debug, Serialize, ToSchema)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// Nombre de recettes.
    pub count: u64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FacetsDto {
    pub recipes: u64,
    pub ingredients: u64,
    pub courses: Vec<Choice>,
    pub difficulties: Vec<Choice>,
    pub diets: Vec<Choice>,
    pub tags: Vec<Choice>,
    pub sources: Vec<Choice>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Stats {
    pub recipes: u64,
    pub ingredients: u64,
    pub rules: usize,
    /// Version du catalogue.
    pub catalog_version: String,
    pub exported_at: String,
    pub api_version: &'static str,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IngredientDto {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub recipes: u64,
}

impl From<&DictionaryEntry> for IngredientDto {
    fn from(e: &DictionaryEntry) -> Self {
        Self {
            id: e.id.clone(),
            name: e.name.clone(),
            category: e.category.clone(),
            recipes: e.recipes,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NamedId {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecipeSummary {
    pub id: String,
    pub title: String,
    pub course: Option<String>,
    pub difficulty: Option<String>,
    /// Préparation et cuisson.
    pub minutes: Option<u32>,
    pub servings: Option<u32>,
    pub source: String,
    /// Régimes respectés sans rien changer, d'après une estimation
    /// automatique des allergènes.
    pub diets: Vec<&'static str>,
}

impl From<RecipeCard> for RecipeSummary {
    fn from(c: RecipeCard) -> Self {
        Self {
            id: c.id,
            title: c.title,
            course: c.course,
            difficulty: c.difficulty,
            minutes: c.minutes,
            servings: c.servings,
            source: c.source,
            diets: c.diets.iter().map(Diet::as_str).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Total {
    pub value: u64,
    /// `false` : il y a plus de `value` résultats.
    pub exact: bool,
}

impl From<Count> for Total {
    fn from(c: Count) -> Self {
        Self {
            value: c.value,
            exact: c.exact,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecipeList {
    pub items: Vec<RecipeSummary>,
    /// À renvoyer dans `cursor` pour la page suivante.
    pub next: Option<String>,
    /// Sur la première page seulement.
    pub total: Option<Total>,
    /// Ingrédients demandés mais inconnus, ignorés.
    pub unknown: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct IngredientLine {
    pub id: String,
    pub name: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub optional: bool,
    /// Dans le placard par défaut.
    pub pantry: bool,
    /// Rôle dans la recette (liant, sucrant…).
    pub role: Option<String>,
    /// Allergènes estimés.
    pub allergens: Vec<&'static str>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StepPart {
    Text {
        text: String,
    },
    Ingredient {
        name: String,
        quantity: Option<f64>,
        unit: Option<String>,
    },
    Timer {
        minutes: f64,
    },
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Substitution {
    pub from: NamedId,
    pub to: NamedId,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    /// Phrase prête à afficher : « 180 g de compote de pommes ».
    pub text: String,
    /// De 0 à 1.
    pub confidence: f64,
    /// Effet sur le résultat.
    pub consequence: Option<String>,
    pub adjustments: Option<String>,
    /// Allergènes ajoutés par le remplacement.
    pub introduces: Vec<&'static str>,
}

impl Substitution {
    pub fn new(a: &Alternative, k: &Knowledge) -> Self {
        Self {
            from: NamedId {
                id: a.from_id.clone(),
                name: k.name(&a.from_id).to_string(),
            },
            to: NamedId {
                id: a.to_id.clone(),
                name: a.to_name.clone(),
            },
            quantity: a.quantity,
            unit: a.unit.clone(),
            text: a.describe(),
            confidence: (a.confidence * 100.0).round() / 100.0,
            consequence: a.consequence.clone(),
            adjustments: a.adjustments.clone(),
            introduces: a.introduces.iter().map(|x| x.label()).collect(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Change {
    pub ingredient: NamedId,
    /// Mots de `without` qui le désignent.
    pub unwanted: Vec<String>,
    /// Régimes qu'il ne respecte pas.
    pub breaks: Vec<&'static str>,
    /// `removed` (facultatif, retiré), `replaced` ou `stuck` (rien de connu).
    pub action: &'static str,
    /// La première est utilisée dans la recette adaptée.
    pub alternatives: Vec<Substitution>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdaptationDto {
    pub changes: Vec<Change>,
    /// Mots de `without` absents de cette recette.
    pub absent: Vec<String>,
    /// Toutes les demandes ont pu être satisfaites.
    pub complete: bool,
}

impl AdaptationDto {
    pub fn new(a: &Adaptation, k: &Knowledge) -> Self {
        let written = !matches!(a.cook, Some(Err(_)));
        Self {
            complete: written && !a.changes.iter().any(|c| matches!(c.action, Action::Stuck)),
            absent: a.absent.clone(),
            changes: a
                .changes
                .iter()
                .map(|c| Change {
                    ingredient: NamedId {
                        id: c.ingredient.id.clone(),
                        name: c.ingredient.name.clone(),
                    },
                    unwanted: c.unwanted.clone(),
                    breaks: c.breaks.iter().map(Diet::as_str).collect(),
                    action: match &c.action {
                        Action::Removed => "removed",
                        Action::Replaced(_) => "replaced",
                        Action::Stuck => "stuck",
                    },
                    alternatives: match &c.action {
                        Action::Replaced(l) => {
                            l.iter().take(4).map(|x| Substitution::new(x, k)).collect()
                        }
                        _ => vec![],
                    },
                })
                .collect(),
        }
    }
}

/// Origine de la recette, à afficher avec elle (licences CC BY et CC BY-SA).
#[derive(Debug, Serialize, ToSchema)]
pub struct Credit {
    pub source: String,
    pub url: Option<String>,
    pub author: Option<String>,
    pub attribution: Option<String>,
    pub license: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RecipeDetail {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub course: Option<String>,
    pub difficulty: Option<String>,
    pub servings: Option<u32>,
    pub prep_minutes: Option<u32>,
    pub cook_minutes: Option<u32>,
    pub tags: Vec<String>,
    /// Ingrédients d'origine, avant adaptation.
    pub ingredients: Vec<IngredientLine>,
    /// Étapes, adaptées si une adaptation est demandée.
    pub steps: Vec<Vec<StepPart>>,
    pub adaptation: Option<AdaptationDto>,
    pub credit: Credit,
}

impl RecipeDetail {
    pub fn new(
        r: RecipeFull,
        body: Body,
        adaptation: Option<AdaptationDto>,
        k: &Knowledge,
    ) -> Self {
        Self {
            ingredients: r
                .ingredients
                .into_iter()
                .map(|i| IngredientLine {
                    allergens: k.allergens(&i.id).iter().map(|a| a.label()).collect(),
                    id: i.id,
                    name: i.name,
                    quantity: i.quantity,
                    unit: i.unit,
                    optional: i.optional,
                    pantry: i.pantry,
                    role: i.role,
                })
                .collect(),
            steps: body
                .steps
                .into_iter()
                .map(|s| {
                    s.into_iter()
                        .map(|p| match p {
                            StepItem::Text(text) => StepPart::Text { text },
                            StepItem::Ingredient {
                                name,
                                quantity,
                                unit,
                            } => StepPart::Ingredient {
                                name,
                                quantity,
                                unit,
                            },
                            StepItem::Timer { minutes } => StepPart::Timer { minutes },
                        })
                        .collect()
                })
                .collect(),
            id: r.id,
            title: r.title,
            description: r.description,
            course: r.course,
            difficulty: r.difficulty,
            servings: r.servings,
            prep_minutes: r.prep_min,
            cook_minutes: r.cook_min,
            tags: r.tags,
            adaptation,
            credit: Credit {
                source: r.source,
                url: r.source_url,
                author: r.author,
                attribution: r.attribution,
                license: r.license,
            },
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Face {
    pub recipe: RecipeSummary,
    /// Nombre d'ingrédients demandés que la recette utilise.
    pub used_words: usize,
    /// Ingrédients que tu as et que la recette utilise.
    pub matched: Vec<NamedId>,
    pub substitutions: Vec<Substitution>,
    /// Ingrédients facultatifs retirés à cause d'un régime.
    pub dropped: Vec<NamedId>,
    /// À acheter.
    pub missing: Vec<NamedId>,
}

impl Face {
    pub fn new(s: &Scored, card: RecipeCard, k: &Knowledge) -> Self {
        let named = |ids: &[String]| {
            ids.iter()
                .map(|id| NamedId {
                    id: id.clone(),
                    name: k.name(id).to_string(),
                })
                .collect()
        };
        Self {
            recipe: card.into(),
            used_words: s.groups_used,
            matched: named(&s.matched),
            substitutions: s
                .substitutions
                .iter()
                .map(|a| Substitution::new(a, k))
                .collect(),
            dropped: named(&s.dropped),
            missing: named(&s.missing),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RollResult {
    /// Faces du dé, la plus adaptée en premier. Vide si rien ne convient.
    pub faces: Vec<Face>,
    /// Position dans `faces` de la recette tirée.
    pub winner: Option<usize>,
    /// Recettes utilisant au moins un des ingrédients.
    pub candidates: usize,
    /// Ingrédients non reconnus, ignorés.
    pub unknown: Vec<String>,
    /// À renvoyer pour retrouver ce tirage.
    pub seed: u64,
}

/// French label of a facet value.
pub fn label(id: &str) -> String {
    match id {
        "entree" => "Entrée",
        "plat" => "Plat",
        "accompagnement" => "Accompagnement",
        "dessert" => "Dessert",
        "gouter" => "Goûter",
        "boisson" => "Boisson",
        "sauce" => "Sauce",
        "autre" => "Autre",
        "facile" => "Facile",
        "moyen" => "Moyen",
        "difficile" => "Difficile",
        "sans-oeuf" => "Sans œuf",
        "sans-gluten" => "Sans gluten",
        "sans-lactose" => "Sans lactose",
        "sans-fruits-a-coque" => "Sans fruits à coque",
        "sans-arachide" => "Sans arachide",
        "vegetarien" => "Végétarien",
        "vegan" => "Végan",
        other => other,
    }
    .to_string()
}
