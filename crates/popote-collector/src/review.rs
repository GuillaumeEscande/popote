//! `popote substitutes review`: a local web page to review the substitution
//! rules proposed by the LLM (decision D12: nothing is published before a
//! human review). Bound to 127.0.0.1 only. Every decision is written to the
//! catalog and to `data/substitutions/llm-reviewed.toml` (versioned).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use popote_catalog::{Catalog, RuleFilter, RuleRow, RuleStatus};
use popote_core::substitute::{Allergen, Knowledge};
use popote_core::{Role, Technique};
use serde::Deserialize;
use serde_json::{Value, json};

const PAGE: &str = include_str!("review.html");

struct ReviewState {
    catalog: Arc<Catalog>,
    rules_dir: PathBuf,
}

type Shared = Arc<ReviewState>;

struct ApiError(anyhow::Error);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("{:#}", self.0) })),
        )
            .into_response()
    }
}

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}

pub async fn serve(catalog: Arc<Catalog>, rules_dir: PathBuf, port: u16, open: bool) -> Result<()> {
    let state = Arc::new(ReviewState { catalog, rules_dir });
    let app = Router::new()
        .route("/", get(|| async { Html(PAGE) }))
        .route("/api/meta", get(meta))
        .route("/api/rules", get(list))
        .route("/api/rules/{id}", post(update))
        .with_state(state);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let url = format!("http://{addr}/");
    println!("Page de relecture : {url}");
    println!("Chaque décision est enregistrée dans le catalogue et dans data/substitutions/llm-reviewed.toml.");
    println!("Ctrl-C pour arrêter.");
    if open {
        let _ = std::process::Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
            .arg(&url)
            .status();
    }
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

async fn meta(State(s): State<Shared>) -> Result<Json<Value>, ApiError> {
    let counts = s.catalog.rule_counts()?;
    Ok(Json(json!({
        "roles": Role::ALL.iter().map(|r| r.as_str()).collect::<Vec<_>>(),
        "techniques": Technique::ALL.iter().map(|t| t.as_str()).collect::<Vec<_>>(),
        "courses": popote_pipeline::propose::COURSES,
        "counts": counts.iter().map(|(o, st, n)| json!({"origin": o, "status": st, "n": n})).collect::<Vec<_>>(),
    })))
}

fn rule_json(c: &Catalog, k: &Knowledge, r: &RuleRow) -> Result<Value> {
    let from_allergens = k.allergens(&r.rule.from_id);
    let introduces: Vec<&str> = k
        .allergens(&r.rule.to_id)
        .difference(&from_allergens)
        .map(Allergen::label)
        .collect();
    let examples: Vec<Value> = c
        .recipes_using(&r.rule.from_id, 4)?
        .into_iter()
        .map(|(id, title, course, role)| json!({"id": id, "title": title, "course": course, "role": role}))
        .collect();
    Ok(json!({
        "id": r.rule.id,
        "from_id": r.rule.from_id,
        "from_name": k.name(&r.rule.from_id),
        "to_id": r.rule.to_id,
        "to_name": k.name(&r.rule.to_id),
        "level": r.rule.level,
        "ratio": r.rule.ratio,
        "unit_from": r.rule.unit_from,
        "unit_to": r.rule.unit_to,
        "max_share": r.rule.max_share,
        "roles": r.rule.roles,
        "courses": r.rule.courses,
        "excluded_techniques": r.rule.excluded_techniques,
        "confidence": r.rule.confidence,
        "consequence": r.rule.consequence,
        "adjustments": r.rule.adjustments,
        "origin": r.origin,
        "status": r.status,
        "note": r.note,
        "updated_at": r.updated_at,
        "introduces": introduces,
        "examples": examples,
    }))
}

async fn list(State(s): State<Shared>) -> Result<Json<Value>, ApiError> {
    let k = s.catalog.knowledge()?;
    let rows = s.catalog.rules(&RuleFilter::default())?;
    let usage = s.catalog.usage_counts()?;
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let mut v = rule_json(&s.catalog, &k, r)?;
        v["uses"] = json!(usage.get(&r.rule.from_id).copied().unwrap_or(0));
        out.push(v);
    }
    Ok(Json(json!({ "rules": out })))
}

