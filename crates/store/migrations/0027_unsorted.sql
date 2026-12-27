-- Somebody said that a source is an organiser on the road, or no longer. Its events keep their
-- old places until a reading brings the new ones.
ALTER TABLE channel ADD COLUMN unsorted INTEGER NOT NULL DEFAULT 0;
