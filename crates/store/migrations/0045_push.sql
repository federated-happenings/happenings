-- Browsers that show notifications (ADR 0060).
CREATE TABLE push_device (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    cookie      TEXT NOT NULL,              -- digest of what it is signed in with
    endpoint    TEXT NOT NULL UNIQUE,       -- its address at the push service
    p256dh      TEXT NOT NULL,
    auth        TEXT NOT NULL,
    device      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    failing_since TEXT                      -- nothing has arrived since then
);
CREATE INDEX push_device_profile ON push_device (profile_id);
CREATE INDEX push_device_cookie ON push_device (cookie);
-- Whoever is signed out hears nothing any more, whatever ended the session.
CREATE TRIGGER push_device_signed_out AFTER DELETE ON session
BEGIN
    DELETE FROM push_device WHERE cookie = OLD.digest;
END;
-- What somebody with such a browser counts on. A new date takes their answer away, so the event
-- alone does not say who has to hear of it.
CREATE TABLE counted_on (
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    event_id    INTEGER NOT NULL REFERENCES event(id) ON DELETE CASCADE,
    start_date  TEXT NOT NULL,
    all_day     INTEGER NOT NULL,
    cancelled   INTEGER NOT NULL,
    PRIMARY KEY (profile_id, event_id)
) WITHOUT ROWID;
-- Told by a notification. Only a mail counts for "one mail a day".
ALTER TABLE reminded ADD COLUMN push INTEGER NOT NULL DEFAULT 0;
