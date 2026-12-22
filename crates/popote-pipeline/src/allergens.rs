//! Allergens of each dictionary ingredient (Phase 8.5), asked to the LLM in
//! batches. The catalog unions the answer with allergens deduced from the
//! name and the category (`substitute::obvious_allergens`): when in doubt,
//! the user is warned.

use std::collections::{BTreeSet, HashMap};

use anyhow::{Result, bail};
use popote_core::substitute::Allergen;
use popote_llm::Message;
use serde_json::{Value, json};

use crate::Context;

/// v2: only what the ingredient contains, not possible traces (v1 flagged
/// dark chocolate as milk and neutral oil as soy).
pub const PROMPT: &str = "allergens.v2.md";

#[derive(Debug, Default)]
pub struct AllergenReport {
    pub checked: usize,
    pub with_allergens: usize,
    pub forgotten: usize,
}

pub async fn check_allergens(ctx: &Context, limit: usize, batch: usize) -> Result<AllergenReport> {
    let path = ctx.settings.prompts_dir.join(PROMPT);
    let prompt = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("missing prompt {}: {e}", path.display()))?;
    let llm = ctx.llm()?;
    let mut report = AllergenReport::default();
    let mut done = 0;
    while done < limit {
        let todo = ctx.catalog.allergens_unchecked(batch.min(limit - done))?;
        if todo.is_empty() {
            break;
        }
        done += todo.len();
        let ids: HashMap<&str, ()> = todo.iter().map(|(i, _, _)| (i.as_str(), ())).collect();
        let input: Vec<Value> = todo
            .iter()
            .map(|(id, name, cat)| json!({"id": id, "nom": name, "categorie": cat}))
            .collect();
        let resp = llm
            .complete_json(
                &[
                    Message::system(&prompt),
                    Message::user(json!({ "ingredients": input }).to_string()),
                ],
                &json!({"type": "object"}),
            )
            .await?;
        let Some(items) = resp.value["ingredients"].as_array() else {
            bail!("allergens: answer without `ingredients`");
        };
        let mut answered = BTreeSet::new();
        for it in items {
            let Some(id) = it["id"].as_str().filter(|i| ids.contains_key(i)) else {
                continue;
            };
            let found: BTreeSet<Allergen> = it["allergenes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|a| a.as_str().and_then(Allergen::parse))
                .collect();
            if !found.is_empty() {
                report.with_allergens += 1;
            }
            ctx.catalog.set_allergens(id, &found)?;
            answered.insert(id.to_string());
            report.checked += 1;
        }
        // Forgotten by the model: deduced allergens still apply; mark them
        // checked so they are not asked forever.
        for (id, _, _) in &todo {
            if !answered.contains(id) {
                ctx.catalog.set_allergens(id, &BTreeSet::new())?;
                report.forgotten += 1;
            }
        }
        tracing::info!(batch = todo.len(), answered = answered.len(), "allergens batch");
    }
    Ok(report)
}
