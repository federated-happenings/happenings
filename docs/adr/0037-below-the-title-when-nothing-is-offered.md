# 37. Below the title, when a page offers nothing for links

- Status: accepted
- Date: 2026-12-27
- Changes: for exhibitions only, that no other picture of a page is taken ([ADR 0035](0035-exhibitions-show-their-preview.md))

## Context

Some houses leave the preview of their pages empty. On most pages of the Kunstsammlung NRW `og:image` and `og:description` have no value, and one description of the whole website stands in for all of them. Their exhibitions had no picture and one meaningless sentence, while the page itself begins with both.

## Decision

**What is offered comes first.** Only if a page offers no picture, or one that cannot be used, the first picture right below the main heading that names the exhibition is taken. It has to stand close to it. Signs of sponsors, pop-ups and small pictures are left out. Only one picture is kept.

**A text likewise.** If no paragraph belongs to the summary, the long paragraphs below the title are taken, at most three. Captions, notices and short lines do not count. The summary stands only where there is no such text.

**Everything else of ADR 0035 holds for them:** robots.txt, reservations, `noimageindex`, small, with the source, only on this instance, deleted when it goes there, and one switch for all.

## Consequences

A picture at the top of a page was not chosen for links by the house. This is a step further than ADR 0035, and whoever runs an instance for many people has one more reason to ask the museums or to switch pictures off. A page whose heading is no `h1`, or whose picture is only in its style sheet, still has none.
