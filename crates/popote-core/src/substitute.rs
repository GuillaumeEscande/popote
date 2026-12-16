//! Ingredient alternatives (Phase 8): which ingredient can replace a missing
//! one in *this* recipe, how much of it, and with which consequence.
//!
//! Pure functions over an in-memory [`Knowledge`] (rules + dictionary), so
//! the CLI, the API and the mobile app share them. Nothing here touches the
//! database: the catalog builds the `Knowledge`, the caller decides what is
//! available (`have` + pantry) and which diets apply.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::contracts::{Role, Technique};
use crate::cook;
use crate::text::normalize;

// ---------------------------------------------------------------- allergens

/// The 14 major allergens of EU regulation 1169/2011.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Allergen {
    Gluten,
    Crustaces,
    Oeuf,
    Poisson,
    Arachide,
    Soja,
    Lait,
    FruitsACoque,
    Celeri,
    Moutarde,
    Sesame,
    Sulfites,
    Lupin,
    Mollusques,
}

impl Allergen {
    pub const ALL: &[Allergen] = &[
        Allergen::Gluten,
        Allergen::Crustaces,
        Allergen::Oeuf,
        Allergen::Poisson,
        Allergen::Arachide,
        Allergen::Soja,
        Allergen::Lait,
        Allergen::FruitsACoque,
        Allergen::Celeri,
        Allergen::Moutarde,
        Allergen::Sesame,
        Allergen::Sulfites,
        Allergen::Lupin,
        Allergen::Mollusques,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Allergen::Gluten => "gluten",
            Allergen::Crustaces => "crustaces",
            Allergen::Oeuf => "oeuf",
            Allergen::Poisson => "poisson",
            Allergen::Arachide => "arachide",
            Allergen::Soja => "soja",
            Allergen::Lait => "lait",
            Allergen::FruitsACoque => "fruits_a_coque",
            Allergen::Celeri => "celeri",
            Allergen::Moutarde => "moutarde",
            Allergen::Sesame => "sesame",
            Allergen::Sulfites => "sulfites",
            Allergen::Lupin => "lupin",
            Allergen::Mollusques => "mollusques",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Allergen::Gluten => "gluten",
            Allergen::Crustaces => "crustacés",
            Allergen::Oeuf => "œuf",
            Allergen::Poisson => "poisson",
            Allergen::Arachide => "arachide",
            Allergen::Soja => "soja",
            Allergen::Lait => "lait",
            Allergen::FruitsACoque => "fruits à coque",
            Allergen::Celeri => "céleri",
            Allergen::Moutarde => "moutarde",
            Allergen::Sesame => "sésame",
            Allergen::Sulfites => "sulfites",
            Allergen::Lupin => "lupin",
            Allergen::Mollusques => "mollusques",
        }
    }

    pub fn parse(s: &str) -> Option<Allergen> {
        let n = normalize(s).replace([' ', '-'], "_");
        Allergen::ALL
            .iter()
            .copied()
            .find(|a| a.as_str() == n)
            .or(match n.as_str() {
                "oeufs" => Some(Allergen::Oeuf),
                "lactose" | "produits_laitiers" => Some(Allergen::Lait),
                "fruits_secs" | "noix" | "fruit_a_coque" => Some(Allergen::FruitsACoque),
                "arachides" | "cacahuete" => Some(Allergen::Arachide),
                "crustace" => Some(Allergen::Crustaces),
                "mollusque" => Some(Allergen::Mollusques),
                "sulfite" | "anhydride_sulfureux" => Some(Allergen::Sulfites),
                _ => None,
            })
    }
}

