# 70. Names come from the event's own page, whatever kind it is

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0025](0025-one-job-per-event.md), [ADR 0030](0030-sales-are-data.md)

## Context

Who plays was taken from an event's own page only for festivals and exhibitions, because their programme comes last. A club prints "Klubnacht" and its floors in the programme and fifty names on the page of the night. The model read all of them, they were stored with the page, and nobody ever saw them.

People could not see either that a page had been read, or ask for it to be read again.

## Decision

**Names count for every kind of event.** They are added to those we have, like those of a second source, and only if they are printed on the page (ADR 0025). A name that is part of one we have, or the other way round, is nobody new: "Lotte Fluss" next to "Lotte Fluss & Band".

**An instrument is no part of a name.** "Lotte Fluss – Posaune / Tuba" is Lotte Fluss, whatever source prints it. Only a known list of instruments behind a dash is cut off, so names with a dash of their own stay whole.

**What was read before the change counts, too.** The migration takes the names from what is stored, so no page is read and no question asked again for them.

**A page can be read again by hand**, by curators, at the event. What is known stays until the new answer is there, whatever goes wrong. Then neither an unchanged page nor another date of the event is a reason not to ask the model. The poster is not looked at again.

**The event says what became of its page**: when it was read and by whom, how many names were on it, why it could not be read, and when it has its next turn.

## Consequences

More artists become known, and each is looked up once (ADR 0026, 0034). That takes the free questions of some days after the update. A name that is part of another's is left out even if both play.
