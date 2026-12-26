-- Wishes, answers and offers between instances (ADR 0022).
ALTER TABLE record ADD COLUMN target TEXT;  -- wishes: keys of those who may help, by line; answers: who asked
CREATE INDEX record_help ON record (kind, at) WHERE kind IN ('wish', 'answer', 'offer');
CREATE INDEX record_answer ON record (target, venue) WHERE kind = 'answer';
