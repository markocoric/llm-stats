//! Account repository.

use libsql::params;
use serde_json::Value;
use uuid::Uuid;

use super::{now_rfc3339, Database, DbError};

const ACCOUNT_COLUMNS: &str = "id, label, provider, encrypted_secret, config_json, \
     warn_threshold, enabled, sort_order, created_at, updated_at, COALESCE(tag, 'Personal') AS tag, \
     plan_id, conversion_rate, api_conversion_rate, vibe_conversion_rate";

/// Hard cap on stored accounts. Bounds database growth and the number of
/// provider calls / CLI processes a single deployment can spawn.
pub const MAX_ACCOUNTS: i64 = 64;

/// A stored subscription account (server-internal representation).
///
/// `Debug` is intentionally not derived: the struct carries the encrypted
/// provider secret and must never be printed wholesale.
#[derive(Clone)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub provider: String,
    pub encrypted_secret: String,
    pub config_json: String,
    pub warn_threshold: Option<f64>,
    pub enabled: bool,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
    pub tag: String,
    /// Selected subscription plan id (e.g. `payg`, `starter`).
    pub plan_id: Option<String>,
    /// USD spend implied by one USD of remaining balance (`cost / credits`).
    pub conversion_rate: Option<f64>,
    /// Mistral API credit conversion factor.
    pub api_conversion_rate: Option<f64>,
    /// Mistral Vibe credit conversion factor.
    pub vibe_conversion_rate: Option<f64>,
}

impl Account {
    /// Parses the stored provider-specific configuration object.
    pub fn parse_config(&self) -> Result<Value, serde_json::Error> {
        serde_json::from_str(&self.config_json)
    }
}

/// Fields accepted when creating a new account.
#[derive(Clone)]
pub struct NewAccount {
    pub label: String,
    pub provider: String,
    pub encrypted_secret: String,
    pub config_json: String,
    pub warn_threshold: Option<f64>,
    pub sort_order: i64,
    /// Account tag, e.g. `Personal` or `Work`.
    pub tag: String,
    /// Selected subscription plan id, if any.
    pub plan_id: Option<String>,
    /// Conversion rate resolved from the plan catalog.
    pub conversion_rate: Option<f64>,
    /// Mistral API credit conversion factor.
    pub api_conversion_rate: Option<f64>,
    /// Mistral Vibe credit conversion factor.
    pub vibe_conversion_rate: Option<f64>,
}

/// Mutable fields for an account update. `None` means "leave unchanged";
/// `warn_threshold` uses a nested option so it can be explicitly cleared.
#[derive(Clone, Default)]
pub struct AccountChanges {
    pub label: Option<String>,
    pub encrypted_secret: Option<String>,
    pub config_json: Option<String>,
    pub warn_threshold: Option<Option<f64>>,
    pub enabled: Option<bool>,
    pub sort_order: Option<i64>,
    pub tag: Option<String>,
    pub plan_id: Option<String>,
    pub conversion_rate: Option<Option<f64>>,
    pub api_conversion_rate: Option<Option<f64>>,
    pub vibe_conversion_rate: Option<Option<f64>>,
}

pub async fn list(db: &Database, enabled_only: bool) -> Result<Vec<Account>, DbError> {
    let sql = if enabled_only {
        format!(
            "SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE enabled = 1 \
             ORDER BY sort_order ASC, created_at ASC"
        )
    } else {
        format!("SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY sort_order ASC, created_at ASC")
    };

    let mut rows = db.conn().query(&sql, ()).await?;
    let mut accounts = Vec::new();
    while let Some(row) = rows.next().await? {
        accounts.push(row_to_account(&row)?);
    }
    Ok(accounts)
}

pub async fn get(db: &Database, id: &str) -> Result<Option<Account>, DbError> {
    let sql = format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ? LIMIT 1");
    let mut rows = db.conn().query(&sql, params![id.to_string()]).await?;
    match rows.next().await? {
        Some(row) => Ok(Some(row_to_account(&row)?)),
        None => Ok(None),
    }
}

