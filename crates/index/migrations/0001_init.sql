-- An index keeps what others signed, word for word. It never writes a record itself.

CREATE TABLE author (
    key         TEXT PRIMARY KEY,
    name        TEXT NOT NULL DEFAULT '',
    state       TEXT NOT NULL,              -- waiting | open | blocked
    created_at  TEXT NOT NULL,
    seen_at     TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE record (
    seq         INTEGER PRIMARY KEY AUTOINCREMENT, -- a new version gets a new number
    author      TEXT NOT NULL REFERENCES author(key) ON DELETE CASCADE,
    id          TEXT NOT NULL,
    kind        TEXT NOT NULL,              -- instance | venue | event | source | artist | gone
    at          INTEGER NOT NULL,           -- unix ms
    ends        INTEGER,                    -- events: when they are over; others: when to forget
    venue       TEXT,                       -- events, sources: their venue's id
    artists     TEXT,                       -- events: ids of artist records, by line
    lat         REAL,
    lon         REAL,
    payload     TEXT NOT NULL,
    sig         TEXT NOT NULL,
    UNIQUE (author, id)
);
CREATE INDEX record_page ON record (author, seq);
CREATE INDEX record_venue ON record (author, venue) WHERE kind = 'source';
CREATE INDEX record_ends ON record (ends) WHERE ends IS NOT NULL;
CREATE INDEX record_place ON record (lat, lon) WHERE kind = 'venue';
