-- Series somebody follows (ADR 0054): words that titles at one venue, or of one organiser, share.
-- The numbers are never used again, because reasons on the wall are weighted by them.
CREATE TABLE follow_series (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    venue_id    TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    words       TEXT NOT NULL,              -- as printed
    plain       TEXT NOT NULL,              -- in lower case, without signs: what is compared
    UNIQUE (profile_id, venue_id, plain)
);
