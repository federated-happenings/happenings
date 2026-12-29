-- When to open the website of a venue once for its colours and its logo, although nobody reads its
-- programme (ADR 0052). Empty: at the next opportunity. NULL: never again, because that is done or
-- somebody chose a look.
ALTER TABLE venue ADD COLUMN look_due TEXT DEFAULT '';

-- The map often knows the website of places that came with a tour. It was not asked for it.
UPDATE venue SET located_at = NULL WHERE url IS NULL AND part_of IS NULL AND profile_id IS NULL;
