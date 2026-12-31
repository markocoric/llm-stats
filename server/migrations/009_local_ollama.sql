-- Local Ollama status reports pushed by clients on the LAN.
-- The server is in the cloud; the Android client polls its local Ollama
-- instance and reports the observed models here.
CREATE TABLE IF NOT EXISTS local_ollama_stats (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL,
    model_name TEXT NOT NULL,
    size_bytes INTEGER,
    vram_usage_bytes INTEGER,
    recorded_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_local_ollama_device_time
    ON local_ollama_stats(device_id, recorded_at DESC);
