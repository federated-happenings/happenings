-- Facts about the world: shared by everyone who uses this instance.

CREATE TABLE venue (
    id          TEXT PRIMARY KEY,           -- slug, part of the address
    name        TEXT NOT NULL,
    address     TEXT NOT NULL DEFAULT '',
    city        TEXT NOT NULL DEFAULT '',
    lat         REAL,
    lon         REAL,
    url         TEXT,
    paper       TEXT,                       -- guest colours, #rrggbb
    ink         TEXT,
    created_at  TEXT NOT NULL
);

CREATE TABLE channel (
    id              INTEGER PRIMARY KEY,
    venue_id        TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    url             TEXT NOT NULL,          -- what the person entered
    kind            TEXT NOT NULL DEFAULT 'web', -- web | demo
    feed_url        TEXT,                   -- iCal feed found behind url
    interval_hours  INTEGER NOT NULL DEFAULT 72,
    enabled         INTEGER NOT NULL DEFAULT 1,
    share           INTEGER NOT NULL DEFAULT 1,
    extractor       TEXT,                   -- what worked last time
    raw_hash        TEXT,
    last_run        TEXT,
    last_success    TEXT,
    last_error      TEXT,
    UNIQUE (venue_id, url)
);

CREATE TABLE artist (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL UNIQUE COLLATE NOCASE
);

CREATE TABLE event (
    id              INTEGER PRIMARY KEY,
    title           TEXT NOT NULL,
    schema_type     TEXT NOT NULL,
    start_date      TEXT NOT NULL,
    end_date        TEXT,
    all_day         INTEGER NOT NULL DEFAULT 0,
    door_time       TEXT,
    status          TEXT NOT NULL DEFAULT 'scheduled',
    venue_id        TEXT NOT NULL REFERENCES venue(id) ON DELETE CASCADE,
    description     TEXT,
    url             TEXT,
    ticket_url      TEXT,
    price           TEXT,
    visibility      TEXT NOT NULL DEFAULT 'public',
    previous_start  TEXT,                   -- set when the date moved
    sequence        INTEGER NOT NULL DEFAULT 0, -- iCalendar SEQUENCE
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);
CREATE INDEX event_start ON event (start_date);
CREATE INDEX event_venue ON event (venue_id, start_date);

CREATE TABLE event_artist (
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    artist_id   INTEGER NOT NULL REFERENCES artist(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (event_id, artist_id)
);

-- Provenance (ADR 0007): no event without an observation.
CREATE TABLE observation (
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
    UNIQUE (channel_id, event_id)
);
CREATE INDEX observation_uid ON observation (channel_id, source_uid);

CREATE TABLE dedupe_decision (
    id          INTEGER PRIMARY KEY,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    candidate   TEXT NOT NULL,
    decision    TEXT NOT NULL,              -- same | unclear
    decided_by  TEXT NOT NULL,              -- rules | model name | profile
    reason      TEXT NOT NULL,
    decided_at  TEXT NOT NULL
);

-- Plugins write here and nowhere else (ADR 0007).
CREATE TABLE annotation (
    id              INTEGER PRIMARY KEY,
    event_id        INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    namespace       TEXT NOT NULL,
    body_json       TEXT NOT NULL,
    plugin          TEXT NOT NULL,
    plugin_version  TEXT NOT NULL,
    model           TEXT,
    created_at      TEXT NOT NULL,
    UNIQUE (event_id, namespace)
);

-- People: everything personal hangs on a profile (ADR 0014) and never leaves the instance.

CREATE TABLE profile (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    secret      TEXT NOT NULL UNIQUE,
    is_owner    INTEGER NOT NULL DEFAULT 0,
    settings    TEXT NOT NULL DEFAULT '{}', -- JSON, see happenings_store::Settings
    created_at  TEXT NOT NULL,
    seen_at     TEXT
);

CREATE TABLE follow (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    target_type TEXT NOT NULL,              -- venue | artist
    target_id   TEXT NOT NULL,
    PRIMARY KEY (profile_id, target_type, target_id)
);

CREATE TABLE feedback (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    answer      TEXT NOT NULL,              -- yes | maybe | no
    channel     TEXT NOT NULL,              -- web | calendar
    answered_at TEXT NOT NULL,
    PRIMARY KEY (profile_id, event_id)
);

CREATE TABLE weight (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    key         TEXT NOT NULL,
    value       REAL NOT NULL,
    PRIMARY KEY (profile_id, key)
);

CREATE TABLE invitation (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    sequence    INTEGER NOT NULL,
    suggested   INTEGER NOT NULL,           -- counts towards the weekly cap
    cancelled   INTEGER NOT NULL DEFAULT 0,
    sent_at     TEXT NOT NULL,
    PRIMARY KEY (profile_id, event_id)
);
