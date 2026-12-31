-- Whom the search did not find is looked for once more (ADR 0076): the search had been blocked for
-- a while, and that counted as "nobody". What a person said stays.
UPDATE artist_profile SET next_at = strftime('%Y-%m-%dT%H:%M:%f+00:00', 'now'), note = ''
WHERE state = 'none' AND how != 'person';
