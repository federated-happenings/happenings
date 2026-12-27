# 18. A guest's look is read from their website

- Status: accepted, its last paragraph of the decision superseded by [ADR 0031](0031-posters-of-our-own.md)
- Date: 2026-12-26

## Context

Posters should look the way a venue or an artist usually shows itself. Nobody will set colours by hand for hundreds of venues, and foreign fonts, layouts and pictures would break the wall, privacy and rights.

## Decision

`server/src/style.rs` reads style sheets and logo of a website with plain rules and derives four values: paper, ink, one of five typefaces we ship, and a mark. The mark is redrawn by us as a one-colour mask from their logo; the original is not kept. The result is a proposal the owner can change.

Paper, ink and typeface travel in the network. The mark does not: every instance decides itself whether to print it. Photos and posters are not taken over; they need the venue's consent.

An LLM may later fill in the same four values where rules find nothing. It never writes CSS or draws a poster.

## Consequences

No website can bring code, fonts or trackers into the interface. Sites that build their look with scripts, or whose logo is a photo, need a hand.
