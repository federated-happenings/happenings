-- Marks that no website offers (ADR 0066). They stay when the website is read again.
--   ''      offered by the website
--   'name'  the name of a house, drawn by us
--   'own'   made from a picture somebody chose
ALTER TABLE mark_found ADD COLUMN origin TEXT NOT NULL DEFAULT '';
