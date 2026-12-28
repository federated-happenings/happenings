-- What somebody was reminded of by mail, so that it happens once. `what` says of what: the last
-- day of an exhibition, the start of a sale, an artist they follow.
CREATE TABLE reminded (
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    event_id   INTEGER NOT NULL REFERENCES event (id) ON DELETE CASCADE,
    what       TEXT NOT NULL,
    sent_at    TEXT NOT NULL,
    PRIMARY KEY (profile_id, event_id, what)
);
