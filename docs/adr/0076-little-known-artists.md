# 76. Little-known artists are looked for where they are

- Status: accepted
- Date: 2026-12-31
- Changes: [ADR 0034](0034-artists-on-the-web.md)

## Context

A DJ who plays small clubs has no website and no article. What there is of them is a profile at SoundCloud, a name on a bill, a link on a club's page. We threw exactly that away: hits at SoundCloud, Bandcamp and the like were never opened, a name of four letters was never recognised in an address, and the model was told to leave out whatever is in doubt.

Worse, a search engine that had blocked us looked like one that finds nothing. People stayed without a profile for two months because nobody could look.

## Decision

**A search that is blocked is not an answer.** If SearXNG finds nothing and some engine behind it is silent, we ask once for somebody everybody knows. If that finds nothing either, the engine is left alone for half an hour, then longer, up to twelve hours. Meanwhile nobody is searched for unless a person asks. There is a minute between two questions to SearXNG.

**Up to four searches, one after the other**: trade and city, SoundCloud, the rarest name on the same bill, the venue. We stop once a page is sure, after two at the earliest.

**Profiles are read where that is wanted.** SoundCloud tells programs name and description of a profile through its [oEmbed address](https://developers.soundcloud.com/docs/oembed). Bandcamp and Mixcloud are read like any page. Instagram and others stay a link. Resident Advisor stays a link, too: its terms want no programs.

**Two lines are enough.** A trade, or a link that fits, makes a profile. There need not be a text.

**The model says why, page by page.** It copies words from our events and from the page. We look whether both are there and whether they share a word that means something, which the name, "Musik" or "Club" do not. Then the profile appears, listed under *Jobs* with these words, and one press takes it back. Without such words it stays a question.

## Consequences

With SearXNG one artist takes some minutes, and a few hundred take a day. Whoever plays soonest comes first.

Somebody of the same name in the same city can pass, if the page says nothing else. The name alone never does.
