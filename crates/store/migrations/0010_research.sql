-- What an event's own page says beyond the programme, and how far finding out is (ADR 0025).
-- Every upcoming event with a page of its own is a job; one without a row has not begun.
CREATE TABLE research (
    event_id    INTEGER PRIMARY KEY REFERENCES event(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,              -- the page; if the event gets another one, it starts again
    state       TEXT NOT NULL,              -- waiting | done | failed
    note        TEXT NOT NULL DEFAULT '',   -- why it waits or failed
    tries       INTEGER NOT NULL DEFAULT 0,
    next_at     TEXT NOT NULL,
    changed_at  TEXT NOT NULL,
    description TEXT,
    genres      TEXT NOT NULL DEFAULT '',   -- one per line
    source      TEXT NOT NULL DEFAULT '',
    model       TEXT,
    raw_hash    TEXT NOT NULL DEFAULT '',
    via         TEXT                        -- the instance that found out, if it was not this one
);
CREATE INDEX research_url ON research (url) WHERE state = 'done';
