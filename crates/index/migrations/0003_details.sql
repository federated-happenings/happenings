-- Events whose page somebody has read, by its address, so that nobody has to read it again.
ALTER TABLE record ADD COLUMN page TEXT;
CREATE INDEX record_details ON record (page) WHERE page IS NOT NULL;
