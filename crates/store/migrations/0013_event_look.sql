-- A look of its own for one event (DESIGN.md, Guests). Not a column of "event": only matching
-- writes there. Without a paper it was decided here that the event looks like artist or venue.
CREATE TABLE event_look (
    event_id    INTEGER PRIMARY KEY REFERENCES event(id) ON DELETE CASCADE,
    channel_id  INTEGER REFERENCES channel(id) ON DELETE CASCADE,  -- the peer who said so; NULL: chosen here
    paper       TEXT,
    ink         TEXT,
    face        TEXT
);
