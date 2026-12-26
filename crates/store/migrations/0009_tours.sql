-- The website of an artist, read for the dates of a tour (ADR 0024).
CREATE TABLE tour (
    artist_id       INTEGER PRIMARY KEY REFERENCES artist(id) ON DELETE CASCADE,
    url             TEXT NOT NULL,
    feed_url        TEXT,
    extractor       TEXT,
    raw_hash        TEXT,
    pages           TEXT,
    found           TEXT NOT NULL DEFAULT '[]', -- JSON, all candidates, near or not
    reach           TEXT NOT NULL DEFAULT '',   -- for whom they were placed
    last_run        TEXT,
    last_success    TEXT,
    last_error      TEXT
);

-- Where cities are, each asked once. Without coordinates: not found on that day.
CREATE TABLE locality (
    name        TEXT PRIMARY KEY,
    lat         REAL,
    lon         REAL,
    asked_at    TEXT NOT NULL
) WITHOUT ROWID;
