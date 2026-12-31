//! One-off backfill: recomputes `usage_24h_usd` from snapshot remaining deltas.
//!
//! Usage: `backfill_usage [path-to-local-database]`
//! When no path is given, `TURSO_DATABASE_URL` is used (local file only).

use std::collections::BTreeMap;
use std::str::FromStr;

use anyhow::{Context, Result};
use llm_stats_server::db::{accounts, daily_usage, snapshots, Database};
use llm_stats_server::poller::usage_from_remaining;
use llm_stats_server::providers::{self, ProviderKind};

#[tokio::main]
async fn main() -> Result<()> {
    let path = match std::env::args().nth(1) {
        Some(path) => path,
        None => std::env::var("TURSO_DATABASE_URL")
            .context("pass a database path or set TURSO_DATABASE_URL")?,
    };
    let path = path.trim();
    let path = path.strip_prefix("file:").unwrap_or(path);

    let db = Database::open_local(path)
        .await
        .context("open local database")?;
    let accounts = accounts::list(&db, false).await.context("list accounts")?;

    for account in accounts {
        let kind = ProviderKind::from_str(&account.provider).ok();
        let snapshots = snapshots::for_account(&db, &account.id)
            .await
            .with_context(|| format!("load snapshots for {}", account.id))?;
        let mut previous_remaining: Option<f64> = None;
        let mut previous_quotas: BTreeMap<String, Option<f64>> = BTreeMap::new();
        let mut daily_totals: BTreeMap<(String, String), f64> = BTreeMap::new();

        for snapshot in snapshots {
            let quotas = kind
                .map(|kind| providers::quota_balances(kind, &snapshot.raw_json))
                .unwrap_or_default();

            if snapshot.is_ok() {
                if !quotas.is_empty() {
                    if let Some(date) = snapshot.fetched_at.get(..10) {
                        for balance in &quotas {
                            if let Some(previous) = previous_quotas.get(&balance.quota_type) {
                                let delta = usage_from_remaining(*previous, balance.remaining)
                                    .unwrap_or(0.0);
                                if delta > 0.0 {
                                    *daily_totals
                                        .entry((date.to_string(), balance.quota_type.clone()))
                                        .or_insert(0.0) += delta;
                                }
                            }
                            previous_quotas.insert(balance.quota_type.clone(), balance.remaining);
                        }
                    }
                } else if let Some(current) = snapshot.remaining {
                    let delta =
                        usage_from_remaining(previous_remaining, Some(current)).unwrap_or(0.0);
                    if delta > 0.0 {
                        if let Some(date) = snapshot.fetched_at.get(..10) {
                            *daily_totals
                                .entry((date.to_string(), "primary".to_string()))
                                .or_insert(0.0) += delta;
                        }
                    }
                }
            }
            if snapshot.usage_24h_usd.is_some() {
                if snapshot.is_ok() && snapshot.remaining.is_some() {
                    previous_remaining = snapshot.remaining;
                }
                continue;
            }
            let usage = usage_from_remaining(previous_remaining, snapshot.remaining).unwrap_or(0.0);
            snapshots::update_usage(&db, snapshot.id, usage)
                .await
                .with_context(|| format!("update snapshot {}", snapshot.id))?;
            if snapshot.is_ok() && snapshot.remaining.is_some() {
                previous_remaining = snapshot.remaining;
            }
        }

        for ((date, quota_type), total) in daily_totals {
            daily_usage::set_quota_usage_for_date(
                &db,
                &account.id,
                &account.provider,
                Some(&quota_type),
                &date,
                total,
            )
            .await
            .with_context(|| {
                format!(
                    "update {quota_type} daily usage for {} on {}",
                    account.id, date
                )
            })?;
        }
    }

    Ok(())
}
