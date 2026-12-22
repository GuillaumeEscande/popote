//! HTTP routes.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use popote_catalog::{BrowseQuery, Catalog, Facet, Sort};
use popote_core::substitute::Diet;
use popote_core::text::{normalize, singularize_fr};
use popote_query::{AdaptRequest, DiceRequest, Selection, adapt_recipe, parse_diets, roll_dice};
use tokio::sync::Semaphore;
use tower::ServiceExt;
use tower_http::CompressionLevel;
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa::OpenApi;

use crate::dto::*;
use crate::error::{ApiError, ErrorBody};
use crate::limit::{Limiter, Network, client_ip};
use crate::store::{Snapshot, Store};

/// Faces of the dice.
const FACES: usize = 8;
/// Recipes ranked exactly by a roll.
const SHORTLIST: usize = 400;
/// Longest list of ingredients accepted.
const MAX_WORDS: usize = 30;
const MAX_PANTRY: usize = 200;
const MAX_TEXT: usize = 200;

pub struct App {
    pub store: Arc<Store>,
    pub limiter: Limiter,
    pub trusted: Vec<Network>,
    /// One permit per database connection.
    pub gate: Arc<Semaphore>,
    /// Longest wait for a permit.
    pub max_wait: Duration,
    /// Longest work on a request.
    pub max_work: Duration,
    /// Built web application (`web/dist`), served at the root.
    pub web: Option<std::path::PathBuf>,
}

type Reply<T> = Result<Json<T>, ApiError>;

impl App {
    fn snapshot(&self) -> Result<Arc<Snapshot>, ApiError> {
        self.store.current().ok_or(ApiError::Unavailable(
            "La base de recettes n'est pas encore en place.",
        ))
    }

    /// Run `f` on a database connection, away from the async threads.
    async fn query<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Snapshot, &Catalog) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let snapshot = self.snapshot()?;
        let permit = tokio::time::timeout(self.max_wait, self.gate.clone().acquire_owned())
            .await
            .map_err(|_| {
                ApiError::Unavailable("Trop de monde en cuisine : réessaie dans un instant.")
            })?
            .map_err(|e| ApiError::Internal(e.into()))?;
        let deadline = Instant::now() + self.max_work;
        tokio::task::spawn_blocking(move || {
            // Held until the work ends, even if the client has left.
            let _permit = permit;
            snapshot.with(deadline, |c| Ok(f(&snapshot, c)))?
        })
        .await
        .map_err(|e| ApiError::Internal(e.into()))?
    }
}

