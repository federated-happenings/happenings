-- What the page of an exhibition offers for links to it (ADR 0035): a few sentences and one
-- picture, made small. For people on this instance only.
CREATE TABLE preview (
    event_id     INTEGER PRIMARY KEY REFERENCES event(id) ON DELETE CASCADE,
    url          TEXT NOT NULL,
    text         TEXT NOT NULL DEFAULT '',
    picture      BLOB,                      -- JPEG
    picture_from TEXT NOT NULL DEFAULT '',  -- its address on the website
    width        INTEGER NOT NULL DEFAULT 0,
    height       INTEGER NOT NULL DEFAULT 0,
    paper        TEXT NOT NULL DEFAULT '',  -- the colour that leads in it, #rrggbb
    next_at      TEXT NOT NULL,
    changed_at   TEXT NOT NULL
);
-- Pages of exhibitions are read once more, for the people whose work is shown. What is known
-- stays until then.
UPDATE research SET raw_hash = '', next_at = changed_at WHERE state = 'done'
    AND event_id IN (SELECT id FROM event WHERE schema_type = 'ExhibitionEvent');
