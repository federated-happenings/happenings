-- Who already has a ticket for what (issue 86).
CREATE TABLE purchase (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    bought_at   TEXT NOT NULL,
    PRIMARY KEY (profile_id, event_id)
) WITHOUT ROWID;
