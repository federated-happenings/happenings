-- What a person says about genres (ADR 0055). It stands above everything read or worked out.
-- One per line, and none at all if nothing fits.
CREATE TABLE event_genres (
    event_id    INTEGER PRIMARY KEY REFERENCES event(id) ON DELETE CASCADE,
    genres      TEXT NOT NULL,
    changed_at  TEXT NOT NULL
);
CREATE TABLE artist_genres (
    artist_id   INTEGER PRIMARY KEY REFERENCES artist(id) ON DELETE CASCADE,
    genres      TEXT NOT NULL,
    changed_at  TEXT NOT NULL
);
-- A venue's genres are counted from its evenings. These do not count there.
CREATE TABLE venue_not_genre (
    venue_id    TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    genre       TEXT NOT NULL,
    PRIMARY KEY (venue_id, genre)
);
-- The genres of a past evening were chosen by a person: nobody else is asked.
ALTER TABLE past_evening ADD COLUMN by_hand INTEGER NOT NULL DEFAULT 0;