/// Deterministic allergens deduced from the category and the name. The
/// catalog unions them with the LLM's answer: when in doubt, warn.
pub fn obvious_allergens(name: &str, category: Option<&str>) -> BTreeSet<Allergen> {
    let n = format!(" {} ", normalize(name).replace(['-', '\''], " "));
    let has = |words: &[&str]| words.iter().any(|w| n.contains(&format!(" {w} ")) || n.contains(&format!(" {w}s ")));
    let mut out = BTreeSet::new();
    match category {
        Some("fromage") => {
            out.insert(Allergen::Lait);
        }
        Some("oeuf") => {
            out.insert(Allergen::Oeuf);
        }
        Some("poisson") => {
            out.insert(Allergen::Poisson);
        }
        _ => {}
    }
    let vegetal_milk = has(&["coco", "soja", "amande", "riz", "avoine", "noisette", "cajou"]);
    if has(&["lait", "beurre", "creme", "fromage", "yaourt", "yogourt", "mascarpone", "ricotta", "mozzarella", "parmesan", "emmental", "gruyere", "comte", "feta", "babeurre", "ghee", "lactoserum", "chantilly"])
        && !vegetal_milk
        && !has(&["cacahuete", "arachide"])
    {
        out.insert(Allergen::Lait);
    }
    if has(&["oeuf", "jaune", "blanc d oeuf", "mayonnaise", "meringue"]) && !has(&["poisson", "crevette"]) {
        out.insert(Allergen::Oeuf);
    }
    if has(&["farine", "ble", "seigle", "orge", "epeautre", "pain", "pate", "pates", "semoule", "boulgour", "couscous", "chapelure", "biscuit", "brioche", "spaghetti", "tagliatelle", "lasagne", "nouille", "macaroni", "penne", "gnocchi", "seitan", "biere", "panko"])
        && !has(&["pain de sucre", "farine de riz", "farine de mais", "farine de sarrasin", "farine de pois chiche", "farine de chataigne", "farine de coco", "farine de manioc", "farine de tapioca", "farine d amande", "pate d amande", "pate de curry", "pate de piment", "pate de tomate", "pate de crevette", "nouille de riz", "pate de riz", "galette de riz"])
    {
        out.insert(Allergen::Gluten);
    }
    if has(&["avoine"]) {
        out.insert(Allergen::Gluten);
    }
    if has(&["amande", "noisette", "noix", "pistache", "cajou", "pecan", "macadamia", "praline", "nougat", "frangipane", "massepain"]) && !has(&["noix de coco", "noix de muscade", "noix de saint jacques", "noix de veau", "noix de beurre"]) {
        out.insert(Allergen::FruitsACoque);
    }
    if has(&["arachide", "cacahuete", "beurre de cacahuete"]) {
        out.insert(Allergen::Arachide);
    }
    if has(&["soja", "tofu", "tempeh", "miso", "edamame", "tamari"]) || n.contains(" sauce soja ") {
        out.insert(Allergen::Soja);
    }
    if has(&["sesame", "tahini", "tahin", "gomasio"]) {
        out.insert(Allergen::Sesame);
    }
    if has(&["moutarde"]) {
        out.insert(Allergen::Moutarde);
    }
    if has(&["celeri", "celeri rave", "celeri branche"]) {
        out.insert(Allergen::Celeri);
    }
    if has(&["crevette", "crabe", "homard", "langoustine", "ecrevisse", "langouste", "gambas"]) {
        out.insert(Allergen::Crustaces);
    }
    if has(&["moule", "huitre", "calamar", "seiche", "poulpe", "palourde", "coque", "bulot", "escargot", "saint jacques", "encornet"]) {
        out.insert(Allergen::Mollusques);
    }
    if has(&["vin", "vinaigre de vin", "porto", "madere", "cidre", "champagne", "abricot sec"]) {
        out.insert(Allergen::Sulfites);
    }
    if has(&["poisson", "saumon", "thon", "cabillaud", "anchois", "sardine", "maquereau", "colin", "merlu", "truite", "hareng", "morue", "bar", "dorade", "sole", "nuoc mam", "sauce poisson"]) {
        out.insert(Allergen::Poisson);
    }
    if has(&["lupin"]) {
        out.insert(Allergen::Lupin);
    }
    out
}

// ---------------------------------------------------------------- diets

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Diet {
    SansOeuf,
    SansGluten,
    SansLactose,
    SansFruitsACoque,
    SansArachide,
    Vegetarien,
    Vegan,
}

impl Diet {
    pub const ALL: &[Diet] = &[
        Diet::SansOeuf,
        Diet::SansGluten,
        Diet::SansLactose,
        Diet::SansFruitsACoque,
        Diet::SansArachide,
        Diet::Vegetarien,
        Diet::Vegan,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            Diet::SansOeuf => "sans-oeuf",
            Diet::SansGluten => "sans-gluten",
            Diet::SansLactose => "sans-lactose",
            Diet::SansFruitsACoque => "sans-fruits-a-coque",
            Diet::SansArachide => "sans-arachide",
            Diet::Vegetarien => "vegetarien",
            Diet::Vegan => "vegan",
        }
    }

    pub fn parse(s: &str) -> Option<Diet> {
        let n = normalize(s).replace([' ', '_'], "-");
        Diet::ALL.iter().copied().find(|d| d.as_str() == n).or(match n.as_str() {
            "sans-oeufs" => Some(Diet::SansOeuf),
            "sans-lait" | "sans-produits-laitiers" => Some(Diet::SansLactose),
            "sans-noix" => Some(Diet::SansFruitsACoque),
            "vegetarienne" | "veggie" => Some(Diet::Vegetarien),
            "vegane" | "vegetalien" => Some(Diet::Vegan),
            _ => None,
        })
    }
}

const ANIMAL_FLESH: &[&str] = &["viande", "volaille", "poisson", "fruit_de_mer"];
/// Not flesh by category, but made from a slaughtered animal: not vegetarian.
/// Their descendants (`bouillon-de-volaille` → `bouillon-de-viande`) follow.
const SLAUGHTER_PRODUCTS: &[&str] = &[
    "gelatine",
    "saindoux",
    "lard",
    "suif",
    "graisse-animale",
    "graisse-de-canard",
    "graisse-d-oie",
    "bouillon-de-viande",
    "bouillon-de-boeuf",
    "fond-de-veau",
    "fond-de-viande",
    "extrait-de-viande",
];
/// From a living animal: vegetarian, not vegan (eggs and milk are allergens).
const ANIMAL_PRODUCTS: &[&str] = &["miel"];

