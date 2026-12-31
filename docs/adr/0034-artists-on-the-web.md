# 34. The web says who artists are, and it has to prove it

- Status: accepted, in part superseded by [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md) and [ADR 0076](0076-little-known-artists.md)
- Date: 2026-12-27

## Context

MusicBrainz (ADR 0026) knows musicians. Painters, actors, authors and many small bands are not in there, so their pages here stay empty. What they do is written on the web: on their own website, on the page of the exhibition, in Wikipedia. A search engine finds such pages and a language model can read them. But both mix up people of the same name, and a model likes to invent. Artists are people: a wrong profile is worse than none.

## Decision

**Whom.** Artists who appear here soon or are followed and whom MusicBrainz does not know, once per artist, after the pages of their events are read. Curators can start a search for anybody. Without being asked, the search uses at most half of the day's questions.

**Where.** Links people entered, links on the event's page with the name in their address, the event's page itself, Wikipedia, and a search engine if admins have chosen one: SearXNG on a machine of their own, or Brave with a key. A hit is only an address. We open it like every page, with robots.txt and reservations respected, and up to five pages that print the full name go to the model in one question.

**Copied, not written.** The model picks sentences. Each has to stand word for word on one of the pages, otherwise it is dropped. The page is named below the text, with licence if it is Wikipedia. Website and profiles are not the model's choice: they are links on these pages with the artist's name in the address. The model is told to leave out private matters.

**A model does not decide about identity.** This part of ADR 0026 stays. A page counts by itself if

- it is linked from the event or the artist's profile here, links to an address known to be theirs, or is linked from a page that counts, or
- it names a venue where the artist appears here, together with its city.

If only other pages are left, the result is a proposal. Curators see it on the artist's page and under *Jobs* and say yes or no. After a no, these pages are never used for this artist again, and there is no new search unless a person asks.

**One building block for searching.** `search.rs` knows nothing about artists. Other parts may use it, and `agent::ask_json` for a question with a schema of their own.

**Stays here.** Profiles are not part of our signed records. Texts belong to others, and each instance can find them itself.

## Consequences

The search engine learns names and venues from public events, not who follows whom. Private events are never searched for. With SearXNG at home, the engines behind it see the questions without knowing which instance asks, but they may block it for a while. Without a search engine, small artists are found only through links on event pages.

A page that names both a namesake and the venue would be believed. Every profile can be taken back with one press.
