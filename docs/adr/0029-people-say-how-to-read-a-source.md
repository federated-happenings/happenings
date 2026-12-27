# 29. People say how to read a source

- Status: accepted
- Date: 2026-12-26

## Context

Some pages list more than people want: all cities of a tour, all series of a theatre. Some organisers have no house, so their events belong to other places. Some programmes are pictures. None of that should need a change of the program for one page (issue 85).

## Decision

**Rules belong to a channel.** Its curators can say which words an event must have, which cities count, and leave a remark for the language model. Words and cities are checked by us, after any extractor, so they work without a model and hold whatever a model answers. The remark only helps the model to read; what it returns is still checked against the page (ADR 0019).

**An organiser is a venue that roams.** It keeps its page and its channel, so people can follow it. Each of its events goes to the place printed with it, the way tours do (ADR 0024). An event whose place is not known stays with the organiser. Without chosen cities, events too far from everybody here are left out.

**Pictures are looked at when words are missing.** If a page has no dates, up to four pictures whose names look like a current programme are transcribed (ADR 0028). Curators can also say that the programme is in pictures; then names do not matter. Their addresses are part of what has to change before a model is asked again. robots.txt and reservations of the server that keeps the picture count.

**Changed rules clean up.** Upcoming events only this source told of, which no longer fit and which nobody answered, are removed. If a source becomes an organiser on the road, or stops being one, its events first stay as they are: only a reading that found events tells where they belong, and it may have to wait for a model. Then those it did not name again are removed.

## Consequences

A picture replaced under the same address goes unnoticed until somebody presses "Jetzt lesen". Whoever lends a model to others (ADR 0022) reads no pictures for them, because the others could not check the result. Rules are not shared with other instances.
