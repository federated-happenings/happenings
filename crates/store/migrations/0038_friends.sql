-- Who may see where somebody goes (ADR 0050). Both sides have a say: `wants` is up to
-- profile_id, `allowed` only to friend_id. Nothing is seen unless both are 1.
CREATE TABLE friend (
    -- Who looks.
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    -- Whose answers it is about.
    friend_id  INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    wants      INTEGER NOT NULL DEFAULT 0,
    -- NULL: nobody has decided yet.
    allowed    INTEGER,
    changed_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, friend_id),
    CHECK (profile_id != friend_id)
);
CREATE INDEX friend_of ON friend (friend_id);

-- Events somebody keeps to themselves, whatever they answer. Apart from the answer, because
-- that is deleted when they change their mind or the date moves.
CREATE TABLE discreet (
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    event_id   INTEGER NOT NULL REFERENCES event (id) ON DELETE CASCADE,
    PRIMARY KEY (profile_id, event_id)
);