pub async fn create(db: &Database, new: NewAccount) -> Result<Account, DbError> {
    let now = now_rfc3339();
    let account = Account {
        id: Uuid::new_v4().to_string(),
        label: new.label,
        provider: new.provider,
        encrypted_secret: new.encrypted_secret,
        config_json: new.config_json,
        warn_threshold: new.warn_threshold,
        enabled: true,
        sort_order: new.sort_order,
        created_at: now.clone(),
        updated_at: now,
        tag: new.tag,
        plan_id: new.plan_id,
        conversion_rate: new.conversion_rate,
        api_conversion_rate: new.api_conversion_rate,
        vibe_conversion_rate: new.vibe_conversion_rate,
    };

    // Atomic conditional insert: the count check and the insert happen in a
    // single statement, so parallel creates cannot race past the cap.
    let affected = db
        .conn()
        .execute(
            "INSERT INTO accounts \
             (id, label, provider, encrypted_secret, config_json, warn_threshold, enabled, sort_order, created_at, updated_at, tag, \
              plan_id, conversion_rate, api_conversion_rate, vibe_conversion_rate) \
             SELECT ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ? \
             WHERE (SELECT COUNT(*) FROM accounts) < ?",
            params![
                account.id.clone(),
                account.label.clone(),
                account.provider.clone(),
                account.encrypted_secret.clone(),
                account.config_json.clone(),
                account.warn_threshold,
                bool_to_i64(account.enabled),
                account.sort_order,
                account.created_at.clone(),
                account.updated_at.clone(),
                account.tag.clone(),
                account.plan_id.clone(),
                account.conversion_rate,
                account.api_conversion_rate,
                account.vibe_conversion_rate,
                MAX_ACCOUNTS,
            ],
        )
        .await?;

    if affected == 0 {
        return Err(DbError::LimitReached);
    }

    Ok(account)
}

pub async fn update(
    db: &Database,
    id: &str,
    changes: AccountChanges,
) -> Result<Option<Account>, DbError> {
    let mut account = match get(db, id).await? {
        Some(account) => account,
        None => return Ok(None),
    };

    if let Some(label) = changes.label {
        account.label = label;
    }
    if let Some(secret) = changes.encrypted_secret {
        account.encrypted_secret = secret;
    }
    if let Some(config_json) = changes.config_json {
        account.config_json = config_json;
    }
    if let Some(threshold) = changes.warn_threshold {
        account.warn_threshold = threshold;
    }
    if let Some(enabled) = changes.enabled {
        account.enabled = enabled;
    }
    if let Some(sort_order) = changes.sort_order {
        account.sort_order = sort_order;
    }
    if let Some(tag) = changes.tag {
        account.tag = tag;
    }
    if let Some(plan_id) = changes.plan_id {
        account.plan_id = Some(plan_id);
    }
    if let Some(rate) = changes.conversion_rate {
        account.conversion_rate = rate;
    }
    if let Some(rate) = changes.api_conversion_rate {
        account.api_conversion_rate = rate;
    }
    if let Some(rate) = changes.vibe_conversion_rate {
        account.vibe_conversion_rate = rate;
    }
    account.updated_at = now_rfc3339();

    db.conn()
        .execute(
            "UPDATE accounts SET label = ?, encrypted_secret = ?, config_json = ?, \
             warn_threshold = ?, enabled = ?, sort_order = ?, updated_at = ?, tag = ?, \
             plan_id = ?, conversion_rate = ?, api_conversion_rate = ?, vibe_conversion_rate = ? \
             WHERE id = ?",
            params![
                account.label.clone(),
                account.encrypted_secret.clone(),
                account.config_json.clone(),
                account.warn_threshold,
                bool_to_i64(account.enabled),
                account.sort_order,
                account.updated_at.clone(),
                account.tag.clone(),
                account.plan_id.clone(),
                account.conversion_rate,
                account.api_conversion_rate,
                account.vibe_conversion_rate,
                account.id.clone(),
            ],
        )
        .await?;

    Ok(Some(account))
}

pub async fn delete(db: &Database, id: &str) -> Result<bool, DbError> {
    if get(db, id).await?.is_none() {
        return Ok(false);
    }

    // Explicit cascade so we do not depend on the SQLite foreign_keys pragma.
    db.conn()
        .execute(
            "DELETE FROM snapshots WHERE account_id = ?",
            params![id.to_string()],
        )
        .await?;
    db.conn()
        .execute(
            "DELETE FROM alert_rules WHERE account_id = ?",
            params![id.to_string()],
        )
        .await?;
    db.conn()
        .execute(
            "DELETE FROM daily_usage WHERE account_id = ?",
            params![id.to_string()],
        )
        .await?;
    db.conn()
        .execute("DELETE FROM accounts WHERE id = ?", params![id.to_string()])
        .await?;
    Ok(true)
}

fn bool_to_i64(value: bool) -> i64 {
    if value {
        1
    } else {
        0
    }
}

fn row_to_account(row: &libsql::Row) -> Result<Account, DbError> {
    Ok(Account {
        id: row.get(0)?,
        label: row.get(1)?,
        provider: row.get(2)?,
        encrypted_secret: row.get(3)?,
        config_json: row.get(4)?,
        warn_threshold: row.get(5)?,
        enabled: row.get::<i64>(6)? != 0,
        sort_order: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        tag: row.get(10)?,
        plan_id: row.get(11)?,
        conversion_rate: row.get(12)?,
        api_conversion_rate: row.get(13)?,
        vibe_conversion_rate: row.get(14)?,
    })
}
