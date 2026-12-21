//! The dice: pick one recipe matching the ingredients the user has, with a
//! controlled share of randomness. Pure function over candidates so it can be
//! shared by the CLI, the API and the mobile app.

use std::collections::BTreeSet;
use std::sync::Arc;

use rand::{RngExt, SeedableRng, rngs::StdRng};

use crate::contracts::{Role, Technique};
use crate::substitute::{Alternative, Diet, Knowledge, Need, Query, RecipeContext, alternatives};

#[derive(Debug, Clone, Default)]
pub struct Candidate {
    pub recipe_id: String,
    pub title: String,
    pub quality: f64,
    pub course: Option<String>,
    pub techniques: BTreeSet<Technique>,
    pub ingredients: Vec<CandidateIngredient>,
}

#[derive(Debug, Clone, Default)]
pub struct CandidateIngredient {
    pub ingredient_id: String,
    pub optional: bool,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub role: Option<Role>,
}

#[derive(Debug, Clone)]
pub struct RollRequest {
    /// Ingredient ids the user has on hand.
    pub have: BTreeSet<String>,
    /// What the user typed, one family of ids per word (`jambon` → jambon,
    /// jambon-cru…). Used to measure how much of the user's input a recipe
    /// uses; when empty, each id of `have` is its own group.
    pub groups: Vec<BTreeSet<String>>,
    /// Ingredient ids always available (salt, oil…): never counted as missing.
    pub pantry: BTreeSet<String>,
    /// Seed for reproducible rolls.
    pub seed: Option<u64>,
    /// Number of best candidates the dice chooses from.
    pub pool: usize,
    /// Substitution rules and dictionary (`None`: no adaptations, D15).
    pub knowledge: Option<Arc<Knowledge>>,
    /// Minimum confidence of an adaptation used by the dice (D15: 0.6).
    pub min_confidence: f64,
    /// At most this many adaptations per recipe (D15: 2), besides those
    /// imposed by a diet.
    pub max_substitutions: usize,
    /// Diets: every ingredient breaking one must be replaced, or the recipe
    /// is left out. Needs `knowledge`.
    pub diets: BTreeSet<Diet>,
}

