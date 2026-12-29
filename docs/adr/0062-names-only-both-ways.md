# 62. Names only between two who both share

- Status: accepted
- Date: 2026-12-29
- Changes: [ADR 0050](0050-friends.md), [ADR 0051](0051-circles.md)

## Context

So far seeing went one way: Ben asked, Anna allowed it, and Ben saw Anna while she saw nothing of him. The rule is to be simpler and stricter: where somebody goes is shown with a name only if two people have agreed to share it with each other.

## Decision

- **One request, one answer, both ways.** Asking says "I share with you". Saying yes says the same back. From then on both see where the other goes, before that nobody sees anything.
- **Either ends it for both,** at once.
- **A no stays quiet,** as before: the other one goes on reading "Angefragt".
- **In a circle** the switch works between those who both use it. At an event for the circle itself people still see who comes: everybody who joined was told so and sees the others, too.
- **Finding each other needs no list.** People pass on their own link, as text or as a QR code. Whoever wants to can also be found on the instance, by somebody who types the whole name. Nobody can look through names, and the search is limited to twenty tries an hour.
- **Keeping a single event to oneself** stays as it was.

## Consequences

- Whoever was seen in one direction only is not seen any more after the update. The one who was allowed to look reads that the other wants to share, and can agree. Nothing becomes visible by the update.
- There is no way to share without seeing. Nobody has asked for it.
- `friend.allowed` says whether somebody shares. `wants` only remembers who asked.
