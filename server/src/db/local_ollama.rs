//! Local Ollama statistics reported by LAN clients.

use libsql::params;

use super::{Database, DbError};

/// One reported local Ollama model.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLocalOllamaModel {
    pub model_name: String,
    pub size_bytes: Option<i64>,
    pub vram_usage_bytes: Option<i64>,
}

/// One stored latest-status row.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalOllamaModel {
    pub device_id: String,
    pub model_name: String,
    pub size_bytes: Option<i64>,
    pub vram_usage_bytes: Option<i64>,
    pub recorded_at: i64,
}

/// Stores one report batch atomically (one row per model).
pub async fn insert_report(
    db: &Database,
    device_id: &str,
    recorded_at: i64,
    models: &[NewLocalOllamaModel],
) -> Result<usize, DbError> {
    for model in models {
        db.conn()
            .execute(
                "INSERT INTO local_ollama_stats \
                 (device_id, model_name, size_bytes, vram_usage_bytes, recorded_at) \
                 VALUES (?, ?, ?, ?, ?)",
                params![
                    device_id.to_string(),
                    model.model_name.clone(),
                    model.size_bytes,
                    model.vram_usage_bytes,
                    recorded_at,
                ],
            )
            .await?;
    }
    Ok(models.len())
}

/// Returns the latest report per device, ordered by device id and model name.
///
/// A device's latest batch is identified by its maximum `recorded_at`; earlier
/// batches are ignored so a removed model disappears from the current status.
pub async fn latest_by_device(db: &Database) -> Result<Vec<LocalOllamaModel>, DbError> {
    let mut rows = db
        .conn()
        .query(
            "SELECT s.device_id, s.model_name, s.size_bytes, s.vram_usage_bytes, s.recorded_at \
             FROM local_ollama_stats s \
             JOIN ( \
                SELECT device_id, MAX(recorded_at) AS max_recorded \
                FROM local_ollama_stats GROUP BY device_id \
             ) m ON s.device_id = m.device_id AND s.recorded_at = m.max_recorded \
             ORDER BY s.device_id ASC, s.recorded_at DESC, s.id DESC, s.model_name ASC",
            (),
        )
        .await?;

    let mut models = Vec::new();
    let mut seen: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    while let Some(row) = rows.next().await? {
        let device_id: String = row.get(0)?;
        let model_name: String = row.get(1)?;
        if !seen.insert((device_id.clone(), model_name.clone())) {
            continue;
        }
        models.push(LocalOllamaModel {
            device_id,
            model_name,
            size_bytes: row.get(2)?,
            vram_usage_bytes: row.get(3)?,
            recorded_at: row.get(4)?,
        });
    }
    models.sort_by(|left, right| {
        left.device_id
            .cmp(&right.device_id)
            .then_with(|| left.model_name.cmp(&right.model_name))
    });
    Ok(models)
}
