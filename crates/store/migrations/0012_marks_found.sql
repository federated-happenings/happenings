-- Every mark a venue's website offers, so whoever runs the instance can choose. The chosen one
-- is in "mark".
CREATE TABLE mark_found (
    venue_id    TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    hash        TEXT NOT NULL,
    png         BLOB NOT NULL,
    ratio       REAL NOT NULL,              -- width / height
    place       INTEGER NOT NULL,           -- 0 is our proposal
    PRIMARY KEY (venue_id, hash)
);
INSERT INTO mark_found (venue_id, hash, png, ratio, place)
    SELECT venue_id, hash, png, ratio, 0 FROM mark;
