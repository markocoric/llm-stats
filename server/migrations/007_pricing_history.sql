-- Historical reference prices from pricing.json, one row per provider per snapshot.

CREATE TABLE IF NOT EXISTS pricing_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    provider TEXT NOT NULL,
    avg_input_price REAL NOT NULL,
    avg_output_price REAL NOT NULL,
    recorded_at INTEGER NOT NULL -- epoch seconds
);

CREATE INDEX IF NOT EXISTS idx_pricing_history_provider ON pricing_history(provider);
CREATE INDEX IF NOT EXISTS idx_pricing_history_recorded ON pricing_history(recorded_at);