/// Partial update sent by the page: an absent field is unchanged; an empty
/// string, `0` or `[]` clears it.
#[derive(Debug, Deserialize)]
struct Patch {
    status: Option<RuleStatus>,
    to_name: Option<String>,
    ratio: Option<f64>,
    unit_from: Option<String>,
    unit_to: Option<String>,
    max_share: Option<f64>,
    roles: Option<Vec<Role>>,
    courses: Option<Vec<String>>,
    excluded_techniques: Option<Vec<Technique>>,
    confidence: Option<f64>,
    consequence: Option<String>,
    adjustments: Option<String>,
    note: Option<String>,
}

fn clean(s: Option<String>) -> Option<String> {
    s.map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

async fn update(
    State(s): State<Shared>,
    Path(id): Path<i64>,
    Json(p): Json<Patch>,
) -> Result<Json<Value>, ApiError> {
    let Some(mut row) = s.catalog.rule(id)? else {
        return Err(anyhow::anyhow!("règle {id} introuvable").into());
    };
    if row.origin != "llm" {
        return Err(anyhow::anyhow!(
            "règle manuelle : la modifier dans data/substitutions/*.toml puis `popote substitutes load`"
        )
        .into());
    }
    if let Some(st) = p.status {
        row.status = st;
    }
    if let Some(name) = clean(p.to_name) {
        let id = match s.catalog.lookup_ingredient(&name)? {
            Some(id) => id,
            None => s.catalog.resolve_ingredient(&name, &name, true)?.0,
        };
        if id == row.rule.from_id {
            return Err(anyhow::anyhow!("même ingrédient que l'original").into());
        }
        row.rule.to_id = id;
    }
    if let Some(r) = p.ratio {
        if !(r.is_finite() && r > 0.0) {
            return Err(anyhow::anyhow!("ratio invalide").into());
        }
        row.rule.ratio = r;
    }
    if p.unit_from.is_some() {
        row.rule.unit_from = clean(p.unit_from);
    }
    if p.unit_to.is_some() {
        row.rule.unit_to = clean(p.unit_to);
    }
    if let Some(m) = p.max_share {
        row.rule.max_share = Some(m).filter(|x| *x > 0.0 && *x < 1.0);
    }
    if let Some(r) = p.roles {
        row.rule.roles = Some(r).filter(|l| !l.is_empty());
    }
    if let Some(c) = p.courses {
        row.rule.courses = Some(c).filter(|l| !l.is_empty());
    }
    if let Some(t) = p.excluded_techniques {
        row.rule.excluded_techniques = t;
    }
    if let Some(c) = p.confidence {
        row.rule.confidence = c.clamp(0.0, 1.0);
    }
    if p.consequence.is_some() {
        row.rule.consequence = clean(p.consequence);
    }
    if p.adjustments.is_some() {
        row.rule.adjustments = clean(p.adjustments);
    }
    if p.note.is_some() {
        row.note = clean(p.note);
    }
    row.rule.level = if row.rule.roles.is_some()
        || row.rule.courses.is_some()
        || !row.rule.excluded_techniques.is_empty()
    {
        2
    } else {
        1
    };
    s.catalog.update_rule(id, &row)?;
    crate::subst::export_reviewed(&s.catalog, &s.rules_dir)?;
    let k = s.catalog.knowledge()?;
    let row = s.catalog.rule(id)?.expect("just updated");
    let mut v = rule_json(&s.catalog, &k, &row)?;
    v["uses"] = json!(s.catalog.usage_counts()?.get(&row.rule.from_id).copied().unwrap_or(0));
    Ok(Json(v))
}
