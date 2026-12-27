-- How to read one source without a model: a recipe somebody took over, and one a model
-- proposes (ADR 0041).
CREATE TABLE channel_recipe (
    channel_id  INTEGER PRIMARY KEY REFERENCES channel(id) ON DELETE CASCADE,
    used        TEXT,                       -- recipe.toml, taken over by a person
    proposal    TEXT,                       -- recipe.toml, waits for a person
    state       TEXT NOT NULL DEFAULT '',   -- '', 'again' (propose one), 'open', 'refused', 'failed'
    events      TEXT NOT NULL DEFAULT '[]', -- what the proposal found in its test run
    missing     TEXT NOT NULL DEFAULT '[]', -- what the model had found, and the proposal has not
    note        TEXT NOT NULL DEFAULT '',   -- why it failed
    model       TEXT NOT NULL DEFAULT '',
    changed_at  TEXT NOT NULL
);
