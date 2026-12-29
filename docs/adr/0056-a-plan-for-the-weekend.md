# 56. A plan for the weekend is worked out, not stored

- Status: accepted
- Date: 2026-12-29

## Context

The wall says what is on, "Dabei" says what is settled. Nobody says what would make a good weekend of it: what fits together in time, suits this person and leaves nobody rushing across town.

## Decision

**`/wochenende` fills the gaps around what somebody said yes or maybe to.** Saturday and Sunday have two halves, one by day and one from 17:00, Friday only the evening. A night until 5:00 belongs to the evening before. A half holds one thing, so whatever is settled there leaves no suggestion.

**The best comes first.** The order is that of the wall ([scoring](../architecture.md)): taste, whom they follow, and friends who let them know that they go. Something this person would rather not see is not suggested, even if the gap stays.

**Nothing overlaps, and the way counts.** Up to 25 minutes on foot, otherwise by bus or bike, and 20 minutes if a place is not on the map. An event without an hour is not suggested, because nobody can say whether it fits. One without an end is taken to last three hours.

**A free afternoon gets an exhibition** that runs then and is not known to be closed that day, those they want to see first.

**The plan is worked out anew each time and never stored.** "Etwas anderes" keeps what was passed over in the address, so it is forgotten with the page and says nothing about taste. A no does.

**Friends who go somewhere else are listed below,** also if it overlaps.

## Consequences

- The plan changes when a new event is found. What counts is under "Dabei".
- The rules are in `core/src/weekend.rs`, without database and clock.
- No language model is asked.
