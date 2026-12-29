-- How many go to an event, for everybody on this instance and without names (ADR 0061).
-- Who was counted last night. Who they are never leaves the store.
CREATE TABLE headcount (
    event_id   INTEGER NOT NULL REFERENCES event (id) ON DELETE CASCADE,
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    PRIMARY KEY (event_id, profile_id)
);
CREATE TABLE headcount_state (
    id    INTEGER PRIMARY KEY CHECK (id = 1),
    -- Answers from before were given when nothing was counted, so they are not.
    since TEXT NOT NULL,
    -- The day of the last count, in the time zone of the instance.
    day   TEXT NOT NULL
);
INSERT INTO headcount_state VALUES (1, strftime('%Y-%m-%dT%H:%M:%f+00:00', 'now'), '');
