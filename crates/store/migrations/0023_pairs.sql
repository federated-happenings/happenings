-- Two events that may be one (ADR 0032), and what became of the question.
CREATE TABLE pair (
    a           INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    b           INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    state       TEXT NOT NULL DEFAULT 'open',   -- open | unsure (a person has to say) | two
    reason      TEXT NOT NULL,                  -- why anybody asks
    note        TEXT NOT NULL DEFAULT '',       -- what the model said
    decided_by  TEXT,                           -- model name | person
    tries       INTEGER NOT NULL DEFAULT 0,
    next_at     TEXT NOT NULL,
    PRIMARY KEY (a, b),
    CHECK (a < b)
) WITHOUT ROWID;
CREATE INDEX pair_b ON pair (b);

-- Events that went into another one: their old addresses still lead somewhere.
CREATE TABLE merged (
    old_id      INTEGER PRIMARY KEY,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE
);
CREATE INDEX merged_event ON merged (event_id);

-- A source may list the same event twice. The second entry is an echo: kept, so that it is
-- recognised and can be taken apart again, but it has no say.
CREATE TABLE observation_new (
    id              INTEGER PRIMARY KEY,
    channel_id      INTEGER NOT NULL REFERENCES channel(id) ON DELETE CASCADE,
    event_id        INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    source_uid      TEXT,
    source          TEXT NOT NULL,
    extractor       TEXT NOT NULL,
    model           TEXT,
    raw_hash        TEXT NOT NULL,
    extract_json    TEXT NOT NULL,
    observed_at     TEXT NOT NULL,
    echo            INTEGER NOT NULL DEFAULT 0,
    was             INTEGER                 -- number of the event it belonged to before a merger
);
INSERT INTO observation_new (id, channel_id, event_id, source_uid, source, extractor, model,
        raw_hash, extract_json, observed_at)
    SELECT id, channel_id, event_id, source_uid, source, extractor, model,
        raw_hash, extract_json, observed_at FROM observation;
DROP TABLE observation;
ALTER TABLE observation_new RENAME TO observation;
CREATE UNIQUE INDEX observation_once ON observation (channel_id, event_id) WHERE NOT echo;
CREATE INDEX observation_uid ON observation (channel_id, source_uid);
CREATE INDEX observation_event ON observation (event_id);
