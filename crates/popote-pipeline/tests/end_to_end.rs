//! End-to-end test of the pipeline with an in-memory source and a fake LLM:
//! selection quota with replacement, idempotence, and re-runs after a
//! version change.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use popote_catalog::Catalog;
use popote_core::{ExtractedIngredient, ExtractedRecipe, ExtractedStep, Extraction, RawDocument};
use popote_llm::{JsonResponse, LlmClient, Message};
use popote_pipeline::{Context, RunOptions, Settings, Translator, discover, run_pipeline};
use popote_sources::{
    DiscoverPage, Discovered, HttpConfig, HttpCtx, ItemRef, Source, SourceConfig,
};
use popote_store::{PipelineStore, SqliteStore};
use serde_json::{Value, json};

/// Three recipes; "Omelette bis" duplicates "Omelette".
struct MemorySource {
    config: SourceConfig,
}

const RECIPES: &[(&str, &str, &[&str])] = &[
    ("a", "Omelette", &["3 oeufs", "1 pincée de sel"]),
    ("b", "Omelette", &["3 oeufs", "sel"]),
    ("c", "Poireaux vinaigrette", &["4 poireaux", "vinaigre"]),
];

#[async_trait]
impl Source for MemorySource {
    fn config(&self) -> &SourceConfig {
        &self.config
    }

    async fn discover(&self, _: &HttpCtx, _: Option<&str>, _: usize) -> Result<DiscoverPage> {
        let items = RECIPES
            .iter()
            .map(|(id, title, ings)| Discovered {
                external_id: id.to_string(),
                url: None,
                prefetched: Some(RawDocument {
                    content_type: "application/json".into(),
                    url: None,
                    body: json!({"title": title, "ingredients": ings}).to_string(),
                }),
            })
            .collect();
        Ok(DiscoverPage {
            items,
            next_cursor: None,
            exhausted: true,
        })
    }

    async fn fetch(&self, _: &HttpCtx, _: &ItemRef) -> Result<RawDocument> {
        anyhow::bail!("prefetched")
    }

    fn extract(&self, item: &ItemRef, raw: &RawDocument) -> Result<Extraction> {
        let v: Value = serde_json::from_str(&raw.body)?;
        Ok(Extraction::Recipe(ExtractedRecipe {
            provenance: Some(self.config.provenance(item, None)),
            lang: "fr".into(),
            title: v["title"].as_str().unwrap().into(),
            ingredients: v["ingredients"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| ExtractedIngredient {
                    section: None,
                    raw: i.as_str().unwrap().into(),
                })
                .collect(),
            steps: vec![ExtractedStep {
                section: None,
                text: "Cuisiner.".into(),
            }],
            // Item "a" is the best ranked, then "b", then "c".
            signals: popote_core::RankSignals {
                pageviews: Some(match item.external_id.as_str() {
                    "a" => 300,
                    "b" => 200,
                    _ => 100,
                }),
                ..Default::default()
            },
            ..Default::default()
        }))
    }
}

/// Fake LLM: builds a valid structured recipe from the title it receives,
/// or annotates it (roles, techniques) when called by `annotate`.
struct FakeLlm {
    calls: Arc<AtomicUsize>,
    annotations: Arc<AtomicUsize>,
}

#[async_trait]
impl LlmClient for FakeLlm {
    fn model(&self) -> &str {
        "fake"
    }

