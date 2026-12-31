-- Artists an agent looks for, after our own search has found nobody (ADR 0076).
CREATE TABLE artist_errand (
    id          INTEGER PRIMARY KEY,
    artist_id   INTEGER NOT NULL REFERENCES artist (id) ON DELETE CASCADE,
    agent       TEXT NOT NULL DEFAULT '',
    run         TEXT NOT NULL DEFAULT '',   -- its number there; empty until it has arrived
    state       TEXT NOT NULL,              -- wanted | running | done | none | failed
    started_at  TEXT NOT NULL,
    ended_at    TEXT,
    retort      TEXT NOT NULL DEFAULT '',   -- what was wrong with the first answer
    note        TEXT NOT NULL DEFAULT ''
);
CREATE INDEX artist_errand_state ON artist_errand (state, started_at);
CREATE INDEX artist_errand_artist ON artist_errand (artist_id);
