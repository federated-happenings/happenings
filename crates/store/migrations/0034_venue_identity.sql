-- Which house a venue is, in the words of OpenStreetMap ("way/123") and Wikidata ("Q42"), so
-- that one house under two spellings is known as one (ADR 0043).
ALTER TABLE venue ADD COLUMN osm_id TEXT;
ALTER TABLE venue ADD COLUMN wikidata_id TEXT;
-- What the map found under a name.
ALTER TABLE locality ADD COLUMN osm_id TEXT;
-- Venues whose place is known were not looked up any more.
UPDATE venue SET located_at = NULL WHERE address != '' AND country != '';
