-- Separate daily usage rows per quota type so providers with multiple
-- independent quotas (Mistral api_budget + vibe_budget, Ollama legacy
-- session + weekly) keep their usage isolated.

ALTER TABLE daily_usage ADD COLUMN quota_type TEXT;

-- Backfill existing rows; they all belong to the primary quota.
UPDATE daily_usage SET quota_type = 'primary' WHERE quota_type IS NULL OR quota_type = '';

-- SQLite cannot drop the old UNIQUE(account_id, date) constraint in place, so
-- rebuild the table with the quota-aware uniqueness.
DROP TABLE IF EXISTS daily_usage_new;
CREATE TABLE daily_usage_new (
    id                 TEXT PRIMARY KEY,
    account_id         TEXT NOT NULL,
    provider           TEXT NOT NULL,
    date               TEXT NOT NULL,
    quota_type         TEXT NOT NULL DEFAULT 'primary',
    max_usage_24h_usd  REAL DEFAULT 0,
    total_usage_usd    REAL DEFAULT 0,
    max_usage_24h_tokens INTEGER DEFAULT 0,
    input_tokens       INTEGER DEFAULT 0,
    output_tokens      INTEGER DEFAULT 0,
    snapshot_count     INTEGER DEFAULT 0,
    created_at         INTEGER NOT NULL,
    UNIQUE(account_id, date, quota_type)
);

INSERT INTO daily_usage_new (
    id, account_id, provider, date, quota_type, max_usage_24h_usd,
    total_usage_usd, max_usage_24h_tokens, input_tokens, output_tokens,
    snapshot_count, created_at
)
SELECT
    id, account_id, provider, date, COALESCE(quota_type, 'primary'),
    COALESCE(max_usage_24h_usd, 0), COALESCE(total_usage_usd, 0),
    COALESCE(max_usage_24h_tokens, 0), COALESCE(input_tokens, 0),
    COALESCE(output_tokens, 0), COALESCE(snapshot_count, 0), created_at
FROM daily_usage;

DROP TABLE daily_usage;
ALTER TABLE daily_usage_new RENAME TO daily_usage;

CREATE INDEX IF NOT EXISTS idx_daily_usage_date ON daily_usage(date);
CREATE INDEX IF NOT EXISTS idx_daily_usage_account ON daily_usage(account_id);
CREATE INDEX IF NOT EXISTS idx_daily_usage_account_date ON daily_usage(account_id, date);
CREATE INDEX IF NOT EXISTS idx_daily_usage_quota_type ON daily_usage(account_id, date, quota_type);
