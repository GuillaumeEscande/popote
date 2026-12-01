//! The per-item stages. Each one is a thin adapter between two contracts.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use async_trait::async_trait;
use popote_catalog::{PublishIngredient, PublishInput};
use popote_core::{
    AnnotatedArtifact, Annotation, CONTRACT_VERSION, ExtractedRecipe, Extraction, LlmTrace,
    PublishReceipt, RawDocument, RenderedRecipe, ResolvedIngredient, ResolvedRecipe, Role,
    StructuredArtifact, StructuredRecipe, TARGET_LANG, Technique, cook,
};
use popote_llm::{Message, truncate};
use popote_store::ItemRow;
use serde_json::{Value, json};

use crate::{Context, Outcome, Stage, Translator};

pub fn all(ctx: &Context) -> Result<Vec<Arc<dyn Stage>>> {
    let structure = Structure::new(ctx)?;
    let translate = Translate::new(ctx)?;
    let annotate = Annotate::new(ctx);
    Ok(vec![
        Arc::new(Fetch),
        Arc::new(Extract),
        Arc::new(translate),
        Arc::new(structure),
        Arc::new(annotate),
        Arc::new(Render),
        Arc::new(Resolve),
        Arc::new(Publish),
    ])
}

/// Short content hash: any prompt edit yields a new stage version.
fn fingerprint(text: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(text.as_bytes()))[..8].to_string()
}

fn ok_json<T: serde::Serialize>(v: &T) -> Result<Outcome> {
    Ok(Outcome::Ok(serde_json::to_vec(v)?))
}

fn read<T: serde::de::DeserializeOwned>(input: &[u8], what: &str) -> Result<T> {
    serde_json::from_slice(input).with_context(|| format!("invalid {what} contract"))
}

// ------------------------------------------------------------------ fetch

struct Fetch;

#[async_trait]
impl Stage for Fetch {
    fn name(&self) -> &'static str {
        "fetch"
    }
    fn version(&self) -> String {
        "fetch@1".into()
    }
    fn concurrency(&self) -> usize {
        // Per-host throttling lives in HttpCtx; parallelism helps across hosts.
        4
    }
    async fn run(&self, ctx: &Context, item: &ItemRow, _input: &[u8]) -> Result<Outcome> {
        let source = ctx.source(&item.source_name)?;
        match source.fetch(&ctx.http, &Context::item_ref(item)).await {
            Ok(raw) => ok_json(&raw),
            // Gone for good: no point retrying.
            Err(e) if is_gone(&e) => Ok(Outcome::Reject(format!("{e:#}"))),
            Err(e) => Err(e),
        }
    }
}

fn is_gone(e: &anyhow::Error) -> bool {
    let msg = format!("{e:#}");
    msg.contains("HTTP 404") || msg.contains("HTTP 410")
}

// ------------------------------------------------------------------ extract

struct Extract;

#[async_trait]
impl Stage for Extract {
    fn name(&self) -> &'static str {
        "extract"
    }
    fn version(&self) -> String {
        format!("extract@1.c{CONTRACT_VERSION}")
    }
    fn concurrency(&self) -> usize {
        8
    }
    fn max_attempts(&self) -> u32 {
        1 // deterministic: retrying cannot help
    }
    async fn run(&self, ctx: &Context, item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        let raw: RawDocument = read(input, "RawDocument")?;
        let source = ctx.source(&item.source_name)?;
        match source.extract(&Context::item_ref(item), &raw)? {
            Extraction::Recipe(r) => ok_json(&r),
            Extraction::NotARecipe { reason } => Ok(Outcome::Reject(reason)),
        }
    }
}

// ------------------------------------------------------------------ translate

struct Translate {
    prompt: String,
    prompt_version: String,
    model: String,
}

impl Translate {
    fn new(ctx: &Context) -> Result<Self> {
        let s = &ctx.settings;
        let path = s
            .prompts_dir
            .join(format!("translate.{}.md", s.translate_prompt));
        let prompt = std::fs::read_to_string(&path).unwrap_or_default();
        Ok(Self {
            prompt_version: format!("{}-{}", s.translate_prompt, fingerprint(&prompt)),
            prompt,
            model: ctx
                .llm
                .as_ref()
                .map(|l| l.model().to_string())
                .unwrap_or_default(),
        })
    }
}

