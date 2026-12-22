//! MediaWiki adapter (Wikibooks / Wikilivres, Wikisource…).
//!
//! Two modes:
//! * `wikitext` (default): pages and their wikitext are listed together, 50 per
//!   request (`generator=allpages` + `prop=revisions`), so discovery prefetches
//!   everything: ~30 requests for 1 500 recipes.
//! * `html`: for wikis where content is transcluded (Wikisource `<pages
//!   index=…>`), each page is rendered by `action=parse` during `fetch`.

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use popote_core::{ExtractedIngredient, ExtractedRecipe, ExtractedStep, Extraction, RawDocument};
use scraper::{Html, Selector};
use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::util::{fr_duration_minutes, squash};
use crate::wikitext::{self, is_ingredient_heading, is_steps_heading, list_item};
use crate::{DiscoverPage, Discovered, HttpCtx, ItemRef, Source, SourceConfig};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Wikitext,
    Html,
}

pub struct MediaWiki {
    config: SourceConfig,
    api: String,
    prefix: String,
    namespace: i64,
    mode: Mode,
    exclude: Vec<String>,
    /// Hand unusually laid-out pages to the LLM as raw text.
    raw_fallback: bool,
    /// Keep only pages in this category (e.g. "Recipes").
    require_category: Option<String>,
    /// Category tree giving the origin of recipes (en: "Recipes by origin").
    origin_category: Option<String>,
    /// Regex on category names capturing the country ("^Kochbuch/ (.+) Küche$").
    country_pattern: Option<regex::Regex>,
    /// normalized category name → (country label, depth in the origin tree).
    origins: tokio::sync::OnceCell<HashMap<String, (String, usize)>>,
}

impl MediaWiki {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let api = config.req_str("api")?;
        let prefix = config.opt_str("prefix").unwrap_or_default();
        let namespace = config
            .options
            .get("namespace")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let mode = match config.opt_str("mode").as_deref() {
            None | Some("wikitext") => Mode::Wikitext,
            Some("html") => Mode::Html,
            Some(m) => bail!("mediawiki: unknown mode `{m}` (wikitext|html)"),
        };
        let exclude = config.opt_list("exclude_prefixes");
        let raw_fallback = config
            .options
            .get("raw_fallback")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let require_category = config.opt_str("require_category");
        let origin_category = config.opt_str("origin_category");
        let country_pattern = config
            .opt_str("country_pattern")
            .map(|r| regex::Regex::new(&r))
            .transpose()?;
        Ok(Self {
            raw_fallback,
            require_category,
            origin_category,
            country_pattern,
            origins: tokio::sync::OnceCell::new(),
            config,
            api,
            prefix,
            namespace,
            mode,
            exclude,
        })
    }

    fn page_url(&self, title: &str) -> String {
        let base = self.api.trim_end_matches("api.php").trim_end_matches("w/");
        format!("{base}wiki/{}", title.replace(' ', "_"))
    }

    fn excluded(&self, title: &str) -> bool {
        let rest = title.strip_prefix(&self.prefix).unwrap_or(title);
        self.exclude
            .iter()
            .any(|p| title.starts_with(p.as_str()) || rest.starts_with(p.as_str()))
    }

    fn short_title(&self, title: &str) -> String {
        // Strip the namespace ("Cookbook:") for pages outside the main one.
        let title = if self.namespace != 0 {
            title.split_once(':').map(|x| x.1).unwrap_or(title)
        } else {
            title
        };
        title
            .strip_prefix(&self.prefix)
            .unwrap_or(title)
            .trim()
            .to_string()
    }
}

#[async_trait]
impl Source for MediaWiki {
    fn config(&self) -> &SourceConfig {
        &self.config
    }