// ---------------------------------------------------------------- knowledge

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IngredientInfo {
    pub name: String,
    pub category: Option<String>,
    pub parent_id: Option<String>,
    pub allergens: BTreeSet<Allergen>,
}

/// A substitution rule (`from` → `to`), level 1 (always valid) or 2
/// (valid in some roles / dishes, never with some techniques).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    #[serde(default)]
    pub id: i64,
    pub from_id: String,
    pub to_id: String,
    pub level: u8,
    /// Quantity of `to` for 1 of `from` (in `unit_to` when converting units).
    pub ratio: f64,
    #[serde(default)]
    pub unit_from: Option<String>,
    #[serde(default)]
    pub unit_to: Option<String>,
    /// Share of `from` that can be replaced (0.5 = half); `None` = all.
    #[serde(default)]
    pub max_share: Option<f64>,
    /// Roles where the rule applies (`None` = all).
    #[serde(default)]
    pub roles: Option<Vec<Role>>,
    /// Dish types where the rule applies (`None` = all).
    #[serde(default)]
    pub courses: Option<Vec<String>>,
    #[serde(default)]
    pub excluded_techniques: Vec<Technique>,
    pub confidence: f64,
    #[serde(default)]
    pub consequence: Option<String>,
    #[serde(default)]
    pub adjustments: Option<String>,
}

/// Everything `alternatives` needs: approved rules and the dictionary.
#[derive(Debug, Clone, Default)]
pub struct Knowledge {
    rules: HashMap<String, Vec<Rule>>,
    ingredients: HashMap<String, IngredientInfo>,
    children: HashMap<String, Vec<String>>,
}

impl Knowledge {
    pub fn new(rules: Vec<Rule>, ingredients: HashMap<String, IngredientInfo>) -> Self {
        let mut by_from: HashMap<String, Vec<Rule>> = HashMap::new();
        for r in rules {
            by_from.entry(r.from_id.clone()).or_default().push(r);
        }
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        for (id, info) in &ingredients {
            if let Some(p) = &info.parent_id {
                children.entry(p.clone()).or_default().push(id.clone());
            }
        }
        for c in children.values_mut() {
            c.sort();
        }
        Self {
            rules: by_from,
            ingredients,
            children,
        }
    }

    pub fn rule_count(&self) -> usize {
        self.rules.values().map(Vec::len).sum()
    }

    pub fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.ingredients
            .get(id)
            .map(|i| i.name.as_str())
            .unwrap_or(id)
    }

    pub fn info(&self, id: &str) -> Option<&IngredientInfo> {
        self.ingredients.get(id)
    }

    /// `id` and its ancestors, closest first.
    pub fn lineage(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_string()];
        let mut cur = id.to_string();
        for _ in 0..8 {
            match self.ingredients.get(&cur).and_then(|i| i.parent_id.clone()) {
                Some(p) if !out.contains(&p) => {
                    out.push(p.clone());
                    cur = p;
                }
                _ => break,
            }
        }
        out
    }

    /// Allergens of the ingredient and of its ancestors (emmental → fromage → lait).
    pub fn allergens(&self, id: &str) -> BTreeSet<Allergen> {
        self.lineage(id)
            .iter()
            .filter_map(|i| self.ingredients.get(i))
            .flat_map(|i| i.allergens.iter().copied())
            .collect()
    }

    fn categories(&self, id: &str) -> Vec<&str> {
        self.lineage(id)
            .iter()
            .filter_map(|i| self.ingredients.get(i)?.category.as_deref())
            .collect()
    }

    /// Does `id` break this diet?
    pub fn violates(&self, id: &str, diet: Diet) -> bool {
        let allergens = self.allergens(id);
        let lineage = self.lineage(id);
        let flesh = self
            .categories(id)
            .iter()
            .any(|c| ANIMAL_FLESH.contains(c));
        match diet {
            Diet::SansOeuf => allergens.contains(&Allergen::Oeuf),
            Diet::SansGluten => allergens.contains(&Allergen::Gluten),
            Diet::SansLactose => allergens.contains(&Allergen::Lait),
            Diet::SansFruitsACoque => allergens.contains(&Allergen::FruitsACoque),
            Diet::SansArachide => allergens.contains(&Allergen::Arachide),
            Diet::Vegetarien => {
                flesh
                    || lineage.iter().any(|i| SLAUGHTER_PRODUCTS.contains(&i.as_str()))
                    || allergens.contains(&Allergen::Poisson)
                    || allergens.contains(&Allergen::Crustaces)
                    || allergens.contains(&Allergen::Mollusques)
            }
            Diet::Vegan => {
                self.violates(id, Diet::Vegetarien)
                    || allergens.contains(&Allergen::Oeuf)
                    || allergens.contains(&Allergen::Lait)
                    || lineage.iter().any(|i| ANIMAL_PRODUCTS.contains(&i.as_str()))
            }
        }
    }

    pub fn violated_diets(&self, id: &str, diets: &BTreeSet<Diet>) -> Vec<Diet> {
        diets
            .iter()
            .copied()
            .filter(|d| self.violates(id, *d))
            .collect()
    }
}

