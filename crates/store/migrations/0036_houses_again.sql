-- More houses are found on the map now (ADR 0043), so those not found are looked for again. A venue
-- with several houses has no entry of its own any more.
UPDATE venue SET located_at = NULL
WHERE (osm_id IS NULL AND (address != '' OR part_of IS NOT NULL))
    OR (osm_id IS NOT NULL AND id IN (SELECT part_of FROM venue WHERE part_of IS NOT NULL));
