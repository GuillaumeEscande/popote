//! `select`: a barrier between the cheap stages (fetch, extract) and the
//! expensive ones (translate, LLM). It ranks the extracted recipes of each
//! source (per country for multi-country sources) and lets only the best
//! `max_per_source` through. Unlike the other stages it works on a whole
//! source at once, so it is not a per-item [`crate::Stage`].

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use popote_core::ExtractedRecipe;
use popote_core::select::{Candidate, RankBy, choose, rank};
use popote_store::{ArtifactRecord, Status};

use crate::{Context, STAGES};

pub const SELECT_VERSION: &str = "select@1";

#[derive(Debug, Clone, Default)]
pub struct SelectReport {
    pub source: String,
    pub candidates: usize,
    pub newly_selected: usize,
    pub skipped: usize,
    pub alive: usize,
    pub partitions: BTreeMap<String, String>,
}

pub fn run_select(
    ctx: &Context,
    only: Option<&str>,
    max_override: Option<usize>,
) -> Result<Vec<SelectReport>> {
    let max = max_override.unwrap_or(ctx.settings.select_max_per_source);
    let downstream: Vec<&str> = STAGES
        .iter()
        .skip_while(|s| **s != "select")
        .skip(1)
        .copied()
        .collect();
    let mut reports = Vec::new();

    for source in ctx.store.sources()? {
        if only.is_some_and(|o| o != source.name) || !ctx.sources.contains_key(&source.name) {
            continue;
        }
        let rank_by: RankBy = ctx
            .source(&source.name)?
            .config()
            .opt_str("rank_by")
            .map(|s| serde_json::from_value(serde_json::Value::String(s)))
            .transpose()?
            .unwrap_or_default();

        // Candidates: items with an ok extraction.
        let extracted: Vec<(i64, String)> = ctx
            .store
            .latest_for_source(source.id, "extract")?
            .into_iter()
            .filter(|(_, a)| a.status == "ok")
            .filter_map(|(id, a)| a.output_hash.map(|h| (id, h)))
            .collect();
        let mut recipes: BTreeMap<i64, (String, ExtractedRecipe)> = BTreeMap::new();
        for (id, hash) in extracted {
            let r: ExtractedRecipe = serde_json::from_slice(&ctx.store.get_blob(&hash)?)?;
            recipes.insert(id, (hash, r));
        }

        // Current selection and downstream deaths.
        let previous: BTreeMap<i64, (String, Option<String>)> = ctx
            .store
            .latest_for_source(source.id, "select")?
            .into_iter()
            .map(|(id, a)| (id, (a.status, a.input_hash)))
            .collect();
        let mut dead = BTreeSet::new();
        for stage in &downstream {
            for (id, a) in ctx.store.latest_for_source(source.id, stage)? {
                if a.status == "rejected" || a.status == "failed" {
                    dead.insert(id);
                }
            }
        }

        // Partition (one quota per country for multi-country sources).
        let mut partitions: BTreeMap<String, Vec<Candidate<'_>>> = BTreeMap::new();
        for (id, (_, r)) in &recipes {
            let key = if ctx.settings.select_split_by_country {
                r.country.clone().unwrap_or_else(|| "*".into())
            } else {
                "*".into()
            };
            partitions.entry(key).or_default().push(Candidate {
                item_id: *id,
                recipe: r,
            });
        }

        let mut report = SelectReport {
            source: source.name.clone(),
            candidates: recipes.len(),
            ..Default::default()
        };
        let mut to_translate = Vec::new();
        for (key, cands) in &partitions {
            let (ranked, used) = rank(cands, rank_by);
            report
                .partitions
                .insert(key.clone(), format!("{used:?}").to_lowercase());
            let selected: BTreeSet<i64> = cands
                .iter()
                .map(|c| c.item_id)
                .filter(|id| previous.get(id).is_some_and(|(st, _)| st == "ok"))
                .collect();
            let choice = choose(&ranked, max, &selected, &dead);
            report.alive += selected.iter().filter(|id| !dead.contains(id)).count();
            let position: BTreeMap<i64, (usize, f64)> = ranked
                .iter()
                .enumerate()
                .map(|(i, (id, s))| (*id, (i + 1, *s)))
                .collect();

            // Selected items whose extraction changed are sent again.
            for id in &selected {
                let hash = &recipes[id].0;
                if !dead.contains(id) && previous[id].1.as_deref() != Some(hash.as_str()) {
                    record(ctx, *id, hash, Status::Ok, None)?;
                    to_translate.push(*id);
                }
            }
            for id in &choice.select {
                record(ctx, *id, &recipes[id].0, Status::Ok, None)?;
                to_translate.push(*id);
                report.newly_selected += 1;
            }
            for id in &choice.skip {
                report.skipped += 1;
                if previous.get(id).is_some_and(|(st, _)| st == "skipped") {
                    continue;
                }
                let (rank_pos, score) = position[id];
                let why = format!(
                    "hors quota : rang {rank_pos} sur {} (score {score:.3}, max {max})",
                    cands.len()
                );
                record(ctx, *id, &recipes[id].0, Status::Skipped, Some(why))?;
            }
        }
        ctx.store.enqueue("translate", &to_translate)?;
        ctx.store.clear_jobs("select", Some(source.id))?;
        reports.push(report);
    }
    Ok(reports)
}

fn record(
    ctx: &Context,
    item_id: i64,
    hash: &str,
    status: Status,
    error: Option<String>,
) -> Result<()> {
    // The selected document is the extraction itself: same blob, no copy.
    ctx.store.record(&ArtifactRecord {
        item_id,
        stage: "select".into(),
        stage_version: SELECT_VERSION.into(),
        input_hash: Some(hash.to_string()),
        output_hash: (status == Status::Ok).then(|| hash.to_string()),
        status,
        error,
        attempts: 1,
        duration_ms: 0,
    })
}
