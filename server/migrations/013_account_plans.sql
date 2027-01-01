-- Subscription plan selection per account, with conversion rates resolved
-- from the server plan catalog when the account is created or updated.

ALTER TABLE accounts ADD COLUMN plan_id TEXT;
ALTER TABLE accounts ADD COLUMN conversion_rate REAL;
ALTER TABLE accounts ADD COLUMN api_conversion_rate REAL;
ALTER TABLE accounts ADD COLUMN vibe_conversion_rate REAL;
