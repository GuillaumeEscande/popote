//! The processing pipeline: independent stages connected by a job queue.
//!
//! ```text
//!  discover ─▶ fetch ─▶ extract ─▶ select ─▶ translate ─▶ structure ─▶ annotate ─▶ render ─▶ resolve ─▶ publish
//!  (source)   (http)   (adapter)  (quota)   (fr: no-op)     (LLM)     (LLM:rôles)  (cooklang)  (dico)   (catalog)
//! ```
//!
//! Each [`Stage`] reads the latest `ok` artifact of its upstream stage, writes
//! its own versioned artifact and enqueues the next stage. Stages share
//! nothing but the store and the contracts of `popote_core`; each can run
//! alone (`popote stage run structure`), on another machine, or be re-run
//! after a version bump (`popote stage requeue structure`).

pub mod allergens;
pub mod classify;
pub mod propose;
mod discover;
mod retract;
mod runner;
pub mod select;
pub mod stages;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use popote_catalog::Catalog;
use popote_llm::LlmClient;
use popote_sources::{HttpCtx, ItemRef, Source};
use popote_store::{ItemRow, PipelineStore};

pub use discover::{DiscoverReport, discover};
pub use retract::retract_rejected;
pub use runner::{RunOptions, RunReport, run_pipeline, run_stage};
pub use select::{SelectReport, run_select};

/// Stage names in pipeline order.
pub const STAGES: &[&str] = &[
    "fetch",
    "extract",
    "select",
    "translate",
    "structure",
    "annotate",
    "render",
    "resolve",
    "publish",
];

/// Stages working on a whole source at once (barriers), not per item.
pub const BARRIERS: &[&str] = &["select"];

pub fn upstream_of(stage: &str) -> Option<&'static str> {
    let i = STAGES.iter().position(|s| *s == stage)?;
    (i > 0).then(|| STAGES[i - 1])
}

pub fn downstream_of(stage: &str) -> Option<&'static str> {
    let i = STAGES.iter().position(|s| *s == stage)?;
    STAGES.get(i + 1).copied()
}

/// Result of a stage on one item.
pub enum Outcome {
    /// Serialized output contract.
    Ok(Vec<u8>),
    /// Expected, terminal: the item stops here (not a recipe, duplicate…).
    Reject(String),
}

#[async_trait]
pub trait Stage: Send + Sync {
    fn name(&self) -> &'static str;
    /// Changing the version (code, prompt, model) makes previous outputs
    /// outdated; `requeue` re-runs only what is affected.
    fn version(&self) -> String;
    /// Items processed in parallel by this stage.
    fn concurrency(&self) -> usize;
    /// Transient errors are retried this many times before `failed`.
    fn max_attempts(&self) -> u32 {
        3
    }
    async fn run(&self, ctx: &Context, item: &ItemRow, input: &[u8]) -> Result<Outcome>;
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub prompts_dir: PathBuf,
    pub structure_prompt: String,
    pub translate_prompt: String,
    /// Prompt of the `annotate` stage (roles, techniques).
    pub annotate_prompt: String,
    pub translator: Translator,
    pub llm_parallel: usize,
    pub llm_max_attempts: u32,
    pub min_quality: f64,
    /// Decision D10: at most this many recipes per source (per country).
    pub select_max_per_source: usize,
    pub select_split_by_country: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Translator {
    /// Non-French items are rejected.
    None,
    /// The LLM translates before structuring (one extra LLM call).
    Llm,
    /// No separate call: the `structure` prompt writes French directly from
    /// any language (half the LLM cost for foreign sources).
    Structure,
}

/// Everything a stage may need. Built once by the CLI.
pub struct Context {
    pub store: Arc<dyn PipelineStore>,
    pub catalog: Arc<Catalog>,
    pub http: Arc<HttpCtx>,
    pub llm: Option<Arc<dyn LlmClient>>,
    pub sources: HashMap<String, Arc<dyn Source>>,
    pub settings: Settings,
}

impl Context {
    pub fn source(&self, name: &str) -> Result<&Arc<dyn Source>> {
        self.sources
            .get(name)
            .ok_or_else(|| anyhow!("source `{name}` is not configured (or disabled)"))
    }

    pub fn llm(&self) -> Result<&Arc<dyn LlmClient>> {
        self.llm
            .as_ref()
            .ok_or_else(|| anyhow!("no LLM configured"))
    }

    pub fn item_ref(item: &ItemRow) -> ItemRef {
        ItemRef {
            external_id: item.external_id.clone(),
            url: item.url.clone(),
        }
    }

    /// Instantiate all stages with the current settings.
    pub fn stages(&self) -> Result<Vec<Arc<dyn Stage>>> {
        stages::all(self)
    }

    pub fn stage(&self, name: &str) -> Result<Arc<dyn Stage>> {
        self.stages()?
            .into_iter()
            .find(|s| s.name() == name)
            .ok_or_else(|| anyhow!("unknown stage `{name}` (stages: {})", STAGES.join(", ")))
    }
}

/// Upstream stage of `stage`, if any (used by `requeue`).
pub fn stages_upstream(stage: &str) -> Option<&'static str> {
    upstream_of(stage)
}
