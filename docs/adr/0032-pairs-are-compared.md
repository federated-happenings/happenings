# 32. Pairs that may be one event are compared, and every merger can be undone

- Status: accepted, in part superseded by [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md)
- Date: 2026-12-27
- Adds to: [ADR 0007](0007-provenance-and-annotations.md), [ADR 0019](0019-agents-come-last-and-are-checked.md)

## Context

Two sources call the same evening "Lieder am Kamin" and "Konzert: Lotte Fluss". Matching while reading compares titles, so both stayed and hung side by side. Until now such pairs were only written to a log. A wrong merger is worse than a duplicate: it hides an event.

## Decision

**Rules merge only what is clear.** While reading, a similar title at the same venue on the same day is the same event, as before. New: not if the starts are more than three hours apart (two shows a day), and not if the titles carry different numbers ("ab 4", "ab 8").

**Everything else is looked for among the stored events.** Every five minutes all upcoming events are compared. A pair is noted if both are at one venue on one day and have a somewhat similar title, the same people or the same start (for exhibitions: the same last day); or if they are at places within 150 metres and the title fits. What one source lists as two is a pair only if the start is the same and at least two people and half of the shorter line-up are at both ("Kessler (live) b2b Mira" are Kessler and Mira): clubs announce a night by guest and by series. An opening is not its exhibition, a concert not its festival.

**A model compares, a person has the last word.** Each pair is one question, within the share of the daily limit that details have. The answer is yes, no or unsure. A yes does not count if the starts are more than three hours apart. Unsure, and everything on an instance without a model, waits on the page *Jobs* for whoever looks after the venues. What a person said is never asked again.

**Merging keeps everything.** The event that stays has all observations and is written anew from them, the venue's own source first. Answers, tickets and what people have seen move along. The event that is already in somebody's calendar stays, otherwise the older one. The other number leads to it and is never given to another event.

**So it can be taken apart.** Any source but the first can be made an event of its own again, from what it said last. If it came with a merger, it has its old number again, so links and calendars are right. Both events are then written from their own sources, and the visibility of each is that of its sources. Answers stay with the first event.

**One source, two entries.** If two entries of the same source are merged, the second becomes an echo: it is recognised, but has no say. If only the second links to a page of the right day (`/schedule/2027-01-16`), the first becomes the echo.

An echo leaves again by itself when its source gives another day: at once if its address names that day, otherwise when it says so twice, because an event that is put off moves with all its entries, but one after the other. The evening it leaves keeps its number and answers.

**From a model to a recipe.** A recipe names the entries of a page anew. If neither title nor link fits what a model read there before, the event is there twice. So the two count as different sources when pairs are looked for, and the same start is enough to ask. If they are merged, the entry the page is read by now has the say.

**Links that name another day.** A model sometimes takes the link of the entry above or below. If an address names a day that is not the event's, and another event of the same source is on that day, the link is wrong: the one of the right day takes its place, or none. Without such another event it stays, because an event that was put off may keep its address, and days that are not to come are those of blog posts. An event stored with a wrong link is recognised by the very same title and start when the source comes with the right one, and nobody else's entry is taken for it.

## Consequences

A decision is logged with who made it and why (*Betreiben*). If two events were both in one person's calendar, one entry stays there and has to be deleted by hand.

How good a model is at this can be measured: `happenings doubles test` asks it about a test set of made-up pairs. A test makes sure that the rules pass on every duplicate in the set and merge nothing wrong.
