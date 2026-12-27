-- What a model made of an event's own poster (ADR 0031): colours and shapes as JSON, never the
-- picture. '-' is: looked, there is none. '' is: not looked yet.
ALTER TABLE research ADD COLUMN poster TEXT NOT NULL DEFAULT '';
-- Pages read before now are opened once more for it.
UPDATE research SET next_at = changed_at WHERE state = 'done';
-- Which motif a curator wants: '-' none, a number is the one we make up at that throw.
-- NULL: from the poster if there is one, else the first we make up.
ALTER TABLE event_look ADD COLUMN motif TEXT;