// ---------------------------------------------------------------- queries

/// A recipe ingredient that needs a replacement.
#[derive(Debug, Clone, Default)]
pub struct Need {
    pub ingredient_id: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub role: Option<Role>,
}

/// What we know about the recipe around the ingredient.
#[derive(Debug, Clone, Default)]
pub struct RecipeContext {
    /// Dish type (`dessert`, `plat`…).
    pub course: Option<String>,
    pub techniques: BTreeSet<Technique>,
}

#[derive(Debug, Clone, Default)]
pub struct Query<'a> {
    /// Only replacements the user has (`None`: every known replacement).
    pub available: Option<&'a BTreeSet<String>>,
    pub diets: BTreeSet<Diet>,
    /// The original is entirely missing: partial rules (`max_share`) do not help.
    pub full_only: bool,
    /// Ingredients that must not be used as replacements (`--without oeufs`
    /// excludes the whole egg family).
    pub excluded: Option<&'a BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Origin {
    /// Written in a rule (manual or reviewed LLM proposal).
    Rule(i64),
    /// The recipe asks for a generic ingredient and this is a variety of it.
    Variety,
    /// The recipe asks for a variety and this is the generic ingredient.
    Generic,
    /// Same family (both children of the same parent).
    Sibling,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Alternative {
    pub from_id: String,
    pub to_id: String,
    pub to_name: String,
    /// Converted quantity of `to` (`None` when the recipe has none or the
    /// units cannot be converted).
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    /// Partial replacement: share of the original replaced (the rest is kept).
    pub share: Option<f64>,
    pub confidence: f64,
    pub consequence: Option<String>,
    pub adjustments: Option<String>,
    /// Allergens brought by `to` that `from` did not have.
    pub introduces: Vec<Allergen>,
    pub origin: Origin,
}

impl Alternative {
    /// "50 g de sucre", "sucre", "2 c. à soupe d'huile".
    pub fn describe(&self) -> String {
        let qty = match (self.quantity, &self.unit) {
            (Some(q), Some(u)) => format!("{} {u} ", cook::fmt_num(q)),
            (Some(q), None) => format!("{} ", cook::fmt_num(q)),
            _ => String::new(),
        };
        let mut s = if qty.is_empty() {
            self.to_name.clone()
        } else if self.unit.is_some() {
            let elide = self
                .to_name
                .chars()
                .next()
                .is_some_and(|c| "aeiouyhâéèêîôûœAEIOUYH".contains(c));
            format!("{qty}{}{}", if elide { "d'" } else { "de " }, self.to_name)
        } else {
            format!("{qty}{}", self.to_name)
        };
        if let Some(share) = self.share {
            s.push_str(&format!(" (pour {} % seulement)", (share * 100.0).round()));
        }
        s
    }
}

fn unit_key(u: Option<&str>) -> String {
    let n = u.map(normalize).unwrap_or_default();
    let n = n.trim().trim_end_matches('.').to_string();
    match n.as_str() {
        "" | "piece" | "pieces" | "unite" | "unites" => String::new(),
        "gramme" | "grammes" | "gr" => "g".into(),
        "kilo" | "kilogramme" | "kilogrammes" => "kg".into(),
        "litre" | "litres" => "l".into(),
        _ => n.trim_end_matches('s').to_string(),
    }
}

/// Convert the quantity of `need` with `rule`; `(quantity, unit, exact)`.
fn convert(need: &Need, rule: &Rule, share: f64) -> (Option<f64>, Option<String>, bool) {
    let Some(q) = need.quantity else {
        return (None, rule.unit_to.clone().or(need.unit.clone()), true);
    };
    let q = q * share;
    match &rule.unit_to {
        None => (Some(q * rule.ratio), need.unit.clone(), true),
        Some(to) => {
            let from_ok = unit_key(rule.unit_from.as_deref()) == unit_key(need.unit.as_deref());
            if from_ok {
                (Some(q * rule.ratio), Some(to.clone()), true)
            } else {
                // Units we cannot convert (beurre in spoons, rule in grams).
                (None, None, false)
            }
        }
    }
}