    async fn complete_json(&self, messages: &[Message], _: &Value) -> Result<JsonResponse> {
        if messages[0].content.starts_with("ANNOTATE") {
            self.annotations.fetch_add(1, Ordering::SeqCst);
            let value = json!({
                "techniques": ["sans cuisson"],
                "roles": {"i1": "principal", "{i2}": "assaisonnement"}
            });
            return Ok(JsonResponse {
                raw: value.to_string(),
                value,
                prompt_tokens: 5,
                completion_tokens: 5,
                duration: Duration::from_millis(1),
            });
        }
        self.calls.fetch_add(1, Ordering::SeqCst);
        let input: Value = serde_json::from_str(&messages[1].content)?;
        let title = input["titre"].as_str().unwrap_or_default();
        let (main, canon) = if title.starts_with("Poireaux") {
            ("poireaux", "poireau")
        } else {
            ("œufs", "oeuf")
        };
        // Prompt of the last scenario: rejects item "a", not its duplicate "b".
        let accepted = !(messages[0].content.contains("sans pincée")
            && messages[1].content.contains("pincée"));
        let value = json!({
            "est_une_recette": accepted,
            "titre": title,
            "portions": 2,
            "difficulte": "facile",
            "type_plat": "plat",
            "tags": [],
            "ingredients": [
                {"id": "i1", "canonique": canon, "texte": main, "quantite": 3},
                {"id": "i2", "canonique": "sel", "texte": "sel"}
            ],
            "etapes": [{"texte": "Cuire {i1} avec {i2}."}]
        });
        Ok(JsonResponse {
            raw: value.to_string(),
            value,
            prompt_tokens: 10,
            completion_tokens: 10,
            duration: Duration::from_millis(1),
        })
    }
}

fn context(dir: &PathBuf, calls: Arc<AtomicUsize>, prompt: &str, max: usize) -> Arc<Context> {
    context_with(dir, calls, Arc::new(AtomicUsize::new(0)), prompt, max)
}

fn context_with(
    dir: &PathBuf,
    calls: Arc<AtomicUsize>,
    annotations: Arc<AtomicUsize>,
    prompt: &str,
    max: usize,
) -> Arc<Context> {
    std::fs::create_dir_all(dir.join("prompts")).unwrap();
    std::fs::write(dir.join("prompts/structure.v1.md"), prompt).unwrap();
    std::fs::write(dir.join("prompts/translate.v1.md"), "traduire").unwrap();
    std::fs::write(dir.join("prompts/annotate.v1.md"), "ANNOTATE roles").unwrap();
    let config: SourceConfig = serde_json::from_value(json!({
        "name": "memory", "adapter": "memory", "lang": "fr", "license": "CC0"
    }))
    .unwrap();
    let store: Arc<dyn PipelineStore> =
        Arc::new(SqliteStore::open(dir.join("pipeline.db"), dir.join("blobs")).unwrap());
    store
        .upsert_source("memory", "memory", "{}", "fr", "CC0")
        .unwrap();
    let catalog = Arc::new(Catalog::open(dir.join("popote.db")).unwrap());
    catalog.seed_pantry(&["sel".into()]).unwrap();
    let mut sources: HashMap<String, Arc<dyn Source>> = HashMap::new();
    sources.insert("memory".into(), Arc::new(MemorySource { config }));
    Arc::new(Context {
        store,
        catalog,
        http: Arc::new(
            HttpCtx::new(HttpConfig {
                user_agent: "test".into(),
                min_interval: Duration::from_millis(1),
                timeout: Duration::from_secs(1),
                max_retries: 0,
            })
            .unwrap(),
        ),
        llm: Some(Arc::new(FakeLlm { calls, annotations })),
        sources,
        settings: Settings {
            prompts_dir: dir.join("prompts"),
            structure_prompt: "v1".into(),
            translate_prompt: "v1".into(),
            annotate_prompt: "v1".into(),
            translator: Translator::None,
            llm_parallel: 2,
            llm_max_attempts: 2,
            min_quality: 0.0,
            select_max_per_source: max,
            select_split_by_country: true,
        },
    })
}

