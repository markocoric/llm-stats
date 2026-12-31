-- Server-side spending budgets (Phase 3).
-- Timestamps are epoch milliseconds.

CREATE TABLE IF NOT EXISTS budgets (
    id            TEXT PRIMARY KEY,              -- UUIDv4
    provider      TEXT NOT NULL,                 -- e.g. "mistral", "ollama"
    amount        REAL NOT NULL,                 -- budget in the given currency
    currency      TEXT NOT NULL DEFAULT 'USD',
    start_balance REAL,                          -- PAYG: balance when the budget was created
    created_at    INTEGER NOT NULL               -- epoch milliseconds
);

CREATE INDEX IF NOT EXISTS idx_budgets_provider ON budgets(provider);
