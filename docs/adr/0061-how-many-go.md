# 61. How many go: a number for everybody, names only for friends

- Status: accepted. The part about other instances is a plan and not built.
- Date: 2026-12-29
- Extends: [ADR 0050](0050-friends.md), [ADR 0051](0051-circles.md), [ADR 0017](0017-index-nodes-sqlite-push.md)

## Context

It helps to know that others go. So far only friends and circles learn it, by name and after two people agreed. ADR 0050 promises that nothing is seen before that and that an update shows nothing. A number for everybody on the instance is new. On an instance with ten people a number can be as good as a name.

## Decision

**A number, never a name.** At an event stands "7 gehen hin", friends among them. Names of friends and circles are listed under *Dabei* and in the weekend plan. Where no number can be shown, the sheet and the page of the event name friends as before. The person who reads it is not in the number. Only people with an account on the instance see it: not feeds, shared links, pictures, the API, plugins or an index.

**What counts.** A yes to an event that is not over. Never a maybe, a private event or one for a circle. Never an event somebody keeps to themselves: that button is now there for everybody, also for those without friends.

**Counted unless switched off.** This is the one thing that needs no yes beforehand, so it is said: once on the wall, with "Nicht mitzählen" next to it, at every event, and under *Leute und Kreise*. Switching it off and keeping an event to oneself work at once.

**The promise of ADR 0050 holds.** Names still need two who agree. Answers from before the update were given under the old promise and are not counted.

**Nobody can be worked out.** For each person who looks, the number is shown only if

1. at least three go whom they cannot know by name. "Three in all" would not do: whoever knows that Jana goes subtracts her and is left with two.
2. at least three others are around who are not counted. Where everybody goes, a number is a list of names. Around is who answered anything in the last 90 days, so that forgotten accounts do not help.

Whoever is ready to share with the reader (ADR 0062) never counts towards the three, whether the reader has agreed or not. Else one could agree and end it again to get below the limit.

**Counted once a night.** If the number moved while somebody answers, it would say who it was. Taking back a yes shows the next night, too.

If one of this is not so, there is no number and no hint that there could be one.

## Consequences

- It takes seven people who use an instance, three of whom go, before anybody sees a number. Small instances will hardly see one.
- Among those counted nobody is told apart, but the odds are not hidden: if three of six go, it is one in two for each.
- Two people who compare what they see, or who know what somebody plans, can narrow it down further. Whoever may make accounts can make some that answer. They are admins and could read the database.
- A number may be a day old, and an event that becomes known and is over on the same day never has one.
- An answer from before the update counts once it is given again.

## Plan: across instances

Not built. It needs a public index first.

- **Instances report sums.** One that wants to take part tells its index "event X: 7", signed like its other records (ADR 0016). No names, no accounts, nothing about friends. It is off until an admin switches it on, and people who are not counted here are not counted there.
- **The limits come first.** An instance reports only what it could show somebody without friends: three who go and three who do not, counted at night. A smaller sum is not reported, not even as "fewer than three". Members are told before the first report, since they agreed to a number for their instance and not for all.
- **Rounded.** The index adds up and hands back "Rund 40 gehen hin", in steps (10, 20, 50, 100 …), so that one instance cannot be worked out from the total by subtracting one's own.
- **No instance decides alone.** An instance could make numbers up. Its share is capped, both by a fixed number and by a part of the total. Whoever runs the index sees who reported what, and can leave out one that stands out. New ones do not count until they are admitted, as with venues.
- **The same event.** Sums are added per event as the index has matched it, never by title.
- **From the Fediverse later.** Mobilizon sends `Join`, others `Accept` for an event. Those of accounts of venues (ADR 0049) could be counted, today they are dropped unread. They come with a name, so the index would keep only the count and a hash against counting twice, and one server is capped like one instance.
- **Open:** whether somebody who uses two instances counts twice (probably yes, rounding hides it), and what the caps are. That needs real numbers.
