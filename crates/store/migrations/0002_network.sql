-- Network between instances (ADR 0016) and artists with a look of their own.

-- What the instance knows about itself: seed of its key, name, whether it shares.
CREATE TABLE instance (
    key     TEXT PRIMARY KEY,
    value   TEXT NOT NULL
);

-- Instances we follow.
CREATE TABLE peer (
    id              INTEGER PRIMARY KEY,
    url             TEXT NOT NULL UNIQUE,
    name            TEXT NOT NULL DEFAULT '',
    key             TEXT UNIQUE,            -- pinned at first contact
    etag            TEXT,
    last_run        TEXT,
    last_success    TEXT,
    last_error      TEXT,
    added_at        TEXT NOT NULL
);

-- Which of our venues is meant by theirs. NULL: removed here, stays away.
CREATE TABLE peer_venue (
    peer_id     INTEGER NOT NULL REFERENCES peer(id) ON DELETE CASCADE,
    remote_id   TEXT NOT NULL,
    venue_id    TEXT REFERENCES venue(id) ON DELETE SET NULL,
    created     INTEGER NOT NULL DEFAULT 0, -- the venue came with this record
    PRIMARY KEY (peer_id, remote_id)
);

-- Addresses a peer has read, so we need not.
CREATE TABLE peer_source (
    peer_id     INTEGER NOT NULL REFERENCES peer(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,
    read_at     TEXT NOT NULL,
    PRIMARY KEY (peer_id, url)
);

ALTER TABLE artist ADD COLUMN url TEXT;
ALTER TABLE artist ADD COLUMN paper TEXT;
ALTER TABLE artist ADD COLUMN ink TEXT;