#[async_trait]
impl Stage for Translate {
    fn name(&self) -> &'static str {
        "translate"
    }
    fn version(&self) -> String {
        format!("translate@1:{}:{}", self.prompt_version, self.model)
    }
    fn concurrency(&self) -> usize {
        2
    }
    async fn run(&self, ctx: &Context, _item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        let recipe: ExtractedRecipe = read(input, "ExtractedRecipe")?;
        if recipe.lang == TARGET_LANG || ctx.settings.translator == Translator::Structure {
            // Pass-through: no copy, the same bytes are stored (deduplicated).
            return Ok(Outcome::Ok(input.to_vec()));
        }
        match ctx.settings.translator {
            Translator::Structure => unreachable!("handled above"),
            Translator::None => Ok(Outcome::Reject(format!(
                "langue `{}` et traduction désactivée",
                recipe.lang
            ))),
            Translator::Llm => {
                if self.prompt.is_empty() {
                    bail!(
                        "missing prompt translate.{}.md",
                        ctx.settings.translate_prompt
                    );
                }
                let llm = ctx.llm()?;
                let payload = translatable(&recipe);
                let resp = llm
                    .complete_json(
                        &[
                            Message::system(&self.prompt),
                            Message::user(payload.to_string()),
                        ],
                        &json!({"type": "object"}),
                    )
                    .await?;
                ok_json(&apply_translation(recipe, &resp.value)?)
            }
        }
    }
}

fn translatable(r: &ExtractedRecipe) -> Value {
    json!({
        "title": r.title,
        "description": r.description,
        "servings": r.servings,
        "ingredients": r.ingredients.iter().map(|i| &i.raw).collect::<Vec<_>>(),
        "steps": r.steps.iter().map(|s| &s.text).collect::<Vec<_>>(),
        "raw_text": r.raw_text,
        "notes": r.notes,
    })
}

fn apply_translation(mut r: ExtractedRecipe, v: &Value) -> Result<ExtractedRecipe> {
    let s = |k: &str| v[k].as_str().map(str::to_string);
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let ings = list("ingredients");
    let steps = list("steps");
    if ings.len() != r.ingredients.len() || steps.len() != r.steps.len() {
        bail!("translation changed the number of ingredients or steps");
    }
    r.title = s("title").unwrap_or(r.title);
    r.description = s("description").or(r.description);
    r.raw_text = s("raw_text").or(r.raw_text);
    r.notes = s("notes").or(r.notes);
    for (i, t) in r.ingredients.iter_mut().zip(ings) {
        i.raw = t;
    }
    for (st, t) in r.steps.iter_mut().zip(steps) {
        st.text = t;
    }
    r.lang = TARGET_LANG.into();
    Ok(r)
}

// ------------------------------------------------------------------ structure

struct Structure {
    prompt: String,
    prompt_version: String,
    model: String,
    parallel: usize,
    max_attempts: u32,
}

impl Structure {
    fn new(ctx: &Context) -> Result<Self> {
        let s = &ctx.settings;
        let path = s
            .prompts_dir
            .join(format!("structure.{}.md", s.structure_prompt));
        let template = std::fs::read_to_string(&path).unwrap_or_default();
        let schema = serde_json::to_string_pretty(&schemars::schema_for!(StructuredRecipe))?;
        let prompt = template.replace("{{schema}}", &schema);
        Ok(Self {
            prompt_version: format!("{}-{}", s.structure_prompt, fingerprint(&prompt)),
            prompt,
            model: ctx
                .llm
                .as_ref()
                .map(|l| l.model().to_string())
                .unwrap_or_default(),
            parallel: s.llm_parallel,
            max_attempts: s.llm_max_attempts,
        })
    }
}

