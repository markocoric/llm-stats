//! HTTP error type shared by every route.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

use crate::db::DbError;

/// Errors that can cross the HTTP boundary.
#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    Unauthorized,
    NotFound,
    Conflict(String),
    TooManyRequests { retry_after_secs: u64 },
    Internal(anyhow::Error),
}

#[derive(Serialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Serialize)]
struct ErrorDetail {
    code: &'static str,
    message: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message, retry_after) = match self {
            ApiError::BadRequest(message) => {
                (StatusCode::BAD_REQUEST, "bad_request", message, None)
            }
            ApiError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "missing or invalid credentials".to_string(),
                None,
            ),
            ApiError::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "resource not found".to_string(),
                None,
            ),
            ApiError::Conflict(message) => (StatusCode::CONFLICT, "conflict", message, None),
            ApiError::TooManyRequests { retry_after_secs } => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                format!("refresh rate limited; retry in {retry_after_secs}s"),
                Some(retry_after_secs),
            ),
            ApiError::Internal(error) => {
                tracing::error!(error = ?error, "internal API error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal_error",
                    "internal server error".to_string(),
                    None,
                )
            }
        };

        let mut response = (
            status,
            Json(ErrorBody {
                error: ErrorDetail { code, message },
            }),
        )
            .into_response();

        if let Some(seconds) = retry_after {
            match HeaderValue::from_str(&seconds.to_string()) {
                Ok(value) => {
                    response.headers_mut().insert(header::RETRY_AFTER, value);
                }
                Err(error) => {
                    tracing::warn!(%error, "could not encode Retry-After header");
                }
            }
        }

        response
    }
}

impl From<DbError> for ApiError {
    fn from(error: DbError) -> Self {
        match error {
            DbError::LimitReached => ApiError::Conflict(format!(
                "account limit reached (max {})",
                crate::db::accounts::MAX_ACCOUNTS
            )),
            other => ApiError::Internal(anyhow::Error::new(other)),
        }
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        ApiError::Internal(anyhow::Error::new(error))
    }
}
