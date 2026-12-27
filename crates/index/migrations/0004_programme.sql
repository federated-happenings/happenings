-- The next events of a venue, for instances that look for venues (ADR 0033).
CREATE INDEX record_programme ON record (author, venue, ends) WHERE kind = 'event';
