-- Provider rate limit headers captured alongside each snapshot.

ALTER TABLE snapshots ADD COLUMN rate_limit_remaining INTEGER;
ALTER TABLE snapshots ADD COLUMN rate_limit_limit INTEGER;
ALTER TABLE snapshots ADD COLUMN rate_limit_reset INTEGER;
