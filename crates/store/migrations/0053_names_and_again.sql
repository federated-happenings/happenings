-- Somebody asked for the event's page to be read again, though it has been (ADR 0070).
ALTER TABLE research ADD COLUMN again INTEGER NOT NULL DEFAULT 0;

-- Names on an event's own page used to count for festivals and exhibitions alone. What has been
-- read already need not be read again. A name that is part of one we have, or the other way
-- round ("Lotte Fluss" and "Lotte Fluss & Band"), says nothing new.
CREATE TABLE late_name AS
WITH RECURSIVE line (event_id, position, name, rest) AS (
    SELECT event_id, -1, '', replace(lineup, char(13), '') || char(10) FROM research WHERE state = 'done' AND lineup != ''
    UNION ALL
    SELECT event_id, position + 1, trim(substr(rest, 1, instr(rest, char(10)) - 1)), substr(rest, instr(rest, char(10)) + 1)
    FROM line WHERE rest != ''
)
SELECT event_id, position, name FROM line WHERE name != '' AND NOT EXISTS (
    SELECT 1 FROM event_artist ea JOIN artist a ON a.id = ea.artist_id WHERE ea.event_id = line.event_id
        AND (instr(lower(a.name), lower(line.name)) > 0 OR instr(lower(line.name), lower(a.name)) > 0));
INSERT OR IGNORE INTO artist (name) SELECT name FROM late_name ORDER BY event_id, position;
INSERT OR IGNORE INTO event_artist (event_id, artist_id, position)
    SELECT l.event_id, a.id, l.position + (SELECT count(*) FROM event_artist x WHERE x.event_id = l.event_id)
    FROM late_name l JOIN artist a ON a.name = l.name COLLATE NOCASE ORDER BY l.event_id, l.position;
DROP TABLE late_name;
