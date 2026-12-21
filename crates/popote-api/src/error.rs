//! Errors as sent to the client: `{"error": {"code": …, "message": …}}`.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use popote_catalog::snapshot::BadCursor;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorDetail {
    /// Stable code, for programs.
    #[schema(example = "introuvable")]
    pub code: &'static str,
    /// Message for people, in French.
    pub message: String,
}

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    NotFound(String),
    TooManyRequests(u64),
    /// No snapshot yet, or too many requests at once.
    Unavailable(&'static str),
    TooSlow,
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        if e.is::<BadCursor>() {
            return ApiError::BadRequest(
                "Curseur invalide : reprends la valeur `next` de la page précédente, avec les mêmes filtres.".into(),
            );
        }
        // SQLite reports a missed deadline as an interruption.
        if format!("{e:#}").contains("interrupted") {
            ApiError::TooSlow
        } else {
            ApiError::Internal(e)
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut retry = None;
        let (status, code, message) = match self {
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, "requete_invalide", m),
            ApiError::NotFound(m) => (StatusCode::NOT_FOUND, "introuvable", m),
            ApiError::TooManyRequests(secs) => {
                retry = Some(secs.max(1));
                (
                    StatusCode::TOO_MANY_REQUESTS,
                    "trop_de_requetes",
                    format!("Trop de requêtes : réessaie dans {} s.", secs.max(1)),
                )
            }
            ApiError::Unavailable(m) => {
                retry = Some(5);
                (StatusCode::SERVICE_UNAVAILABLE, "indisponible", m.into())
            }
            ApiError::TooSlow => (
                StatusCode::SERVICE_UNAVAILABLE,
                "trop_long",
                "La recherche prend trop de temps : précise-la.".into(),
            ),
            ApiError::Internal(e) => {
                // The details stay in the log.
                tracing::error!("erreur interne : {e:#}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "erreur_interne",
                    "Erreur interne.".into(),
                )
            }
        };
        let mut r = (
            status,
            Json(ErrorBody {
                error: ErrorDetail { code, message },
            }),
        )
            .into_response();
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(s) = retry {
            r.headers_mut().insert(header::RETRY_AFTER, s.into());
        }
        r
    }
}
