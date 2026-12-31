-- Jobs we give to an agent system under an address somebody set (ADR 0071).
CREATE TABLE errand (
    id          INTEGER PRIMARY KEY,
    channel_id  INTEGER NOT NULL REFERENCES channel (id) ON DELETE CASCADE,
    agent       TEXT NOT NULL,              -- hermes
    run         TEXT NOT NULL DEFAULT '',   -- its number there; empty until it has arrived
    state       TEXT NOT NULL,              -- running | asked | done | failed | refused | undone
    started_at  TEXT NOT NULL,
    ended_at    TEXT,
    retort      TEXT NOT NULL DEFAULT '',   -- what was wrong with the first answer
    found       INTEGER NOT NULL DEFAULT 0,
    feed        TEXT,                       -- a calendar we can read ourselves from now on
    proven      INTEGER NOT NULL DEFAULT 0, -- we found it on the pages ourselves
    note        TEXT NOT NULL DEFAULT '',
    model       TEXT NOT NULL DEFAULT '',
    answer      TEXT NOT NULL DEFAULT ''    -- the events, while a person is asked
);
CREATE INDEX errand_state ON errand (state, started_at);
CREATE INDEX errand_channel ON errand (channel_id);

-- How a source stands with the agent.
CREATE TABLE errand_standing (
    channel_id  INTEGER PRIMARY KEY REFERENCES channel (id) ON DELETE CASCADE,
    wanted      INTEGER NOT NULL DEFAULT 0, -- a person asked for it
    believed    INTEGER NOT NULL DEFAULT 0, -- a person said that what it brings is right
    paused      INTEGER NOT NULL DEFAULT 0, -- not again until a person says so
    tries       INTEGER NOT NULL DEFAULT 0, -- failures in a row
    next_at     TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT ''
);
