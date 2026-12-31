# 26. Artists are looked up once, at MusicBrainz

- Status: accepted, in part superseded by [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md)
- Date: 2026-12-26

## Context

Events name artists. What they play, their website and their profiles are the same for every date, so finding out per event would be the same work again and again. MusicBrainz knows many of them, is open to everybody and needs no language model. But a name is not an identity: there are many bands called Nebula, and a small band here may only share its name with an entry there. Artists are people. Showing somebody a stranger's profile is worse than showing nothing.

## Decision

**Once per artist.** Whoever plays music here soon or is followed is looked up once, and again after 120 days. The website found there becomes the artist's website if nobody has entered one, so tours are read for followers (ADR 0024).

**A name is not enough.** An entry counts if exactly one of those with this name

- has a link that is also on the event's page or among the links entered here, or
- has a genre that is also on the event's page. Genres everybody has, such as rock, do not count.

Otherwise nothing is shown and curators find a question on the artist's page and under *Jobs*. A person has the last word: "none of them" is never asked again, and a wrong match can be undone. No language model decides about identity.

**Others only give a hint.** The identifier travels in the artist's signed record, in a new optional field. Whoever receives it looks at this one entry and checks the name, instead of searching and asking a person again. There is no question to the index: MusicBrainz is already the shared place.

**Licences are kept apart.** Names, links and identifiers are CC0. Which genres an artist has comes from tags and is CC BY-NC-SA 3.0. So genres are never put into our records, each instance fetches them itself, and the page names the source and licence. Who runs an instance commercially needs an agreement with MetaBrainz or sets `HAPPENINGS_MUSICBRAINZ_URL=off`.

**Politely.** One request a second at most, with the name and address of this project. The service is often busy for a moment, so a refused request is sent again with growing pauses, up to about a minute in all. After that everything rests for ten minutes.

## Consequences

MusicBrainz learns which names an instance looks up, not who follows whom. Theatre, readings and everything else that is not music find nothing there; Wikidata may follow. Artists come from what programmes name, so an event whose programme names nobody has nobody to look up.
