# 67. A museum can be read for its exhibitions alone

- Status: accepted
- Date: 2026-12-31
- Adds to: [ADR 0029](0029-people-say-how-to-read-a-source.md)

## Context

Museums print guided tours, workshops, concerts and openings next to their exhibitions, often dozens a month. Whoever looks for exhibitions finds the wall full of tours.

## Decision

**It is one more rule of a source**, beside words and cities: *Nur Ausstellungen lesen*. There is no switch for all museums, because some have concerts people want.

**A new museum starts with it on**, however it is added. A museum is what declares itself one, or has it in its name (museum, Kunsthalle, Kunstsammlung, Pinakothek). When a link is added the choice is in sight.

**Museums that are here already are not switched over silently.** The page *Museen* asks curators once, for all of them together, and says how many events would go. Other places with exhibitions are in the list, too, but not ticked.

**Code says what an exhibition is, no model.** Whatever is open for more than a day and a half and is no workshop, course, tour or festival by its title. Up to two weeks its type must not say otherwise; beyond that the type is ignored, because it is often guessed from a word ("Film als Form"). What has a first day and no last one counts if its type says exhibition and its title names no occasion. All that passes is stored as an exhibition, so that it is on the page *Museen*.

**What goes** are upcoming events only this source told of and nobody answered, as with the other rules. Answered ones stay, and are still kept up to date: a new hour or a cancellation, and a new day if the website gives the entry a number of its own.

The rules now also count for what an agent or a helping instance brings.

## Consequences

- Switched off again, the next reading brings back what the website still names.
- The model still reads the whole page, so this saves no questions to it.
- A tour that a page lists as one entry for months, without a word for it in the title, counts as an exhibition. An exhibition called "Festival" does not.
