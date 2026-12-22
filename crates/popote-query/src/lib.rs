//! Questions asked to a catalog, shared by the CLI and the API: roll the dice
//! and adapt a recipe. Nothing here prints nor knows about HTTP.

pub mod adapt;
pub mod dice;

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Result, bail};
use popote_catalog::Catalog;
use popote_core::substitute::{Diet, Knowledge};

pub use adapt::{Action, AdaptRequest, Adaptation, AdaptedIngredient, adapt_recipe};
pub use dice::{DiceOutcome, DiceRequest, Selection, roll_dice};

/// The only part of the catalog worth keeping in memory: ingredients, rules
/// and pantry. It does not grow with the number of recipes.
#[derive(Clone)]
pub struct Reference {
    pub knowledge: Arc<Knowledge>,
    /// Default pantry, varieties included.
    pub pantry: BTreeSet<String>,
}

impl Reference {
    pub fn load(catalog: &Catalog) -> Result<Self> {
        Ok(Self {
            knowledge: Arc::new(catalog.knowledge()?),
            pantry: catalog.pantry()?,
        })
    }
}

/// Ingredients meant by a word: an id (`jaune-d-oeuf`) or free text
/// (`œufs`), with their varieties. Empty when unknown.
pub fn family(catalog: &Catalog, word: &str) -> Result<BTreeSet<String>> {
    let word = word.trim();
    let ids = if catalog.ingredient_exists(word)? {
        catalog.family_of(word)?
    } else {
        catalog.lookup_family(&word.replace(['-', '_'], " "))?
    };
    Ok(ids.into_iter().collect())
}

/// Union of the families of several words, and the words not understood.
pub fn families(catalog: &Catalog, words: &[String]) -> Result<(BTreeSet<String>, Vec<String>)> {
    let mut ids = BTreeSet::new();
    let mut unknown = Vec::new();
    for w in words {
        let f = family(catalog, w)?;
        if f.is_empty() {
            unknown.push(w.clone());
        }
        ids.extend(f);
    }
    Ok((ids, unknown))
}

/// `["sans-oeuf,vegan"]` → diets.
pub fn parse_diets(list: &[String]) -> Result<BTreeSet<Diet>> {
    list.iter()
        .flat_map(|s| s.split(','))
        .filter(|s| !s.trim().is_empty())
        .map(|s| match Diet::parse(s) {
            Some(d) => Ok(d),
            None => bail!(
                "régime inconnu `{s}` ; possibles : {}",
                Diet::ALL
                    .iter()
                    .map(|d| d.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
        .collect()
}
