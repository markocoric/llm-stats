//! Server-side export generation.
//!
//! Builds the JSON and sectioned CSV documents served by
//! `GET /api/v1/export`. The CSV layout mirrors the client-side fallback
//! (`android/.../ExportManager.kt`) so an export produced by an older server
//! and one produced by a newer one open the same way in a spreadsheet.

use std::collections::HashMap;
use std::str::FromStr;

use serde::Serialize;

use crate::db::accounts::Account;
use crate::db::alert_rules::AlertRule;
use crate::db::budgets::Budget;
use crate::db::snapshots::Snapshot;

/// Complete portable snapshot of server-stored data.
#[derive(Debug, Serialize, PartialEq)]
pub struct ExportDocument {
    pub exported_at: String,
    pub accounts: Vec<ExportAccount>,
    pub snapshots: Vec<ExportSnapshot>,
    pub alert_rules: Vec<AlertRule>,
    pub budgets: Vec<Budget>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ExportAccount {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub enabled: bool,
    pub sort_order: i64,
    pub tag: String,
    pub warn_threshold: Option<f64>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ExportSnapshot {
    pub account_id: String,
    pub fetched_at: String,
    pub status: String,
    pub error_message: Option<String>,
    pub unit: String,
    pub remaining: Option<f64>,
    pub limit_total: Option<f64>,
    pub used: Option<f64>,
    pub secondary_balance: Option<f64>,
    pub secondary_label: Option<String>,
    pub reset_at: Option<String>,
    pub usage_24h_usd: Option<f64>,
    pub usage_24h_tokens: Option<i64>,
}

/// Flattens repository data into one deterministic export document.
///
/// `latest` is keyed by account id; snapshots are emitted in account order so
/// repeated exports of unchanged data are byte-identical.
pub fn build_document(
    accounts: &[Account],
    latest: &HashMap<String, Snapshot>,
    alert_rules: Vec<AlertRule>,
    budgets: Vec<Budget>,
    exported_at: String,
) -> ExportDocument {
    let mut exported_accounts = Vec::with_capacity(accounts.len());
    let mut exported_snapshots = Vec::new();

    for account in accounts {
        let provider = crate::providers::ProviderKind::from_str(&account.provider)
            .map(|kind| kind.as_str().to_string())
            .unwrap_or_else(|_| account.provider.clone());

        exported_accounts.push(ExportAccount {
            id: account.id.clone(),
            label: account.label.clone(),
            provider,
            enabled: account.enabled,
            sort_order: account.sort_order,
            tag: account.tag.clone(),
            warn_threshold: account.warn_threshold,
            created_at: account.created_at.clone(),
            updated_at: account.updated_at.clone(),
        });

        if let Some(snapshot) = latest.get(&account.id) {
            exported_snapshots.push(ExportSnapshot {
                account_id: snapshot.account_id.clone(),
                fetched_at: snapshot.fetched_at.clone(),
                status: snapshot.status.clone(),
                error_message: snapshot.error_message.clone(),
                unit: snapshot.unit.clone(),
                remaining: snapshot.remaining,
                limit_total: snapshot.limit_total,
                used: snapshot.used,
                secondary_balance: snapshot.secondary_balance,
                secondary_label: snapshot.secondary_label.clone(),
                reset_at: snapshot.reset_at.clone(),
                usage_24h_usd: snapshot.usage_24h_usd,
                usage_24h_tokens: snapshot.usage_24h_tokens,
            });
        }
    }

    ExportDocument {
        exported_at,
        accounts: exported_accounts,
        snapshots: exported_snapshots,
        alert_rules,
        budgets,
    }
}

/// Renders the document as the same sectioned CSV the clients used to build.
pub fn encode_csv(document: &ExportDocument) -> String {
    let mut out = String::new();

    out.push_str("# Accounts\n");
    out.push_str(&csv_row(&["id", "label", "provider", "enabled"]));
    for account in &document.accounts {
        out.push_str(&csv_row(&[
            account.id.as_str(),
            account.label.as_str(),
            account.provider.as_str(),
            if account.enabled { "true" } else { "false" },
        ]));
    }

    out.push('\n');
    out.push_str("# Latest snapshots\n");
    out.push_str(&csv_row(&[
        "account_id",
        "fetched_at",
        "status",
        "unit",
        "remaining",
        "limit_total",
        "used",
    ]));
    for snapshot in &document.snapshots {
        out.push_str(&csv_row(&[
            snapshot.account_id.as_str(),
            snapshot.fetched_at.as_str(),
            snapshot.status.as_str(),
            snapshot.unit.as_str(),
            &optional_number(snapshot.remaining),
            &optional_number(snapshot.limit_total),
            &optional_number(snapshot.used),
        ]));
    }

    out.push('\n');
    out.push_str("# Alert rules\n");
    out.push_str(&csv_row(&[
        "id",
        "account_id",
        "type",
        "threshold",
        "enabled",
        "last_triggered_at",
    ]));
    for rule in &document.alert_rules {
        out.push_str(&csv_row(&[
            rule.id.as_str(),
            rule.account_id.as_str(),
            rule.rule_type.as_str(),
            &number(rule.threshold),
            if rule.enabled { "true" } else { "false" },
            &rule
                .last_triggered_at
                .map(|value| value.to_string())
                .unwrap_or_default(),
        ]));
    }

    out.push('\n');
    out.push_str("# Budgets\n");
    out.push_str(&csv_row(&["id", "provider", "amount", "currency"]));
    for budget in &document.budgets {
        out.push_str(&csv_row(&[
            budget.id.as_str(),
            budget.provider.as_str(),
            &number(budget.amount),
            budget.currency.as_str(),
        ]));
    }

    out
}

fn optional_number(value: Option<f64>) -> String {
    value.map(number).unwrap_or_default()
}

/// Matches the client's `Double.toString()` for whole numbers (`50.0`, not `50`)
/// so the CSV contract is stable across client and server generation.
fn number(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

fn csv_row(cells: &[&str]) -> String {
    let mut row = String::new();
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            row.push(',');
        }
        row.push_str(&csv_cell(cell));
    }
    row.push('\n');
    row
}

fn csv_cell(value: &str) -> String {
    // Formula-injection guard: a cell that starts with `=`, `+`, `-` or `@`
    // is interpreted as a formula by spreadsheet applications. Values are
    // admin-entered, but an export may be opened on another machine, so the
    // prefix is neutralized before quoting.
    let guarded = match value.chars().next() {
        Some('=' | '+' | '-' | '@') => format!("'{value}"),
        _ => value.to_string(),
    };
    let needs_quoting = guarded
        .chars()
        .any(|character| matches!(character, ',' | '"' | '\n' | '\r'));
    if needs_quoting {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cell_neutralizes_formula_prefixes() {
        assert_eq!(csv_cell("=cmd|'/C calc'!A0"), "'=cmd|'/C calc'!A0");
        assert_eq!(
            csv_cell("+HYPERLINK(\"http://evil\")"),
            "\"'+HYPERLINK(\"\"http://evil\"\")\""
        );
        assert_eq!(csv_cell("-2+3"), "'-2+3");
        assert_eq!(csv_cell("@SUM(A1:A2)"), "'@SUM(A1:A2)");
    }

    #[test]
    fn csv_cell_keeps_plain_values_untouched() {
        assert_eq!(csv_cell("Work account"), "Work account");
        assert_eq!(csv_cell("USD"), "USD");
        // Quoting still applies to cells with separators.
        assert_eq!(csv_cell("a,b"), "\"a,b\"");
        assert_eq!(csv_cell("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
