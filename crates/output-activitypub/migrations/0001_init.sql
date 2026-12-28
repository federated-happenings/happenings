-- Who follows, and what is on its way. Events and calendars stay with the index.

-- One key for all calendars. Whoever loses it loses every follower.
CREATE TABLE own_key (
    one         INTEGER PRIMARY KEY CHECK (one = 1),
    pem         TEXT NOT NULL
);

CREATE TABLE follower (
    handle      TEXT NOT NULL,              -- of the calendar
    actor       TEXT NOT NULL,              -- their address
    inbox       TEXT NOT NULL,              -- of their whole server, if it has one
    at          INTEGER NOT NULL,           -- unix ms, as all times here
    PRIMARY KEY (handle, actor)
) WITHOUT ROWID;
CREATE INDEX follower_actor ON follower (actor);
CREATE INDEX follower_inbox ON follower (inbox);

CREATE TABLE parcel (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    handle      TEXT NOT NULL,              -- who signs
    inbox       TEXT NOT NULL,
    body        TEXT NOT NULL,
    tries       INTEGER NOT NULL DEFAULT 0,
    due         INTEGER NOT NULL
);
CREATE INDEX parcel_inbox ON parcel (inbox, id);
