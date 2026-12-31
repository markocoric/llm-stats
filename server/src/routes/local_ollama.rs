//! Local Ollama status reported by LAN clients.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::db;
use crate::db::local_ollama::{self, LocalOllamaModel, NewLocalOllamaModel};
use crate::error::ApiError;
use crate::state::AppState;

/// Maximum models accepted in one report.
const MAX_MODELS_PER_REPORT: usize = 1000;

/// One model entry in `POST /api/v1/local-ollama/report`.
#[derive(Debug, Deserialize)]
pub struct LocalOllamaModelReport {
    #[serde(alias = "name", alias = "model")]
    pub model_name: String,
    #[serde(default)]
    pub size_bytes: Option<i64>,
    #[serde(default)]
    pub vram_usage_bytes: Option<i64>,
}

/// Request body of `POST /api/v1/local-ollama/report`.
#[derive(Debug, Deserialize)]
pub struct LocalOllamaReportRequest {
    pub device_id: String,
    #[serde(default)]
    pub models: Vec<LocalOllamaModelReport>,
    /// Client-reported reachability status (e.g. `ok` / `unreachable`).
    #[serde(default)]
    pub status: Option<String>,
    /// Unix timestamp in seconds; defaults to the server clock.
    #[serde(default)]
    pub recorded_at: Option<i64>,
}

/// Response of `POST /api/v1/local-ollama/report`.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct LocalOllamaReportResponse {
    pub ok: bool,
    pub device_id: String,
    pub models_recorded: usize,
    pub recorded_at: i64,
}

/// One model in the latest status response.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct LocalOllamaModelView {
    pub model_name: String,
    pub size_bytes: Option<i64>,
    pub vram_usage_bytes: Option<i64>,
}

/// Latest reported status of one device.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceOllamaStatus {
    pub device_id: String,
    pub recorded_at: i64,
    pub models: Vec<LocalOllamaModelView>,
}

/// Response of `GET /api/v1/local-ollama`.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct LocalOllamaStatusResponse {
    pub generated_at: String,
    pub devices: Vec<DeviceOllamaStatus>,
}

pub async fn report(
    State(state): State<AppState>,
    Json(body): Json<LocalOllamaReportRequest>,
) -> Result<(StatusCode, Json<LocalOllamaReportResponse>), ApiError> {
    let device_id = body.device_id.trim();
    if device_id.is_empty() {
        return Err(ApiError::BadRequest(
            "device_id must not be empty".to_string(),
        ));
    }
    if device_id.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "device_id must be at most 200 characters".to_string(),
        ));
    }
    if body.models.len() > MAX_MODELS_PER_REPORT {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_MODELS_PER_REPORT} models per report"
        )));
    }

    let mut models = Vec::with_capacity(body.models.len());
    for model in &body.models {
        let name = model.model_name.trim();
        if name.is_empty() {
            return Err(ApiError::BadRequest(
                "model_name must not be empty".to_string(),
            ));
        }
        if name.chars().count() > 200 {
            return Err(ApiError::BadRequest(
                "model_name must be at most 200 characters".to_string(),
            ));
        }
        if model.size_bytes.is_some_and(|value| value < 0)
            || model.vram_usage_bytes.is_some_and(|value| value < 0)
        {
            return Err(ApiError::BadRequest(
                "size_bytes and vram_usage_bytes must be >= 0".to_string(),
            ));
        }
        models.push(NewLocalOllamaModel {
            model_name: name.to_string(),
            size_bytes: model.size_bytes,
            vram_usage_bytes: model.vram_usage_bytes,
        });
    }

    let recorded_at = body
        .recorded_at
        .filter(|value| *value > 0)
        .unwrap_or_else(|| Utc::now().timestamp());
    let models_recorded =
        local_ollama::insert_report(&state.db, device_id, recorded_at, &models).await?;

    Ok((
        StatusCode::CREATED,
        Json(LocalOllamaReportResponse {
            ok: true,
            device_id: device_id.to_string(),
            models_recorded,
            recorded_at,
        }),
    ))
}

pub async fn latest(
    State(state): State<AppState>,
) -> Result<Json<LocalOllamaStatusResponse>, ApiError> {
    let rows: Vec<LocalOllamaModel> = local_ollama::latest_by_device(&state.db).await?;

    let mut grouped: BTreeMap<String, (i64, Vec<LocalOllamaModelView>)> = BTreeMap::new();
    for row in rows {
        let entry = grouped
            .entry(row.device_id)
            .or_insert_with(|| (row.recorded_at, Vec::new()));
        if row.recorded_at > entry.0 {
            entry.0 = row.recorded_at;
        }
        entry.1.push(LocalOllamaModelView {
            model_name: row.model_name,
            size_bytes: row.size_bytes,
            vram_usage_bytes: row.vram_usage_bytes,
        });
    }

    let devices = grouped
        .into_iter()
        .map(|(device_id, (recorded_at, models))| DeviceOllamaStatus {
            device_id,
            recorded_at,
            models,
        })
        .collect();

    Ok(Json(LocalOllamaStatusResponse {
        generated_at: db::now_rfc3339(),
        devices,
    }))
}
