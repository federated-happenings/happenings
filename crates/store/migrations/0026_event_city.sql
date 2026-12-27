-- Organisers often print only the city of an event. It is kept with the event: the name as asked
-- for in `locality`, which says where that is.
ALTER TABLE event ADD COLUMN locality TEXT NOT NULL DEFAULT '';
ALTER TABLE locality ADD COLUMN city TEXT NOT NULL DEFAULT '';
ALTER TABLE locality ADD COLUMN state TEXT NOT NULL DEFAULT '';
ALTER TABLE locality ADD COLUMN country TEXT NOT NULL DEFAULT '';
-- Only a memory of what the map said. It is asked again, now for state and country, too.
DELETE FROM locality;

-- An organiser is no place. What we found in its imprint is an office, and its events have
-- cities now: read them again.
UPDATE venue SET address = '', city = '', region = '', state = '', country = '', lat = NULL, lon = NULL,
    address_source = NULL
WHERE address_source IS NOT NULL AND id IN (SELECT venue_id FROM channel WHERE roams);
UPDATE channel SET raw_hash = NULL WHERE roams;
