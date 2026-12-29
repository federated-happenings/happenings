# 55. A person has the last word about genres

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0053](0053-what-people-and-places-are-known-for.md)

## Context

Genres are read from pages, taken from MusicBrainz, passed on from artists to events and counted for venues. One wrong genre of an artist therefore reaches all their evenings and every venue they play at. Nobody could correct it.

## Decision

**Curators correct genres with one tap** on the page of an event, an artist or a venue: away with this one, add that one, or back to what we find out ourselves. It counts for everybody on the instance.

**For events and artists the whole list is kept,** not the change. What a person chose stands above every source, also if new data comes later, and also if the list is empty: then nothing fits, and nobody is asked instead. An event keeps its own list when its artist is corrected.

**A corrected event counts as one that names its genres itself.** Artists and series learn from it as before. When it is forgotten, its past evening remembers that the list came from a person.

**From a venue genres can only be taken away.** What a venue is known for is counted from its evenings, so there is nothing to add. A genre taken away no longer counts there, nor do parts of it, nor when new evenings name it.

**The page of an event says whose genre it is** and leads to the artist, because a mistake is best corrected where it begins.

## Consequences

- Corrections stay on this instance. They are not part of signed records.
- An artist somebody corrected is not forgotten, even without events.
- A corrected artist does not get better by itself any more. "Zurücksetzen" undoes that.