/// Compact view of the extracted recipe sent to the LLM.
fn llm_input(r: &ExtractedRecipe) -> Value {
    let mut v = json!({ "langue_source": r.lang, "titre": r.title });
    let mut put = |k: &str, val: Value| {
        if !val.is_null() && val != json!([]) && val != json!("") {
            v[k] = val;
        }
    };
    put("description", json!(r.description));
    put("portions", json!(r.servings));
    put("temps_preparation_min", json!(r.prep_min));
    put("temps_cuisson_min", json!(r.cook_min));
    put("temps_total_min", json!(r.total_min));
    put("difficulte", json!(r.difficulty));
    put("categorie", json!(r.category));
    put("tags", json!(r.tags));
    let ings: Vec<String> = r
        .ingredients
        .iter()
        .map(|i| match &i.section {
            Some(s) => format!("[{s}] {}", i.raw),
            None => i.raw.clone(),
        })
        .collect();
    put("ingredients", json!(ings));
    let steps: Vec<String> = r
        .steps
        .iter()
        .map(|s| match &s.section {
            Some(sec) => format!("[{sec}] {}", s.text),
            None => s.text.clone(),
        })
        .collect();
    put("etapes", json!(steps));
    put("texte_brut", json!(r.raw_text));
    put("notes", json!(r.notes));
    v
}

#[async_trait]
impl Stage for Structure {
    fn name(&self) -> &'static str {
        "structure"
    }
    fn version(&self) -> String {
        format!("structure@{}:{}", self.prompt_version, self.model)
    }
    fn concurrency(&self) -> usize {
        self.parallel
    }
    fn max_attempts(&self) -> u32 {
        2 // validation retries happen inside `run`
    }
    async fn run(&self, ctx: &Context, _item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        if self.prompt.is_empty() {
            bail!(
                "missing prompt structure.{}.md",
                ctx.settings.structure_prompt
            );
        }
        let extracted: ExtractedRecipe = read(input, "ExtractedRecipe")?;
        let provenance = extracted
            .provenance
            .clone()
            .ok_or_else(|| anyhow!("no provenance"))?;
        let llm = ctx.llm()?;
        let schema = serde_json::to_value(schemars::schema_for!(StructuredRecipe))?;

        let mut messages = vec![
            Message::system(&self.prompt),
            Message::user(serde_json::to_string_pretty(&llm_input(&extracted))?),
        ];
        let mut trace = LlmTrace {
            model: self.model.clone(),
            prompt_version: self.prompt_version.clone(),
            ..Default::default()
        };
        let mut last_errors = Vec::new();
        for attempt in 1..=self.max_attempts {
            trace.attempts = attempt;
            let resp = match llm.complete_json(&messages, &schema).await {
                Ok(r) => r,
                Err(e) if attempt < self.max_attempts => {
                    last_errors = vec![format!("{e:#}")];
                    messages.push(Message::user(
                        "Ta réponse n'était pas un objet JSON valide. Réponds uniquement par l'objet JSON demandé.",
                    ));
                    continue;
                }
                Err(e) => return Err(e),
            };
            trace.prompt_tokens += resp.prompt_tokens;
            trace.completion_tokens += resp.completion_tokens;
            trace.duration_ms += resp.duration.as_millis() as u64;

            let mut value = resp.value.clone();
            trace.repairs += cook::repair_json(&mut value) as u32;
            let problems = match serde_json::from_value::<StructuredRecipe>(value) {
                Err(e) => vec![format!("Le JSON ne respecte pas le schéma : {e}")],
                Ok(recipe) if !recipe.est_une_recette => {
                    return Ok(Outcome::Reject(format!(
                        "LLM : pas une recette ({})",
                        recipe.raison_rejet.unwrap_or_default()
                    )));
                }
                Ok(mut recipe) => {
                    trace.repairs += cook::repair(&mut recipe) as u32;
                    let rendered = cook::render(&recipe, &provenance);
                    match rendered {
                        Ok(_) => {
                            return ok_json(&StructuredArtifact {
                                provenance,
                                recipe,
                                llm: trace,
                            });
                        }
                        Err(problems) => problems,
                    }
                }
            };
            tracing::debug!(attempt, ?problems, "structure: invalid answer");
            last_errors = problems.clone();
            messages.push(Message::assistant(resp.raw));
            messages.push(Message::user(format!(
                "Ta réponse a des erreurs. Corrige-les et renvoie l'objet JSON complet :\n- {}",
                problems.join("\n- ")
            )));
        }
        bail!(
            "LLM output still invalid after {} attempts: {}",
            self.max_attempts,
            truncate(&last_errors.join(" | "), 500)
        )
    }
}

