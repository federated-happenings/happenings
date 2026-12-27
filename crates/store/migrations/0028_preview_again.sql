-- Pages that offer nothing for links are read below their title now (ADR 0037): look again at
-- those without a picture or with a short text.
UPDATE preview SET next_at = changed_at WHERE picture IS NULL OR length(text) < 200;
