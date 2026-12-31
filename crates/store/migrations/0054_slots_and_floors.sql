-- Who plays when, and on which floor, as the event's own page says: JSON, empty if it does not
-- (ADR 0072). `late`: the page is read again shortly before, because hours come last.
ALTER TABLE research ADD COLUMN slots TEXT NOT NULL DEFAULT '';
ALTER TABLE research ADD COLUMN late INTEGER NOT NULL DEFAULT 0;

-- A floor is a venue that belongs to another one, like a house, but at the same address, and one
-- night may be on several.
ALTER TABLE venue ADD COLUMN floor INTEGER NOT NULL DEFAULT 0;

-- Pages with a line-up were read before anybody asked them for hours. A hash that fits nothing
-- has them read once more.
UPDATE research SET late = 1, raw_hash = '-', next_at = changed_at
WHERE state = 'done' AND length(lineup) - length(replace(lineup, char(10), '')) >= 2
    AND event_id IN (SELECT id FROM event WHERE schema_type IN ('MusicEvent', 'DanceEvent', 'Festival')
        AND coalesce(end_date, start_date) >= strftime('%Y-%m-%dT%H:%M:%S', 'now'));