/// Replacements for one ingredient of a recipe, best first.
pub fn alternatives(
    k: &Knowledge,
    need: &Need,
    ctx: &RecipeContext,
    q: &Query<'_>,
) -> Vec<Alternative> {
    let from = need.ingredient_id.as_str();
    let from_allergens = k.allergens(from);
    let usable = |to: &str| -> bool {
        to != from
            && q.excluded.is_none_or(|e| !e.contains(to))
            && q.available.is_none_or(|a| a.contains(to))
            && !q.diets.iter().any(|d| k.violates(to, *d))
    };
    let mut best: BTreeMap<String, Alternative> = BTreeMap::new();
    let mut push = |alt: Alternative| {
        if alt.confidence <= 0.0 {
            return;
        }
        match best.get(&alt.to_id) {
            Some(b) if b.confidence >= alt.confidence => {}
            _ => {
                best.insert(alt.to_id.clone(), alt);
            }
        }
    };
    let introduces = |to: &str| -> Vec<Allergen> {
        k.allergens(to)
            .difference(&from_allergens)
            .copied()
            .collect()
    };

    // 1. Rules on the ingredient, then on its ancestors (a rule for `beurre`
    //    also serves `beurre-doux`), slightly less sure.
    for (depth, id) in k.lineage(from).iter().enumerate() {
        let Some(rules) = k.rules.get(id) else {
            continue;
        };
        for rule in rules {
            if !usable(&rule.to_id) {
                continue;
            }
            if rule
                .excluded_techniques
                .iter()
                .any(|t| ctx.techniques.contains(t))
            {
                continue;
            }
            let mut conf = rule.confidence * 0.95f64.powi(depth as i32);
            if let Some(roles) = &rule.roles {
                match need.role {
                    Some(r) if roles.contains(&r) => {}
                    Some(_) => continue,
                    None => conf *= 0.85,
                }
            }
            if let Some(courses) = &rule.courses {
                match &ctx.course {
                    Some(c) if courses.iter().any(|x| x == c) => {}
                    Some(_) => continue,
                    None => conf *= 0.9,
                }
            }
            let share = rule.max_share.filter(|s| *s < 0.999);
            if share.is_some() && q.full_only {
                continue;
            }
            let (quantity, unit, exact) = convert(need, rule, share.unwrap_or(1.0));
            if !exact {
                conf *= 0.9;
            }
            push(Alternative {
                from_id: from.to_string(),
                to_id: rule.to_id.clone(),
                to_name: k.name(&rule.to_id).to_string(),
                quantity,
                unit,
                share,
                confidence: conf,
                consequence: rule.consequence.clone(),
                adjustments: match (rule.adjustments.clone(), exact) {
                    (a, true) => a,
                    (None, false) => Some("Quantité à ajuster (unités différentes).".into()),
                    (Some(a), false) => Some(format!(
                        "{} Quantité à ajuster (unités différentes).",
                        a.trim_end()
                    )),
                },
                introduces: introduces(&rule.to_id),
                origin: Origin::Rule(rule.id),
            });
        }
    }

    // 2. The dictionary hierarchy: implicit level-1 rules, only when we know
    //    what the user has (otherwise every variety would be listed).
    let same = |to: &str, conf: f64, origin: Origin, consequence: Option<String>| Alternative {
        from_id: from.to_string(),
        to_id: to.to_string(),
        to_name: k.name(to).to_string(),
        quantity: need.quantity,
        unit: need.unit.clone(),
        share: None,
        confidence: conf,
        consequence,
        adjustments: None,
        introduces: introduces(to),
        origin,
    };
    let mut implicit: Vec<Alternative> = Vec::new();
    let children = if q.available.is_some() {
        k.children.get(from)
    } else {
        None
    };
    for child in children.into_iter().flatten() {
        if usable(child) {
            implicit.push(same(child, 0.9, Origin::Variety, None));
        }
    }
    if let Some(parent) = k
        .info(from)
        .and_then(|i| i.parent_id.clone())
        .filter(|_| q.available.is_some())
    {
        if usable(&parent) {
            implicit.push(same(
                &parent,
                0.75,
                Origin::Generic,
                Some(format!("Version plus générique de « {} ».", k.name(from))),
            ));
        }
        for sib in k.children.get(&parent).into_iter().flatten() {
            if usable(sib) {
                implicit.push(same(
                    sib,
                    0.55,
                    Origin::Sibling,
                    Some(format!("Même famille ({}), goût différent.", k.name(&parent))),
                ));
            }
        }
    }
    for alt in implicit {
        push(alt);
    }

    let mut out: Vec<Alternative> = best.into_values().collect();
    out.sort_by(|a, b| {
        b.confidence
            .total_cmp(&a.confidence)
            .then(a.to_name.cmp(&b.to_name))
    });
    out
}

// ---------------------------------------------------------------- adapt

/// A chosen replacement, with the names the ingredient has in the `.cook`.
#[derive(Debug, Clone)]
pub struct Choice {
    pub cook_names: Vec<String>,
    pub original_name: String,
    /// `None`: the ingredient is simply removed (optional ingredient).
    pub alternative: Option<Alternative>,
    /// Original quantity (to keep the rest of a partial replacement).
    pub quantity: Option<f64>,
    pub unit: Option<String>,
}

