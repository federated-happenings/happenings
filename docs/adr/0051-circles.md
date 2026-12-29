# 51. Circles: private events with a few more eyes

- Status: accepted, changed by [ADR 0062](0062-names-only-both-ways.md): the switch works between those who both use it
- Date: 2026-12-28
- Extends: [ADR 0027](0027-events-by-hand.md), [ADR 0050](0050-friends.md)

## Context

An event entered by hand is for oneself, for everybody on the instance, or public. The dinner with the choir fits none of these, and members who are not curators could tell nobody at all.

`circle` is already a word in the data: since ADR 0027 it means everybody on this instance.

## Decision

- **A circle is a group on one instance.** Anybody may begin one. It has a name and a link; only whoever looks after it sees the link, and can renew it. Removing somebody renews it as well. Those who open the link are asked before they join, because the others will see their name.
- **An event for a circle stays `private` and names its circle.** The other way, a level of its own, would have meant to find every place that leaves out private events: index, plugins, language model, map, merging. Forgetting one would have published somebody's home address. This way a forgotten place shows too little, never too much.
- **Members may enter events for their circles.** Being a curator is about what everybody sees. Only whoever entered an event may change it.
- **In a circle people see who comes.** An event for a circle is an invitation, and the door says so. Everything else somebody goes to is seen by the circle only if they switch it on, for each circle. The way to keep a single event to oneself (ADR 0050) works here, too.
- **Leaving takes one's events along.** What others said about an event they may no longer see is deleted, so that it does not go on naming it. If whoever looks after a circle leaves or deletes their account, the one who has been in it the longest takes over.

## Consequences

Not even an admin sees that a circle exists or what it plans, except in the database.

A circle does not reach beyond its instance. Unlisted events (by link only) and subscriptions by topic and area for public events of schools, the rest of issue 47, are not decided here.