impl Default for RollRequest {
    fn default() -> Self {
        Self {
            have: BTreeSet::new(),
            groups: Vec::new(),
            pantry: BTreeSet::new(),
            seed: None,
            pool: 8,
            knowledge: None,
            min_confidence: 0.6,
            max_substitutions: 2,
            diets: BTreeSet::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Scored {
    pub recipe_id: String,
    pub title: String,
    pub score: f64,
    /// How many of the user's groups (typed words) the recipe uses.
    pub groups_used: usize,
    pub matched: Vec<String>,
    pub missing: Vec<String>,
    /// Adaptations: missing ingredients replaced by something available, and
    /// ingredients replaced to respect a diet.
    pub substitutions: Vec<Alternative>,
    /// Optional ingredients dropped because of a diet.
    pub dropped: Vec<String>,
}

/// Score every candidate sharing at least one ingredient with `have`.
pub fn rank(candidates: &[Candidate], req: &RollRequest) -> Vec<Scored> {
    let mut available = req.have.clone();
    available.extend(req.pantry.iter().cloned());
    let mut out: Vec<Scored> = candidates
        .iter()
        .filter_map(|c| score(c, req, &available))
        .collect();
    // A recipe using all the typed ingredients always beats one that ignores
    // some of them, however few things it needs to buy.
    out.sort_by(|a, b| {
        b.groups_used
            .cmp(&a.groups_used)
            .then(b.score.total_cmp(&a.score))
            // Same seed, same recipe: ties must not depend on the input order.
            .then(a.recipe_id.cmp(&b.recipe_id))
    });
    out
}

fn score(c: &Candidate, req: &RollRequest, available: &BTreeSet<String>) -> Option<Scored> {
    let ctx = RecipeContext {
        course: c.course.clone(),
        techniques: c.techniques.clone(),
    };
    let need = |i: &CandidateIngredient| Need {
        ingredient_id: i.ingredient_id.clone(),
        quantity: i.quantity,
        unit: i.unit.clone(),
        role: i.role,
    };
    let mut substitutions: Vec<Alternative> = Vec::new();
    let mut dropped = Vec::new();
    let mut to_buy: BTreeSet<String> = BTreeSet::new();
    let mut replaced: BTreeSet<&str> = BTreeSet::new();

    // 1. Diets: every offending ingredient goes, replaced or dropped.
    if !req.diets.is_empty() {
        let k = req.knowledge.as_deref()?;
        for i in &c.ingredients {
            if !req.diets.iter().any(|d| k.violates(&i.ingredient_id, *d)) {
                continue;
            }
            if i.optional {
                dropped.push(i.ingredient_id.clone());
                replaced.insert(&i.ingredient_id);
                continue;
            }
            let q = Query {
                available: None,
                diets: req.diets.clone(),
                full_only: true,
                excluded: None,
            };
            let alts: Vec<Alternative> = alternatives(k, &need(i), &ctx, &q)
                .into_iter()
                .filter(|a| a.confidence >= req.min_confidence)
                .collect();
            // Prefer what the user has, then the most reliable.
            let alt = alts
                .iter()
                .find(|a| available.contains(&a.to_id))
                .or(alts.first())?
                .clone();
            if !available.contains(&alt.to_id) {
                to_buy.insert(alt.to_id.clone());
            }
            replaced.insert(&i.ingredient_id);
            substitutions.push(alt);
        }
    }

    let required: BTreeSet<&str> = c
        .ingredients
        .iter()
        .filter(|i| !i.optional && !req.pantry.contains(&i.ingredient_id))
        .map(|i| i.ingredient_id.as_str())
        .filter(|id| !replaced.contains(id))
        .collect();
    let matched: Vec<String> = required
        .iter()
        .filter(|i| req.have.contains(**i))
        .map(|s| s.to_string())
        .collect();
    if matched.is_empty() {
        return None;
    }

    // 2. Missing ingredients the user can replace with what they have.
    let mut voluntary = 0;
    let mut sub_conf = 0.0;
    for i in &c.ingredients {
        let id = i.ingredient_id.as_str();
        if !required.contains(id) || req.have.contains(id) {
            continue;
        }
        let Some(k) = req.knowledge.as_deref() else {
            to_buy.insert(id.to_string());
            continue;
        };
        let found = (voluntary < req.max_substitutions)
            .then(|| {
                let q = Query {
                    available: Some(available),
                    diets: req.diets.clone(),
                    full_only: true,
                    excluded: None,
                };
                alternatives(k, &need(i), &ctx, &q)
                    .into_iter()
                    .find(|a| a.confidence >= req.min_confidence)
            })
            .flatten();
        match found {
            Some(alt) => {
                voluntary += 1;
                sub_conf += alt.confidence;
                substitutions.push(alt);
            }
            None => {
                to_buy.insert(id.to_string());
            }
        }
    }
    let missing: Vec<String> = to_buy.into_iter().collect();

    let used_ids: BTreeSet<&str> = required
        .iter()
        .copied()
        .filter(|id| req.have.contains(*id))
        .chain(substitutions.iter().map(|a| a.to_id.as_str()))
        .collect();
    let (groups_used, groups_total) = if req.groups.is_empty() {
        (matched.len(), req.have.len().max(1))
    } else {
        let used = req
            .groups
            .iter()
            .filter(|g| g.iter().any(|id| used_ids.contains(id.as_str())))
            .count();
        (used, req.groups.len())
    };
    let recipe_cov = (matched.len() as f64 + sub_conf) / required.len().max(1) as f64;
    let user_cov = groups_used as f64 / groups_total as f64;
    // Using what the user has matters more than needing few things; an
    // adaptation is a small cost.
    let score = 0.40 * recipe_cov + 0.50 * user_cov - 0.06 * missing.len() as f64
        - 0.03 * substitutions.len() as f64
        + 0.10 * c.quality;
    Some(Scored {
        recipe_id: c.recipe_id.clone(),
        title: c.title.clone(),
        score,
        groups_used,
        matched,
        missing,
        substitutions,
        dropped,
    })
}

/// The faces of the dice: the `pool` best candidates, restricted to those
/// using the most typed ingredients when there are at least 3 of them (enough
/// variety); otherwise completed by the next best.
pub fn faces(ranked: &[Scored], pool: usize) -> &[Scored] {
    let pool = pool.max(1).min(ranked.len());
    let Some(best) = ranked.first().map(|s| s.groups_used) else {
        return ranked;
    };
    let tier = ranked.iter().take_while(|s| s.groups_used == best).count();
    &ranked[..if tier >= 3 { tier.min(pool) } else { pool }]
}

/// Roll the dice: weighted draw among the `pool` best candidates.
pub fn roll(candidates: &[Candidate], req: &RollRequest) -> Option<Scored> {
    let ranked = rank(candidates, req);
    draw(faces(&ranked, req.pool), req.seed).map(|i| ranked[i].clone())
}

/// Weighted draw among the faces of the dice: index of the winner.
pub fn draw(pool: &[Scored], seed: Option<u64>) -> Option<usize> {
    if pool.is_empty() {
        return None;
    }
    // Sharp preference for the best candidates, with a share of chance.
    let weights: Vec<f64> = pool.iter().map(|s| (s.score * 10.0).exp()).collect();
    let total: f64 = weights.iter().sum();
    let mut rng = match seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_rng(&mut rand::rng()),
    };
    let mut pick = rng.random::<f64>() * total;
    for (i, w) in weights.iter().enumerate() {
        if pick < *w {
            return Some(i);
        }
        pick -= w;
    }
    Some(pool.len() - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(id: &str, ings: &[&str]) -> Candidate {
        Candidate {
            recipe_id: id.into(),
            title: id.into(),
            quality: 0.5,
            ingredients: ings
                .iter()
                .map(|i| CandidateIngredient {
                    ingredient_id: i.to_string(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn prefers_full_matches_and_ignores_pantry() {
        let cands = vec![
            cand("omelette", &["oeuf", "sel", "beurre"]),
            cand("quiche", &["oeuf", "lardon", "creme", "pate brisee"]),
            cand("salade", &["laitue"]),
        ];
        let req = RollRequest {
            have: ["oeuf".to_string()].into(),
            pantry: ["sel".to_string(), "beurre".to_string()].into(),
            groups: vec![],
            seed: Some(1),
            pool: 5,
            ..Default::default()
        };
        let ranked = rank(&cands, &req);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].recipe_id, "omelette");
        assert!(ranked[0].missing.is_empty());
        assert!(roll(&cands, &req).is_some());
    }

    #[test]
    fn using_every_typed_ingredient_beats_buying_nothing() {
        let mut cands = vec![cand("croque", &["pain", "jambon", "fromage"])];
        for i in 0..5 {
            cands.push(cand(&format!("omelette{i}"), &["oeuf"]));
        }
        let req = RollRequest {
            have: ["oeuf", "jambon", "fromage"].map(String::from).into(),
            groups: ["oeuf", "jambon", "fromage"]
                .map(|g| [g.to_string()].into())
                .to_vec(),
            seed: Some(3),
            pool: 8,
            ..Default::default()
        };
        let ranked = rank(&cands, &req);
        assert_eq!(ranked[0].recipe_id, "croque");
        assert_eq!(ranked[0].groups_used, 2);
        // Only one recipe in the best tier: the dice keeps some variety.
        assert_eq!(faces(&ranked, 8).len(), 6);
        let three: Vec<Candidate> = (0..3)
            .map(|i| cand(&format!("croque{i}"), &["pain", "jambon", "fromage"]))
            .chain(cands.clone())
            .collect();
        let ranked = rank(&three, &req);
        assert!(faces(&ranked, 8).iter().all(|s| s.groups_used == 2));
    }

    fn knowledge() -> Arc<Knowledge> {
        use crate::substitute::{IngredientInfo, Rule, obvious_allergens};
        let info = |name: &str, cat: &str| IngredientInfo {
            name: name.into(),
            category: Some(cat.into()),
            parent_id: None,
            allergens: obvious_allergens(name, Some(cat)),
        };
        let ings = [
            ("glucose", info("glucose", "sucre")),
            ("sucre", info("sucre", "sucre")),
            ("lardon", info("lardon", "viande")),
            ("tofu-fume", info("tofu fumé", "legumineuse")),
            ("oeuf", info("oeuf", "oeuf")),
            ("poudre-d-amande", info("poudre d'amande", "fruit_sec_graine")),
            ("creme", info("crème", "produit_laitier")),
            ("pate-brisee", info("pâte brisée", "pain_patisserie")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let rule = |from: &str, to: &str| Rule {
            id: 0,
            from_id: from.into(),
            to_id: to.into(),
            level: 2,
            ratio: 1.0,
            unit_from: None,
            unit_to: None,
            max_share: None,
            roles: None,
            courses: None,
            excluded_techniques: vec![],
            confidence: 0.85,
            consequence: None,
            adjustments: None,
        };
        Arc::new(Knowledge::new(
            vec![rule("glucose", "sucre"), rule("lardon", "tofu-fume")],
            ings,
        ))
    }

    #[test]
    fn missing_ingredient_replaced_by_the_pantry() {
        let cands = vec![
            cand("financiers", &["poudre-d-amande", "oeuf", "glucose"]),
            cand("macarons", &["poudre-d-amande", "oeuf", "colorant"]),
        ];
        let base = RollRequest {
            have: ["poudre-d-amande", "oeuf"].map(String::from).into(),
            pantry: ["sucre".to_string()].into(),
            ..Default::default()
        };
        let plain = rank(&cands, &base);
        assert_eq!(plain[0].missing.len(), 1);
        let req = RollRequest {
            knowledge: Some(knowledge()),
            ..base
        };
        let ranked = rank(&cands, &req);
        assert_eq!(ranked[0].recipe_id, "financiers");
        assert!(ranked[0].missing.is_empty());
        assert_eq!(ranked[0].substitutions[0].to_id, "sucre");
        assert_eq!(ranked[1].missing, vec!["colorant".to_string()]);
    }

    #[test]
    fn diets_replace_or_exclude() {
        let cands = vec![
            cand("quiche", &["oeuf", "lardon", "creme", "pate-brisee"]),
            cand("omelette", &["oeuf"]),
        ];
        let req = RollRequest {
            have: ["creme".to_string(), "oeuf".to_string()].into(),
            knowledge: Some(knowledge()),
            diets: [Diet::Vegetarien].into(),
            ..Default::default()
        };
        let ranked = rank(&cands, &req);
        let quiche = ranked.iter().find(|s| s.recipe_id == "quiche").unwrap();
        assert_eq!(quiche.substitutions[0].to_id, "tofu-fume");
        assert!(quiche.missing.contains(&"tofu-fume".to_string()));
        // No egg substitute known: egg-free leaves out both recipes.
        let req = RollRequest {
            diets: [Diet::SansOeuf].into(),
            ..req
        };
        assert!(rank(&cands, &req).is_empty());
    }
}