/// Rewrite a Cooklang recipe with the chosen replacements. The original is
/// never stored modified: the adaptation is computed when displayed.
pub fn adapt(cook: &str, choices: &[Choice]) -> Result<String, Vec<String>> {
    let (front, body) = split_front_matter(cook);
    let mut body = body.to_string();
    let mut notes = Vec::new();
    for c in choices {
        let names: Vec<&str> = c.cook_names.iter().map(String::as_str).collect();
        match &c.alternative {
            Some(alt) => {
                let new_first = match alt.share {
                    Some(share) => format!(
                        "@{}{{{}}} et @{}{{{}}}",
                        c.cook_names.first().map(String::as_str).unwrap_or(&c.original_name),
                        cook::qty_str(c.quantity.map(|q| q * (1.0 - share)), c.unit.as_deref()),
                        alt.to_name,
                        cook::qty_str(alt.quantity, alt.unit.as_deref())
                    ),
                    None => format!(
                        "@{}{{{}}}",
                        alt.to_name,
                        cook::qty_str(alt.quantity, alt.unit.as_deref())
                    ),
                };
                let new_next = match alt.share {
                    Some(_) => None,
                    None => Some(format!("@{}{{}}", alt.to_name)),
                };
                body = replace_ingredient(&body, &names, &new_first, new_next.as_deref());
                let mut note = format!("{} remplacé par {}", c.original_name, alt.describe());
                if let Some(cons) = &alt.consequence {
                    note.push_str(&format!(" — {cons}"));
                }
                if let Some(adj) = &alt.adjustments {
                    note.push_str(&format!(" ({adj})"));
                }
                if !alt.introduces.is_empty() {
                    let a: Vec<&str> = alt.introduces.iter().map(|a| a.label()).collect();
                    note.push_str(&format!(" ⚠️ contient : {}", a.join(", ")));
                }
                notes.push(note);
            }
            None => {
                body = remove_ingredient(&body, &names, &c.original_name);
                notes.push(format!("{} retiré (facultatif)", c.original_name));
            }
        }
    }
    let mut out = String::from(front);
    for n in &notes {
        out.push_str(&format!("> Adaptée : {}.\n", n.trim_end_matches('.')));
    }
    if !notes.is_empty() {
        out.push('\n');
    }
    out.push_str(body.trim_start_matches('\n'));
    cook::check(&out)?;
    Ok(out)
}

fn split_front_matter(cook: &str) -> (&str, &str) {
    if let Some(rest) = cook.strip_prefix("---\n")
        && let Some(end) = rest.find("\n---\n")
    {
        let cut = 4 + end + 5;
        let cut = if cook[cut..].starts_with('\n') { cut + 1 } else { cut };
        return (&cook[..cut], &cook[cut..]);
    }
    ("", cook)
}

/// Find `@name{…}` for any of `names`; returns (start, end) byte offsets.
fn find_ingredient(text: &str, names: &[&str], from: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    for name in names {
        let pat = format!("@{name}{{");
        if let Some(pos) = text[from..].find(&pat) {
            let start = from + pos;
            if let Some(close) = text[start + pat.len()..].find('}') {
                let end = start + pat.len() + close + 1;
                if best.is_none_or(|(s, _)| start < s) {
                    best = Some((start, end));
                }
            }
        }
    }
    best
}

fn replace_ingredient(text: &str, names: &[&str], first: &str, next: Option<&str>) -> String {
    let mut out = String::new();
    let mut pos = 0;
    let mut n = 0;
    while let Some((s, e)) = find_ingredient(text, names, pos) {
        out.push_str(&text[pos..s]);
        let original = &text[s..e];
        let has_qty = !original.ends_with("{}");
        if n == 0 || (has_qty && next.is_none()) {
            out.push_str(if n == 0 { first } else { original });
        } else {
            match next {
                Some(nx) => out.push_str(nx),
                None => out.push_str(original),
            }
        }
        n += 1;
        pos = e;
    }
    out.push_str(&text[pos..]);
    out
}

