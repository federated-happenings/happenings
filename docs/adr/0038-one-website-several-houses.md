# 38. One website may speak for several houses

- Status: accepted, in part superseded by [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md)
- Date: 2026-12-27
- Extends: [ADR 0029](0029-people-say-how-to-read-a-source.md)

## Context

A source belonged to one venue, and all it told happened there. The Kunstsammlung NRW has one website and two museums, K20 and K21, which are a walk apart. The Pinakotheken in Munich are similar. "Findet an wechselnden Orten statt" is for organisers on the road: it takes any place that is printed, and drops what is far away. A museum has few houses, always the same, and its overview often does not say which one it means.

## Decision

**A house is a venue that belongs to another one** (`venue.part_of`), one level deep. It has its own address, colours and followers. The website stays with the venue it was added for, and so do its channel and all observations. Only the place of the event is the house.

**The house is read, never guessed.** In this order:

1. The place printed with the event, or a house in its title.
2. The event's own page, opened once in the background and again after a week while the house is unknown: its structured data, the short lines below the title, its description if that names one house only, and at last its text without menus and footer, if that speaks of one house far more often than of the others.
3. A person. Until then the event stays with the venue that has the website, and curators are asked.

Several houses for one event are possible ("K20 und K21"). It then stays with the venue and says so.

**What a person said stays**, whatever is read later. A reading that names no house changes nothing.

**A website may offer its houses** when it prints names above addresses. They are a suggestion for a form, nothing is added without a person.

**Whoever follows the venue follows its houses.** Following both counts once.

**A house that goes gives its events back.** With the venue go the houses nobody else speaks of. A house with a website of its own stays.

No model is needed for any of this. If one reads the programme, it is told the names of the houses.

## Consequences

One more page is fetched for each event whose house is not printed in the programme, within the usual limits. Pages that name all houses alike leave the question open. A tour at the same hour in two houses is two events. Other instances get the house as the place of the event, but not that it belongs to a museum.
