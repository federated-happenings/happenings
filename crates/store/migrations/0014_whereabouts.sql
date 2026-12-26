-- Where a venue is beyond its city, as the map says, and where its address was found.
ALTER TABLE venue ADD COLUMN region TEXT NOT NULL DEFAULT '';      -- district around the city
ALTER TABLE venue ADD COLUMN state TEXT NOT NULL DEFAULT '';
ALTER TABLE venue ADD COLUMN country TEXT NOT NULL DEFAULT '';
ALTER TABLE venue ADD COLUMN address_source TEXT;                  -- NULL: entered, or printed with an event
ALTER TABLE venue ADD COLUMN located_at TEXT;                      -- when we looked last
