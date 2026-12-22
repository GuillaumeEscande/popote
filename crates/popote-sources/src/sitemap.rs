//! Sitemap adapter: discovers pages from an XML sitemap and extracts
//! `schema.org/Recipe` data. With `wayback = true`, both the sitemap and the
//! pages are read from the Internet Archive (for sites that went offline,
//! like cuisine-libre.org).
//!
//! Options:
//! * `sitemap` (required): sitemap URL.
//! * `wayback` (bool), `wayback_timestamp` (default "2026"): closest snapshot.
//! * `wayback_variants`: URL suffixes tried when a page was never archived
//!   as-is (e.g. `["?lang=fr"]`).
//! * `include` / `exclude`: regexes on the page URL.
//! * `entry_must_contain`: keep only `<url>` entries containing this text
//!   (e.g. `xhtml:link`, which cuisine-libre only emits for recipes).
//! * `license_selector` + `license_map`: per-page licence detection
//!   (e.g. cuisine-libre shows a licence icon in `footer#license`).
//! * `attribution_selector`: text appended to the attribution.

use anyhow::{Result, bail};
use async_trait::async_trait;
use popote_core::{Extraction, RawDocument};
use regex::Regex;
use scraper::{Html, Selector};
use tokio::sync::OnceCell;

use crate::util::squash;
use crate::{DiscoverPage, Discovered, HttpCtx, ItemRef, Source, SourceConfig, schema_org};

pub struct Sitemap {
    config: SourceConfig,
    sitemap: String,
    wayback: bool,
    timestamp: String,
    include: Option<Regex>,
    exclude: Option<Regex>,
    entry_must_contain: Option<String>,
    variants: Vec<String>,
    license_selector: Option<String>,
    license_map: Vec<(String, String)>,
    attribution_selector: Option<String>,
    urls: OnceCell<Vec<String>>,
}

impl Sitemap {
    pub fn new(config: SourceConfig) -> Result<Self> {
        let sitemap = config.req_str("sitemap")?;
        let wayback = config
            .options
            .get("wayback")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let timestamp = config
            .opt_str("wayback_timestamp")
            .unwrap_or_else(|| "2026".into());
        let include = config
            .opt_str("include")
            .map(|r| Regex::new(&r))
            .transpose()?;
        let exclude = config
            .opt_str("exclude")
            .map(|r| Regex::new(&r))
            .transpose()?;
        let license_map = config
            .options
            .get("license_map")
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_str().map(|v| (k.to_lowercase(), v.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            license_selector: config.opt_str("license_selector"),
            entry_must_contain: config.opt_str("entry_must_contain"),
            variants: config.opt_list("wayback_variants"),
            attribution_selector: config.opt_str("attribution_selector"),
            config,
            sitemap,
            wayback,
            timestamp,
            include,
            exclude,
            license_map,
            urls: OnceCell::new(),
        })
    }

    fn via_archive(&self, url: &str) -> String {
        if self.wayback {
            format!("https://web.archive.org/web/{}id_/{url}", self.timestamp)
        } else {
            url.to_string()
        }
    }

    fn keep(&self, url: &str) -> bool {
        self.include.as_ref().is_none_or(|r| r.is_match(url))
            && !self.exclude.as_ref().is_some_and(|r| r.is_match(url))
    }

    /// Licence shown on the page, mapped through `license_map` (keys are
    /// substrings of the element's `src`, `href`, `alt`, `title` or text).
    fn page_license(&self, doc: &Html) -> Option<String> {
        let sel = Selector::parse(self.license_selector.as_deref()?).ok()?;
        for el in doc.select(&sel) {
            let v = el.value();
            let hay = [
                v.attr("src"),
                v.attr("href"),
                v.attr("alt"),
                v.attr("title"),
            ]
            .into_iter()
            .flatten()
            .map(str::to_string)
            .chain(std::iter::once(el.text().collect::<String>()))
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
            if let Some((_, lic)) = self
                .license_map
                .iter()
                .find(|(k, _)| hay.contains(k.as_str()))
            {
                return Some(lic.clone());
            }
        }
        None
    }
}

#[async_trait]
impl Source for Sitemap {
    fn config(&self) -> &SourceConfig {
        &self.config
    }

