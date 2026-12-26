# 24. Artists' websites are read as tours

- Status: proposed
- Date: 2026-12-26

## Context

Events are found through venues: a channel belongs to a venue, and all it finds happens there. Artists announce their dates on their own websites. There one address names many venues, most of them far away.

## Decision

**A tour is its own thing.** The website of an artist somebody follows is read as a *tour*, in the same order as a venue's: feed, event data, language model. Interval, memory and errors are kept per tour. What was found is kept as candidates, with their provenance.

**Places are part of the answer.** Every date needs a city that is printed on the page. A date without one is dropped, and so is a year that is not on a page which groups its dates by year.

**Only what is near becomes an event.** Cities are located first, each once. A date is taken in if it lies within the reach a follower of the artist has for artists. The others stay on the artist's page as plain lines. If people move or start to follow, the kept candidates are looked at again without reading the page.

**Known venues first.** A date goes to a venue we know with the same name in the same city, otherwise to a new venue. There it is observed through a channel of kind `tour`, like what peers tell us. So matching stays the only writer, and a date both sides announce is one event. What a venue says about itself comes before what a tour says.

**Finding is not researching.** Reading a tour ends with observed events and their links. Looking closer at a single event (description, genre, picture) is the same work whether a venue or a tour announced it, so it is not part of this and starts from the stored event.

**Not shared for now.** Other instances get no events from tours: they would take us for a source of the venue.

## Consequences

A venue can exist without being read. If somebody adds its website later, it becomes an ordinary one. Cities have several names (Köln, Cologne); names of venues are compared within a short distance, not by the city's name. Social networks stay links (ADR 0012).
