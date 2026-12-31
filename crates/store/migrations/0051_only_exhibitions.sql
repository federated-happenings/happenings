-- A museum may be read for its exhibitions alone (ADR 0067).
ALTER TABLE channel ADD COLUMN exhibitions INTEGER NOT NULL DEFAULT 0;
-- Read before there was the choice: people are asked once, on the page of the museums.
ALTER TABLE channel ADD COLUMN unasked INTEGER NOT NULL DEFAULT 0;
UPDATE channel SET unasked = 1 WHERE kind = 'web';
