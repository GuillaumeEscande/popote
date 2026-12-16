//! Substitution proposals by the LLM (Phase 8.4). Like `classify`, it works
//! on the dictionary (most used ingredients first), not on recipes. Every
//! proposal is stored `proposed` and has no effect before a human review
//! (decision D12).

use anyhow::{Result, bail};
use popote_catalog::{RuleRow, RuleStatus};
use popote_core::substitute::Rule;
use popote_core::{Role, Technique};
use popote_llm::Message;
use serde_json::{Value, json};

use crate::Context;

pub const COURSES: &[&str] = &[
    "entree",
    "plat",
    "accompagnement",
    "dessert",
    "gouter",
    "boisson",
    "sauce",
    "autre",
];

#[derive(Debug, Default)]
pub struct ProposeReport {
    pub subjects: usize,
    pub proposed: usize,
    pub already_known: usize,
    pub invalid: usize,
}

fn opt_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(s.to_lowercase().as_str(), "null" | "none" | "aucun"))
        .map(String::from)
}

/// One proposal of the model → a rule, or `None` if unusable.
pub fn parse_proposal(from_id: &str, to_id: &str, p: &Value) -> Option<Rule> {
    let ratio = p["ratio"].as_f64().filter(|r| r.is_finite() && *r > 0.0 && *r < 1000.0)?;
    let confidence = p["confiance"].as_f64()?.clamp(0.0, 1.0);
    let roles: Option<Vec<Role>> = p["roles"].as_array().map(|a| {
        a.iter()
            .filter_map(|r| r.as_str().and_then(Role::parse))
            .collect()
    });
    let courses: Option<Vec<String>> = p["plats"].as_array().map(|a| {
        a.iter()
            .filter_map(|c| c.as_str())
            .map(|c| popote_core::text::normalize(c).replace([' ', '-'], "_"))
            .filter(|c| COURSES.contains(&c.as_str()))
            .collect()
    });
    let excluded_techniques: Vec<Technique> = p["techniques_exclues"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().and_then(Technique::parse))
        .collect();
    let max_share = p["part_max"]
        .as_f64()
        .filter(|s| *s > 0.0 && *s < 1.0);
    Some(Rule {
        id: 0,
        from_id: from_id.to_string(),
        to_id: to_id.to_string(),
        level: 2,
        ratio,
        unit_from: opt_str(&p["unite_de"]),
        unit_to: opt_str(&p["unite_vers"]),
        max_share,
        roles: roles.filter(|r| !r.is_empty()),
        courses: courses.filter(|c| !c.is_empty()),
        excluded_techniques,
        confidence,
        consequence: opt_str(&p["consequence"]),
        adjustments: opt_str(&p["ajustements"]),
    })
}

pub async fn propose_substitutes(
    ctx: &Context,
    limit: usize,
    batch: usize,
    min_recipes: u64,
) -> Result<ProposeReport> {
    let path = ctx.settings.prompts_dir.join("substitutes.v1.md");
    let prompt = std::fs::read_to_string(&path)
        .map_err(|e| anyhow::anyhow!("missing prompt {}: {e}", path.display()))?;
    let llm = ctx.llm()?;
    let mut report = ProposeReport::default();
    let subjects = ctx.catalog.proposal_subjects(limit, min_recipes)?;
    for chunk in subjects.chunks(batch.max(1)) {
        let input: Vec<Value> = chunk
            .iter()
            .map(|s| {
                json!({
                    "id": s.id,
                    "nom": s.name,
                    "categorie": s.category,
                    "roles": s.roles.iter().map(|(r, _)| r).collect::<Vec<_>>(),
                    "plats": s.courses.iter().map(|(c, _)| c).collect::<Vec<_>>(),
                })
            })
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
            bail!("propose: answer without `ingredients`");
        };
        for s in chunk {
            report.subjects += 1;
            ctx.catalog.mark_substitutes_checked(&s.id)?;
            let Some(it) = items.iter().find(|it| it["id"].as_str() == Some(s.id.as_str())) else {
                continue;
            };
            for p in it["remplacements"].as_array().into_iter().flatten() {
                let Some(to_name) = opt_str(&p["vers"]) else {
                    report.invalid += 1;
                    continue;
                };
                // Replacements may be ingredients no recipe uses yet
                // (compote de pomme): created, flagged for review.
                let (to_id, _) = ctx.catalog.resolve_ingredient(&to_name, &to_name, true)?;
                let Some(rule) = parse_proposal(&s.id, &to_id, p) else {
                    report.invalid += 1;
                    continue;
                };
                if rule.from_id == rule.to_id {
                    report.invalid += 1;
                    continue;
                }
                let row = RuleRow {
                    rule,
                    origin: "llm".into(),
                    status: RuleStatus::Proposed,
                    note: Some(format!(
                        "Proposé pour « {} » ({} recettes).",
                        s.name, s.recipes
                    )),
                    updated_at: None,
                };
                match ctx.catalog.upsert_rule(&row, false)? {
                    (_, true) => report.proposed += 1,
                    (_, false) => report.already_known += 1,
                }
            }
        }
        tracing::info!(batch = chunk.len(), proposed = report.proposed, "propose batch");
    }
    Ok(report)
}