// ------------------------------------------------------------------ annotate

/// Role of each ingredient and techniques of the recipe (Phase 8.1), in a
/// separate, short LLM call: changing it never re-runs `structure`, and
/// `ingredients rebuild` (resolve) never re-runs it either.
struct Annotate {
    prompt: String,
    prompt_version: String,
    model: String,
    parallel: usize,
    max_attempts: u32,
}

impl Annotate {
    fn new(ctx: &Context) -> Self {
        let s = &ctx.settings;
        let path = s
            .prompts_dir
            .join(format!("annotate.{}.md", s.annotate_prompt));
        let prompt = std::fs::read_to_string(&path).unwrap_or_default();
        Self {
            prompt_version: format!("{}-{}", s.annotate_prompt, fingerprint(&prompt)),
            prompt,
            model: ctx
                .llm
                .as_ref()
                .map(|l| l.model().to_string())
                .unwrap_or_default(),
            parallel: s.llm_parallel,
            max_attempts: s.llm_max_attempts.max(1),
        }
    }
}

/// What the model sees: the structured recipe, compact.
fn annotate_input(r: &StructuredRecipe) -> Value {
    json!({
        "titre": r.titre,
        "type_plat": r.type_plat,
        "tags": r.tags,
        "ingredients": r.ingredients.iter().map(|i| json!({
            "id": i.id,
            "texte": i.texte,
            "quantite": i.quantite,
            "unite": i.unite,
        })).collect::<Vec<_>>(),
        "etapes": r.etapes.iter().map(|e| e.texte.as_str()).collect::<Vec<_>>(),
    })
}

/// Lenient reading of the answer; unknown labels are dropped.
pub fn parse_annotation(v: &Value, ids: &[&str]) -> (Vec<Technique>, std::collections::BTreeMap<String, Role>) {
    let mut techniques: Vec<Technique> = v["techniques"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t.as_str().and_then(Technique::parse))
        .collect();
    techniques.sort();
    techniques.dedup();
    let mut roles = std::collections::BTreeMap::new();
    let mut put = |id: &str, role: &Value| {
        let id = id.trim().trim_matches(|c| c == '{' || c == '}');
        if ids.contains(&id)
            && let Some(r) = role.as_str().and_then(Role::parse)
        {
            roles.insert(id.to_string(), r);
        }
    };
    match &v["roles"] {
        Value::Object(map) => map.iter().for_each(|(k, r)| put(k, r)),
        // [{"id": "i1", "role": "structure"}, …]
        Value::Array(list) => list.iter().for_each(|it| {
            if let Some(id) = it["id"].as_str() {
                put(id, &it["role"]);
            }
        }),
        _ => {}
    }
    (techniques, roles)
}

