# 36. An event may name only its city, and people choose how far to look

- Status: accepted
- Date: 2026-12-27

## Context

An organiser is a venue that roams (ADR 0029). Many print only the city of an evening, not the hall. Such an event stayed with the organiser and its city was lost, so nobody could tell whether it was near: it counted as near everywhere, or lay at the office from the imprint. People also want to look further than their radius: at the region, the state, the country.

## Decision

**The city stays with the event.** If the organiser names no hall, the event keeps the city, and the map says once where that is. Distance and reach follow from it. The organiser's own address is not looked for: nothing happens there.

**The page of the event may know the hall.** When it is read for details (ADR 0025) and declares its place for machines, the event moves there, with an observation of its own. Whoever organised it stays named.

**How far is a choice of the person.** Steps go from the city over the radius, 50 km, the state, a part of Germany and the country to Europe, and each holds the one before. The map tells to which state and country a home belongs. The choice is remembered and counts for "Aktuell" and "Entdecken". Invitations, museums and everything else keep to the radius.

**Another city is one step away.** The same menu leads to the walls of other cities: those the person has kept, those where something is on, and any they type. Looking at one does not change home. A typed or kept city is remembered.

**What is chosen is also taken in.** Dates of tours and organisers in the chosen area become events, not only those within the radius.

## Consequences

A wide area shows what this instance knows, not everything that is on there. Venues that only say their district are missing from the step "only the city". A reading of an organiser is repeated when somebody chooses another area. Names of parts exist only for Germany, and the continent only for Europe.
