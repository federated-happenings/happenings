-- Installed plugins (ADR 0023).
CREATE TABLE plugin (
    name          TEXT PRIMARY KEY,
    version       TEXT NOT NULL,
    module        BLOB NOT NULL,
    digest        TEXT NOT NULL,             -- sha256 of the module
    listed        INTEGER NOT NULL,          -- from the directory, not a file somebody uploaded
    enabled       INTEGER NOT NULL DEFAULT 1,
    last_error    TEXT,
    installed_at  TEXT NOT NULL
);
-- What the plugin was asked. As long as that stays the same, so does the answer.
ALTER TABLE annotation ADD COLUMN input TEXT NOT NULL DEFAULT '';
CREATE INDEX annotation_plugin ON annotation (plugin);
