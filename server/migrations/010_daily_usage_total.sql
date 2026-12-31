-- Cumulative spend observed during the day, summed from repeated quota drops.

ALTER TABLE daily_usage ADD COLUMN total_usage_usd REAL DEFAULT 0;