fn remove_ingredient(text: &str, names: &[&str], plain: &str) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while let Some((s, e)) = find_ingredient(text, names, pos) {
        out.push_str(&text[pos..s]);
        // Keep the word, drop the ingredient markup: "(facultatif)".
        out.push_str(&format!("{plain} (facultatif)"));
        pos = e;
    }
    out.push_str(&text[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str, cat: &str, parent: Option<&str>) -> IngredientInfo {
        IngredientInfo {
            name: name.into(),
            category: Some(cat.into()),
            parent_id: parent.map(Into::into),
            allergens: obvious_allergens(name, Some(cat)),
        }
    }

    fn knowledge() -> Knowledge {
        let ings: HashMap<String, IngredientInfo> = [
            ("glucose", info("glucose", "sucre", None)),
            ("sucre", info("sucre", "sucre", None)),
            ("beurre", info("beurre", "matiere_grasse", None)),
            ("beurre-doux", info("beurre doux", "matiere_grasse", Some("beurre"))),
            ("huile", info("huile", "matiere_grasse", None)),
            ("oeuf", info("oeuf", "oeuf", None)),
            ("compote-de-pomme", info("compote de pomme", "fruit", None)),
            ("fromage", info("fromage", "fromage", None)),
            ("emmental", info("emmental", "fromage", Some("fromage"))),
            ("comte", info("comté", "fromage", Some("fromage"))),
            ("farine", info("farine", "cereale_feculent", None)),
            ("poudre-d-amande", info("poudre d'amande", "fruit_sec_graine", None)),
            ("lardon", info("lardon", "viande", None)),
            ("tofu-fume", info("tofu fumé", "legumineuse", None)),
            ("miel", info("miel", "autre", None)),
            ("bouillon-de-viande", info("bouillon de viande", "autre", None)),
            (
                "bouillon-de-volaille",
                info("bouillon de volaille", "condiment_sauce", Some("bouillon-de-viande")),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let rule = |id, from: &str, to: &str, ratio, conf| Rule {
            id,
            from_id: from.into(),
            to_id: to.into(),
            level: 2,
            ratio,
            unit_from: None,
            unit_to: None,
            max_share: None,
            roles: None,
            courses: None,
            excluded_techniques: vec![],
            confidence: conf,
            consequence: None,
            adjustments: None,
        };
        let rules = vec![
            Rule {
                roles: Some(vec![Role::Sucrant]),
                excluded_techniques: vec![Technique::Caramel, Technique::Confiserie],
                consequence: Some("Un peu moins moelleux.".into()),
                ..rule(1, "glucose", "sucre", 1.0, 0.85)
            },
            Rule {
                courses: Some(vec!["dessert".into(), "gouter".into()]),
                excluded_techniques: vec![Technique::PateFeuilletee],
                ..rule(2, "beurre", "huile", 0.8, 0.8)
            },
            Rule {
                roles: Some(vec![Role::Liant]),
                unit_from: None,
                unit_to: Some("g".into()),
                ..rule(3, "oeuf", "compote-de-pomme", 60.0, 0.7)
            },
            Rule {
                max_share: Some(0.25),
                ..rule(4, "farine", "poudre-d-amande", 1.0, 0.75)
            },
            rule(5, "lardon", "tofu-fume", 1.0, 0.65),
        ];
        Knowledge::new(rules, ings)
    }

    fn need(id: &str, q: Option<f64>, unit: Option<&str>, role: Option<Role>) -> Need {
        Need {
            ingredient_id: id.into(),
            quantity: q,
            unit: unit.map(Into::into),
            role,
        }
    }

    fn dessert(techniques: &[Technique]) -> RecipeContext {
        RecipeContext {
            course: Some("dessert".into()),
            techniques: techniques.iter().copied().collect(),
        }
    }

    #[test]
    fn glucose_becomes_sugar_except_in_a_caramel() {
        let k = knowledge();
        let n = need("glucose", Some(50.0), Some("g"), Some(Role::Sucrant));
        let alts = alternatives(&k, &n, &dessert(&[Technique::Patisserie]), &Query::default());
        assert_eq!(alts[0].to_id, "sucre");
        assert_eq!(alts[0].quantity, Some(50.0));
        assert_eq!(alts[0].describe(), "50 g de sucre");
        let alts = alternatives(&k, &n, &dessert(&[Technique::Caramel]), &Query::default());
        assert!(alts.iter().all(|a| a.to_id != "sucre"));
        // Anti-crystallizing role: the sweetener rule does not apply.
        let n = need("glucose", Some(50.0), Some("g"), Some(Role::AntiCristallisant));
        assert!(alternatives(&k, &n, &dessert(&[]), &Query::default()).is_empty());
    }

    #[test]
    fn rules_on_a_parent_serve_its_varieties_and_respect_courses() {
        let k = knowledge();
        let n = need("beurre-doux", Some(100.0), Some("g"), Some(Role::MatiereGrasse));
        let alts = alternatives(&k, &n, &dessert(&[Technique::Patisserie]), &Query::default());
        let oil = alts.iter().find(|a| a.to_id == "huile").unwrap();
        assert_eq!(oil.quantity, Some(80.0));
        assert!(oil.confidence < 0.8);
        // The generic parent is proposed only when the user has it.
        assert!(alts.iter().all(|a| a.origin != Origin::Generic));
        let have: BTreeSet<String> = ["beurre".to_string()].into();
        let q = Query {
            available: Some(&have),
            ..Default::default()
        };
        let alts = alternatives(&k, &n, &dessert(&[]), &q);
        assert_eq!(alts[0].to_id, "beurre");
        assert_eq!(alts[0].origin, Origin::Generic);
        let q = Query {
            available: Some(&have),
            excluded: Some(&have),
            ..Default::default()
        };
        assert!(alternatives(&k, &n, &dessert(&[]), &q).is_empty());
        let plat = RecipeContext {
            course: Some("plat".into()),
            ..Default::default()
        };
        let alts = alternatives(&k, &n, &plat, &Query::default());
        assert!(alts.iter().all(|a| a.to_id != "huile"));
    }

    #[test]
    fn unit_conversion_and_partial_rules() {
        let k = knowledge();
        let n = need("oeuf", Some(2.0), None, Some(Role::Liant));
        let alts = alternatives(&k, &n, &dessert(&[]), &Query::default());
        assert_eq!(alts[0].describe(), "120 g de compote de pomme");
        // Missing flour: replacing a quarter of it does not help.
        let n = need("farine", Some(200.0), Some("g"), Some(Role::Structure));
        let q = Query {
            full_only: true,
            ..Default::default()
        };
        assert!(alternatives(&k, &n, &dessert(&[]), &q).is_empty());
        let alts = alternatives(&k, &n, &dessert(&[]), &Query::default());
        assert_eq!(alts[0].share, Some(0.25));
        assert_eq!(alts[0].quantity, Some(50.0));
        assert_eq!(alts[0].introduces, vec![Allergen::FruitsACoque]);
    }

    #[test]
    fn availability_hierarchy_and_diets() {
        let k = knowledge();
        let have: BTreeSet<String> = ["comte".to_string(), "tofu-fume".to_string()].into();
        let q = Query {
            available: Some(&have),
            ..Default::default()
        };
        let alts = alternatives(&k, &need("emmental", Some(100.0), Some("g"), None), &RecipeContext::default(), &q);
        assert_eq!(alts.len(), 1);
        assert_eq!(alts[0].origin, Origin::Sibling);
        assert!(k.violates("lardon", Diet::Vegetarien));
        assert!(!k.violates("tofu-fume", Diet::Vegetarien));
        assert!(k.violates("emmental", Diet::SansLactose), "inherits lait from fromage");
        assert!(k.violates("beurre-doux", Diet::Vegan));
        let q = Query {
            diets: [Diet::Vegetarien].into(),
            ..Default::default()
        };
        let alts = alternatives(&k, &need("lardon", None, None, Some(Role::Garniture)), &RecipeContext::default(), &q);
        assert_eq!(alts[0].to_id, "tofu-fume");
    }

    #[test]
    fn meat_broths_are_not_vegetarian() {
        let k = knowledge();
        assert!(k.violates("bouillon-de-viande", Diet::Vegetarien));
        assert!(k.violates("bouillon-de-volaille", Diet::Vegetarien), "inherited");
        assert!(!k.violates("miel", Diet::Vegetarien));
        assert!(k.violates("miel", Diet::Vegan));
    }

    #[test]
    fn adapt_rewrites_the_cooklang() {
        let cook = "---\ntitle: \"Financiers\"\n---\n\nMélanger le @sirop de glucose{50%g} et la @farine{40%g}.\n\nAjouter le @sirop de glucose{} chaud.\n";
        let k = knowledge();
        let alt = alternatives(
            &k,
            &need("glucose", Some(50.0), Some("g"), Some(Role::Sucrant)),
            &dessert(&[]),
            &Query::default(),
        )
        .remove(0);
        let out = adapt(
            cook,
            &[Choice {
                cook_names: vec!["sirop de glucose".into()],
                original_name: "glucose".into(),
                alternative: Some(alt),
                quantity: Some(50.0),
                unit: Some("g".into()),
            }],
        )
        .unwrap();
        assert!(out.contains("> Adaptée : glucose remplacé par 50 g de sucre — Un peu moins moelleux.\n"), "{out}");
        assert!(out.contains("Mélanger le @sucre{50%g} et la @farine{40%g}."), "{out}");
        assert!(out.contains("Ajouter le @sucre{} chaud."), "{out}");
        assert!(out.starts_with("---\ntitle"));
    }

    #[test]
    fn obvious_allergens_from_names() {
        let a = |n: &str, c: Option<&str>| obvious_allergens(n, c);
        assert!(a("farine de blé", None).contains(&Allergen::Gluten));
        assert!(!a("farine de riz", None).contains(&Allergen::Gluten));
        assert!(a("beurre", None).contains(&Allergen::Lait));
        assert!(!a("lait de coco", None).contains(&Allergen::Lait));
        assert!(!a("noix de coco", None).contains(&Allergen::FruitsACoque));
        assert!(a("poudre d'amande", None).contains(&Allergen::FruitsACoque));
        assert!(a("sauce soja", None).contains(&Allergen::Soja));
        assert!(a("crevettes", None).contains(&Allergen::Crustaces));
    }
}
