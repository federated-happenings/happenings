# 52. Many venues: a first look for all, reading only on request

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0024](0024-tours-bring-their-places.md), [ADR 0033](0033-suggested-venues.md), [ADR 0046](0046-similar-events.md)

## Context

Tours, organisers and artists' pages bring venues nobody has added. On the first instance they are soon the majority: a name, an evening, no colours. Reading all of them would find new artists, whose tours name new venues, and so on. That never ends, and every website without data costs questions to a model.

The page with all venues was made for a dozen.

## Decision

- **Every venue gets one look, no venue is read by itself.** Its website is opened once for colours, typeface and logo. Only that page, its style sheets and its logo, no programme, no model, one venue every five seconds. robots.txt and reservations count as everywhere. Who does not answer has another chance after a month.
- **The look stops there.** What is found never leads to another venue, so the net does not grow by it.
- **Nothing somebody chose is touched.** A venue with colours or a logo is left alone, also after its look was taken away on purpose. Platforms are not opened, and a logo that several venues of one website share is only offered.
- **The website may come from the map.** OpenStreetMap often knows it when a tour does not.
- **Reading is offered to curators where it is worth it:** venues with the most events that suit this person, six at most. One press reads the programme; nobody has to follow the venue for it.
- **Venues are alike by their programmes, too.** From the vectors of the texts (ADR 0046) each venue gets the middle of its own. Two are alike if they are much closer than pairs usually are. It needs eight venues with three different texts each, and says a little less in the points of ADR 0033 than one artist somebody follows.
- **Data beside a page is read before the page.** Some websites offer their whole programme as JSON-LD in a file of its own and say so in the head (`rel="alternate"`). It needs neither a model nor an agent, however complicated the page looks.
- **The page of venues searches instead of listing.** Followed ones first, then those where something is on, 24 at a time, with the biggest cities as filters. All of it are links and a form.

## Consequences

A venue from a tour looks like itself after a few minutes, or not at all if nobody knows its website.

Migration 0040 marks all venues without a look as due and asks the map once more about those without a website. With many venues that takes a while, at one question a second.

Venues we only know from an index are not compared by their texts, because nobody here has read them.