pub fn router(app: Arc<App>) -> Router {
    let header =
        |name, value| SetResponseHeaderLayer::if_not_present(name, HeaderValue::from_static(value));
    let api = Router::new()
        .route("/v1/recipes", get(recipes))
        .route("/v1/recipes/{id}", get(recipe))
        .route("/v1/roll", post(roll))
        .route("/v1/ingredients", get(ingredients))
        .route("/v1/pantry", get(pantry))
        .route("/v1/facets", get(facets))
        .route("/v1/stats", get(stats))
        .route("/openapi.json", get(openapi))
        .layer(from_fn_with_state(app.clone(), cache))
        .layer(from_fn_with_state(app.clone(), throttle));
    Router::new()
        .merge(api)
        // Outside the limit: polled by Docker.
        .route("/healthz", get(healthz))
        .fallback(web)
        .method_not_allowed_fallback(async || {
            (
                StatusCode::METHOD_NOT_ALLOWED,
                ApiError::BadRequest("Méthode non prise en charge.".into()),
            )
                .into_response()
        })
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(CompressionLayer::new().quality(CompressionLevel::Fastest))
        .layer(header(header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .layer(header(
            header::REFERRER_POLICY,
            "strict-origin-when-cross-origin",
        ))
        .with_state(app)
}

// ---------------------------------------------------------------- middleware

/// The web application, or a JSON 404 for an unknown API address. Any
/// other path gets `index.html`: the application routes it.
async fn web(State(app): State<Arc<App>>, request: Request) -> Response {
    let path = request.uri().path();
    let Some(dir) = app.web.clone().filter(|_| !path.starts_with("/v1/")) else {
        return ApiError::NotFound("Adresse inconnue.".into()).into_response();
    };
    // Vite puts a content hash in these names.
    let versioned = path.starts_with("/assets/");
    let index = ServeFile::new(dir.join("index.html"));
    let Ok(mut r) = ServeDir::new(&dir).fallback(index).oneshot(request).await;
    let h = r.headers_mut();
    let cache = match versioned {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; \
             frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
        ),
    );
    r.map(axum::body::Body::new)
}

/// Tokens taken by a request: a roll works more than a lookup.
fn cost(path: &str) -> f64 {
    match path {
        "/v1/roll" => 5.0,
        "/v1/recipes" => 2.0,
        _ => 1.0,
    }
}

async fn throttle(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    let path = request.uri().path().to_string();
    let ip = client_ip(peer.ip(), request.headers(), &app.trusted);
    let response = match app.limiter.take(ip, cost(&path), started) {
        Ok(()) => next.run(request).await,
        Err(wait) => {
            tracing::debug!(%path, "limite atteinte");
            ApiError::TooManyRequests(wait.as_secs_f64().ceil() as u64).into_response()
        }
    };
    let elapsed = started.elapsed();
    if elapsed > Duration::from_millis(500) {
        // No address nor query here: they are personal data.
        tracing::warn!(%path, status = response.status().as_u16(), ms = elapsed.as_millis() as u64, "requête lente");
    }
    response
}

/// The data only changes with the file: answer 304 without any query.
async fn cache(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let etag = match app.store.current() {
        Some(s) if request.method() == Method::GET => {
            HeaderValue::from_str(&s.etag).expect("ASCII etag")
        }
        _ => {
            let mut r = next.run(request).await;
            r.headers_mut()
                .entry(header::CACHE_CONTROL)
                .or_insert(HeaderValue::from_static("no-store"));
            return r;
        }
    };
    let known = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| etag == t.trim()));
    let mut r = if known {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        next.run(request).await
    };
    if known || r.status().is_success() {
        r.headers_mut().insert(header::ETAG, etag);
        r.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=60"),
        );
    }
    r
}

// ---------------------------------------------------------------- helpers

fn list(text: Option<&str>, max: usize) -> Result<Vec<String>, ApiError> {
    words(
        text.unwrap_or_default()
            .split(',')
            .map(str::to_string)
            .collect(),
        max,
    )
}

fn words(list: Vec<String>, max: usize) -> Result<Vec<String>, ApiError> {
    let out: Vec<String> = list
        .into_iter()
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .collect();
    if out.len() > max {
        return Err(ApiError::BadRequest(format!(
            "Trop d'éléments : {max} au plus."
        )));
    }
    if out.iter().any(|w| w.chars().count() > 80) {
        return Err(ApiError::BadRequest("Nom d'ingrédient trop long.".into()));
    }
    Ok(out)
}

fn diets(list: &[String]) -> Result<std::collections::BTreeSet<Diet>, ApiError> {
    parse_diets(list).map_err(|e| ApiError::BadRequest(e.to_string()))
}

fn choices(list: &[Facet]) -> Vec<Choice> {
    list.iter()
        .map(|f| Choice {
            id: f.id.clone(),
            label: label(&f.id),
            count: f.count,
        })
        .collect()
}

fn query<T>(q: Result<Query<T>, QueryRejection>) -> Result<T, ApiError> {
    q.map(|Query(q)| q)
        .map_err(|e| ApiError::BadRequest(format!("Paramètre invalide : {}", e.body_text())))
}

// ---------------------------------------------------------------- routes

/// Liste, recherche et filtre les recettes.
#[utoipa::path(get, path = "/v1/recipes", params(ListQuery), responses(
    (status = 200, body = RecipeList), (status = 400, body = ErrorBody), (status = 429, body = ErrorBody)))]
