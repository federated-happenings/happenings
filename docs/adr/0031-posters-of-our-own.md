# 31. Posters are built from our own shapes

- Status: accepted
- Date: 2026-12-27
- Supersedes: the last paragraph of the decision in [ADR 0018](0018-guest-look-from-website.md)

## Context

A wall of plain colours is calm but says little about each event. The original posters belong to others, and pictures made by an image AI are ruled out: no instance shows any. ADR 0018 therefore let nobody draw a poster. But an abstract sheet from plain shapes copies nobody, and a model that can see is able to say what a poster is like.

## Decision

**A motif is data.** It is a list of at most 24 shapes out of ten we draw ourselves (disc, ring, half, quarter, block, triangle, stripes, dots, wave, arch) on a grid of 12 by 17. Nobody, neither a model nor another instance, can bring a picture, a path, a font or text. What does not fit is left out.

**After the original, if there is one.** The job for an event (ADR 0025) also looks for a picture on its page. A model that can see is shown it once and answers with paper, ink, one more colour, one of our five typefaces, and shapes in the spirit of the poster. It is told to copy no letters, faces or logos, and our shapes could not show any. The picture is treated as in ADR 0028: robots.txt and reservations count, it is made small, never stored and never handed on.

**Made up, if not.** Without a poster or a model the shapes come from the names on the sheet by plain arithmetic, for a loud evening from their letters as bars. The same people have the same motif on every instance and on the index.

**Always readable.** Shapes lie behind the text. Shades take at most 16 percent of the ink, and the second colour is mixed with the paper until the ink reaches 4.5:1 on it.

**People have the last word.** Curators choose between the motif after the poster, an abstract one, another abstract one, and none; the colours stay unless they choose others. A quiet wall shows no motifs.

**Found once.** The result travels in the details of the event, in an optional field that older versions ignore, so other instances do not ask again.

## Consequences

An event with a poster costs one more question, out of the share for event pages. If the model cannot see, the event keeps everything else and the poster is tried again a week later. Weak models may choose dull shapes, but never unreadable or foreign ones. A curator's choice of motif stays on the instance: the page behind a shared link shows the motif after the poster or the first one we make up.
