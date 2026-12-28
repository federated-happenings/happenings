-- Venues in other networks, such as the Fediverse (ADR 0049).

-- Networks an author agreed to.
CREATE TABLE agreed (
    author      TEXT NOT NULL REFERENCES author(key) ON DELETE CASCADE,
    network     TEXT NOT NULL,
    PRIMARY KEY (author, network)
) WITHOUT ROWID;

-- A venue of an author under a name of its own. Never deleted: a name others know must not
-- lead to somebody else one day.
CREATE TABLE calendar (
    handle      TEXT PRIMARY KEY,
    author      TEXT NOT NULL,
    venue       TEXT NOT NULL,              -- id of its record
    created_at  INTEGER NOT NULL,           -- unix ms, as all times below
    UNIQUE (author, venue)
) WITHOUT ROWID;

-- What a network has heard of an event, or could have.
CREATE TABLE told (
    network     TEXT NOT NULL,
    author      TEXT NOT NULL,
    id          TEXT NOT NULL,
    handle      TEXT NOT NULL,
    seq         INTEGER NOT NULL,           -- version of the record that was looked at
    digest      TEXT NOT NULL,
    first       INTEGER NOT NULL,
    changed     INTEGER NOT NULL,
    ends        INTEGER NOT NULL,
    loud        INTEGER NOT NULL,           -- somebody was listening when it was new
    gone        INTEGER NOT NULL DEFAULT 0, -- withdrawn, or never fit to be told
    PRIMARY KEY (network, author, id)
) WITHOUT ROWID;
CREATE INDEX told_handle ON told (handle, network, ends);
