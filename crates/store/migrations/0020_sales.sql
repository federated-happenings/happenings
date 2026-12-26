-- When tickets go on sale, as JSON (see `Sale` in the core). For festivals and congresses
-- with several rounds (ADR 0030, issue 87).
ALTER TABLE event ADD COLUMN sales TEXT NOT NULL DEFAULT '';     -- from the programme or a person
ALTER TABLE research ADD COLUMN sales TEXT NOT NULL DEFAULT '';  -- from the event's own page
ALTER TABLE research ADD COLUMN lineup TEXT NOT NULL DEFAULT ''; -- who plays, one per line

-- Whom somebody has seen: at a festival nobody sees everybody.
CREATE TABLE saw (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, event_id, artist_id)
) WITHOUT ROWID;
