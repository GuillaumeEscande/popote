use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use popote_llm::LlmConfig;
use popote_sources::SourceConfig;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub paths: Paths,
    pub llm: LlmSection,
    #[serde(default)]
    pub translation: Translation,
    pub collect: Collect,
    #[serde(default)]
    pub publish: Publish,
    #[serde(default)]
    pub select: Select,
    #[serde(default)]
    pub substitutes: Substitutes,
    #[serde(default)]
    pub sources: Vec<toml::Value>,
}

/// Phase 8: ingredient alternatives (decisions D12–D15).
#[derive(Debug, Deserialize)]
pub struct Substitutes {
    /// The dice proposes adaptations (D15).
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Minimum confidence of an adaptation used by the dice.
    #[serde(default = "min_confidence")]
    pub min_confidence: f64,
    /// At most this many adaptations per recipe in the dice.
    #[serde(default = "two")]
    pub max_per_recipe: usize,
    /// Versioned rule files (`*.toml`), loaded by `popote substitutes load`.
    #[serde(default = "rules_dir")]
    pub rules_dir: PathBuf,
}

impl Default for Substitutes {
    fn default() -> Self {
        Self {
            enabled: true,
            min_confidence: min_confidence(),
            max_per_recipe: 2,
            rules_dir: rules_dir(),
        }
    }
}

fn yes() -> bool {
    true
}
fn min_confidence() -> f64 {
    0.6
}
fn rules_dir() -> PathBuf {
    "data/substitutions".into()
}

#[derive(Debug, Deserialize)]
pub struct Paths {
    pub pipeline_db: PathBuf,
    pub blobs: PathBuf,
    pub catalog: PathBuf,
    pub prompts: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct LlmSection {
    #[serde(flatten)]
    pub client: LlmConfig,
    #[serde(default = "two")]
    pub parallel: usize,
    #[serde(default = "three")]
    pub max_attempts: u32,
    #[serde(default = "v1")]
    pub structure_prompt: String,
    #[serde(default = "v1")]
    pub translate_prompt: String,
    #[serde(default = "v1")]
    pub annotate_prompt: String,
}

#[derive(Debug, Deserialize)]
pub struct Translation {
    pub provider: String,
}

impl Default for Translation {
    fn default() -> Self {
        Self {
            provider: "none".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Collect {
    pub user_agent: String,
    #[serde(default = "one")]
    pub requests_per_second: f64,
    #[serde(default = "sixty")]
    pub timeout_secs: u64,
}

#[derive(Debug, Deserialize)]
pub struct Publish {
    #[serde(default = "min_quality")]
    pub min_quality: f64,
    #[serde(default)]
    pub pantry_file: Option<PathBuf>,
}

impl Default for Publish {
    fn default() -> Self {
        Self {
            min_quality: min_quality(),
            pantry_file: None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Select {
    #[serde(default = "two_thousand")]
    pub max_recipes_per_source: usize,
    /// "country" (one quota per country for multi-country sources) or "none".
    #[serde(default = "country")]
    pub split_by: String,
}

impl Default for Select {
    fn default() -> Self {
        Self {
            max_recipes_per_source: two_thousand(),
            split_by: country(),
        }
    }
}

fn two_thousand() -> usize {
    2000
}
fn country() -> String {
    "country".into()
}
fn two() -> usize {
    2
}
fn three() -> u32 {
    3
}
fn one() -> f64 {
    1.0
}
fn sixty() -> u64 {
    60
}
fn min_quality() -> f64 {
    0.4
}
fn v1() -> String {
    "v1".into()
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "cannot read {} (copy popote.example.toml to popote.toml)",
                path.display()
            )
        })?;
        let mut cfg: Config =
            toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        // Relative paths are relative to the config file.
        let base = path.parent().unwrap_or(Path::new("."));
        for p in [
            &mut cfg.paths.pipeline_db,
            &mut cfg.paths.blobs,
            &mut cfg.paths.catalog,
            &mut cfg.paths.prompts,
            &mut cfg.substitutes.rules_dir,
        ] {
            if p.is_relative() {
                *p = base.join(&*p);
            }
        }
        if let Some(p) = cfg.publish.pantry_file.as_mut()
            && p.is_relative()
        {
            *p = base.join(&*p);
        }
        if !cfg.collect.user_agent.contains("http") && !cfg.collect.user_agent.contains('@') {
            bail!("[collect] user_agent must contain a contact URL or email (Wikimedia policy)");
        }
        Ok(cfg)
    }

    pub fn source_configs(&self) -> Result<Vec<SourceConfig>> {
        self.sources
            .iter()
            .map(|v| {
                let json = serde_json::to_value(v)?;
                Ok(serde_json::from_value(json)?)
            })
            .collect()
    }

    pub fn pantry(&self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Pantry {
            pantry: Vec<String>,
        }
        match &self.publish.pantry_file {
            Some(p) => {
                let text =
                    std::fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?;
                Ok(toml::from_str::<Pantry>(&text)?.pantry)
            }
            None => Ok(vec![]),
        }
    }
}