    async fn discover(
        &self,
        http: &HttpCtx,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<DiscoverPage> {
        let mut items = Vec::new();
        // The cursor is the MediaWiki `continue` object taken at a batch
        // boundary (`batchcomplete`), serialized as JSON.
        let mut cont: Option<Map<String, Value>> = cursor.map(|c| match serde_json::from_str(c) {
            Ok(Value::Object(m)) => m,
            // Legacy cursor: a bare gapcontinue / apcontinue value.
            _ => {
                let key = if self.mode == Mode::Wikitext {
                    "gapcontinue"
                } else {
                    "apcontinue"
                };
                let mut m = Map::new();
                m.insert(key.into(), Value::String(c.to_string()));
                m.insert("continue".into(), Value::String(format!("{key}||")));
                m
            }
        });
        let mut exhausted = false;
        while items.len() < budget {
            let batch = if self.mode == Mode::Wikitext { 50 } else { 500 }
                .min(budget - items.len())
                .max(1);
            // Properties (revisions, pageviews) of one batch may need several
            // requests: merge them until `batchcomplete`.
            let mut order: Vec<String> = Vec::new();
            let mut merged: HashMap<String, (Option<String>, Option<u64>, Vec<String>)> =
                HashMap::new();
            let mut request_cont = cont.clone();
            let next = loop {
                let url = self.listing_url(batch, request_cont.as_ref())?;
                let v = http.get_json(url.as_str()).await?;
                if let Some(err) = v.get("error") {
                    bail!("MediaWiki API error: {err}");
                }
                let pages = match self.mode {
                    Mode::Wikitext => v["query"]["pages"].as_array().cloned().unwrap_or_default(),
                    Mode::Html => v["query"]["allpages"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                };
                for p in pages {
                    let Some(title) = p["title"].as_str() else {
                        continue;
                    };
                    let entry = merged.entry(title.to_string()).or_insert_with(|| {
                        order.push(title.to_string());
                        (None, None, Vec::new())
                    });
                    for c in p["categories"].as_array().into_iter().flatten() {
                        if let Some(t) = c["title"].as_str() {
                            let name = t.split_once(':').map(|x| x.1).unwrap_or(t).to_string();
                            if !entry.2.contains(&name) {
                                entry.2.push(name);
                            }
                        }
                    }
                    if let Some(content) = p["revisions"][0]["slots"]["main"]["content"].as_str() {
                        entry.0 = Some(content.to_string());
                    }
                    if let Some(days) = p["pageviews"].as_object() {
                        let n: u64 = days.values().filter_map(Value::as_u64).sum();
                        entry.1 = Some(entry.1.unwrap_or(0) + n);
                    }
                }
                let complete =
                    self.mode == Mode::Html || v["batchcomplete"].as_bool().unwrap_or(false);
                match v.get("continue").and_then(Value::as_object) {
                    None => break None,
                    Some(c) if complete => break Some(c.clone()),
                    Some(c) => request_cont = Some(c.clone()),
                }
            };
            let origins = match &self.origin_category {
                Some(root) => Some(
                    self.origins
                        .get_or_try_init(|| self.crawl_origins(http, root))
                        .await?,
                ),
                None => None,
            };
            for title in order {
                if self.excluded(&title) {
                    continue;
                }
                let (content, views, categories) = merged.remove(&title).unwrap_or_default();
                if self.mode == Mode::Wikitext
                    && let Some(req) = &self.require_category
                    && !categories.iter().any(|c| c == req)
                {
                    continue;
                }
                let country = self.country_of(&categories, origins);
                let url = self.page_url(&title);
                let prefetched = match self.mode {
                    Mode::Wikitext => content.map(|content| RawDocument {
                        content_type: "text/x-wiki".into(),
                        url: Some(url.clone()),
                        body: json!({
                            "title": title,
                            "wikitext": content,
                            "pageviews": views,
                            "categories": categories,
                            "country": country,
                        })
                        .to_string(),
                    }),
                    Mode::Html => None,
                };
                items.push(Discovered {
                    external_id: title,
                    url: Some(url),
                    prefetched,
                });
            }
            match next {
                Some(c) => cont = Some(c),
                None => {
                    exhausted = true;
                    break;
                }
            }
        }
        let next_cursor = if exhausted {
            None
        } else {
            cont.map(|c| Value::Object(c).to_string())
        };
        Ok(DiscoverPage {
            items,
            next_cursor,
            exhausted,
        })
    }

    async fn fetch(&self, http: &HttpCtx, item: &ItemRef) -> Result<RawDocument> {
        let mut url = url::Url::parse(&self.api)?;
        url.query_pairs_mut()
            .append_pair("action", "parse")
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("page", &item.external_id)
            .append_pair("prop", "text|categories")
            .append_pair("disableeditsection", "1")
            .append_pair("maxlag", "5");
        let v = http.get_json(url.as_str()).await?;
        if let Some(err) = v.get("error") {
            bail!("MediaWiki parse error: {err}");
        }
        let categories: Vec<String> = v["parse"]["categories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["hidden"].as_bool() != Some(true))
            .filter_map(|c| c["category"].as_str().map(|s| s.replace('_', " ")))
            .collect();
        Ok(RawDocument {
            content_type: "text/html".into(),
            url: item.url.clone(),
            body: json!({
                "title": item.external_id,
                "html": v["parse"]["text"].as_str().unwrap_or_default(),
                "categories": categories,
            })
            .to_string(),
        })
    }

    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction> {
        let doc: Value = serde_json::from_str(&raw.body).context("mediawiki raw document")?;
        let title = self.short_title(doc["title"].as_str().unwrap_or(&item.external_id));
        if title.is_empty() || title.contains('/') {
            return Ok(Extraction::NotARecipe {
                reason: format!("sous-page « {title} »"),
            });
        }
        if let Some(text) = doc["wikitext"].as_str() {
            let country = doc["country"].as_str().map(str::to_string);
            let mut out = self.extract_wikitext(item, &title, text, country);
            if let Extraction::Recipe(r) = &mut out {
                r.signals.pageviews = doc["pageviews"].as_u64();
            }
            Ok(out)
        } else if let Some(html) = doc["html"].as_str() {
            let cats: Vec<String> = doc["categories"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| c.as_str().map(str::to_string))
                .collect();
            Ok(self.extract_html(item, &title, html, cats))
        } else {
            bail!("mediawiki raw document without wikitext nor html")
        }
    }
}

impl MediaWiki {
    /// Country of a page from its categories: deepest match in the origin
    /// tree, else the `country_pattern` capture.
    fn country_of(
        &self,
        categories: &[String],
        origins: Option<&HashMap<String, (String, usize)>>,
    ) -> Option<String> {
        if let Some(map) = origins
            && let Some((label, _)) = categories
                .iter()
                .filter_map(|c| map.get(&popote_core::text::normalize(c)))
                .max_by_key(|(_, depth)| *depth)
        {
            return Some(label.clone());
        }
        let re = self.country_pattern.as_ref()?;
        categories.iter().find_map(|c| {
            re.captures(c)
                .and_then(|m| m.get(1))
                .map(|m| m.as_str().trim().to_string())
        })
    }

    /// Walk the origin category tree (3 levels): continent → country → region.
    /// Regions inherit the country label.
    async fn crawl_origins(
        &self,
        http: &HttpCtx,
        root: &str,
    ) -> Result<HashMap<String, (String, usize)>> {
        let label_of = |name: &str| {
            let n = name.split_once(':').map(|x| x.1).unwrap_or(name);
            n.trim_end_matches(" recipes")
                .trim_end_matches(" cuisine")
                .trim()
                .to_string()
        };
        let mut map = HashMap::new();
        let mut frontier: Vec<(String, usize, Option<String>)> = vec![(root.to_string(), 0, None)];
        while let Some((cat, depth, _inherited)) = frontier.pop() {
            if depth >= 3 {
                continue;
            }
            let mut cont: Option<String> = None;
            loop {
                let mut url = url::Url::parse(&self.api)?;
                url.query_pairs_mut()
                    .append_pair("action", "query")
                    .append_pair("format", "json")
                    .append_pair("formatversion", "2")
                    .append_pair("list", "categorymembers")
                    .append_pair("cmtitle", &cat)
                    .append_pair("cmtype", "subcat")
                    .append_pair("cmlimit", "500");
                if let Some(c) = &cont {
                    url.query_pairs_mut().append_pair("cmcontinue", c);
                }
                let v = http.get_json(url.as_str()).await?;
                for m in v["query"]["categorymembers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                {
                    let Some(title) = m["title"].as_str() else {
                        continue;
                    };
                    let name = title.split_once(':').map(|x| x.1).unwrap_or(title);
                    let key = popote_core::text::normalize(name);
                    if map.contains_key(&key) {
                        continue;
                    }
                    // Each category keeps its own label (continent, region or
                    // country); the deepest match wins when a page has several.
                    let label = label_of(title);
                    map.insert(key, (label, depth + 1));
                    let next_inherited: Option<String> = None;
                    frontier.push((title.to_string(), depth + 1, next_inherited));
                }
                match v["continue"]["cmcontinue"].as_str() {
                    Some(c) => cont = Some(c.to_string()),
                    None => break,
                }
            }
        }
        tracing::info!(source = %self.config.name, categories = map.len(), "origin tree loaded");
        Ok(map)
    }

    fn listing_url(&self, batch: usize, cont: Option<&Map<String, Value>>) -> Result<url::Url> {
        let mut url = url::Url::parse(&self.api)?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("action", "query")
                .append_pair("format", "json")
                .append_pair("formatversion", "2")
                .append_pair("maxlag", "5");
            match self.mode {
                Mode::Wikitext => {
                    q.append_pair("generator", "allpages")
                        .append_pair("gapprefix", &self.prefix)
                        .append_pair("gapnamespace", &self.namespace.to_string())
                        .append_pair("gapfilterredir", "nonredirects")
                        .append_pair("gaplimit", &batch.to_string())
                        .append_pair("prop", "revisions|pageviews|categories")
                        .append_pair("cllimit", "max")
                        .append_pair("clshow", "!hidden")
                        .append_pair("pvipdays", "60")
                        .append_pair("rvprop", "content|ids")
                        .append_pair("rvslots", "main");
                }
                Mode::Html => {
                    q.append_pair("list", "allpages")
                        .append_pair("apprefix", &self.prefix)
                        .append_pair("apnamespace", &self.namespace.to_string())
                        .append_pair("apfilterredir", "nonredirects")
                        .append_pair("aplimit", &batch.to_string());
                }
            }
            for (k, v) in cont.into_iter().flatten() {
                if let Some(v) = v.as_str() {
                    q.append_pair(k, v);
                }
            }
        }
        Ok(url)
    }

    fn extract_wikitext(
        &self,
        item: &ItemRef,
        title: &str,
        text: &str,
        country: Option<String>,
    ) -> Extraction {
        if text.trim_start().to_lowercase().starts_with("#redirect") {
            return Extraction::NotARecipe {
                reason: "redirection".into(),
            };
        }
        let templates = wikitext::top_level_templates(text);
        let page = wikitext::parse(text);
        let mut ingredients = Vec::new();
        let mut steps = Vec::new();
        let mut notes = Vec::new();
        // Track the kind of the enclosing section so that sub-headings
        // ("=== Pâte ===" under "== Ingrédients ==") become groups.
        let mut kind: Option<(&str, usize)> = None;
        for section in &page.sections {
            let new_kind = if is_ingredient_heading(&section.heading) {
                Some(("ing", section.level))
            } else if is_steps_heading(&section.heading) {
                Some(("steps", section.level))
            } else {
                match kind {
                    Some((k, lvl)) if section.level > lvl => Some((k, lvl)),
                    _ => None,
                }
            };
            kind = new_kind;
            let group = match kind {
                Some((_, lvl)) if section.level > lvl => Some(section.heading.clone()),
                _ => None,
            };
            for line in &section.lines {
                match (kind.map(|k| k.0), list_item(line)) {
                    (Some("ing"), Some((_, t))) => ingredients.push(ExtractedIngredient {
                        section: group.clone(),
                        raw: t.trim_end_matches([',', ';', '.']).trim().to_string(),
                    }),
                    (Some("steps"), Some((_, t))) => steps.push(ExtractedStep {
                        section: group.clone(),
                        text: t,
                    }),
                    (Some("steps"), None) if line.trim().len() > 20 => steps.push(ExtractedStep {
                        section: group.clone(),
                        text: line.trim().to_string(),
                    }),
                    (None, _) if section.level > 0 && line.trim().len() > 20 => {
                        notes.push(format!("{} : {}", section.heading, squash(line)))
                    }
                    _ => {}
                }
            }
        }
        // Recipes stored in template parameters (es: {{Datos de receta|ingredientes=…}}).
        if ingredients.is_empty()
            && let Some(v) = wikitext::param(&templates, wikitext::TEMPLATE_INGREDIENT_KEYS)
        {
            ingredients = template_list(v)
                .into_iter()
                .map(|raw| ExtractedIngredient { section: None, raw })
                .collect();
        }
        if steps.is_empty()
            && let Some(v) = wikitext::param(&templates, wikitext::TEMPLATE_STEP_KEYS)
        {
            steps = template_list(v)
                .into_iter()
                .map(|text| ExtractedStep {
                    section: None,
                    text,
                })
                .collect();
        }
        let plain = |keys: &[&str]| {
            wikitext::param(&templates, keys)
                .map(|v| squash(&template_list(v).join(" ")))
                .filter(|v| !v.is_empty())
        };
        let servings = plain(wikitext::SERVINGS_KEYS);
        let time = plain(wikitext::TIME_KEYS);
        let difficulty = plain(wikitext::DIFFICULTY_KEYS);

        let mut raw_text = None;
        if ingredients.is_empty() || steps.is_empty() {
            // Unusual layout ("Ingredientes e Preparo" in one section…): hand
            // the cleaned text to the LLM, which decides if it is a recipe.
            let full: Vec<String> = page
                .sections
                .iter()
                .flat_map(|s| {
                    let head = (!s.heading.is_empty()).then(|| format!("## {}", s.heading));
                    head.into_iter().chain(s.lines.iter().map(|l| squash(l)))
                })
                .filter(|l| !l.is_empty())
                .collect();
            let full = full.join("\n");
            let has_quantities = full.chars().filter(|c| c.is_ascii_digit()).count() >= 3;
            if !self.raw_fallback || full.chars().count() < 300 || !has_quantities {
                return Extraction::NotARecipe {
                    reason: format!(
                        "pas de recette structurée ({} ingrédients, {} étapes)",
                        ingredients.len(),
                        steps.len()
                    ),
                };
            }
            raw_text = Some(truncate(&full, 8000));
        }
        Extraction::Recipe(ExtractedRecipe {
            provenance: Some(self.config.provenance(item, None)),
            lang: self.config.lang.clone(),
            title: title.to_string(),
            servings,
            total_min: time.as_deref().and_then(fr_duration_minutes),
            difficulty,
            tags: tags_from_categories(&page.categories),
            country,
            ingredients,
            steps,
            raw_text,
            notes: (!notes.is_empty()).then(|| truncate(&notes.join("\n"), 1500)),
            ..Default::default()
        })
    }

    fn extract_html(
        &self,
        item: &ItemRef,
        title: &str,
        html: &str,
        cats: Vec<String>,
    ) -> Extraction {
        let doc = Html::parse_fragment(html);
        let sel = Selector::parse("p, li, dd, h2, h3, h4").expect("static selector");
        let skip = Selector::parse(
            ".ws-noexport, .noprint, .mw-editsection, .reference, .ws-header, #headertemplate, .headertemplate, table",
        )
        .expect("static selector");
        let skipped: std::collections::HashSet<_> = doc
            .select(&skip)
            .flat_map(|e| e.descendants().map(|d| d.id()))
            .collect();
        let mut lines = Vec::new();
        for el in doc.select(&sel) {
            if skipped.contains(&el.id()) {
                continue;
            }
            let t = squash(&el.text().collect::<String>());
            if !t.is_empty() {
                lines.push(t);
            }
        }
        let text = lines.join("\n");
        if text.chars().count() < 60 {
            return Extraction::NotARecipe {
                reason: "page trop courte".into(),
            };
        }
        // "Agneau — Irish Stew" → category "Agneau", title "Irish Stew".
        let (category, short) = match title.split_once(" — ") {
            Some((c, t)) => (Some(c.trim().to_string()), t.trim().to_string()),
            None => (None, title.to_string()),
        };
        Extraction::Recipe(ExtractedRecipe {
            provenance: Some(self.config.provenance(item, None)),
            lang: self.config.lang.clone(),
            title: short,
            category,
            tags: tags_from_categories(&cats),
            raw_text: Some(truncate(&text, 8000)),
            ..Default::default()
        })
    }
}

/// Text items of a wikitext fragment (template parameter value).
fn template_list(value: &str) -> Vec<String> {
    let page = wikitext::parse(value);
    let lines: Vec<String> = page
        .sections
        .iter()
        .flat_map(|s| s.lines.iter())
        .cloned()
        .collect();
    let items: Vec<String> = lines
        .iter()
        .filter_map(|l| list_item(l))
        .map(|x| x.1)
        .collect();
    if items.is_empty() {
        lines
            .iter()
            .map(|l| squash(l))
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        items
    }
}

fn tags_from_categories(cats: &[String]) -> Vec<String> {
    cats.iter()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| !c.is_empty() && c.len() < 50)
        .take(8)
        .collect()
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}
