-- Cumulative daily token total (summed like total_usage_usd) plus a flag that
-- marks rows whose tokens were estimated from USD spend.

ALTER TABLE daily_usage ADD COLUMN total_tokens INTEGER DEFAULT 0;
ALTER TABLE daily_usage ADD COLUMN is_estimated INTEGER DEFAULT 0;
