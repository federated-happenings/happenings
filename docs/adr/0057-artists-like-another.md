# 57. Similar artists come from what is known here

- Status: accepted
- Date: 2026-12-29

## Context

Somebody who likes a band wants to know whom else to hear. Music services answer that with artists from everywhere. Here only those help who can be heard nearby, and asking a service would tell it whose page is open.

## Decision

**The page of an artist names up to six others who are alike and play within reach in the next 90 days.** Nobody else is shown, no matter how similar.

**Alike means shared genres**, with those above them ([ADR 0042](0042-a-small-tree-of-genres.md)). What few play counts more than what everybody plays. "Both electronic" alone is not enough.

**It also means a shared stage**, if there were at most twelve on the bill. Up to four are enough even without a genre.

**Nothing new is read for it.** It uses genres and evenings that are known anyway ([ADR 0053](0053-what-people-and-places-are-known-for.md)), asks no service and no model, and adds no artist and no venue. It is worked out when the page is opened.

**The reason stands beside the name**: the genres both have, or that they shared a stage.

## Consequences

- Without genres and without shared evenings the section is missing.
- It gets better as genres are found or corrected ([ADR 0055](0055-genres-by-hand.md)).
- Shared evenings are those on public programmes. Private events never count.
- The score of events does not change.
