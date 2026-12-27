-- One website may speak for several houses (ADR 0038): each is a venue of its own that belongs
-- to the one with the website.
ALTER TABLE venue ADD COLUMN part_of TEXT REFERENCES venue(id) ON DELETE SET NULL;
CREATE INDEX venue_part_of ON venue (part_of);
-- How we know the house of an event: '' not yet, 'found', 'several' or 'person'.
ALTER TABLE event ADD COLUMN house_from TEXT NOT NULL DEFAULT '';
ALTER TABLE event ADD COLUMN houses TEXT NOT NULL DEFAULT '';      -- "K20 und K21", if several
ALTER TABLE event ADD COLUMN house_at TEXT;                       -- when its page was looked at
