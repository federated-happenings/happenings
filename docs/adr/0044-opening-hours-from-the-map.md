# 44. Opening hours come from the map

- Status: accepted
- Date: 2026-12-28
- Adds to: [ADR 0033](0033-suggested-venues.md), [ADR 0043](0043-venues-on-the-map.md)

## Context

An exhibition is on for months, but not on Mondays. Whoever wants to go needs to know whether the museum is open today. Websites say it in prose, each its own way, and few of them for machines. OpenStreetMap has it for many museums in one notation, and since ADR 0043 we know which entry is theirs.

## Decision

- Hours are read from the venue's entry at OpenStreetMap, once a month, and kept as written there.
- They are shown for houses with exhibitions: on the page *Museen*, on the exhibition and on the venue, with the source named. Bars and clubs are left out; there the event says when it starts.
- `core/src/hours.rs` understands weekdays, seasons, single dates, public holidays and closed days. If an entry contains anything else, nothing is shown.
- On holidays and around Christmas an entry that does not mention them is not trusted: *Heute vielleicht andere Öffnungszeiten*.
- Hours are data of the map (ODbL). They are not put into our records; every instance asks for itself.

## Consequences

- No model and no reading of prose is needed.
- Wrong hours are corrected at OpenStreetMap, for everybody.
- A single day on which a museum closes for a new hanging is not known.
