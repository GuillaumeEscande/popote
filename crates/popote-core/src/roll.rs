//! The dice: pick one recipe matching the ingredients the user has, with a
//! controlled share of randomness. Pure function over candidates so it can be
//! shared by the CLI, the API and the mobile app.

use std::collections::BTreeSet;

use rand::{RngExt, SeedableRng, rngs::StdRng};

#[derive(Debug, Clone)]
pub struct Candidate {
    pub recipe_id: String,
    pub title: String,
    pub quality: f64,
    pub ingredients: Vec<CandidateIngredient>,
}

#[derive(Debug, Clone)]
pub struct CandidateIngredient {
    pub ingredient_id: String,
    pub optional: bool,
}

#[derive(Debug, Clone, Default)]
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
}

/// Score every candidate sharing at least one ingredient with `have`.
pub fn rank(candidates: &[Candidate], req: &RollRequest) -> Vec<Scored> {
    let mut out: Vec<Scored> = candidates
        .iter()
        .filter_map(|c| {
            let required: BTreeSet<&str> = c
                .ingredients
                .iter()
                .filter(|i| !i.optional && !req.pantry.contains(&i.ingredient_id))
                .map(|i| i.ingredient_id.as_str())
                .collect();
            let matched: Vec<String> = required
                .iter()
                .filter(|i| req.have.contains(**i))
                .map(|s| s.to_string())
                .collect();
            if matched.is_empty() {
                return None;
            }
            let missing: Vec<String> = required
                .iter()
                .filter(|i| !req.have.contains(**i))
                .map(|s| s.to_string())
                .collect();
            let recipe_cov = matched.len() as f64 / required.len().max(1) as f64;
            let (groups_used, groups_total) = if req.groups.is_empty() {
                (matched.len(), req.have.len().max(1))
            } else {
                let used = req
                    .groups
                    .iter()
                    .filter(|g| g.iter().any(|id| required.contains(id.as_str())))
                    .count();
                (used, req.groups.len())
            };
            let user_cov = groups_used as f64 / groups_total as f64;
            // Using what the user has matters more than needing few things.
            let score = 0.40 * recipe_cov + 0.50 * user_cov - 0.06 * missing.len() as f64
                + 0.10 * c.quality;
            Some(Scored {
                recipe_id: c.recipe_id.clone(),
                title: c.title.clone(),
                score,
                groups_used,
                matched,
                missing,
            })
        })
        .collect();
    // A recipe using all the typed ingredients always beats one that ignores
    // some of them, however few things it needs to buy.
    out.sort_by(|a, b| {
        b.groups_used
            .cmp(&a.groups_used)
            .then(b.score.total_cmp(&a.score))
    });
    out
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
    let pool = faces(&ranked, req.pool);
    if pool.is_empty() {
        return None;
    }
    // Sharp preference for the best candidates, with a share of chance.
    let weights: Vec<f64> = pool.iter().map(|s| (s.score * 10.0).exp()).collect();
    let total: f64 = weights.iter().sum();
    let mut rng = match req.seed {
        Some(seed) => StdRng::seed_from_u64(seed),
        None => StdRng::from_rng(&mut rand::rng()),
    };
    let mut pick = rng.random::<f64>() * total;
    for (s, w) in pool.iter().zip(&weights) {
        if pick < *w {
            return Some(s.clone());
        }
        pick -= w;
    }
    pool.last().cloned()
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
                    optional: false,
                })
                .collect(),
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
}
