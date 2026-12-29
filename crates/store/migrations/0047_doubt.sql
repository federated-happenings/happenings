-- The first reading of a link found events of many other places (ADR 0063). Nothing of it is kept
-- until somebody says what it is. `trusted`: somebody said that it is all right.
ALTER TABLE channel ADD COLUMN doubt TEXT;
ALTER TABLE channel ADD COLUMN trusted INTEGER NOT NULL DEFAULT 0;
