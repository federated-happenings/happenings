-- What an evening said about its venue and its artists, kept after the event itself is forgotten
-- (ADR 0053). No private events, no texts, nothing about who went there.
CREATE TABLE past_evening (
    id          INTEGER PRIMARY KEY,
    venue_id    TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    schema_type TEXT NOT NULL,
    start_date  TEXT NOT NULL,
    genres      TEXT NOT NULL DEFAULT '',   -- as its page or text named them, one per line
    source      TEXT NOT NULL               -- where the event was read
);
CREATE INDEX past_evening_venue ON past_evening (venue_id);
CREATE TABLE past_act (
    evening_id  INTEGER NOT NULL REFERENCES past_evening(id) ON DELETE CASCADE,
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    PRIMARY KEY (evening_id, artist_id)
);
CREATE INDEX past_act_artist ON past_act (artist_id);
