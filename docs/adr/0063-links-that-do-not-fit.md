# 63. Links that do not fit are held before they do harm

- Status: accepted
- Date: 2026-12-29

## Context

Every link ends in one of four kinds ([ADR 0039](0039-one-field-for-every-link.md)): a venue, several houses, changing places or an artist. Many links are none of these: a ticket shop, the calendar of a whole city, an article, the page of one evening, a PDF, a profile. Until now somebody had to notice. If they did not, a city calendar became a "venue" with the events of forty places, and taking that apart again is work.

## Decision

**There is a fifth answer: this does not fit.** Looking at a link says so, and says what to take instead: enter the event, open the start page, take the venue's own website. What gives a link away, in this order: its address (well-known ticket shops, calendars, maps, encyclopedias), what the page declares (events at many places, one event the page is named after, an article or a product), its path (below a programme and called like the page, or with a date in front: `/programm/moire-meets-probe`; old websites count instead: `/event.php?id=12`), and a model, if there is one. Most venues declare nothing about their events, so without a model the path is all there is. `/programm/konzerte` and `/programm/januar-2027` are lists and pass. A page that declares itself a place is one, unless its card for links says `og:type: event`: that is about the page, and the place is only named there. Files are turned down.

**A person has the last word.** Under *Trotzdem hinzufügen* the form is still there, because some venues do have only a page at a ticket shop. Profiles are the exception: we do not read them, so they belong to an artist or to nobody. If we merely see no dates, that is a hint and no obstacle. The page may need a browser.

**The first reading is a second look.** Some links show only then what they are. Before its events reach the matching stage, code counts places: eight or more, three or more cities, or three venues that are here already, and none of them has more than half of the events. Then nothing is kept, the link rests, and its page asks: wrong link, changing places, or does all of it belong here? Only first readings are asked, and not those of organisers, of venues with several houses or by a recipe.

**No new approval.** Curators and admins add links themselves, without anybody's yes. The questions go to whoever adds the link. Members suggest links as before, and hear at once if the address alone gives a link away.

## Consequences

A house with eight halls that names them as places is asked once, for no reason. That is one tap, and the other mistake costs an evening.

After the answer the page is read again, which can cost a model's questions a second time. Keeping the events meanwhile would mean storing what nobody has confirmed.

The list of addresses grows by hand, and only the best known are in it. Pages by unknown calendars are caught by their places instead.
