-- What the model decided or proposed in the place of a person (ADR 0065), so that it can be read
-- and undone.
CREATE TABLE verdict (
    id          INTEGER PRIMARY KEY,
    kind        TEXT NOT NULL,              -- double | house | artist | profile | recipe | link
    about       INTEGER NOT NULL,           -- event | event | artist | artist | channel | channel
    other       INTEGER NOT NULL DEFAULT 0, -- the second event of a pair
    state       TEXT NOT NULL,              -- waiting | done | unsure | undone
    answer      TEXT NOT NULL DEFAULT '',
    reason      TEXT NOT NULL DEFAULT '',
    quote       TEXT NOT NULL DEFAULT '',   -- the words that prove it
    before      TEXT NOT NULL DEFAULT '',   -- how it was, to undo it
    model       TEXT NOT NULL DEFAULT '',
    tries       INTEGER NOT NULL DEFAULT 0,
    next_at     TEXT NOT NULL,
    changed_at  TEXT NOT NULL,
    UNIQUE (kind, about, other)
);
CREATE INDEX verdict_done ON verdict (state, changed_at);

-- A number may be given again.
CREATE TRIGGER verdict_event AFTER DELETE ON event BEGIN
    DELETE FROM verdict WHERE kind IN ('double', 'house') AND (about = old.id OR other = old.id);
END;
CREATE TRIGGER verdict_artist AFTER DELETE ON artist BEGIN
    DELETE FROM verdict WHERE kind IN ('artist', 'profile') AND about = old.id;
END;
CREATE TRIGGER verdict_channel AFTER DELETE ON channel BEGIN
    DELETE FROM verdict WHERE kind IN ('recipe', 'link') AND about = old.id;
END;
