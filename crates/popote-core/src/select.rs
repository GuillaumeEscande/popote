//! Selection of the best recipes of a source (decision D10): only the top
//! `max` recipes per source (per country for multi-country sources) go
//! through the expensive stages (translation, LLM).
//!
//! Pure functions: the pipeline gathers the candidates and applies the result.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::contracts::ExtractedRecipe;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RankBy {
    /// First available signal: rating, then popularity, then page views, then prescore.
    #[default]
    Auto,
    Rating,
    Popularity,
    Pageviews,
    Prescore,
}

/// Quality pre-score computed from the extraction only (no LLM), in [0, 1].
pub fn prescore(r: &ExtractedRecipe) -> f64 {
    let mut s = 0.0;
    let n_ing = r.ingredients.len();
    let n_steps = r.steps.len();
    if n_ing > 0 {
        let with_qty = r
            .ingredients
            .iter()
            .filter(|i| i.raw.chars().any(|c| c.is_ascii_digit()) || has_fraction_word(&i.raw))
            .count();
        s += 0.30 * with_qty as f64 / n_ing as f64;
        s += if (3..=20).contains(&n_ing) {
            0.15
        } else {
            0.05
        };
    }
    if n_steps > 0 {
        s += if (3..=20).contains(&n_steps) {
            0.15
        } else {
            0.05
        };
    }
    if n_ing == 0 && n_steps == 0 {
        // Free text (old books): judge on length only.
        let len = r.raw_text.as_deref().map(str::len).unwrap_or(0);
        s += if (200..=4000).contains(&len) {
            0.3
        } else {
            0.1
        };
    }
    if r.servings.is_some() {
        s += 0.1;
    }
    if r.prep_min.is_some() || r.cook_min.is_some() || r.total_min.is_some() {
        s += 0.1;
    }
    if r.description.as_deref().is_some_and(|d| d.len() > 20) {
        s += 0.05;
    }
    if !r.tags.is_empty() || r.category.is_some() {
        s += 0.05;
    }
    if r.title.chars().count() > 3 && r.title.chars().count() < 80 {
        s += 0.1;
    }
    s.min(1.0)
}

fn has_fraction_word(s: &str) -> bool {
    let l = s.to_lowercase();
    [
        "un ",
        "une ",
        "deux ",
        "trois ",
        "demi",
        "quart",
        "pincée",
        "cuillère",
    ]
    .iter()
    .any(|w| l.contains(w))
}

#[derive(Debug, Clone)]
pub struct Candidate<'a> {
    pub item_id: i64,
    pub recipe: &'a ExtractedRecipe,
}

