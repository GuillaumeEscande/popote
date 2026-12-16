//! Source adapters: discovery, fetching and deterministic extraction.
//!
//! An adapter knows *one family* of sources (a MediaWiki, a JSON dataset, a
//! sitemap of schema.org pages…) and is configured per source in
//! `popote.toml`. Adapters never call the LLM: they turn a raw document into
//! an [`ExtractedRecipe`] in the source language, or reject it.

mod http;
mod huggingface;
mod mediawiki;
mod metro;
mod schema_org;
mod sitemap;
pub mod util;
mod wikitext;

use anyhow::{Result, bail};
use async_trait::async_trait;
use popote_core::{Extraction, Provenance, RawDocument};
use serde::Deserialize;
use serde_json::Value;

pub use http::{HttpConfig, HttpCtx};

/// Reference to an item, as stored in the pipeline.
#[derive(Debug, Clone)]
pub struct ItemRef {
    pub external_id: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Discovered {
    pub external_id: String,
    pub url: Option<String>,
    /// Some sources return the document with the listing (batch APIs, dumps):
    /// the `fetch` stage is then skipped.
    pub prefetched: Option<RawDocument>,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoverPage {
    pub items: Vec<Discovered>,
    pub next_cursor: Option<String>,
    pub exhausted: bool,
}

/// Configuration of one source, from `[[sources]]` in `popote.toml`.
#[derive(Debug, Clone, Deserialize)]
pub struct SourceConfig {
    pub name: String,
    pub adapter: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub lang: String,
    pub license: String,
    #[serde(default)]
    pub attribution: Option<String>,
    /// Adapter-specific options.
    #[serde(flatten)]
    pub options: serde_json::Map<String, Value>,
}

fn yes() -> bool {
    true
}

impl SourceConfig {
    pub fn opt_str(&self, key: &str) -> Option<String> {
        self.options
            .get(key)
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    pub fn req_str(&self, key: &str) -> Result<String> {
        match self.opt_str(key) {
            Some(v) => Ok(v),
            None => bail!("source `{}`: option `{key}` is required", self.name),
        }
    }

    pub fn opt_list(&self, key: &str) -> Vec<String> {
        self.options
            .get(key)
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn provenance(&self, item: &ItemRef, author: Option<String>) -> Provenance {
        Provenance {
            source: self.name.clone(),
            external_id: item.external_id.clone(),
            url: item.url.clone(),
            license: self.license.clone(),
            attribution: self.attribution.clone(),
            author,
            original_lang: self.lang.clone(),
        }
    }
}

#[async_trait]
pub trait Source: Send + Sync {
    fn config(&self) -> &SourceConfig;

    /// List items from `cursor`, at most about `budget` of them.
    async fn discover(
        &self,
        http: &HttpCtx,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<DiscoverPage>;

    /// Download one item (not called for prefetched items).
    async fn fetch(&self, http: &HttpCtx, item: &ItemRef) -> Result<RawDocument>;

    /// Deterministic extraction, no network, no LLM.
    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction>;
}

/// Build the adapter declared by a source configuration.
pub fn build(config: SourceConfig) -> Result<Box<dyn Source>> {
    Ok(match config.adapter.as_str() {
        "metro" => Box::new(metro::Metro::new(config)?),
        "mediawiki" => Box::new(mediawiki::MediaWiki::new(config)?),
        "sitemap" => Box::new(sitemap::Sitemap::new(config)?),
        "huggingface" => Box::new(huggingface::HuggingFace::new(config)?),
        other => bail!("unknown adapter `{other}` (known: metro, mediawiki, sitemap, huggingface)"),
    })
}
