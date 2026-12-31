-- The model named an artist, its proof did not hold, and that counted as "nobody" (ADR 0069).
-- These questions are open again, as they were before, and the model is asked once more.
UPDATE artist_match SET state = 'open',
    how = coalesce(json_extract(v.before, '$.how'), ''),
    options = json_extract(v.before, '$.options')
FROM verdict v
WHERE v.kind = 'artist' AND v.about = artist_match.artist_id
    AND v.state = 'done' AND v.answer = '' AND v.reason = 'Es fehlt ein Beleg.' AND json_valid(v.before)
    AND artist_match.state = 'none' AND artist_match.how = 'model';

UPDATE artist_profile SET state = 'open',
    note = json_extract(v.before, '$.note'),
    how = json_extract(v.before, '$.how'),
    what = json_extract(v.before, '$.what'),
    about = json_extract(v.before, '$.about'),
    fields = json_extract(v.before, '$.fields'),
    url = json_extract(v.before, '$.url'),
    links = json_extract(v.before, '$.links'),
    sources = json_extract(v.before, '$.sources'),
    model = json_extract(v.before, '$.model'),
    raw_hash = json_extract(v.before, '$.raw_hash')
FROM verdict v
WHERE v.kind = 'profile' AND v.about = artist_profile.artist_id
    AND v.state = 'done' AND v.answer = '' AND v.reason = 'Es fehlt ein Beleg.' AND json_valid(v.before)
    AND artist_profile.state = 'none' AND artist_profile.how = 'model';

DELETE FROM verdict WHERE state = 'done' AND answer = '' AND reason = 'Es fehlt ein Beleg.'
    AND ((kind = 'artist' AND about IN (SELECT artist_id FROM artist_match WHERE state = 'open'))
        OR (kind = 'profile' AND about IN (SELECT artist_id FROM artist_profile WHERE state = 'open')));

-- The title counts now, and so does what is known about the same page.
DELETE FROM verdict WHERE kind = 'house' AND state = 'unsure';
