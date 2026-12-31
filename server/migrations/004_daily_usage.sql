-- Materialized daily usage aggregates.
-- One row per account per UTC day, holding the highest 24h reading observed.

CREATE TABLE IF NOT EXISTS daily_usage (
    id                 TEXT PRIMARY KEY,
    account_id         TEXT NOT NULL,
    provider           TEXT NOT NULL,
    date               TEXT NOT NULL,              -- YYYY-MM-DD (UTC)
    max_usage_24h_usd  REAL DEFAULT 0,
    max_usage_24h_tokens INTEGER DEFAULT 0,
    snapshot_count     INTEGER DEFAULT 0,
    created_at         INTEGER NOT NULL,           -- epoch milliseconds
    UNIQUE(account_id, date)
);

CREATE INDEX IF NOT EXISTS idx_daily_usage_date ON daily_usage(date);
CREATE INDEX IF NOT EXISTS idx_daily_usage_account ON daily_usage(account_id);
CREATE INDEX IF NOT EXISTS idx_daily_usage_account_date ON daily_usage(account_id, date);
