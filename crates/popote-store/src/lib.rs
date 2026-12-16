//! Pipeline state: sources, items, versioned stage artifacts and the job
//! queue.
//!
//! * Metadata lives in SQLite (WAL mode). Writes are short transactions
//!   batched by the runner, which is enough for millions of items on one
//!   machine.
//! * Payloads (raw documents, stage outputs) live in a content-addressed blob
//!   store ([`BlobStore`]), zstd-compressed and deduplicated by SHA-256.
//! * The [`PipelineStore`] trait is what stages and the runner depend on, so a
//!   PostgreSQL implementation (`FOR UPDATE SKIP LOCKED`) can replace
//!   [`SqliteStore`] for multi-machine runs without touching the stages.

mod blob;
mod sqlite;

pub use blob::{BlobStore, FsBlobStore, sha256_hex};
pub use sqlite::SqliteStore;

use anyhow::Result;

#[derive(Debug, Clone)]
pub struct SourceRow {
    pub id: i64,
    pub name: String,
    pub adapter: String,
    pub lang: String,
    pub license: String,
    pub cursor: Option<String>,
    pub exhausted: bool,
}

#[derive(Debug, Clone)]
pub struct NewItem {
    pub external_id: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ItemRow {
    pub id: i64,
    pub source_id: i64,
    pub source_name: String,
    pub external_id: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Output produced; downstream stages may consume it.
    Ok,
    /// Terminal and expected: not a recipe, duplicate, low quality…
    Rejected,
    /// Terminal after exhausting retries.
    Failed,
    /// Outside the selection quota; can be picked up later.
    Skipped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Rejected => "rejected",
            Status::Failed => "failed",
            Status::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArtifactRecord {
    pub item_id: i64,
    pub stage: String,
    pub stage_version: String,
    pub input_hash: Option<String>,
    pub output_hash: Option<String>,
    pub status: Status,
    pub error: Option<String>,
    pub attempts: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ArtifactRow {
    pub stage: String,
    pub stage_version: String,
    pub input_hash: Option<String>,
    pub output_hash: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub attempts: u32,
    pub duration_ms: u64,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Job {
    pub item_id: i64,
    pub attempts: u32,
    /// Recompute even if an artifact exists for this version and input
    /// (explicit `requeue --failed/--rejected`).
    pub force: bool,
}

/// One line of `popote status`.
#[derive(Debug, Clone)]
pub struct StageCount {
    pub source: String,
    pub stage: String,
    pub status: String,
    pub count: u64,
}

/// Storage contract used by the runner and the stages.
pub trait PipelineStore: Send + Sync {
    // sources
    fn upsert_source(
        &self,
        name: &str,
        adapter: &str,
        config_json: &str,
        lang: &str,
        license: &str,
    ) -> Result<i64>;
    fn sources(&self) -> Result<Vec<SourceRow>>;
    fn set_source_cursor(
        &self,
        source_id: i64,
        cursor: Option<&str>,
        exhausted: bool,
    ) -> Result<()>;

    // items
    /// Insert new items, returns `(item_id, newly_inserted)` in input order.
    fn upsert_items(&self, source_id: i64, items: &[NewItem]) -> Result<Vec<(i64, bool)>>;
    fn item(&self, item_id: i64) -> Result<ItemRow>;
    fn find_item(&self, source: &str, external_id: &str) -> Result<Option<ItemRow>>;

    // blobs
    fn put_blob(&self, bytes: &[u8]) -> Result<String>;
    fn get_blob(&self, hash: &str) -> Result<Vec<u8>>;

    // artifacts
    fn record(&self, artifact: &ArtifactRecord) -> Result<()>;
    fn latest_ok(&self, item_id: i64, stage: &str) -> Result<Option<ArtifactRow>>;
    fn artifact(&self, item_id: i64, stage: &str, version: &str) -> Result<Option<ArtifactRow>>;
    fn history(&self, item_id: i64) -> Result<Vec<ArtifactRow>>;
    /// Latest artifact of `stage` for every item of a source (any status).
    fn latest_for_source(&self, source_id: i64, stage: &str) -> Result<Vec<(i64, ArtifactRow)>>;
    /// Items whose latest artifact of `stage` is a rejection, with the reason.
    fn rejected(&self, stage: &str) -> Result<Vec<(i64, String)>>;

    // queue
    fn enqueue(&self, stage: &str, item_ids: &[i64]) -> Result<usize>;
    /// Enqueue and recompute even when an up-to-date artifact exists.
    fn enqueue_forced(&self, stage: &str, item_ids: &[i64]) -> Result<usize>;
    fn claim(&self, stage: &str, limit: usize, lease_secs: i64) -> Result<Vec<Job>>;
    fn complete(&self, stage: &str, item_id: i64) -> Result<()>;
    fn retry_later(&self, stage: &str, item_id: i64, error: &str, delay_secs: i64) -> Result<()>;
    fn queue_depth(&self, stage: &str) -> Result<u64>;
    /// Drop pending jobs of a stage (optionally only for one source).
    fn clear_jobs(&self, stage: &str, source_id: Option<i64>) -> Result<usize>;
    /// Re-enqueue items whose `upstream` artifact is ok (or every item when
    /// `upstream` is `None`) but whose `stage` artifact is missing at
    /// `version`, or has one of the `redo` statuses ("failed", "rejected").
    fn requeue_outdated(
        &self,
        stage: &str,
        upstream: Option<&str>,
        version: &str,
        redo: &[&str],
        source: Option<&str>,
    ) -> Result<usize>;
    /// Re-enqueue, forced, only the items whose latest `stage` artifact (any
    /// version) has one of `statuses` and whose `upstream` artifact is ok.
    /// Unlike `requeue_outdated`, items that are merely outdated are left
    /// alone: `stage requeue structure --failed` retries 10 failures, not the
    /// whole catalogue built with an older prompt.
    fn requeue_status(
        &self,
        stage: &str,
        upstream: Option<&str>,
        statuses: &[&str],
        source: Option<&str>,
    ) -> Result<usize>;

    // reporting
    fn stage_counts(&self) -> Result<Vec<StageCount>>;
    fn queued_counts(&self) -> Result<Vec<(String, u64)>>;
    fn recent_errors(&self, limit: usize) -> Result<Vec<(i64, String, String, String)>>;
}
