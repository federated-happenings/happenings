-- Pages a language model found the programme on (ADR 0019), one address per line.
-- With them, a visit needs no searching.
ALTER TABLE channel ADD COLUMN pages TEXT;
