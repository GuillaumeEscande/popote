//! METRO France professional recipes (data.gouv.fr, Licence Ouverte 2.0).
//! One JSON file; each record already has ingredients and steps.

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use popote_core::{ExtractedIngredient, ExtractedRecipe, ExtractedStep, Extraction, RawDocument};
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::{DiscoverPage, Discovered, HttpCtx, ItemRef, Source, SourceConfig};

pub struct Metro {
    config: SourceConfig,
    url: String,
    dataset: OnceCell<Vec<Value>>,
}

impl Metro {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let url = config.req_str("url")?;
        Ok(Self {
            config,
            url,
            dataset: OnceCell::new(),
        })
    }
}

#[async_trait]
impl Source for Metro {
    fn config(&self) -> &SourceConfig {
        &self.config
    }

    async fn discover(
        &self,
        http: &HttpCtx,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<DiscoverPage> {
        let records = self
            .dataset
            .get_or_try_init(|| async {
                let v = http.get_json(&self.url).await?;
                match v {
                    Value::Array(a) => Ok(a),
                    Value::Object(mut o) => match o.remove("recipes") {
                        Some(Value::Array(a)) => Ok(a),
                        _ => bail!("unexpected METRO dataset shape"),
                    },
                    _ => bail!("unexpected METRO dataset shape"),
                }
            })
            .await?;
        let start: usize = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let end = (start + budget).min(records.len());
        let items = records[start..end]
            .iter()
            .filter_map(|r| {
                let id = r["recipe_id"].as_str()?.to_string();
                let url = r["url"].as_str().map(str::to_string);
                Some(Discovered {
                    external_id: id,
                    url: url.clone(),
                    prefetched: Some(RawDocument {
                        content_type: "application/json".into(),
                        url,
                        body: r.to_string(),
                    }),
                })
            })
            .collect();
        Ok(DiscoverPage {
            items,
            next_cursor: Some(end.to_string()),
            exhausted: end >= records.len(),
        })
    }

    async fn fetch(&self, _http: &HttpCtx, item: &ItemRef) -> Result<RawDocument> {
        bail!(
            "METRO items are prefetched at discovery ({})",
            item.external_id
        )
    }

    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction> {
        let r: Value = serde_json::from_str(&raw.body).context("METRO record")?;
        let s = |v: &Value| {
            v.as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let ingredients: Vec<ExtractedIngredient> = r["ingredients"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                Some(ExtractedIngredient {
                    section: s(&i["section"]).map(|t| title_case(&t)),
                    raw: s(&i["raw"]).or_else(|| s(&i["ingredient"]))?,
                })
            })
            .collect();
        let steps: Vec<ExtractedStep> = r["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|st| {
                Some(ExtractedStep {
                    section: s(&st["section"]).map(|t| title_case(&t)),
                    text: s(&st["text"])?,
                })
            })
            .collect();
        if ingredients.is_empty() || steps.is_empty() {
            return Ok(Extraction::NotARecipe {
                reason: "fiche METRO sans ingrédients ou sans étapes".into(),
            });
        }
        let author = s(&r["chef"]);
        Ok(Extraction::Recipe(ExtractedRecipe {
            provenance: Some(self.config.provenance(item, author)),
            lang: self.config.lang.clone(),
            title: s(&r["title"]).unwrap_or_else(|| item.external_id.clone()),
            description: s(&r["intro"]),
            servings: r["servings"].as_u64().map(|n| n.to_string()),
            total_min: r["duration"]["minutes"].as_u64().map(|m| m as u32),
            difficulty: s(&r["difficulty"]["fr"]),
            category: s(&r["category"]["fr"]),
            ingredients,
            steps,
            ..Default::default()
        }))
    }
}

/// "POUR LA GANACHE" → "Pour la ganache".
fn title_case(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
