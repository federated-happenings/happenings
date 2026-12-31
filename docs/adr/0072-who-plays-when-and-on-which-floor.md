# 72. Who plays when, and on which floor

- Status: accepted
- Date: 2026-12-31
- Extends: [ADR 0025](0025-one-job-per-event.md), [ADR 0038](0038-one-website-several-houses.md), [ADR 0040](0040-recipes-come-first.md), [ADR 0070](0070-names-from-the-events-own-page.md)

## Context

A long night has fifty names on four floors. As one list they help nobody: people want to know when somebody plays, and where. Pages of events print it, but hours often only a day or two before. Some clubs have floors that are nearly clubs of their own, with their own crowd. In others, a floor is just the next room.

## Decision

**A line-up is a list of sets**: name, floor or stage, what stands behind the name (a label, "live"), begin and end. All but the name may be empty. It is stored with what else the event's page says, and handed on with it (ADR 0025). A set needs to be printed on the page, and hours that do not fit the event are dropped.

**A recipe can read it without a model.** The table `[lineup]` says where the sets are on the pages of single events. What it finds counts more than what a model answers, and the model is told not to look for it. If only the hours are new, no question is asked. Pages without such a recipe are left to the model.

**Long line-ups are read again shortly before**: 72, 36 and 6 hours before the event, for concerts, parties and festivals with three names or more.

**The hour an event starts may come from its page**, if the programme names only the day. A source that knows only the day does not take the hour away again.

**A floor is a heading, and only by hand more than that.** The page of the event sorts the sets by floor, whatever the venue. Curators can give a floor an entry of its own at the venue, from the names the pages of its events print. It can be followed then, and lists what is on it. It belongs to its venue and is where the venue is, but it is no house (ADR 0038):

- An event is in one house, but on several floors. So it stays at the venue, and its floors are looked up by their names in the line-up each time. Nothing has to be sorted again when a floor is added or removed.
- Nobody is asked on which floor something is, and no floor is looked for on the map.

## Consequences

The Berghain is read without a model, programme and nights. Up to three more visits to the page of an event with a long line-up, and as many questions if it changes and no recipe knows it. Events read before are read once more after the update, if they have three names or more.

A floor that the page calls by another name than before needs a new entry. Pages that join floors ("Lobby + Annex") have them under that heading.
