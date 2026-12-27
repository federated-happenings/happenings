-- Questions to the language model: how many, on which day, what for and for whom. Before, only
-- the sum of one day was kept.
CREATE TABLE question (
    day     TEXT NOT NULL,              -- the day here, YYYY-MM-DD
    what    TEXT NOT NULL,              -- programme, event, poster ... (agent.rs)
    source  TEXT NOT NULL,              -- venue:<id>, artist:<id>, or empty
    n       INTEGER NOT NULL,
    PRIMARY KEY (day, what, source)
) WITHOUT ROWID;

-- What was asked today still counts.
INSERT INTO question (day, what, source, n)
    SELECT substr(value, 1, 10), 'lent', '', CAST(substr(value, 12) AS INTEGER)
    FROM instance WHERE key = 'lent_day' AND value LIKE '____-__-__ %';
INSERT INTO question (day, what, source, n)
    SELECT substr(i.value, 1, 10), 'earlier', '', CAST(substr(i.value, 12) AS INTEGER)
        - coalesce((SELECT q.n FROM question q WHERE q.day = substr(i.value, 1, 10)), 0)
    FROM instance i WHERE i.key = 'model_day' AND i.value LIKE '____-__-__ %';
DELETE FROM instance WHERE key IN ('model_day', 'lent_day');
