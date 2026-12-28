# 27. People enter events themselves, for one, for all here, or for everybody

- Status: accepted
- Extended by: [ADR 0051](0051-circles.md), events for a circle
- Date: 2026-12-26

## Context

A birthday, a flyer from the café, a poster on the way home: some events are on no website. People have them as a message or a photo. Some are for everybody, others are nobody else's business, not even that of the person who runs the instance's venues.

## Decision

**A form with a helper.** *Event hinzufügen* takes a text, a link or a picture. A language model, if there is one, fills in the form with it. What the person sends back counts, so nothing a model says is stored unseen. Without a model the form is filled in by hand.

**Matching stays the only writer.** An entry is a candidate like any other (`Store::enter`). It has its own channel per venue, of the kind `hand`, that is never read and never shared as a source. The observation says that it was entered by hand and which model helped.

**Three audiences.** *Nur ich* is private, *Alle hier* is for the people of this instance (`circle`), *Öffentlich* also goes to the index if the instance shares. The first is the default and open to all; the others are for curators, who look after what people see here anyway.

**Private means private.** `upcoming`, `event`, `venues` and `venue` in the store never return private events or places; pages have to ask for them in somebody's name (`…_for`). Private events are not compared or merged with others, not researched, not handed to plugins, and names in them that we do not know stay in the text and never become artists we look up elsewhere. The place of a private event is a venue only this person sees. It has an id nobody can guess and is never sent to the map. Places with events for this instance only are not sent there either.

**The venue has the last word.** If a source later tells of the same event, that source leads, and an event for this instance becomes public. Until then whoever entered it may change or delete it.

## Consequences

An event at a private place has no distance. Whoever has access to the database can read private events; they are hidden, not encrypted. With a cloud model, the texts and pictures people hand over go there, which is why the form names the model.
