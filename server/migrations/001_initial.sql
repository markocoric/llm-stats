-- llm-stats initial schema (Turso / libSQL).
-- All timestamps are RFC3339 UTC strings; all booleans are INTEGER 0/1.

CREATE TABLE IF NOT EXISTS accounts (
    id                TEXT PRIMARY KEY,              -- UUIDv4
    label             TEXT NOT NULL,                 -- e.g. "Ollama Personal"
    provider          TEXT NOT NULL,                 -- 'ollama' | 'deepseek' | 'qwen_token_plan'
    encrypted_secret  TEXT NOT NULL,                 -- base64(nonce || ciphertext) via AES-256-GCM
    config_json       TEXT NOT NULL DEFAULT '{}',    -- provider-specific options
    warn_threshold    REAL,                          -- optional low-balance / low-percent warning threshold
    enabled           INTEGER NOT NULL DEFAULT 1,
    sort_order        INTEGER NOT NULL DEFAULT 0,
    created_at        TEXT NOT NULL,                 -- RFC3339 UTC
    updated_at        TEXT NOT NULL                  -- RFC3339 UTC
);

CREATE TABLE IF NOT EXISTS snapshots (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id        TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    fetched_at        TEXT NOT NULL,                 -- RFC3339 UTC
    status            TEXT NOT NULL,                 -- 'ok' | 'error'
    error_message     TEXT,

    -- Normalized primary metric (remaining USD, remaining credits, or remaining %)
    unit              TEXT NOT NULL,                 -- 'USD' | 'CNY' | 'CREDITS' | 'PERCENT'
    remaining         REAL,
    limit_total       REAL,
    used              REAL,
    secondary_balance REAL,
    secondary_label   TEXT,
    reset_at          TEXT,                          -- RFC3339 UTC

    -- 24h usage summary (populated for Ollama; computed from snapshot deltas for others)
    usage_24h_usd     REAL,
    usage_24h_tokens  INTEGER,

    raw_json          TEXT NOT NULL                  -- full raw provider payload
);

CREATE INDEX IF NOT EXISTS idx_snapshots_account_time
    ON snapshots(account_id, fetched_at DESC);

CREATE INDEX IF NOT EXISTS idx_accounts_enabled_sort
    ON accounts(enabled, sort_order, created_at);
