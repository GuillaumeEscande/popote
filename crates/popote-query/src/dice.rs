//! The dice: from what the user typed to the recipe drawn.

use std::collections::BTreeSet;

use anyhow::Result;
use popote_catalog::Catalog;
use popote_core::roll::{RollRequest, Scored, draw, faces, rank};
use popote_core::substitute::Diet;

use crate::{Reference, families, family};

/// How candidates are read from the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Every recipe sharing an ingredient: exact, cost grows with the catalog.
    All,
    /// The most promising recipes only: needs a snapshot, bounded cost.
    Shortlist(usize),
}

#[derive(Debug, Clone)]
pub struct DiceRequest {
    /// Ingredients typed by the user, as ids or free text.
    pub wanted: Vec<String>,
    /// What is always at home (`None`: the default pantry).
    pub pantry: Option<Vec<String>>,
    pub diets: BTreeSet<Diet>,
    pub seed: Option<u64>,
    /// Number of faces of the dice.
    pub pool: usize,
    /// Propose substitutions.
    pub substitutes: bool,
    pub min_confidence: f64,
    pub max_substitutions: usize,
    pub selection: Selection,
}

#[derive(Debug, Clone)]
pub struct DiceOutcome {
    /// Best first.
    pub ranked: Vec<Scored>,
    /// The first `faces` of `ranked` are on the dice.
    pub faces: usize,
    /// Index of the winner in `ranked`.
    pub pick: Option<usize>,
    /// Recipes using at least one ingredient typed.
    pub candidates: usize,
    /// Words understood.
    pub understood: usize,
    pub unknown: Vec<String>,
    /// Seed that gives this result again.
    pub seed: u64,
}

impl DiceOutcome {
    pub fn winner(&self) -> Option<&Scored> {
        self.pick.map(|i| &self.ranked[i])
    }
}

pub fn roll_dice(catalog: &Catalog, reference: &Reference, r: &DiceRequest) -> Result<DiceOutcome> {
    // 32 bits: a JavaScript client can send the seed back unchanged.
    let seed = r.seed.unwrap_or_else(|| u64::from(rand::random::<u32>()));
    let mut have = BTreeSet::new();
    let mut groups = Vec::new();
    let mut unknown = Vec::new();
    for w in &r.wanted {
        let f = family(catalog, w)?;
        if f.is_empty() {
            unknown.push(w.clone());
            continue;
        }
        have.extend(f.iter().cloned());
        groups.push(f);
    }
    // An ingredient typed on purpose is one to use, even if it usually sits
    // in the pantry (`farine sucre`).
    let pantry: BTreeSet<String> = match &r.pantry {
        Some(words) => families(catalog, words)?.0,
        None => reference.pantry.clone(),
    }
    .difference(&have)
    .cloned()
    .collect();

    let (candidates, found) = match r.selection {
        _ if groups.is_empty() => (vec![], 0),
        Selection::All => {
            let c = catalog.candidates(&have)?;
            let n = c.len();
            (c, n)
        }
        Selection::Shortlist(n) => catalog.shortlist(&groups, &r.diets, n)?,
    };
    let understood = groups.len();
    let req = RollRequest {
        have,
        groups,
        pantry,
        seed: Some(seed),
        pool: r.pool,
        knowledge: (r.substitutes || !r.diets.is_empty()).then(|| reference.knowledge.clone()),
        min_confidence: r.min_confidence,
        // With a diet but without adaptations, only the diet's replacements.
        max_substitutions: if r.substitutes {
            r.max_substitutions
        } else {
            0
        },
        diets: r.diets.clone(),
    };
    let ranked = rank(&candidates, &req);
    let on_dice = faces(&ranked, r.pool);
    Ok(DiceOutcome {
        faces: on_dice.len(),
        pick: draw(on_dice, Some(seed)),
        ranked,
        candidates: found,
        understood,
        unknown,
        seed,
    })
}
