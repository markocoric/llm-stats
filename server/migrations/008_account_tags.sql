-- Account tagging: Personal vs Work (or any custom label).
ALTER TABLE accounts ADD COLUMN tag TEXT DEFAULT 'Personal';