#[tokio::test]
async fn pipeline_selects_replaces_and_is_idempotent() {
    let dir = std::env::temp_dir().join(format!("popote-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let calls = Arc::new(AtomicUsize::new(0));
    let opts = RunOptions { limit: None };

    // Quota of 2: "a" and "b" are selected first; "b" is a duplicate of "a"
    // and gets rejected at publish, so "c" takes its slot.
    let annotations = Arc::new(AtomicUsize::new(0));
    let ctx = context_with(&dir, calls.clone(), annotations.clone(), "prompt v1", 2);
    discover(&ctx, "memory", 10).await.unwrap();
    let report = run_pipeline(ctx.clone(), &opts).await.unwrap();
    let stats = ctx.catalog.stats().unwrap();
    assert_eq!(stats.recipes, 2, "{report:?}");
    assert_eq!(
        report["publish"].rejected, 1,
        "duplicate rejected: {report:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    // `annotate`: one short call per structured recipe; roles and
    // techniques reach the catalog.
    assert_eq!(annotations.load(Ordering::SeqCst), 3);
    let r = ctx
        .catalog
        .recipe("poireaux-vinaigrette")
        .unwrap()
        .expect("published");
    assert_eq!(r.techniques, vec!["sans_cuisson".to_string()]);
    let leek = r.ingredients.iter().find(|i| i.id == "poireau").unwrap();
    assert_eq!(leek.role.as_deref(), Some("principal"));
    assert_eq!(leek.cook_names, vec!["poireaux".to_string()]);
    let salt = r.ingredients.iter().find(|i| i.id == "sel").unwrap();
    assert_eq!(salt.role.as_deref(), Some("assaisonnement"));

    // Second run: nothing to do, no LLM call.
    let report = run_pipeline(ctx.clone(), &opts).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3, "{report:?}");

    // Explicit `requeue --rejected` bypasses idempotence: the duplicate is
    // really re-evaluated (and rejected again).
    let publish = ctx.stage("publish").unwrap().version();
    let n = ctx
        .store
        .requeue_outdated("publish", Some("resolve"), &publish, &["rejected"], None)
        .unwrap();
    assert_eq!(n, 1);
    let report = run_pipeline(ctx.clone(), &opts).await.unwrap();
    assert_eq!(report["publish"].rejected, 1, "{report:?}");
    assert_eq!(report["publish"].skipped, 0, "{report:?}");

    // New prompt → new structure version → requeue re-runs only that stage
    // and what depends on it.
    let ctx = context(&dir, calls.clone(), "prompt v1, amélioré", 2);
    let version = ctx.stage("structure").unwrap().version();
    let n = ctx
        .store
        .requeue_outdated("structure", Some("translate"), &version, &[], None)
        .unwrap();
    assert_eq!(n, 3, "the three selected items are outdated");
    run_pipeline(ctx.clone(), &opts).await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 6);
    assert_eq!(ctx.catalog.stats().unwrap().recipes, 2);

    // A prompt that now rejects the published "a": its recipe leaves the
    // catalog and its duplicate "b" takes over.
    let key = |id: &str| ctx.catalog.recipe(&format!("memory:{id}")).unwrap();
    assert!(key("a").is_some() && key("b").is_none());
    let ctx = context(&dir, calls.clone(), "prompt sans pincée", 2);
    let version = ctx.stage("structure").unwrap().version();
    ctx.store
        .requeue_outdated("structure", Some("translate"), &version, &[], None)
        .unwrap();
    run_pipeline(ctx.clone(), &opts).await.unwrap();
    let key = |id: &str| ctx.catalog.recipe(&format!("memory:{id}")).unwrap();
    assert!(key("a").is_none(), "rejected recipe withdrawn");
    assert!(key("b").is_some(), "former duplicate published");
    assert_eq!(ctx.catalog.stats().unwrap().recipes, 2);

    // Re-queuing any later stage must not resurrect "a" from its old output.
    let a = ctx.store.find_item("memory", "a").unwrap().unwrap();
    for stage in ["annotate", "resolve", "publish"] {
        ctx.store.enqueue_forced(stage, &[a.id]).unwrap();
        run_pipeline(ctx.clone(), &opts).await.unwrap();
        assert!(
            ctx.catalog.recipe("memory:a").unwrap().is_none(),
            "resurrected by `{stage}`"
        );
    }

    let _ = std::fs::remove_dir_all(dir);
}