/// Rank score of every candidate (higher is better), with the signal used.
pub fn rank(cands: &[Candidate<'_>], by: RankBy) -> (Vec<(i64, f64)>, RankBy) {
    let has = |f: &dyn Fn(&ExtractedRecipe) -> bool| cands.iter().any(|c| f(c.recipe));
    let by = match by {
        RankBy::Auto
            if has(&|r| r.signals.rating.is_some() && r.signals.rating_count.unwrap_or(0) > 0) =>
        {
            RankBy::Rating
        }
        RankBy::Auto if has(&|r| r.signals.popularity.is_some()) => RankBy::Popularity,
        RankBy::Auto if has(&|r| r.signals.pageviews.is_some()) => RankBy::Pageviews,
        RankBy::Auto => RankBy::Prescore,
        other => other,
    };
    let scores: Vec<(i64, f64)> = match by {
        RankBy::Rating => {
            // Bayesian average: score = v/(v+m)·R + m/(v+m)·C
            let rated: Vec<(f64, f64)> = cands
                .iter()
                .filter_map(|c| {
                    let r = c.recipe.signals.rating?;
                    let v = c.recipe.signals.rating_count.unwrap_or(0) as f64;
                    (v > 0.0).then_some((r, v))
                })
                .collect();
            let c_mean = if rated.is_empty() {
                0.5
            } else {
                // Mean rating of the source (one voice per recipe).
                rated.iter().map(|(r, _)| r).sum::<f64>() / rated.len() as f64
            };
            let mut counts: Vec<f64> = rated.iter().map(|(_, v)| *v).collect();
            counts.sort_by(f64::total_cmp);
            let m = counts
                .get(counts.len() / 2)
                .copied()
                .unwrap_or(1.0)
                .max(1.0);
            cands
                .iter()
                .map(|c| {
                    let r = c.recipe.signals.rating.unwrap_or(c_mean);
                    let v = c.recipe.signals.rating_count.unwrap_or(0) as f64;
                    (c.item_id, v / (v + m) * r + m / (v + m) * c_mean)
                })
                .collect()
        }
        RankBy::Popularity => cands
            .iter()
            .map(|c| {
                (
                    c.item_id,
                    c.recipe.signals.popularity.unwrap_or(0.0).max(0.0).ln_1p(),
                )
            })
            .collect(),
        RankBy::Pageviews => cands
            .iter()
            .map(|c| {
                (
                    c.item_id,
                    (c.recipe.signals.pageviews.unwrap_or(0) as f64).ln_1p(),
                )
            })
            .collect(),
        RankBy::Prescore | RankBy::Auto => cands
            .iter()
            .map(|c| (c.item_id, prescore(c.recipe)))
            .collect(),
    };
    // Tie-break on the prescore, then on the id for determinism.
    let pre: BTreeMap<i64, f64> = cands
        .iter()
        .map(|c| (c.item_id, prescore(c.recipe)))
        .collect();
    let mut scored: Vec<(i64, f64)> = scores
        .into_iter()
        .map(|(id, s)| (id, s + 1e-3 * pre[&id]))
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    (scored, by)
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Choice {
    /// Newly selected items.
    pub select: Vec<i64>,
    /// Items outside the quota.
    pub skip: Vec<i64>,
}

/// Fill the quota: items already selected stay selected (sticky) unless they
/// died downstream (rejected/failed); free slots go to the best-ranked items.
pub fn choose(
    ranked: &[(i64, f64)],
    max: usize,
    already_selected: &BTreeSet<i64>,
    dead: &BTreeSet<i64>,
) -> Choice {
    let alive = already_selected
        .iter()
        .filter(|id| !dead.contains(id))
        .count();
    let mut free = max.saturating_sub(alive);
    let mut choice = Choice::default();
    for (id, _) in ranked {
        if already_selected.contains(id) || dead.contains(id) {
            continue;
        }
        if free > 0 {
            choice.select.push(*id);
            free -= 1;
        } else {
            choice.skip.push(*id);
        }
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contracts::*;

    fn recipe(rating: Option<f64>, count: Option<u64>) -> ExtractedRecipe {
        ExtractedRecipe {
            title: "Tarte".into(),
            lang: "fr".into(),
            ingredients: vec![ExtractedIngredient {
                section: None,
                raw: "250 g de farine".into(),
            }],
            steps: vec![ExtractedStep {
                section: None,
                text: "Cuire.".into(),
            }],
            signals: RankSignals {
                rating,
                rating_count: count,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn bayesian_rating_beats_single_vote() {
        let a = recipe(Some(1.0), Some(1)); // one 5/5
        let b = recipe(Some(0.94), Some(800)); // 4.7/5 over 800 votes
        let c = recipe(Some(0.6), Some(10));
        let cands = vec![
            Candidate {
                item_id: 1,
                recipe: &a,
            },
            Candidate {
                item_id: 2,
                recipe: &b,
            },
            Candidate {
                item_id: 3,
                recipe: &c,
            },
        ];
        let (ranked, by) = rank(&cands, RankBy::Auto);
        assert_eq!(by, RankBy::Rating);
        assert_eq!(ranked[0].0, 2, "{ranked:?}");
    }

    #[test]
    fn quota_is_sticky_and_replaces_dead() {
        let ranked = vec![(1, 0.9), (2, 0.8), (3, 0.7), (4, 0.6)];
        let first = choose(&ranked, 2, &BTreeSet::new(), &BTreeSet::new());
        assert_eq!(first.select, vec![1, 2]);
        assert_eq!(first.skip, vec![3, 4]);
        // Item 2 was rejected downstream: item 3 takes its slot.
        let second = choose(&ranked, 2, &[1, 2].into(), &[2].into());
        assert_eq!(second.select, vec![3]);
        assert_eq!(second.skip, vec![4]);
        // Raising the cap picks up skipped items without re-collecting.
        let third = choose(&ranked, 4, &[1, 2, 3].into(), &[2].into());
        assert_eq!(third.select, vec![4]);
    }
}
