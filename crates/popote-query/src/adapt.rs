//! Adapt a recipe: replace what is missing or breaks a diet. Computed when
//! displayed, never stored (decision D14).

use std::collections::BTreeSet;

use anyhow::Result;
use popote_catalog::{Catalog, RecipeFull, RecipeIngredientRow};
use popote_core::substitute::{
    Alternative, Choice, Diet, Need, Query, RecipeContext, adapt, alternatives,
};
use popote_core::text::{normalize, singularize_fr};
use popote_core::{Role, Technique};

use crate::{Reference, families, family};

#[derive(Debug, Clone, Default)]
pub struct AdaptRequest {
    /// Ingredients to do without (`glucose`, `oeufs`).
    pub without: Vec<String>,
    pub diets: BTreeSet<Diet>,
    /// What the user has; empty: any known alternative is proposed.
    pub have: Vec<String>,
    /// What is always at home (`None`: the default pantry).
    pub pantry: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub enum Action {
    /// Optional: simply left out.
    Removed,
    /// Best first; the first one is used in the adapted text.
    Replaced(Vec<Alternative>),
    /// No known alternative.
    Stuck,
}

#[derive(Debug, Clone)]
pub struct AdaptedIngredient {
    pub ingredient: RecipeIngredientRow,
    /// Words of `without` that designate it.
    pub unwanted: Vec<String>,
    /// Diets it breaks.
    pub breaks: Vec<Diet>,
    pub action: Action,
}

#[derive(Debug, Clone, Default)]
pub struct Adaptation {
    pub changes: Vec<AdaptedIngredient>,
    /// Words of `without` that match nothing in this recipe.
    pub absent: Vec<String>,
    /// The rewritten recipe, or why it could not be written. `None` when
    /// there is nothing to change.
    pub cook: Option<Result<String, Vec<String>>>,
}

/// Does `word` designate this ingredient: by family, or by name?
fn designates(family: &BTreeSet<String>, word: &str, row: &RecipeIngredientRow) -> bool {
    if family.contains(&row.id) {
        return true;
    }
    let w = normalize(&word.replace(['-', '_'], " "));
    let n = normalize(&row.name);
    !w.is_empty()
        && (n == w
            || n.split(' ')
                .any(|x| singularize_fr(x) == singularize_fr(&w)))
}

pub fn adapt_recipe(
    catalog: &Catalog,
    reference: &Reference,
    recipe: &RecipeFull,
    r: &AdaptRequest,
) -> Result<Adaptation> {
    let k = &*reference.knowledge;
    let ctx = RecipeContext {
        course: recipe.course.clone(),
        techniques: recipe
            .techniques
            .iter()
            .filter_map(|t| Technique::parse(t))
            .collect(),
    };
    let available = if r.have.is_empty() {
        None
    } else {
        let mut ids = families(catalog, &r.have)?.0;
        match &r.pantry {
            Some(words) => ids.extend(families(catalog, words)?.0),
            None => ids.extend(reference.pantry.iter().cloned()),
        }
        Some(ids)
    };
    let unwanted: Vec<(&String, BTreeSet<String>)> = r
        .without
        .iter()
        .map(|w| Ok((w, family(catalog, w)?)))
        .collect::<Result<_>>()?;
    // `--without oeufs` excludes the whole family (no egg yolk for eggs).
    let excluded: BTreeSet<String> = unwanted.iter().flat_map(|(_, f)| f.clone()).collect();

    let mut out = Adaptation {
        absent: r.without.clone(),
        ..Default::default()
    };
    let mut choices = Vec::new();
    for row in &recipe.ingredients {
        let words: Vec<String> = unwanted
            .iter()
            .filter(|(w, f)| designates(f, w, row))
            .map(|(w, _)| w.to_string())
            .collect();
        out.absent.retain(|w| !words.contains(w));
        let breaks = k.violated_diets(&row.id, &r.diets);
        if words.is_empty() && breaks.is_empty() {
            continue;
        }
        let mut choice = Choice {
            cook_names: if row.cook_names.is_empty() {
                vec![row.name.clone()]
            } else {
                row.cook_names.clone()
            },
            original_name: row.name.clone(),
            alternative: None,
            quantity: row.quantity,
            unit: row.unit.clone(),
        };
        let action = if row.optional {
            choices.push(choice);
            Action::Removed
        } else {
            let need = Need {
                ingredient_id: row.id.clone(),
                quantity: row.quantity,
                unit: row.unit.clone(),
                role: row.role.as_deref().and_then(Role::parse),
            };
            let q = Query {
                available: available.as_ref(),
                diets: r.diets.clone(),
                full_only: true,
                excluded: Some(&excluded),
            };
            let alts = alternatives(k, &need, &ctx, &q);
            match alts.first() {
                Some(best) => {
                    choice.alternative = Some(best.clone());
                    choices.push(choice);
                    Action::Replaced(alts)
                }
                None => Action::Stuck,
            }
        };
        out.changes.push(AdaptedIngredient {
            ingredient: row.clone(),
            unwanted: words,
            breaks,
            action,
        });
    }
    if !choices.is_empty() {
        out.cook = Some(adapt(&recipe.cook, &choices));
    }
    Ok(out)
}
