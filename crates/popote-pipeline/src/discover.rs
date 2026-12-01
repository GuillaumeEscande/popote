//! Discovery: list new items of a source and enqueue them.

use anyhow::Result;
use popote_store::{ArtifactRecord, NewItem, Status};

use crate::Context;

/// Version of artifacts written for documents prefetched at discovery.
const PREFETCH_VERSION: &str = "prefetch@1";

#[derive(Debug, Default, Clone)]
pub struct DiscoverReport {
    pub source: String,
    pub listed: usize,
    pub new: usize,
    pub changed: usize,
    pub exhausted: bool,
}

/// Discover up to `limit` items of `source` from its saved cursor.
pub async fn discover(ctx: &Context, source_name: &str, limit: usize) -> Result<DiscoverReport> {
    let source = ctx.source(source_name)?.clone();
    let row = ctx
        .store
        .sources()?
        .into_iter()
        .find(|s| s.name == source_name)
        .ok_or_else(|| anyhow::anyhow!("source `{source_name}` not registered"))?;
    let mut report = DiscoverReport {
        source: source_name.into(),
        ..Default::default()
    };
    if row.exhausted {
        report.exhausted = true;
        return Ok(report);
    }
    let mut cursor = row.cursor.clone();

    while report.listed < limit {
        let budget = (limit - report.listed).min(500);
        let page = source
            .discover(&ctx.http, cursor.as_deref(), budget)
            .await?;
        let new_items: Vec<NewItem> = page
            .items
            .iter()
            .map(|d| NewItem {
                external_id: d.external_id.clone(),
                url: d.url.clone(),
            })
            .collect();
        let ids = ctx.store.upsert_items(row.id, &new_items)?;

        let mut to_fetch = Vec::new();
        let mut to_extract = Vec::new();
        for (d, (item_id, inserted)) in page.items.iter().zip(ids) {
            if inserted {
                report.new += 1;
            }
            match &d.prefetched {
                Some(raw) => {
                    let hash = ctx.store.put_blob(&serde_json::to_vec(raw)?)?;
                    let previous = ctx.store.latest_ok(item_id, "fetch")?;
                    if previous.as_ref().and_then(|p| p.output_hash.as_deref())
                        != Some(hash.as_str())
                    {
                        if !inserted {
                            report.changed += 1;
                        }
                        ctx.store.record(&ArtifactRecord {
                            item_id,
                            stage: "fetch".into(),
                            stage_version: PREFETCH_VERSION.into(),
                            input_hash: None,
                            output_hash: Some(hash),
                            status: Status::Ok,
                            error: None,
                            attempts: 1,
                            duration_ms: 0,
                        })?;
                        to_extract.push(item_id);
                    }
                }
                None if inserted => to_fetch.push(item_id),
                None => {}
            }
        }
        ctx.store.enqueue("fetch", &to_fetch)?;
        ctx.store.enqueue("extract", &to_extract)?;

        report.listed += page.items.len();
        cursor = page.next_cursor.clone();
        ctx.store
            .set_source_cursor(row.id, cursor.as_deref(), page.exhausted)?;
        if page.exhausted {
            report.exhausted = true;
            break;
        }
        if page.items.is_empty() {
            break;
        }
    }
    Ok(report)
}
