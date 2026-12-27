# 33. Suggested venues: programmes are compared, no model is asked

- Status: accepted
- Date: 2026-12-27
- Adds to: [ADR 0017](0017-index-nodes-sqlite-push.md), [ADR 0019](0019-agents-come-last-and-are-checked.md)

## Context

People follow a few venues and would like to hear of others that suit them. Two ways were open: ask the index which venues have much in common with somebody's profile, or let a language model search the web.

| | Index | Model with web search |
| --- | --- | --- |
| Knows | what is really on in the next weeks | what search engines and the model say about a venue |
| Reason | "Auch bei Open Ground: …", can be checked | a sentence that sounds right |
| Costs | one call a day | a search service, and questions from the daily limit |
| Who learns of the taste | nobody | the search service, perhaps the model's provider |
| Fails | where few instances share | without model or service; closed or invented venues have to be weeded out |

An index is only as good as the instances around it. At the start there may be none.

## Decision

**What is on decides.** A venue suits somebody if artists they follow are on there, or artists who are also on at a venue they follow, or if genres and kinds of events are spread alike. The arithmetic is in `core/src/affinity.rs`, without a model, and every suggestion says its strongest reason.

**Three sources, in this order.**

1. Venues already here that this person does not follow, for example from an artist's tour.
2. The index: `GET /net/v1/venues?near=<rough area>` hands out signed records of venues with their next twelve events.
3. The map: clubs, concert halls, theatres, cinemas, arts centres, museums and galleries with a website, from an Overpass server, once a month. We do not know what is on there, so they come last, at most three of a sort, and only if a followed venue is of that kind.

**The taste stays at home.** Index and map hear an area rounded to ten kilometres, never whom somebody follows. Comparing happens on the instance.

**A suggestion is not a venue.** What was found is a note of the instance. It becomes a venue, and its events events, only when somebody adds it, and then its own website is read as always. *Nichts für mich* is remembered per person.

**A model may come later, as a fourth source.** It can find what neither index nor map knows. It then delivers names and addresses, which are checked like everything else, never a verdict about taste.

## Consequences

Suggestions work on a single instance without a network and without a model, but there they are only as clever as "a club, like one you follow". With an index they get better with every instance that shares.

Data of the map is © OpenStreetMap contributors (ODbL) and named where it is shown. It is not put into our records. `HAPPENINGS_PLACES_URL=off` asks nobody; a server of one's own can be set instead.

Older indexes do not know the call. Then there are no suggestions from there, and it is tried again every six hours.