async fn recipes(
    State(app): State<Arc<App>>,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Reply<RecipeList> {
    let q = query(q)?;
    if q.q.as_ref().is_some_and(|t| t.chars().count() > MAX_TEXT) {
        return Err(ApiError::BadRequest("Recherche trop longue.".into()));
    }
    let wanted = list(q.ingredients.as_deref(), MAX_WORDS)?;
    let sort = match q.sort.as_deref() {
        None | Some("best") => Sort::Best,
        Some("duration") => Sort::Duration,
        Some(other) => {
            return Err(ApiError::BadRequest(format!(
                "Tri inconnu `{other}` ; possibles : best, duration."
            )));
        }
    };
    let mut b = BrowseQuery {
        text: q.q,
        ingredients: vec![],
        course: q.course,
        difficulty: q.difficulty,
        tag: q.tag,
        source: q.source,
        max_minutes: q.max_minutes,
        diets: diets(&list(q.diets.as_deref(), MAX_WORDS)?)?,
        sort,
        cursor: q.cursor,
        limit: q.limit.unwrap_or(24),
    };
    app.query(move |_, c| {
        let mut unknown = Vec::new();
        for w in wanted {
            let f = popote_query::family(c, &w)?;
            if f.is_empty() {
                unknown.push(w);
            } else {
                b.ingredients.push(f.into_iter().collect());
            }
        }
        let page = c.browse(&b)?;
        Ok(Json(RecipeList {
            items: page.items.into_iter().map(Into::into).collect(),
            next: page.next,
            total: page.total.map(Into::into),
            unknown,
        }))
    })
    .await
}

/// Une recette, éventuellement adaptée. Avec le suffixe `.cook`, le texte
/// Cooklang seul.
#[utoipa::path(get, path = "/v1/recipes/{id}", params(
    ("id" = String, Path, description = "Identifiant, suivi de `.cook` pour le texte Cooklang"), AdaptQuery),
    responses((status = 200, body = RecipeDetail), (status = 404, body = ErrorBody)))]
async fn recipe(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    q: Result<Query<AdaptQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let q = query(q)?;
    let request = AdaptRequest {
        without: list(q.without.as_deref(), MAX_WORDS)?,
        diets: diets(&list(q.diets.as_deref(), MAX_WORDS)?)?,
        have: list(q.have.as_deref(), MAX_WORDS)?,
        pantry: match q.pantry.as_deref() {
            Some(p) => Some(list(Some(p), MAX_PANTRY)?),
            None => None,
        },
    };
    app.query(move |s, c| {
        let (id, text_only) = match id.strip_suffix(".cook") {
            Some(id) => (id, true),
            None => (id.as_str(), false),
        };
        let mut r = c
            .recipe(id)?
            .ok_or_else(|| ApiError::NotFound(format!("Recette `{id}` introuvable.")))?;
        let k = &s.reference.knowledge;
        let adaptation = if request.without.is_empty() && request.diets.is_empty() {
            None
        } else {
            let a = adapt_recipe(c, &s.reference, &r, &request)?;
            let dto = AdaptationDto::new(&a, k);
            if let Some(Ok(cook)) = a.cook {
                r.cook = cook;
            }
            Some(dto)
        };
        if text_only {
            return Ok((
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                r.cook,
            )
                .into_response());
        }
        let body = popote_core::cook::parse_body(&r.cook)
            .map_err(|e| anyhow::anyhow!("recette {} : {}", r.id, e.join("; ")))?;
        Ok(Json(RecipeDetail::new(r, body, adaptation, k)).into_response())
    })
    .await
}

/// Lance le dé : une recette avec ce que tu as.
#[utoipa::path(post, path = "/v1/roll", request_body = RollBody, responses(
    (status = 200, body = RollResult), (status = 400, body = ErrorBody), (status = 429, body = ErrorBody)))]
async fn roll(
    State(app): State<Arc<App>>,
    body: Result<Json<RollBody>, JsonRejection>,
) -> Reply<RollResult> {
    let Json(b) =
        body.map_err(|e| ApiError::BadRequest(format!("Demande invalide : {}", e.body_text())))?;
    let request = DiceRequest {
        wanted: words(b.have, MAX_WORDS)?,
        pantry: b.pantry.map(|p| words(p, MAX_PANTRY)).transpose()?,
        diets: diets(&b.diets)?,
        seed: b.seed.map(u64::from),
        pool: FACES,
        substitutes: b.substitutes.unwrap_or(true),
        min_confidence: 0.6,
        max_substitutions: 2,
        selection: Selection::Shortlist(SHORTLIST),
    };
    if request.wanted.is_empty() {
        return Err(ApiError::BadRequest(
            "Indique au moins un ingrédient dans `have`.".into(),
        ));
    }
    app.query(move |s, c| {
        let o = roll_dice(c, &s.reference, &request)?;
        let on_dice = &o.ranked[..o.faces];
        let ids: Vec<&str> = on_dice.iter().map(|s| s.recipe_id.as_str()).collect();
        let faces = on_dice
            .iter()
            .zip(c.cards(&ids)?)
            .map(|(scored, card)| Face::new(scored, card, &s.reference.knowledge))
            .collect();
        Ok(Json(RollResult {
            faces,
            winner: o.pick,
            candidates: o.candidates,
            unknown: o.unknown,
            seed: o.seed,
        }))
    })
    .await
}

