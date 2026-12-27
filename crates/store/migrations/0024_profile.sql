-- Who an artist is, as pages on the web say (ADR 0034). Only what is `done` is shown to all.
CREATE TABLE artist_profile (
    artist_id   INTEGER PRIMARY KEY REFERENCES artist(id) ON DELETE CASCADE,
    state       TEXT NOT NULL,              -- waiting | done | open (a person has to say) | none
    asked       INTEGER NOT NULL DEFAULT 0, -- a person wants it now
    note        TEXT NOT NULL DEFAULT '',   -- why it waits or found nothing
    how         TEXT NOT NULL DEFAULT '',   -- link | venue | person
    what        TEXT NOT NULL DEFAULT '',   -- sculptor, band, …
    about       TEXT NOT NULL DEFAULT '',   -- sentences copied from the sources
    fields      TEXT NOT NULL DEFAULT '',   -- one per line
    url         TEXT,                       -- website
    links       TEXT NOT NULL DEFAULT '',   -- one address per line
    sources     TEXT NOT NULL DEFAULT '',   -- the pages, one address per line
    model       TEXT,
    raw_hash    TEXT NOT NULL DEFAULT '',
    refused     TEXT NOT NULL DEFAULT '',   -- pages about somebody else, one address per line
    next_at     TEXT NOT NULL,
    changed_at  TEXT NOT NULL
);
