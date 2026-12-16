//! Withdrawal of published recipes whose item is rejected on a re-run.
//!
//! A new prompt or model can reject an item that an earlier version had
//! accepted. Its recipe must then leave the catalog, and the recipes that
//! were rejected only because they duplicated it get another chance.

use anyhow::Result;
use popote_store::ItemRow;

use crate::{Context, STAGES};

/// Catalog key of an item, stable across re-runs.
pub(crate) fn item_key(item: &ItemRow) -> String {
    format!("{}:{}", item.source_name, item.external_id)
}

/// Rejection reason of a duplicate; also used to find the duplicates of a
/// withdrawn recipe.
pub(crate) fn duplicate_of(recipe_id: &str) -> String {
    format!("doublon de `{recipe_id}`")
}

/// Withdraw the recipe of a rejected item. Returns whether it was published.
pub(crate) fn retract(ctx: &Context, item: &ItemRow) -> Result<bool> {
    let Some(id) = ctx.catalog.unpublish(&item_key(item))? else {
        return Ok(false);
    };
    let reason = duplicate_of(&id);
    let freed: Vec<i64> = ctx
        .store
        .rejected("publish")?
        .into_iter()
        .filter(|(other, why)| *other != item.id && *why == reason)
        .map(|(other, _)| other)
        .collect();
    ctx.store.enqueue_forced("publish", &freed)?;
    tracing::info!(recipe = %id, duplicates = freed.len(), "recipe withdrawn");
    Ok(true)
}

/// Withdraw every recipe still published although its item is now rejected.
/// Cheap and idempotent; returns the number of recipes withdrawn.
pub fn retract_rejected(ctx: &Context) -> Result<usize> {
    let mut n = 0;
    for stage in STAGES {
        for (item_id, _) in ctx.store.rejected(stage)? {
            n += retract(ctx, &ctx.store.item(item_id)?)? as usize;
        }
    }
    Ok(n)
}
