-- When a house is open, as OpenStreetMap writes it (ADR 0044). NULL: not said, or not asked yet.
ALTER TABLE venue ADD COLUMN opening_hours TEXT;
-- Whoever is known on the map already is asked soon.
UPDATE venue SET located_at = NULL WHERE osm_id IS NOT NULL;
