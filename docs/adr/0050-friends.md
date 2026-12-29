# 50. Friends: two have to agree before a yes is seen

- Status: accepted, changed by [ADR 0062](0062-names-only-both-ways.md): it no longer works in one direction
- Date: 2026-12-28
- Extends: [ADR 0021](0021-accounts-same-program.md)

## Context

People go out together. An instance knows who goes where, but has never told anybody. The plan says "friends as followers, RSVPs visible to followers or circles only". Followers in the Mastodon sense do not fit: where somebody will be on Saturday evening is more delicate than what they write.

## Decision

- **Both sides have a say.** One wants to see (`wants`), the other allows it (`allowed`). Nothing is seen before both are true, and either can end it at any time. It works in one direction: Ben seeing Anna does not mean that Anna sees Ben.
- **Per person, not per setting.** There is no "visible for all". The decision is the answer to a request, with a name in it.
- **Nothing changes by an update.** After it, nobody sees anything.
- **Only a yes** to an event that is not over. Never a maybe or a no, never a ticket, never a private event. A single event can be kept to oneself, before or after the answer, and that outlives changing the answer.
- **A no is quiet.** Whoever was refused, or can no longer see somebody, reads "Angefragt" as before. Asking again does not bring the request back.
- **Nobody is listed unasked.** People meet by a link they pass on themselves; it only allows asking. Who wants to can be found by everybody on the instance.
- **Friends are a reason for the wall** like others: named, limited to three, and each can be turned down.

## Consequences

On an instance without an admin token everybody is the same person, so there are no friends.

Whoever runs the instance has access to the database and could read all answers, as before.

This is for one instance. Across instances the same two decisions can travel as `Follow` and `Accept` of ActivityPub (ADR 0049), and a yes as an `Accept` or `Join` addressed to those who may see it, never to an index. That needs accounts for people and is not decided here.
