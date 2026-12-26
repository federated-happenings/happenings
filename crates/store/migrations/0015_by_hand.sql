-- Events people enter themselves (ADR 0027). `event.visibility` says who sees them: public,
-- circle (everybody here) or private (only the profile that entered it).
ALTER TABLE event ADD COLUMN profile_id INTEGER REFERENCES profile(id) ON DELETE SET NULL;
-- A place only one person knows, for private events. NULL: a venue for everybody.
ALTER TABLE venue ADD COLUMN profile_id INTEGER REFERENCES profile(id) ON DELETE CASCADE;
CREATE INDEX event_profile ON event (profile_id) WHERE profile_id IS NOT NULL;
