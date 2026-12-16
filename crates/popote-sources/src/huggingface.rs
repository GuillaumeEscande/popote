//! Hugging Face datasets, read through the datasets-server API (no download
//! of the whole dataset: 100 rows per request, the cursor is the row offset).
//!
//! Columns are mapped in the source configuration:
//!
//! ```toml
//! adapter = "huggingface"
//! dataset = "iXrst/RecetasSomosNLP"
//! config  = "default"            # optional
//! split   = "train"              # optional
//! [sources.fields]
//! id = "Id"                      # optional, row index otherwise
//! title = "Nombre"
//! ingredients = "Ingredientes"   # list, lines, comma-separated or HTML table
//! steps = "Pasos"
//! text = "text"                  # free text (markdown…) when there are no columns
//! servings = "Comensales"
//! time = "Duracion"              # minutes, "1 h 30" or "HH:MM"
//! country = "Pais"
//! category = "Categoria"
//! rating = "Valoracion"          # with `rating_scale` (default 5)
//! rating_count = "Votos"
//! url = "URL"
//! ```

use anyhow::{Result, bail};
use async_trait::async_trait;
use popote_core::{
    ExtractedIngredient, ExtractedRecipe, ExtractedStep, Extraction, RankSignals, RawDocument,
};
use scraper::{Html, Selector};
use serde_json::{Map, Value};

use crate::util::{fr_duration_minutes, squash};
use crate::{DiscoverPage, Discovered, HttpCtx, ItemRef, Source, SourceConfig};

const API: &str = "https://datasets-server.huggingface.co/rows";
const PAGE: usize = 100;

pub struct HuggingFace {
    config: SourceConfig,
    dataset: String,
    subset: String,
    split: String,
    fields: Map<String, Value>,
    rating_scale: f64,
}

impl HuggingFace {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let dataset = config.req_str("dataset")?;
        let fields = config
            .options
            .get("fields")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if !fields.contains_key("title") && !fields.contains_key("text") {
            bail!(
                "source `{}`: [sources.fields] needs `title` or `text`",
                config.name
            );
        }
        Ok(Self {
            subset: config.opt_str("config").unwrap_or_else(|| "default".into()),
            split: config.opt_str("split").unwrap_or_else(|| "train".into()),
            rating_scale: config
                .options
                .get("rating_scale")
                .and_then(Value::as_f64)
                .unwrap_or(5.0),
            dataset,
            fields,
            config,
        })
    }

    /// Value of the mapped column, as text.
    fn field(&self, row: &Value, name: &str) -> Option<String> {
        let column = self.fields.get(name)?.as_str()?;
        match &row[column] {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() || s.trim() == "null" => None,
            Value::String(s) => Some(s.clone()),
            Value::Array(a) => Some(
                a.iter()
                    .map(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| v.to_string())
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            other => Some(other.to_string()),
        }
    }
}

#[async_trait]
impl Source for HuggingFace {
    fn config(&self) -> &SourceConfig {
        &self.config
    }

