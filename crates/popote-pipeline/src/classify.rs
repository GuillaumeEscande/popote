//! Dictionary enrichment: the LLM gives each ingredient a category and a
//! generic parent (`emmental` → `fromage`). Works on the dictionary, not on
//! recipes, so it is a separate job like `select`.

use std::collections::HashMap;

use anyhow::{Result, bail};
use popote_llm::Message;
use serde_json::{Value, json};

use crate::Context;

pub const CATEGORIES: &[&str] = &[
    "legume", "fruit", "viande", "volaille", "poisson", "fruit_de_mer", "oeuf", "produit_laitier",
    "fromage", "cereale_feculent", "legumineuse", "pain_patisserie", "matiere_grasse", "sucre",
    "epice", "herbe", "condiment_sauce", "fruit_sec_graine", "boisson_alcool", "autre",
];

#[derive(Debug, Default)]
pub struct ClassifyReport {
    pub classified: usize,
    pub with_parent: usize,
    pub parents_created: usize,
    pub skipped: usize,
}

/// Classify up to `limit` ingredients without category, `batch` per LLM call.
pub async fn classify_ingredients(ctx: &Context, limit: usize, batch: usize) -> Result<ClassifyReport> {
    let path = ctx.settings.prompts_dir.join("classify.v1.md");
    let prompt = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("missing prompt {}: {e}", path.display()))?;
    let llm = ctx.llm()?;
    let mut report = ClassifyReport::default();
    let mut done = 0;
    while done < limit {
        let todo = ctx.catalog.unclassified(batch.min(limit - done))?;
        if todo.is_empty() {
            break;
        }
        done += todo.len();
        let names: HashMap<&str, &str> = todo.iter().map(|(i, n)| (i.as_str(), n.as_str())).collect();
        let input: Vec<Value> = todo.iter().map(|(id, name)| json!({"id": id, "nom": name})).collect();
        let resp = llm
            .complete_json(
                &[Message::system(&prompt), Message::user(json!({ "ingredients": input }).to_string())],
                &json!({"type": "object"}),
            )
            .await?;
        let Some(items) = resp.value["ingredients"].as_array() else {
            bail!("classify: answer without `ingredients`");
        };
        let mut seen = 0;
        for it in items {
            let (Some(id), Some(cat)) = (it["id"].as_str(), it["categorie"].as_str()) else { continue };
            if !names.contains_key(id) || !CATEGORIES.contains(&cat) {
                continue;
            }
            seen += 1;
            let parent_id = match it["parent"]
                .as_str()
                .map(str::trim)
                .filter(|p| !p.is_empty() && !is_null_word(p))
            {
                Some(p) if popote_core::text::normalize(p) != popote_core::text::normalize(names[id]) => {
                    let (pid, created) = ctx.catalog.resolve_ingredient(p, p, true)?;
                    if created {
                        report.parents_created += 1;
                    }
                    (pid != id).then_some(pid)
                }
                _ => None,
            };
            ctx.catalog.set_classification(id, cat, parent_id.as_deref())?;
            report.classified += 1;
            if parent_id.is_some() {
                report.with_parent += 1;
            }
        }
        // Ingredients the model forgot: mark them so they are not asked forever.
        for (id, _) in &todo {
            if !items.iter().any(|it| it["id"].as_str() == Some(id.as_str())) {
                ctx.catalog.set_classification(id, "autre", None)?;
                report.skipped += 1;
            }
        }
        tracing::info!(batch = todo.len(), answered = seen, "classify batch");
    }
    Ok(report)
}

/// The model sometimes writes `"null"` instead of `null`.
fn is_null_word(s: &str) -> bool {
    matches!(
        popote_core::text::normalize(s).as_str(),
        "null" | "none" | "aucun" | "aucune" | "nil" | "n/a" | "-"
    )
}
