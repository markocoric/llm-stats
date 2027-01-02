//! Background poller: periodic snapshots, on-demand refreshes and retention.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use parking_lot::Mutex;
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use zeroize::Zeroizing;

use crate::alerts;
use crate::config::Config;
use crate::crypto::SecretCipher;
use crate::db::accounts::{self, Account};
use crate::db::daily_usage;
use crate::db::snapshots::{self, NewSnapshot, STATUS_ERROR, STATUS_OK};
use crate::db::{self, Database};
use crate::pricing;
use crate::providers::{self, ProviderKind, Unit};

/// Maximum number of provider calls in flight at once.
pub const MAX_CONCURRENT_POLLS: usize = 5;

/// Derives 24h usage from the drop in remaining quota between two snapshots.
///
/// A rise in remaining means the quota reset (or was topped up), and any
/// missing reading breaks the delta, so both cases yield zero usage. When
/// there is no previous snapshot the caller also gets zero (backward
/// compatible).
pub fn usage_from_remaining(
    previous_remaining: Option<f64>,
    current_remaining: Option<f64>,
) -> Option<f64> {
    match (previous_remaining, current_remaining) {
        (Some(previous), Some(current))
            if previous.is_finite() && current.is_finite() && previous > current =>
        {
            Some(previous - current)
        }
        _ => Some(0.0),
    }
}

/// Computes spend deltas per independently tracked quota type.
///
/// Providers with a single quota return an empty list so the caller falls back
/// to the primary `remaining` delta. Providers with multiple quotas each yield
/// their own delta, which keeps independent budgets from being summed.
pub fn quota_usage_deltas(
    kind: ProviderKind,
    previous_raw: Option<&str>,
    current_raw: &str,
) -> Vec<(String, f64)> {
    let current = providers::quota_balances(kind, current_raw);
    if current.is_empty() {
        return Vec::new();
    }
    let previous = previous_raw
        .map(|raw| providers::quota_balances(kind, raw))
        .unwrap_or_default();

    current
        .into_iter()
        .filter_map(|balance| {
            let previous_remaining = previous
                .iter()
                .find(|candidate| candidate.quota_type == balance.quota_type)
                .and_then(|candidate| candidate.remaining);
            let delta = usage_from_remaining(previous_remaining, balance.remaining).unwrap_or(0.0);
            (delta > 0.0).then_some((balance.quota_type, delta))
        })
        .collect()
}

/// Resolves the token delta to record for a positive USD spend delta.
///
/// Actual token readings take precedence. When the provider did not report
/// tokens, the delta is estimated from USD spend using `pricing.json`. The
/// boolean is `true` only when the returned tokens are an estimate.
pub fn resolve_usage_tokens(
    provider: &str,
    usage_usd: f64,
    actual_tokens: Option<i64>,
) -> (i64, bool) {
    let actual = actual_tokens.unwrap_or(0).max(0);
    if actual > 0 {
        return (actual, false);
    }
    let estimated = pricing::estimate_tokens_from_usd(provider, usage_usd).max(0);
    (estimated, estimated > 0)
}

/// Outcome of an on-demand refresh request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshOutcome {
    Refreshed { success: bool },
    Throttled { retry_after_secs: u64 },
    NotFound,
    Disabled,
    Failed,
}

/// Outcome of a full refresh request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshAllOutcome {
    Refreshed,
    Throttled { retry_after_secs: u64 },
}

/// Owns the periodic polling loop and the refresh throttle.
pub struct Poller {
    db: Database,
    cipher: Arc<SecretCipher>,
    config: Arc<Config>,
    http: reqwest::Client,
    throttle: Mutex<HashMap<String, Instant>>,
    last_full_refresh: Mutex<Option<Instant>>,
    tracker: TaskTracker,
    /// Bounds fire-and-forget refreshes so bulk account creation cannot spawn
    /// an unbounded number of concurrent provider calls / CLI processes.
    background_permits: Arc<tokio::sync::Semaphore>,
}

