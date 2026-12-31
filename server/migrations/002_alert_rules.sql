-- Server-side alert rules (Phase 2).
-- Timestamps are epoch milliseconds; booleans are INTEGER 0/1.

CREATE TABLE IF NOT EXISTS alert_rules (
    id                TEXT PRIMARY KEY,              -- UUIDv4
    account_id        TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    rule_type         TEXT NOT NULL,                 -- 'percent_threshold' | 'quota_exhausted' | 'budget_exceeded'
    threshold         REAL NOT NULL,
    enabled           INTEGER NOT NULL DEFAULT 1,
    last_triggered_at INTEGER                        -- epoch milliseconds
);

CREATE INDEX IF NOT EXISTS idx_alert_rules_account
    ON alert_rules(account_id);
