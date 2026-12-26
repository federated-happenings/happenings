-- How a guest speaks (DESIGN.md, Guests) and their mark: a mask we made ourselves.
ALTER TABLE venue ADD COLUMN face TEXT;
ALTER TABLE artist ADD COLUMN face TEXT;

CREATE TABLE mark (
    venue_id    TEXT PRIMARY KEY REFERENCES venue(id) ON DELETE CASCADE,
    png         BLOB NOT NULL,
    ratio       REAL NOT NULL,              -- width / height
    hash        TEXT NOT NULL
);

-- Peers behind an index (ADR 0017) deliver changes instead of snapshots.
ALTER TABLE peer ADD COLUMN cursor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE peer ADD COLUMN area TEXT NOT NULL DEFAULT '';

-- What an index has from us, so only changes are sent and nothing is forgotten there.
CREATE TABLE published (
    index_url   TEXT NOT NULL,
    record_id   TEXT NOT NULL,
    digest      TEXT NOT NULL,
    PRIMARY KEY (index_url, record_id)
) WITHOUT ROWID;

CREATE INDEX event_artist_artist ON event_artist (artist_id);
CREATE INDEX observation_event ON observation (event_id);
