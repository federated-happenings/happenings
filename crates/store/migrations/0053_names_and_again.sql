-- Somebody asked for the event's page to be read again, though it has been (ADR 0070).
ALTER TABLE research ADD COLUMN again INTEGER NOT NULL DEFAULT 0;

-- Names on an event's own page used to count for festivals and exhibitions alone. What has been
-- read already need not be read again. A name that is part of one we have, or the other way
-- round ("Lotte Fluss" and "Lotte Fluss & Band"), says nothing new. An instrument behind a dash
-- is no part of a name; the list is the one in matching.rs.
CREATE TABLE instrument (word TEXT PRIMARY KEY);
INSERT INTO instrument (word) VALUES
    ('akkordeon'), ('altsaxofon'), ('altsaxophon'), ('banjo'), ('bariton'), ('baritonsaxofon'),
    ('baritonsaxophon'), ('bass'), ('bassgitarre'), ('bassklarinette'), ('bassoon'), ('bratsche'),
    ('cello'), ('cembalo'), ('clarinet'), ('cornet'), ('double-bass'), ('drums'), ('e-bass'),
    ('e-gitarre'), ('electronics'), ('elektronik'), ('fagott'), ('flöte'), ('flügel'),
    ('flügelhorn'), ('flute'), ('geige'), ('gesang'), ('gitarre'), ('guitar'), ('harfe'), ('harp'),
    ('horn'), ('keyboard'), ('keyboards'), ('keys'), ('klarinette'), ('klavier'), ('kontrabass'),
    ('live-elektronik'), ('marimba'), ('oboe'), ('orgel'), ('percussion'), ('perkussion'),
    ('piano'), ('posaune'), ('querflöte'), ('sax'), ('saxofon'), ('saxophon'), ('saxophone'),
    ('schlagzeug'), ('sopran'), ('sopransaxofon'), ('sopransaxophon'), ('stimme'), ('synthesizer'),
    ('tenorsaxofon'), ('tenorsaxophon'), ('trombone'), ('trompete'), ('trumpet'), ('tuba'),
    ('vibrafon'), ('vibraphon'), ('viola'), ('violin'), ('violine'), ('violoncello'), ('vocals'),
    ('voice');
CREATE TABLE late_name AS
WITH RECURSIVE line (event_id, position, name, rest) AS (
    SELECT event_id, -1, '', replace(lineup, char(13), '') || char(10) FROM research WHERE state = 'done' AND lineup != ''
    UNION ALL
    SELECT event_id, position + 1, trim(substr(rest, 1, instr(rest, char(10)) - 1)), substr(rest, instr(rest, char(10)) + 1)
    FROM line WHERE rest != ''
), printed AS (
    SELECT event_id, position, name, replace(replace(name, ' – ', ' - '), ' — ', ' - ') AS dashed
    FROM line WHERE name != ''
), split AS (
    -- What stands behind the first dash, its parts divided by slashes.
    SELECT event_id, position, name, substr(name, 1, instr(dashed, ' - ') - 1) AS who,
        replace(replace(replace(replace(replace(lower(substr(dashed, instr(dashed, ' - ') + 3)),
            ' und ', '/'), ' and ', '/'), ',', '/'), '&', '/'), '+', '/') || '/' AS tail
    FROM printed WHERE instr(dashed, ' - ') > 1
), part (event_id, position, word, rest) AS (
    SELECT event_id, position, 'piano', tail FROM split
    UNION ALL
    SELECT event_id, position, trim(substr(rest, 1, instr(rest, '/') - 1)), substr(rest, instr(rest, '/') + 1)
    FROM part WHERE rest != ''
), said AS (
    SELECT p.event_id, p.position, CASE WHEN s.who IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM part t WHERE t.event_id = p.event_id AND t.position = p.position
            AND t.word NOT IN (SELECT word FROM instrument)) THEN trim(s.who) ELSE p.name END AS name
    FROM printed p LEFT JOIN split s ON s.event_id = p.event_id AND s.position = p.position
)
SELECT event_id, position, name FROM said AS line WHERE name != '' AND NOT EXISTS (
    SELECT 1 FROM event_artist ea JOIN artist a ON a.id = ea.artist_id WHERE ea.event_id = line.event_id
        AND (instr(lower(a.name), lower(line.name)) > 0 OR instr(lower(line.name), lower(a.name)) > 0));
INSERT OR IGNORE INTO artist (name) SELECT name FROM late_name ORDER BY event_id, position;
INSERT OR IGNORE INTO event_artist (event_id, artist_id, position)
    SELECT l.event_id, a.id, l.position + (SELECT count(*) FROM event_artist x WHERE x.event_id = l.event_id)
    FROM late_name l JOIN artist a ON a.name = l.name COLLATE NOCASE ORDER BY l.event_id, l.position;
DROP TABLE late_name;
DROP TABLE instrument;
