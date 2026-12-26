-- Exhibitions somebody has been to, and whether they liked them (issue 81).
CREATE TABLE seen (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    liked       INTEGER,             -- 1, 0 or NULL: did not say
    seen_at     TEXT NOT NULL,
    PRIMARY KEY (profile_id, event_id)
) WITHOUT ROWID;
