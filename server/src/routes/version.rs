//! Server version advertisement.
//!
//! Clients call this endpoint before using the API so an outdated server is
//! rejected explicitly instead of relying on partial backwards compatibility.

use axum::Json;
use serde::Serialize;

use crate::config::SERVER_VERSION;

/// Response of `GET /api/v1/version`.
#[derive(Debug, Serialize)]
pub struct VersionResponse {
    pub version: String,
    pub min_client_version: String,
    pub features: Vec<String>,
}

/// Reports the server version, the minimum client version and supported features.
pub async fn get_version() -> Json<VersionResponse> {
    Json(VersionResponse {
        version: SERVER_VERSION.to_string(),
        min_client_version: SERVER_VERSION.to_string(),
        features: vec![
            "badge_text".to_string(),
            "active_alerts".to_string(),
            "budget_alerts".to_string(),
            "usage_analytics".to_string(),
            "model_breakdown".to_string(),
            "export".to_string(),
        ],
    })
}
