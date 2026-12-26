-- Pages we asked another instance to read (ADR 0022).
CREATE TABLE wish (
    channel_id  INTEGER PRIMARY KEY REFERENCES channel(id) ON DELETE CASCADE,
    asked_at    TEXT NOT NULL
);
