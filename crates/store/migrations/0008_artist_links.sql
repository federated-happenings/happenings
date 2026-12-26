-- Where else an artist can be found, one address per line. Shown, not read.
ALTER TABLE artist ADD COLUMN links TEXT NOT NULL DEFAULT '';
