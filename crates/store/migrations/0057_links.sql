-- Venues and artists have links alike (ADR 0074). Profiles of a venue elsewhere: shown, not read.
CREATE TABLE venue_link (
    venue_id    TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,
    PRIMARY KEY (venue_id, url)
) WITHOUT ROWID;
-- A person took this website away. What is looked up by name does not bring it back.
CREATE TABLE artist_unlinked (
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,
    PRIMARY KEY (artist_id, url)
) WITHOUT ROWID;
-- An artist may have several pages with dates.
CREATE TABLE tour_page (
    artist_id       INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    url             TEXT NOT NULL,
    feed_url        TEXT,
    extractor       TEXT,
    raw_hash        TEXT,
    pages           TEXT,
    found           TEXT NOT NULL DEFAULT '[]', -- JSON, all candidates, near or not
    reach           TEXT NOT NULL DEFAULT '',   -- for whom they were placed
    last_run        TEXT,
    last_success    TEXT,
    last_error      TEXT,
    PRIMARY KEY (artist_id, url)
);
INSERT INTO tour_page (artist_id, url, feed_url, extractor, raw_hash, pages, found, reach, last_run, last_success, last_error)
    SELECT artist_id, url, feed_url, extractor, raw_hash, pages, found, reach, last_run, last_success, last_error FROM tour;
DROP TABLE tour;
ALTER TABLE tour_page RENAME TO tour;