    async fn discover(
        &self,
        http: &HttpCtx,
        cursor: Option<&str>,
        budget: usize,
    ) -> Result<DiscoverPage> {
        let urls = self
            .urls
            .get_or_try_init(|| async {
                let xml = http.get_text(&self.via_archive(&self.sitemap)).await?;
                let entry_re = Regex::new(r"(?s)<url>(.*?)</url>")?;
                let loc_re = Regex::new(r"<loc>\s*([^<\s]+)\s*</loc>")?;
                let mut seen = std::collections::BTreeSet::new();
                let urls: Vec<String> = entry_re
                    .captures_iter(&xml)
                    .map(|c| c[1].to_string())
                    .filter(|entry| {
                        self.entry_must_contain
                            .as_deref()
                            .is_none_or(|needle| entry.contains(needle))
                    })
                    .filter_map(|entry| loc_re.captures(&entry).map(|c| c[1].replace("&amp;", "&")))
                    .filter(|u| self.keep(u))
                    .filter(|u| seen.insert(u.clone()))
                    .collect();
                if urls.is_empty() {
                    bail!("sitemap {} has no usable <loc>", self.sitemap);
                }
                Ok::<_, anyhow::Error>(urls)
            })
            .await?;
        let start: usize = cursor.and_then(|c| c.parse().ok()).unwrap_or(0);
        let end = (start + budget).min(urls.len());
        let items = urls[start..end]
            .iter()
            .map(|u| Discovered {
                external_id: external_id(u),
                url: Some(u.clone()),
                prefetched: None,
            })
            .collect();
        Ok(DiscoverPage {
            items,
            next_cursor: Some(end.to_string()),
            exhausted: end >= urls.len(),
        })
    }

    async fn fetch(&self, http: &HttpCtx, item: &ItemRef) -> Result<RawDocument> {
        let Some(url) = &item.url else {
            bail!("sitemap item without url")
        };
        let mut candidates = vec![url.clone()];
        if self.wayback {
            candidates.extend(self.variants.iter().map(|v| format!("{url}{v}")));
        }
        let mut last_err = None;
        for candidate in candidates {
            let fetched_from = self.via_archive(&candidate);
            match http.get_text(&fetched_from).await {
                Ok(body) => {
                    if self.wayback
                        && body.contains("Internet Archive services are temporarily offline")
                    {
                        bail!("Internet Archive temporarily offline");
                    }
                    return Ok(RawDocument {
                        content_type: "text/html".into(),
                        url: Some(fetched_from),
                        body,
                    });
                }
                Err(e) if format!("{e:#}").contains("HTTP 404") => last_err = Some(e),
                Err(e) => return Err(e),
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no candidate URL")))
    }

    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction> {
        let doc = Html::parse_document(&raw.body);
        let Some(schema) = schema_org::parse(&doc) else {
            return Ok(Extraction::NotARecipe {
                reason: "pas de schema.org/Recipe".into(),
            });
        };
        if schema.ingredients.is_empty() || schema.steps.is_empty() {
            return Ok(Extraction::NotARecipe {
                reason: format!(
                    "schema.org incomplet ({} ingrédients, {} étapes)",
                    schema.ingredients.len(),
                    schema.steps.len()
                ),
            });
        }
        let author = schema.author.clone().filter(|a| !a.contains('.'));
        let mut recipe = schema.into_extracted(&item.external_id, &self.config.lang);
        let mut prov = self.config.provenance(item, author);
        // Archived pages: cite the archive URL actually read.
        prov.url = raw.url.clone().or(prov.url);
        if let Some(lic) = self.page_license(&doc) {
            prov.license = lic;
        }
        if let Some(sel) = self
            .attribution_selector
            .as_deref()
            .and_then(|s| Selector::parse(s).ok())
            && let Some(credit) = doc
                .select(&sel)
                .next()
                .map(|e| squash(&e.text().collect::<String>()))
                .filter(|s| !s.is_empty())
        {
            let base = prov.attribution.take().unwrap_or_default();
            prov.attribution = Some(
                squash(&format!("{base} — {credit}"))
                    .trim_start_matches("— ")
                    .to_string(),
            );
        }
        recipe.provenance = Some(prov);
        Ok(Extraction::Recipe(recipe))
    }
}

/// Stable id from a URL: path without leading slash, query stripped.
fn external_id(url: &str) -> String {
    let no_scheme = url.split_once("://").map(|x| x.1).unwrap_or(url);
    let path = no_scheme.split_once('/').map(|x| x.1).unwrap_or("");
    let path = path
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_matches('/');
    if path.is_empty() {
        no_scheme.to_string()
    } else {
        path.to_string()
    }
}
