//! Embedded web dashboard.
//!
//! All HTML/CSS/JS is compiled into the release binary via `rust-embed`, so the
//! deployment is a single static executable with no Node runtime on the VPS.

use axum::body::Body;
use axum::extract::Path;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "web/"]
struct Assets;

const API_DOCS_HTML: &str = include_str!("../../static/api-docs.html");

const INDEX_CACHE: &str = "no-cache";
const ASSET_CACHE: &str = "no-cache";
const VENDOR_CACHE: &str = "public, max-age=31536000, immutable";

/// Serves the single-page dashboard shell.
pub async fn index() -> Response {
    match serve("index.html", INDEX_CACHE) {
        Some(response) => response,
        None => {
            tracing::error!("embedded dashboard index.html is missing");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "dashboard assets are missing from this build",
            )
                .into_response()
        }
    }
}

/// Serves the embedded admin plan editor shell at `/admin-plans.html`.
pub async fn admin_plans() -> Response {
    match serve("admin-plans.html", INDEX_CACHE) {
        Some(response) => response,
        None => {
            tracing::error!("embedded admin plan editor is missing");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "admin plan editor assets are missing from this build",
            )
                .into_response()
        }
    }
}

/// Serves the embedded REST API documentation page at `/docs`.
pub async fn api_docs() -> Response {
    let mut response = Response::new(Body::from(API_DOCS_HTML));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(INDEX_CACHE));
    response
}

/// Serves files mounted under `/assets/...`.
pub async fn asset(Path(path): Path<String>) -> Response {
    let relative = path.trim_start_matches('/');

    // Reject traversal and empty segments before touching the embedded index.
    if relative.is_empty()
        || relative
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    let embedded = format!("assets/{relative}");
    let cache = if relative.starts_with("vendor/") {
        VENDOR_CACHE
    } else {
        ASSET_CACHE
    };

    match serve(&embedded, cache) {
        Some(response) => response,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn serve(path: &str, cache: &'static str) -> Option<Response> {
    let file = Assets::get(path)?;
    let mime = mime_guess::from_path(path).first_or_octet_stream();

    let mut response = Response::new(Body::from(file.data));
    *response.status_mut() = StatusCode::OK;

    let headers = response.headers_mut();
    let content_type = HeaderValue::from_str(mime.as_ref())
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    headers.insert(header::CONTENT_TYPE, content_type);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));

    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_dashboard_entrypoints() {
        assert!(Assets::get("index.html").is_some());
        assert!(Assets::get("admin-plans.html").is_some());
        assert!(Assets::get("assets/admin-plans.js").is_some());
        assert!(Assets::get("assets/admin-plans.css").is_some());
        assert!(Assets::get("assets/app.js").is_some());
        assert!(Assets::get("assets/styles.css").is_some());
        assert!(Assets::get("assets/vendor/chart.umd.min.js").is_some());
    }

    #[test]
    fn classifies_javascript_content_type() {
        let mime = mime_guess::from_path("assets/app.js").first_or_octet_stream();
        assert!(mime.as_ref().contains("javascript"));
    }

    #[test]
    fn rejects_traversal_segments() {
        // Mirrors the guard in `asset` without needing an HTTP request.
        for path in ["", "../Cargo.toml", "vendor/../../Cargo.toml", "a//b"] {
            assert!(
                path.is_empty()
                    || path
                        .split('/')
                        .any(|segment| segment.is_empty() || segment == "." || segment == ".."),
                "expected {path:?} to be rejected"
            );
        }
    }
}