#[async_trait]
impl Stage for Annotate {
    fn name(&self) -> &'static str {
        "annotate"
    }
    fn version(&self) -> String {
        format!("annotate@{}:{}", self.prompt_version, self.model)
    }
    fn concurrency(&self) -> usize {
        self.parallel
    }
    fn max_attempts(&self) -> u32 {
        2
    }
    async fn run(&self, ctx: &Context, _item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        if self.prompt.is_empty() {
            bail!("missing prompt annotate.{}.md", ctx.settings.annotate_prompt);
        }
        let s: StructuredArtifact = read(input, "StructuredArtifact")?;
        let ids: Vec<&str> = s.recipe.ingredients.iter().map(|i| i.id.as_str()).collect();
        let llm = ctx.llm()?;
        let mut messages = vec![
            Message::system(&self.prompt),
            Message::user(annotate_input(&s.recipe).to_string()),
        ];
        let mut trace = LlmTrace {
            model: self.model.clone(),
            prompt_version: self.prompt_version.clone(),
            ..Default::default()
        };
        let mut best: Option<(Vec<Technique>, std::collections::BTreeMap<String, Role>)> = None;
        for attempt in 1..=self.max_attempts {
            trace.attempts = attempt;
            let resp = match llm.complete_json(&messages, &json!({"type": "object"})).await {
                Ok(r) => r,
                Err(e) if attempt < self.max_attempts => {
                    tracing::debug!(attempt, "annotate: {e:#}");
                    continue;
                }
                Err(e) if best.is_some() => {
                    tracing::debug!("annotate: {e:#}");
                    break;
                }
                Err(e) => return Err(e),
            };
            trace.prompt_tokens += resp.prompt_tokens;
            trace.completion_tokens += resp.completion_tokens;
            trace.duration_ms += resp.duration.as_millis() as u64;
            let (techniques, roles) = parse_annotation(&resp.value, &ids);
            let missing: Vec<&str> = ids
                .iter()
                .copied()
                .filter(|i| !roles.contains_key(*i))
                .collect();
            if best.as_ref().is_none_or(|(_, b)| roles.len() > b.len()) {
                best = Some((techniques, roles));
            }
            if missing.is_empty() {
                break;
            }
            messages.push(Message::assistant(resp.raw));
            messages.push(Message::user(format!(
                "Il manque un rôle valide pour : {}. Renvoie l'objet JSON complet, avec un rôle de la liste pour chaque ingrédient.",
                missing.join(", ")
            )));
        }
        // A partial answer is kept: a missing role only makes fewer
        // substitutions possible, it never blocks the recipe.
        let (techniques, roles) = best.unwrap_or_default();
        ok_json(&AnnotatedArtifact {
            provenance: s.provenance,
            recipe: s.recipe,
            annotation: Annotation {
                techniques,
                roles,
                llm: trace,
            },
        })
    }
}

// ------------------------------------------------------------------ render

struct Render;

#[async_trait]
impl Stage for Render {
    fn name(&self) -> &'static str {
        "render"
    }
    fn version(&self) -> String {
        // v2: container phrases and alternatives removed from names.
        // v3: reads the `annotate` output and carries the annotation.
        format!("render@3.c{CONTRACT_VERSION}")
    }
    fn concurrency(&self) -> usize {
        8
    }
    fn max_attempts(&self) -> u32 {
        1
    }
    async fn run(&self, _ctx: &Context, _item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        let s: AnnotatedArtifact = read(input, "AnnotatedArtifact")?;
        let cook = cook::render(&s.recipe, &s.provenance)
            .map_err(|errs| anyhow!("invalid recipe: {}", errs.join("; ")))?;
        ok_json(&RenderedRecipe {
            provenance: s.provenance,
            recipe: s.recipe,
            cook,
            annotation: Some(s.annotation),
        })
    }
}

// ------------------------------------------------------------------ resolve

struct Resolve;

#[async_trait]
impl Stage for Resolve {
    fn name(&self) -> &'static str {
        "resolve"
    }
    fn version(&self) -> String {
        // v2: preparation words stripped from ingredient keys.
        // v3: singular identifiers.
        // v4: carries roles and techniques.
        "resolve@4".into()
    }
    fn concurrency(&self) -> usize {
        1 // dictionary writes are serialized
    }
    async fn run(&self, ctx: &Context, _item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        let r: RenderedRecipe = read(input, "RenderedRecipe")?;
        let mut ingredients = Vec::with_capacity(r.recipe.ingredients.len());
        for ing in &r.recipe.ingredients {
            let (id, created) = ctx
                .catalog
                .resolve_ingredient(&ing.canonique, &ing.texte, true)?;
            ingredients.push(ResolvedIngredient {
                local_id: ing.id.clone(),
                ingredient_id: id,
                quantity: ing.quantite,
                unit: ing.unite.clone(),
                optional: ing.optionnel,
                created,
                role: r
                    .annotation
                    .as_ref()
                    .and_then(|a| a.roles.get(&ing.id).copied()),
            });
        }
        ok_json(&ResolvedRecipe {
            provenance: r.provenance,
            recipe: r.recipe,
            cook: r.cook,
            ingredients,
            annotation: r.annotation,
        })
    }
}

