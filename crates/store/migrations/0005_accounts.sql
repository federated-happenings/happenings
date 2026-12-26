-- Accounts for instances that several people share (ADR 0021). At home nothing changes.

ALTER TABLE profile ADD COLUMN role TEXT NOT NULL DEFAULT 'member';   -- member | curator | admin
ALTER TABLE profile ADD COLUMN email TEXT;                            -- confirmed, lower case
UPDATE profile SET role = 'admin' WHERE is_owner = 1;
CREATE UNIQUE INDEX profile_email ON profile (email) WHERE email IS NOT NULL;

-- A signed-in device. Only digests are kept, so a stolen backup signs nobody in.
CREATE TABLE session (
    digest      TEXT PRIMARY KEY,
    app         TEXT NOT NULL UNIQUE,       -- digest of the key an installed app starts with
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    device      TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    seen_at     TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX session_profile ON session (profile_id);

CREATE TABLE passkey (
    id          TEXT PRIMARY KEY,           -- credential id, base64url
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    public_key  BLOB NOT NULL,              -- SubjectPublicKeyInfo
    counter     INTEGER NOT NULL,
    name        TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    used_at     TEXT
) WITHOUT ROWID;
CREATE INDEX passkey_profile ON passkey (profile_id);

-- A link in a mail, good for one use and a short time.
CREATE TABLE ticket (
    digest      TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,              -- login | join | email
    email       TEXT NOT NULL,
    profile_id  INTEGER REFERENCES profile(id) ON DELETE CASCADE,
    name        TEXT NOT NULL DEFAULT '',
    expires_at  TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE invite (
    code        TEXT PRIMARY KEY,
    role        TEXT NOT NULL,
    uses_left   INTEGER NOT NULL,
    created_at  TEXT NOT NULL,
    expires_at  TEXT NOT NULL
) WITHOUT ROWID;

-- Venues members would like to see.
CREATE TABLE suggestion (
    id          INTEGER PRIMARY KEY,
    profile_id  INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    state       TEXT NOT NULL DEFAULT 'open', -- open | added | declined
    venue_id    TEXT REFERENCES venue(id) ON DELETE SET NULL,
    created_at  TEXT NOT NULL
);
CREATE INDEX suggestion_state ON suggestion (state);
