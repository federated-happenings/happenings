-- What one person does not want to see: words in titles, at one venue or everywhere (issue 83).
CREATE TABLE mute (
    id          INTEGER PRIMARY KEY,
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    venue_id    TEXT REFERENCES venue(id) ON DELETE CASCADE,  -- NULL: everywhere
    words       TEXT NOT NULL,
    created_at  TEXT NOT NULL
);
CREATE INDEX mute_profile ON mute(profile_id);