    async fn discover(
        &self,
        http: &HttpCtx,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<DiscoverPage> {
        let mut offset: usize = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let mut items = Vec::new();
        let mut exhausted = false;
        while items.len() < budget {
            let length = PAGE.min(budget - items.len()).max(1);
            let mut url = url::Url::parse(API)?;
            url.query_pairs_mut()
                .append_pair("dataset", &self.dataset)
                .append_pair("config", &self.subset)
                .append_pair("split", &self.split)
                .append_pair("offset", &offset.to_string())
                .append_pair("length", &length.to_string());
            let v = http.get_json(url.as_str()).await?;
            if let Some(err) = v.get("error") {
                bail!("datasets-server error: {err}");
            }
            let rows = v["rows"].as_array().cloned().unwrap_or_default();
            let total = v["num_rows_total"].as_u64().unwrap_or(0) as usize;
            for r in &rows {
                let idx = r["row_idx"].as_u64().unwrap_or(offset as u64);
                let row = &r["row"];
                let id = self.field(row, "id").unwrap_or_else(|| idx.to_string());
                let url = self
                    .field(row, "url")
                    .filter(|u| u.starts_with("http"))
                    .or_else(|| {
                        Some(format!(
                            "https://huggingface.co/datasets/{}/viewer/{}/{}?row={idx}",
                            self.dataset, self.subset, self.split
                        ))
                    });
                items.push(Discovered {
                    external_id: id,
                    url: url.clone(),
                    prefetched: Some(RawDocument {
                        content_type: "application/json".into(),
                        url,
                        body: row.to_string(),
                    }),
                });
            }
            offset += rows.len();
            if rows.is_empty() || offset >= total {
                exhausted = true;
                break;
            }
        }
        Ok(DiscoverPage {
            items,
            next_cursor: Some(offset.to_string()),
            exhausted,
        })
    }

    async fn fetch(&self, _http: &HttpCtx, item: &ItemRef) -> Result<RawDocument> {
        bail!(
            "Hugging Face rows are prefetched at discovery ({})",
            item.external_id
        )
    }

    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction> {
        let row: Value = serde_json::from_str(&raw.body)?;
        let text = self.field(&row, "text");
        let title = self
            .field(&row, "title")
            .map(|t| squash(&t))
            .or_else(|| text.as_deref().and_then(first_heading))
            .unwrap_or_else(|| item.external_id.clone());
        let ingredients: Vec<ExtractedIngredient> = self
            .field(&row, "ingredients")
            .map(|s| split_items(&s, true))
            .unwrap_or_default()
            .into_iter()
            .map(|raw| ExtractedIngredient { section: None, raw })
            .collect();
        let steps: Vec<ExtractedStep> = self
            .field(&row, "steps")
            .map(|s| split_items(&s, false))
            .unwrap_or_default()
            .into_iter()
            .map(|text| ExtractedStep {
                section: None,
                text,
            })
            .collect();
        let structured = !ingredients.is_empty() && !steps.is_empty();
        if !structured && text.as_deref().is_none_or(|t| t.chars().count() < 80) {
            return Ok(Extraction::NotARecipe {
                reason: format!(
                    "ligne incomplète ({} ingrédients, {} étapes, pas de texte)",
                    ingredients.len(),
                    steps.len()
                ),
            });
        }
        let rating = self
            .field(&row, "rating")
            .and_then(|r| r.replace(',', ".").parse::<f64>().ok())
            .map(|r| (r / self.rating_scale).clamp(0.0, 1.0));
        let rating_count = self
            .field(&row, "rating_count")
            .and_then(|c| c.parse::<f64>().ok())
            .map(|c| c as u64);
        Ok(Extraction::Recipe(ExtractedRecipe {
            provenance: Some(self.config.provenance(item, None)),
            lang: self.config.lang.clone(),
            title,
            servings: self.field(&row, "servings").map(|s| squash(&s)),
            total_min: self.field(&row, "time").as_deref().and_then(parse_minutes),
            category: self.field(&row, "category").map(|s| squash(&s)),
            country: self.field(&row, "country").map(|s| squash(&s)),
            ingredients,
            steps,
            raw_text: (!structured).then(|| text.unwrap_or_default().chars().take(8000).collect()),
            signals: RankSignals {
                rating,
                rating_count,
                ..Default::default()
            },
            ..Default::default()
        }))
    }
}

fn first_heading(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| l.starts_with('#'))
        .map(|l| l.trim_start_matches('#').trim().to_string())
        .filter(|l| !l.is_empty())
}

/// "1:30" / "01:00" (HH:MM), "45", "1 h 30", "45 min".
fn parse_minutes(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some((h, m)) = s.split_once(':') {
        let (h, m) = (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?);
        return (h * 60 + m > 0).then_some(h * 60 + m);
    }
    if let Ok(n) = s.parse::<f64>() {
        return (n > 0.0).then_some(n.round() as u32);
    }
    fr_duration_minutes(s)
}

/// Split a cell into items: HTML table rows, lines, or (ingredients only)
/// comma-separated values.
fn split_items(s: &str, ingredients: bool) -> Vec<String> {
    if s.contains("<table") || s.contains("<tr") {
        let doc = Html::parse_fragment(s);
        let tr = Selector::parse("tr").expect("static selector");
        let cell = Selector::parse("th, td").expect("static selector");
        return doc
            .select(&tr)
            .map(|row| {
                // (name, quantity) → "quantity name"
                let cells: Vec<String> = row
                    .select(&cell)
                    .map(|c| squash(&c.text().collect::<String>()))
                    .collect();
                cells.into_iter().rev().collect::<Vec<_>>().join(" ")
            })
            .filter(|s| !s.is_empty())
            .collect();
    }
    let lines: Vec<String> = s
        .lines()
        .map(|l| squash(l.trim_start_matches(['-', '*', '•', ' '])))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() > 1 || !ingredients {
        return lines;
    }
    // One line of ingredients: "½ taza de cilantro, 1 taza de tomate, …".
    s.split(", ")
        .map(squash)
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_cells() {
        assert_eq!(
            split_items("½ taza de cilantro, 1 taza de tomate", true),
            vec!["½ taza de cilantro", "1 taza de tomate"]
        );
        assert_eq!(split_items("- a\n- b", true), vec!["a", "b"]);
        assert_eq!(
            split_items(
                "<table><tr><th>شیر</th><td>یک پیمانه</td></tr></table>",
                true
            ),
            vec!["یک پیمانه شیر"]
        );
        assert_eq!(parse_minutes("01:00"), Some(60));
        assert_eq!(parse_minutes("45"), Some(45));
        assert_eq!(first_heading("# Tom yum\n## x").as_deref(), Some("Tom yum"));
    }
}
