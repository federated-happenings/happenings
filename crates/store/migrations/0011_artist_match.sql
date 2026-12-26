-- Who an artist is at MusicBrainz, and what is known about them there (ADR 0026).
CREATE TABLE artist_match (
    artist_id   INTEGER PRIMARY KEY REFERENCES artist(id) ON DELETE CASCADE,
    state       TEXT NOT NULL,              -- waiting | done | open (a person has to say) | none
    mbid        TEXT,
    how         TEXT NOT NULL DEFAULT '',   -- link | genre | person | peer
    genres      TEXT NOT NULL DEFAULT '',   -- one per line, most common first
    url         TEXT,                       -- official website
    links       TEXT NOT NULL DEFAULT '',   -- one address per line
    options     TEXT NOT NULL DEFAULT '[]', -- open: JSON, who it may be
    refused     TEXT,                       -- what another instance said and did not fit
    via         TEXT,                       -- the instance that said it
    next_at     TEXT NOT NULL,
    changed_at  TEXT NOT NULL
);
-- Where an event's page leads: one of these may be the artist's own page.
ALTER TABLE research ADD COLUMN links TEXT NOT NULL DEFAULT '';
