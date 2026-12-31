-- Why nothing is on there, as its own website says, as JSON (ADR 0075).
ALTER TABLE channel ADD COLUMN quiet TEXT;
-- So many upcoming events were known when all of them were gone from the page at once.
ALTER TABLE channel ADD COLUMN gone INTEGER NOT NULL DEFAULT 0;

-- Pages on which the model saw nothing are only read again once they change. It is asked once more,
-- now that it can say why.
UPDATE channel SET raw_hash = NULL, last_run = NULL
WHERE extractor = 'llm' AND pages IS NULL AND last_error IS NOT NULL;