/// Complète le nom d'un ingrédient, synonymes compris.
#[utoipa::path(get, path = "/v1/ingredients", params(SuggestQuery), responses(
    (status = 200, body = Vec<IngredientDto>)))]
async fn ingredients(
    State(app): State<Arc<App>>,
    q: Result<Query<SuggestQuery>, QueryRejection>,
) -> Reply<Vec<IngredientDto>> {
    let q = query(q)?;
    let s = app.snapshot()?;
    let text = normalize(q.q.chars().take(80).collect::<String>().as_str());
    if text.is_empty() {
        return Ok(Json(vec![]));
    }
    let singular = singularize_fr(&text);
    // 0: exact, 1: starts the name, 2: starts a synonym, 3: starts a word.
    let rank = |aliases: &[String]| -> Option<u8> {
        aliases
            .iter()
            .enumerate()
            .filter_map(|(i, a)| {
                if *a == text || *a == singular {
                    Some(0)
                } else if a.starts_with(&text) {
                    Some(if i == 0 { 1 } else { 2 })
                } else if a
                    .split([' ', '\''])
                    .any(|w| w.starts_with(&text) || w == singular)
                {
                    Some(3)
                } else {
                    None
                }
            })
            .min()
    };
    let mut found: Vec<(u8, usize)> = s
        .dictionary
        .iter()
        .enumerate()
        .filter_map(|(i, e)| rank(&e.aliases).map(|r| (r, i)))
        .collect();
    // The dictionary is sorted by use: the index breaks ties.
    found.sort_unstable();
    Ok(Json(
        found
            .iter()
            .take(q.limit.unwrap_or(10).clamp(1, 50))
            .map(|(_, i)| (&s.dictionary[*i]).into())
            .collect(),
    ))
}

/// Placard proposé par défaut.
#[utoipa::path(get, path = "/v1/pantry", responses((status = 200, body = Vec<NamedId>)))]
async fn pantry(State(app): State<Arc<App>>) -> Reply<Vec<NamedId>> {
    let s = app.snapshot()?;
    Ok(Json(
        s.pantry
            .iter()
            .map(|(id, name)| NamedId {
                id: id.clone(),
                name: name.clone(),
            })
            .collect(),
    ))
}

/// Valeurs possibles des filtres, avec leur nombre de recettes.
#[utoipa::path(get, path = "/v1/facets", responses((status = 200, body = FacetsDto)))]
async fn facets(State(app): State<Arc<App>>) -> Reply<FacetsDto> {
    let s = app.snapshot()?;
    let f = &s.facets;
    Ok(Json(FacetsDto {
        recipes: f.recipes,
        ingredients: f.ingredients,
        courses: choices(&f.courses),
        difficulties: choices(&f.difficulties),
        diets: choices(&f.diets),
        tags: choices(&f.tags),
        sources: choices(&f.sources),
    }))
}

/// Contenu et version de la base.
#[utoipa::path(get, path = "/v1/stats", responses((status = 200, body = Stats)))]
async fn stats(State(app): State<Arc<App>>) -> Reply<Stats> {
    let s = app.snapshot()?;
    Ok(Json(Stats {
        recipes: s.facets.recipes,
        ingredients: s.facets.ingredients,
        rules: s.reference.knowledge.rule_count(),
        catalog_version: s.version.clone(),
        exported_at: s.exported_at.clone(),
        api_version: env!("CARGO_PKG_VERSION"),
    }))
}

/// État du service : 200 si une base est chargée, 503 sinon.
async fn healthz(State(app): State<Arc<App>>) -> Result<&'static str, ApiError> {
    app.snapshot().map(|_| "ok")
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Popote",
        description = "Recettes libres en français : recherche, adaptation et lancer de dé.\n\nChaque recette garde la licence de sa source : afficher le champ `credit`. Les allergènes et les régimes sont estimés automatiquement, à vérifier en cas d'allergie."
    ),
    paths(recipes, recipe, roll, ingredients, pantry, facets, stats)
)]
struct ApiDoc;

async fn openapi() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}
