-- Imprints are found under more names now, so venues without an address get another look.
UPDATE venue SET located_at = NULL WHERE address = '';
