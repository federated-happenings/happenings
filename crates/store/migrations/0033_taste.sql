-- Whom somebody listens to, as a music service says. `plugin` is the service, `account` the name
-- they have there.
CREATE TABLE taste_source (
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    plugin     TEXT NOT NULL,
    account    TEXT NOT NULL,
    next_at    TEXT NOT NULL,
    read_at    TEXT,            -- last time it went well
    error      TEXT,
    PRIMARY KEY (profile_id, plugin)
);
CREATE TABLE taste (
    profile_id INTEGER NOT NULL,
    plugin     TEXT NOT NULL,
    place      INTEGER NOT NULL, -- 0 is whom they hear most
    name       TEXT NOT NULL,
    mbid       TEXT,
    listens    INTEGER NOT NULL,
    PRIMARY KEY (profile_id, plugin, place),
    FOREIGN KEY (profile_id, plugin) REFERENCES taste_source (profile_id, plugin) ON DELETE CASCADE
);
