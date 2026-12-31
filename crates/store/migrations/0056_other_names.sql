-- What else an artist is called in sources (ADR 0073). Nobody: a person removed the name, and
-- reading does not bring it back.
CREATE TABLE artist_alias (
    name        TEXT PRIMARY KEY COLLATE NOCASE,
    artist_id   INTEGER REFERENCES artist(id) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX artist_alias_artist ON artist_alias (artist_id);
-- A name that somebody they link to has at MusicBrainz. `refused`: a person said no.
CREATE TABLE artist_offer (
    artist_id   INTEGER PRIMARY KEY REFERENCES artist(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    link        TEXT NOT NULL,              -- the profile that says so
    refused     INTEGER NOT NULL DEFAULT 0
);
