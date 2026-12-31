# 74. Links of venues and artists are alike

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0024](0024-tours-bring-their-places.md), [ADR 0039](0039-one-field-for-every-link.md)

## Context

A venue could be read from several addresses, but its page had no field for that. The way was to add a link as if it were new and to type the very same name, otherwise there were two venues. An artist had one field for a website and another for profiles, and only the website was read. A link could not be taken away from either.

## Decision

**One list and one field, at both.** Whoever curates adds an address on the page of the venue or artist. The address says what it is: platforms with profiles are shown, everything else is read. Calendars for everybody and encyclopedias are refused at a venue, as before, and only shown at an artist. Venues can have profiles, too.

**All pages of an artist are read**, each on its own turn. The first is what we call their website.

**Every link can be taken away, and the page says before what goes with it:** events ahead that only this link told of, unless somebody answered or has a ticket. If it was the only one that is read, the whole entry may go as well.

**What stays keeps its source.** Rule 1 says that no event is without an observation, so a channel that was taken away stays as a silent one of the kind `gone`. It is not read, shared or listed. Where another source tells of the same event, that one has the word from then on. Adding the address again wakes the channel.

**A website taken from an artist stays away**, also if a search by name finds it once more.

## Consequences

Links that were entered before as "profiles" and are websites are read now, for artists somebody follows.

A second address that prints the same programme makes no doubles, matching sees to that as for any two sources. It does cost a visit, and a question if a model reads it.
