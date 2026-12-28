-- Circles: groups of people on this instance, by invitation (ADR 0051).
CREATE TABLE circle (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL,
    -- Who looks after it: invites, removes, closes.
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    -- Part of the link that lets people in.
    code       TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL
);
CREATE TABLE circle_member (
    circle_id  INTEGER NOT NULL REFERENCES circle (id) ON DELETE CASCADE,
    profile_id INTEGER NOT NULL REFERENCES profile (id) ON DELETE CASCADE,
    -- The others in it may see where this person goes, also outside the circle.
    shows      INTEGER NOT NULL DEFAULT 0,
    joined_at  TEXT NOT NULL,
    PRIMARY KEY (circle_id, profile_id)
);
CREATE INDEX circle_of ON circle_member (profile_id);

-- An event for a circle stays `private` and names the circle. So everything that leaves out
-- private events leaves it out, too, and without its circle only its person sees it.
ALTER TABLE event ADD COLUMN circle_id INTEGER REFERENCES circle (id) ON DELETE SET NULL;
CREATE INDEX event_circle ON event (circle_id) WHERE circle_id IS NOT NULL;