impl Poller {
    pub fn new(
        db: Database,
        cipher: Arc<SecretCipher>,
        config: Arc<Config>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            db,
            cipher,
            config,
            http,
            throttle: Mutex::new(HashMap::new()),
            last_full_refresh: Mutex::new(None),
            tracker: TaskTracker::new(),
            background_permits: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_POLLS)),
        }
    }

    /// Runs until `cancel` is triggered. The first poll happens immediately.
    pub async fn run(self: Arc<Self>, cancel: CancellationToken) {
        let mut poll_interval = tokio::time::interval(self.config.poll_interval);
        poll_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        // INVARIANT: compile-time constant (one day in seconds); cannot overflow.
        let mut retention_interval = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
        retention_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                _ = poll_interval.tick() => {
                    self.clone().poll_all().await;
                }
                _ = retention_interval.tick() => {
                    self.clone().prune().await;
                }
            }
        }

        tracing::info!("poller loop stopped");
    }

    /// Polls every enabled account concurrently, isolating failures.
    pub async fn poll_all(self: &Arc<Self>) {
        let accounts = match accounts::list(&self.db, true).await {
            Ok(accounts) => accounts,
            Err(error) => {
                tracing::error!(%error, "failed to list accounts for polling");
                return;
            }
        };

        if accounts.is_empty() {
            tracing::debug!("no enabled accounts to poll");
            return;
        }

        let total = accounts.len();
        let outcomes: Vec<bool> = futures::stream::iter(accounts)
            .map(|account| {
                let poller = Arc::clone(self);
                async move { poller.poll_account(&account).await }
            })
            .buffer_unordered(MAX_CONCURRENT_POLLS)
            .collect()
            .await;

        let succeeded = outcomes.iter().filter(|ok| **ok).count();
        tracing::info!(
            total,
            succeeded,
            failed = total.saturating_sub(succeeded),
            "poll cycle finished"
        );
    }

    /// Fetches one account and stores either an ok or an error snapshot.
    /// Returns `true` when an ok snapshot was persisted.
    async fn poll_account(&self, account: &Account) -> bool {
        let kind = match ProviderKind::from_str(&account.provider) {
            Ok(kind) => kind,
            Err(message) => {
                self.record_error(account, Unit::Usd, message).await;
                return false;
            }
        };

        let secret = match self.cipher.decrypt(&account.encrypted_secret) {
            Ok(secret) => Zeroizing::new(secret),
            Err(error) => {
                self.record_error(
                    account,
                    kind.default_unit(),
                    format!("secret decryption failed: {error}"),
                )
                .await;
                return false;
            }
        };

        let config = match account.parse_config() {
            Ok(Value::Object(map)) => Value::Object(map),
            Ok(_) => {
                tracing::warn!(
                    account_id = %account.id,
                    "config_json is not an object; using defaults"
                );
                Value::Object(Map::new())
            }
            Err(error) => {
                tracing::warn!(
                    account_id = %account.id,
                    %error,
                    "config_json is invalid; using defaults"
                );
                Value::Object(Map::new())
            }
        };

        let fetch = providers::fetch(&self.http, kind, secret.as_str(), &config);
        let result = match tokio::time::timeout(self.config.http_request_timeout, fetch).await {
            Ok(result) => result,
            Err(_) => {
                self.record_error(
                    account,
                    kind.default_unit(),
                    format!(
                        "provider request timed out after {}s",
                        self.config.http_request_timeout.as_secs()
                    ),
                )
                .await;
                return false;
            }
        };

        let normalized = match result {
            Ok(normalized) => normalized,
            Err(error) => {
                self.record_error(account, kind.default_unit(), error.to_string())
                    .await;
                return false;
            }
        };

        // Providers without an explicit 24h spend reading report only their
        // remaining quota. Derive usage from the drop since the previous
        // snapshot; a rise means the quota reset, so it counts as zero.
        let previous = match snapshots::latest_for_account(&self.db, &account.id).await {
            Ok(previous) => previous,
            Err(error) => {
                tracing::warn!(
                    account_id = %account.id,
                    %error,
                    "failed to load previous snapshot for usage delta"
                );
                None
            }
        };
        let derived_usage_24h_usd = usage_from_remaining(
            previous.as_ref().and_then(|snapshot| snapshot.remaining),
            normalized.remaining,
        );
        let usage_24h_usd = normalized.usage_24h_usd.or(derived_usage_24h_usd);
        let raw_json = normalized.raw_json.to_string();
        let quota_deltas = quota_usage_deltas(
            kind,
            previous.as_ref().map(|snapshot| snapshot.raw_json.as_str()),
            &raw_json,
        );

        let snapshot = NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_OK.to_string(),
            error_message: None,
            unit: normalized.unit.as_str().to_string(),
            remaining: normalized.remaining,
            limit_total: normalized.limit_total,
            used: normalized.used,
            secondary_balance: normalized.secondary_balance,
            secondary_label: normalized.secondary_label.clone(),
            reset_at: normalized.reset_at.clone(),
            usage_24h_usd,
            usage_24h_tokens: normalized.usage_24h_tokens,
            rate_limit_remaining: normalized.rate_limit_remaining,
            rate_limit_limit: normalized.rate_limit_limit,
            rate_limit_reset: normalized.rate_limit_reset,
            rate_limit_remaining_requests: normalized.rate_limit_remaining_requests,
            rate_limit_limit_requests: normalized.rate_limit_limit_requests,
            rate_limit_remaining_tokens: normalized.rate_limit_remaining_tokens,
            rate_limit_limit_tokens: normalized.rate_limit_limit_tokens,
            raw_json,
        };

        match snapshots::insert(&self.db, &snapshot).await {
            Ok(()) => {
                // Every positive drop in remaining is spend that happened now,
                // even if the provider later resets its quota. Providers with
                // multiple independent quotas write one row per quota type.
                if quota_deltas.is_empty() {
                    let remaining_drop_usd = derived_usage_24h_usd.unwrap_or(0.0);
                    if remaining_drop_usd > 0.0 {
                        let (tokens, is_estimated) = resolve_usage_tokens(
                            &account.provider,
                            remaining_drop_usd,
                            snapshot.usage_24h_tokens,
                        );
                        if let Err(error) = daily_usage::increment_total_usage(
                            &self.db,
                            &account.id,
                            &account.provider,
                            None,
                            remaining_drop_usd,
                            tokens,
                            is_estimated,
                        )
                        .await
                        {
                            tracing::error!(
                                account_id = %account.id,
                                %error,
                                "failed to increment total daily usage"
                            );
                        }
                    }
                } else {
                    for (quota_type, delta) in quota_deltas {
                        let (tokens, is_estimated) = resolve_usage_tokens(
                            &account.provider,
                            delta,
                            snapshot.usage_24h_tokens,
                        );
                        if let Err(error) = daily_usage::increment_total_usage(
                            &self.db,
                            &account.id,
                            &account.provider,
                            Some(&quota_type),
                            delta,
                            tokens,
                            is_estimated,
                        )
                        .await
                        {
                            tracing::error!(
                                account_id = %account.id,
                                %quota_type,
                                %error,
                                "failed to increment quota daily usage"
                            );
                        }
                    }
                }
                let split_total = match (normalized.input_tokens, normalized.output_tokens) {
                    (Some(input), Some(output)) => {
                        input.checked_add(output).filter(|total| *total >= 0)
                    }
                    (Some(input), None) => Some(input.max(0)),
                    (None, Some(output)) => Some(output.max(0)),
                    (None, None) => None,
                };
                let (aggregate_tokens, aggregate_estimated) = match snapshot.usage_24h_tokens {
                    Some(tokens) => (Some(tokens.max(0)), false),
                    None if split_total.is_some() => (split_total, false),
                    None => {
                        let estimated = pricing::estimate_tokens_from_usd(
                            &account.provider,
                            snapshot.usage_24h_usd.unwrap_or(0.0),
                        );
                        ((estimated > 0).then_some(estimated), estimated > 0)
                    }
                };
                let (split_input, split_output) = if aggregate_estimated {
                    (None, None)
                } else {
                    (normalized.input_tokens, normalized.output_tokens)
                };
                if let Err(error) = daily_usage::upsert_daily_usage_with_estimation(
                    &self.db,
                    &account.id,
                    &account.provider,
                    snapshot.usage_24h_usd,
                    aggregate_tokens,
                    split_input,
                    split_output,
                    aggregate_estimated,
                )
                .await
                {
                    tracing::error!(
                        account_id = %account.id,
                        %error,
                        "failed to update daily usage aggregate"
                    );
                }
                tracing::info!(
                    account_id = %account.id,
                    provider = %account.provider,
                    unit = %snapshot.unit,
                    remaining = ?snapshot.remaining,
                    "snapshot stored"
                );
                match alerts::evaluate_alerts(&self.db, &account.id, &normalized).await {
                    Ok(triggered) => {
                        if !triggered.is_empty() {
                            tracing::info!(
                                account_id = %account.id,
                                alerts = triggered.len(),
                                "alerts triggered"
                            );
                        }
                    }
                    Err(error) => {
                        tracing::error!(
                            account_id = %account.id,
                            %error,
                            "failed to evaluate alert rules"
                        );
                    }
                }
                true
            }
            Err(error) => {
                tracing::error!(
                    account_id = %account.id,
                    %error,
                    "failed to persist snapshot"
                );
                false
            }
        }
    }

    async fn record_error(&self, account: &Account, unit: Unit, message: impl Into<String>) {
        let message = message.into();
        tracing::warn!(
            account_id = %account.id,
            provider = %account.provider,
            error_message = %message,
            "provider poll failed"
        );

        let snapshot = NewSnapshot {
            account_id: account.id.clone(),
            fetched_at: db::now_rfc3339(),
            status: STATUS_ERROR.to_string(),
            error_message: Some(message.clone()),
            unit: unit.as_str().to_string(),
            remaining: None,
            limit_total: None,
            used: None,
            secondary_balance: None,
            secondary_label: None,
            reset_at: None,
            usage_24h_usd: None,
            usage_24h_tokens: None,
            rate_limit_remaining: None,
            rate_limit_limit: None,
            rate_limit_reset: None,
            rate_limit_remaining_requests: None,
            rate_limit_limit_requests: None,
            rate_limit_remaining_tokens: None,
            rate_limit_limit_tokens: None,
            raw_json: json!({ "error": message }).to_string(),
        };

        if let Err(error) = snapshots::insert(&self.db, &snapshot).await {
            tracing::error!(
                account_id = %account.id,
                %error,
                "failed to persist error snapshot"
            );
        }
    }

    /// Refreshes a single account synchronously, honouring the throttle.
    pub async fn refresh_account(self: &Arc<Self>, id: &str) -> RefreshOutcome {
        let account = match accounts::get(&self.db, id).await {
            Ok(Some(account)) => account,
            Ok(None) => return RefreshOutcome::NotFound,
            Err(error) => {
                tracing::error!(%error, account_id = %id, "failed to load account");
                return RefreshOutcome::Failed;
            }
        };

        if !account.enabled {
            return RefreshOutcome::Disabled;
        }

        if let Err(retry_after_secs) = self.reserve(id) {
            return RefreshOutcome::Throttled { retry_after_secs };
        }

        let success = self.poll_account(&account).await;
        RefreshOutcome::Refreshed { success }
    }

    /// Refreshes every enabled account synchronously and returns once all
    /// provider calls finish. A single 15s provider timeout bounds each call;
    /// with `MAX_CONCURRENT_POLLS` in flight this is sized for a personal
    /// deployment (a handful of accounts).
    pub async fn refresh_all(self: &Arc<Self>) -> RefreshAllOutcome {
        let now = Instant::now();
        {
            let mut last = self.last_full_refresh.lock();
            if let Some(previous) = *last {
                let elapsed = now.saturating_duration_since(previous);
                if elapsed < self.config.refresh_throttle {
                    let wait = self
                        .config
                        .refresh_throttle
                        .checked_sub(elapsed)
                        .unwrap_or_default();
                    return RefreshAllOutcome::Throttled {
                        retry_after_secs: wait.as_secs().saturating_add(1),
                    };
                }
            }
            *last = Some(now);
        }

        self.poll_all().await;
        RefreshAllOutcome::Refreshed
    }

    /// Fire-and-forget refresh used after account creation/rotation.
    ///
    /// Bounded by a semaphore: when all permits are busy the immediate
    /// refresh is skipped and the regular poll cycle picks the account up.
    /// The outcome is logged inside the poller, so it is intentionally ignored.
    pub fn spawn_refresh_account(self: &Arc<Self>, id: String) {
        let Ok(permit) = Arc::clone(&self.background_permits).try_acquire_owned() else {
            tracing::debug!(
                account_id = %id,
                "background refresh deferred to the next poll cycle"
            );
            return;
        };
        let poller = Arc::clone(self);
        self.tracker.spawn(async move {
            let _permit = permit;
            // Intentional discard: refresh_account logs its own outcome, and
            // the periodic poll cycle retries anything that failed here.
            let _ = poller.refresh_account(&id).await;
        });
    }

    /// Closes the tracker and waits for in-flight background refreshes.
    pub async fn wait_background(&self) {
        self.tracker.close();
        self.tracker.wait().await;
    }

    /// Per-account throttle. `Err` carries the suggested `Retry-After`.
    fn reserve(&self, id: &str) -> Result<(), u64> {
        let now = Instant::now();
        let mut throttle = self.throttle.lock();

        if throttle.len() > 256 {
            let ttl = self
                .config
                .refresh_throttle
                .checked_mul(4)
                .unwrap_or(Duration::from_secs(60));
            throttle.retain(|_, last| now.saturating_duration_since(*last) < ttl);
        }

        if let Some(last) = throttle.get(id) {
            let elapsed = now.saturating_duration_since(*last);
            if elapsed < self.config.refresh_throttle {
                let wait = self
                    .config
                    .refresh_throttle
                    .checked_sub(elapsed)
                    .unwrap_or_default();
                return Err(wait.as_secs().saturating_add(1));
            }
        }

        throttle.insert(id.to_string(), now);
        Ok(())
    }

    async fn prune(&self) {
        let cutoff = db::rfc3339_days_ago(self.config.snapshot_retention_days);
        match snapshots::prune_before(&self.db, &cutoff).await {
            Ok(removed) => {
                tracing::info!(removed, cutoff = %cutoff, "pruned old snapshots");
            }
            Err(error) => {
                tracing::error!(%error, "failed to prune old snapshots");
            }
        }
    }
}
