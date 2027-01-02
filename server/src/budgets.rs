//! Server-side budget evaluation (Phase 3).
//!
//! Budgets are stored per provider in `budgets`. Evaluation runs while a
//! summary is built against the latest snapshot; clients receive the resulting
//! alerts in `SummaryResponse::budget_alerts` and fall back to local evaluation
//! on older servers.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::db::budgets::Budget;
use crate::db::snapshots::Snapshot;
use crate::providers::{NormalizedSnapshot, Unit};

/// A budget whose spend has reached the configured amount.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BudgetAlert {
    pub budget_id: String,
    pub provider: String,
    pub amount: f64,
    pub spent: f64,
    pub currency: String,
    pub message: String,
}

/// Evaluates `budgets` for one account's provider against its latest snapshot.
///
/// `account_id` is accepted so per-account budgets can be introduced without
/// changing the call sites; budgets are currently keyed by provider.
pub fn evaluate_budgets(
    budgets: &[Budget],
    _account_id: &str,
    provider: &str,
    snapshot: &NormalizedSnapshot,
) -> Vec<BudgetAlert> {
    let mut alerts = Vec::new();

    let provider_budgets: Vec<&Budget> = budgets
        .iter()
        .filter(|budget| budget.provider == provider)
        .collect();

    if provider_budgets.is_empty() {
        return alerts;
    }

    let spent = calculate_spent(snapshot, provider_budgets[0]);
    if !spent.is_finite() {
        return alerts;
    }

    for budget in provider_budgets {
        if !budget.amount.is_finite() || budget.amount <= 0.0 {
            continue;
        }
        if spent >= budget.amount {
            let message = format!(
                "{} budget exceeded: {:.2} / {:.2} {}",
                provider, spent, budget.amount, budget.currency
            );
            alerts.push(BudgetAlert {
                budget_id: budget.id.clone(),
                provider: provider.to_string(),
                amount: budget.amount,
                spent,
                currency: budget.currency.clone(),
                message,
            });
        }
    }

    alerts
}

fn calculate_spent(snapshot: &NormalizedSnapshot, budget: &Budget) -> f64 {
    // Credit plans (for example Mistral and Ollama Credit) publish a limit.
    if let Some(limit_total) = snapshot.limit_total {
        if limit_total > 0.0 && limit_total.is_finite() {
            let remaining = snapshot
                .remaining
                .filter(|value| value.is_finite())
                .unwrap_or(0.0);
            return (limit_total - remaining).max(0.0);
        }
    }

    // Pay-as-you-go providers are measured as a delta from the balance when
    // the budget was created.
    if let Some(start_balance) = budget
        .start_balance
        .filter(|value| value.is_finite() && *value > 0.0)
    {
        let remaining = snapshot
            .remaining
            .filter(|value| value.is_finite())
            .unwrap_or(0.0);
        return (start_balance - remaining).max(0.0);
    }

    0.0
}

/// Projects a stored snapshot into the normalized form used by evaluation.
pub fn normalized_snapshot(snapshot: &Snapshot) -> NormalizedSnapshot {
    let raw_json = serde_json::from_str(&snapshot.raw_json).unwrap_or(Value::Null);
    NormalizedSnapshot {
        unit: parse_unit(&snapshot.unit),
        remaining: snapshot.remaining,
        limit_total: snapshot.limit_total,
        used: snapshot.used,
        secondary_balance: snapshot.secondary_balance,
        secondary_label: snapshot.secondary_label.clone(),
        reset_at: snapshot.reset_at.clone(),
        usage_24h_usd: snapshot.usage_24h_usd,
        usage_24h_tokens: snapshot.usage_24h_tokens,
        input_tokens: None,
        output_tokens: None,
        rate_limit_remaining: snapshot.rate_limit_remaining,
        rate_limit_limit: snapshot.rate_limit_limit,
        rate_limit_reset: snapshot.rate_limit_reset,
        rate_limit_remaining_requests: snapshot.rate_limit_remaining_requests,
        rate_limit_limit_requests: snapshot.rate_limit_limit_requests,
        rate_limit_remaining_tokens: snapshot.rate_limit_remaining_tokens,
        rate_limit_limit_tokens: snapshot.rate_limit_limit_tokens,
        raw_json,
    }
}

fn parse_unit(raw: &str) -> Unit {
    match raw.to_ascii_uppercase().as_str() {
        "USD" => Unit::Usd,
        "CNY" => Unit::Cny,
        "CREDITS" => Unit::Credits,
        "TOKENS" => Unit::Tokens,
        "PERCENT" => Unit::Percent,
        _ => Unit::Credits,
    }
}
