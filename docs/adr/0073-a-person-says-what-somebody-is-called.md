# 73. A person says what somebody is called

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0034](0034-artists-on-the-web.md), [ADR 0039](0039-one-field-for-every-link.md)

## Context

An artist was known by the name a source printed, and it stayed that way. Adding KETTAMA by the link to a ticket page made "kettama tickets", and nobody could correct or remove the entry. A better link next to it changed nothing. A plain change in the database would not have helped either: artists are recognised by their names, so the next reading would have brought the old one back.

## Decision

**A corrected name is remembered with the old one.** Curators change it on the artist's page. The old name still leads to the same entry, whatever source prints it. What had been looked up by the old name is looked up again, unless a person or a link said who it is.

**Two entries can become one.** If the new name is taken, the page asks. Events, past evenings, links, whom somebody saw and who follows move to the entry that had the name. That cannot be undone, so it takes a second tap.

**A removed name stays away.** The events stay, and the name is gone from their bills. No source brings it back, only a person who enters it.

**Other names are offered, not taken.** If somebody adds a link to a profile and MusicBrainz knows whose it is, the page offers that name. We still do not open profiles. A name that was refused is not offered again.

**Adding a link shows the name.** It was folded away, now it is in sight. Words such as "tickets" or "official website" at its end are left out, and the form says so.

## Consequences

What we hand on to other instances is what the source printed (ADR 0007), so they correct names for themselves. An artist with another name is not tidied away, because the correction would be lost.

A name that two artists share is one entry here, as before.
