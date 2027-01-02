-- Request (RPM) and token (TPM) rate limit headers captured from provider responses.

ALTER TABLE snapshots ADD COLUMN rate_limit_remaining_requests INTEGER;
ALTER TABLE snapshots ADD COLUMN rate_limit_limit_requests INTEGER;
ALTER TABLE snapshots ADD COLUMN rate_limit_remaining_tokens INTEGER;
ALTER TABLE snapshots ADD COLUMN rate_limit_limit_tokens INTEGER;