// ------------------------------------------------------------------ publish

struct Publish;

/// Heuristic completeness score in [0, 1].
pub fn quality(r: &ResolvedRecipe) -> f64 {
    let rec = &r.recipe;
    let mut q: f64 = 0.4;
    if rec.portions.is_some() {
        q += 0.1;
    }
    if rec.temps_preparation_min.is_some() || rec.temps_cuisson_min.is_some() {
        q += 0.1;
    }
    if rec.etapes.len() >= 3 {
        q += 0.1;
    }
    if (2..=25).contains(&rec.ingredients.len()) {
        q += 0.1;
    }
    if rec.description.as_deref().is_some_and(|d| !d.is_empty()) {
        q += 0.1;
    }
    if !rec.tags.is_empty() {
        q += 0.05;
    }
    let created = r.ingredients.iter().filter(|i| i.created).count();
    q -= (0.03 * created as f64).min(0.15);
    q.clamp(0.0, 1.0)
}

#[async_trait]
impl Stage for Publish {
    fn name(&self) -> &'static str {
        "publish"
    }
    fn version(&self) -> String {
        // v2: roles, techniques and `.cook` names (Phase 8).
        "publish@2".into()
    }
    fn concurrency(&self) -> usize {
        1
    }
    async fn run(&self, ctx: &Context, item: &ItemRow, input: &[u8]) -> Result<Outcome> {
        let r: ResolvedRecipe = read(input, "ResolvedRecipe")?;
        let item_key = format!("{}:{}", item.source_name, item.external_id);
        let q = quality(&r);
        if q < ctx.settings.min_quality {
            return Ok(Outcome::Reject(format!("qualité insuffisante ({q:.2})")));
        }
        let ids: BTreeSet<String> = r
            .ingredients
            .iter()
            .map(|i| i.ingredient_id.clone())
            .collect();
        if let Some(dup) = ctx
            .catalog
            .find_duplicate(&item_key, &r.recipe.titre, &ids)?
        {
            return Ok(Outcome::Reject(format!("doublon de `{dup}`")));
        }
        let by_local: std::collections::HashMap<&str, &popote_core::StructuredIngredient> = r
            .recipe
            .ingredients
            .iter()
            .map(|i| (i.id.as_str(), i))
            .collect();
        let enum_str = |v: Value| v.as_str().unwrap_or_default().to_string();
        let input = PublishInput {
            item_key,
            title: r.recipe.titre.clone(),
            description: r.recipe.description.clone(),
            cook: r.cook.clone(),
            servings: r.recipe.portions,
            prep_min: r.recipe.temps_preparation_min,
            cook_min: r.recipe.temps_cuisson_min,
            difficulty: enum_str(serde_json::to_value(r.recipe.difficulte)?),
            course: enum_str(serde_json::to_value(r.recipe.type_plat)?),
            quality: q,
            author: r.provenance.author.clone(),
            source: r.provenance.source.clone(),
            source_url: r.provenance.url.clone(),
            license: r.provenance.license.clone(),
            attribution: r.provenance.attribution.clone(),
            tags: r.recipe.tags.clone(),
            techniques: r
                .annotation
                .as_ref()
                .map(|a| a.techniques.iter().map(|t| t.as_str().to_string()).collect())
                .unwrap_or_default(),
            ingredients: r
                .ingredients
                .iter()
                .map(|i| {
                    let src = by_local.get(i.local_id.as_str());
                    PublishIngredient {
                        ingredient_id: i.ingredient_id.clone(),
                        name: src.map(|s| s.canonique.clone()).unwrap_or_default(),
                        quantity: i.quantity,
                        unit: i.unit.clone(),
                        optional: i.optional,
                        role: i.role.map(|r| r.as_str().to_string()),
                        cook_name: src.map(|s| cook::display_name(s)),
                    }
                })
                .collect(),
        };
        let (id, version) = ctx.catalog.publish(&input)?;
        ok_json(&PublishReceipt {
            recipe_id: Some(id),
            duplicate_of: None,
            quality: q,
            catalog_version: version,
        })
    }
}
