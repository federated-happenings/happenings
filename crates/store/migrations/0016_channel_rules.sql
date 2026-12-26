-- What people tell us about a source, so that we read it well (ADR 0029).
ALTER TABLE channel ADD COLUMN only_with TEXT NOT NULL DEFAULT '';  -- one line per choice, "a + b" means both
ALTER TABLE channel ADD COLUMN cities TEXT NOT NULL DEFAULT '';     -- separated by commas
ALTER TABLE channel ADD COLUMN hint TEXT NOT NULL DEFAULT '';       -- for the language model
ALTER TABLE channel ADD COLUMN roams INTEGER NOT NULL DEFAULT 0;    -- an organiser without a house
ALTER TABLE channel ADD COLUMN pictures INTEGER NOT NULL DEFAULT 0; -- the programme is in pictures
