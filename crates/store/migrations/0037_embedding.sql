-- What a model made of the text of an event (ADR 0046). `hash` is of that text and the model's
-- name, so events with the same text share a row. `vector`: 32-bit floats, little endian.
CREATE TABLE embedding (
    hash   TEXT PRIMARY KEY,
    vector BLOB NOT NULL
);
