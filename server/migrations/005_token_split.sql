-- Split 24h token usage into input and output where the provider exposes it.

ALTER TABLE daily_usage ADD COLUMN input_tokens INTEGER DEFAULT 0;
ALTER TABLE daily_usage ADD COLUMN output_tokens INTEGER DEFAULT 0;
