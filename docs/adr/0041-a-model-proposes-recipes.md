# 41. A model proposes a recipe, a run checks it, a person decides

- Status: accepted, in part superseded by [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md)
- Date: 2026-12-27

## Context

With [ADR 0040](0040-recipes-come-first.md) a website with a recipe needs no language model. But somebody has to write the recipe, and a new one reaches people only with a new version of the program. Most venues will never get one that way, although their pages would allow it: the model reads the same list again and again.

## Decision

**The model reads first, the recipe follows.** A venue is added as before. Once the model has found at least two upcoming events of a source, it is asked, once and in the background, for a recipe for that page. So nobody waits, and there is something to compare with.

**It sees entries, not the page.** We look up the known events on the page by their links and titles, find the list around them, and show a few entries as shortened HTML. That fits a small model. A page where the events do not stand one by one gets no recipe.

**A run decides if it is worth showing.** The recipe runs on the page at once. It has to find two events or more and at least two thirds of what the model had found, on the same day and at the same hour. If it does not, the model hears what is missing and has one more try. After that the page is left alone.

**A person decides if it is used.** The page of the proposal shows every event of the run, and what is missing or different. A model can be wrong in the same way twice, so agreement between the two is no proof.

**It belongs to one source of one instance.** It is stored in `channel_recipe`, not in `recipes/`, and counts before a built-in one, because somebody chose it for this source. It is parsed and run like any other recipe: data, no code. The page itself is not stored, only the events of the run.

**When it breaks, the circle begins again.** The page is then read as if there were no recipe, and if the model has to help, it is asked for a new one. The old one stays until a person decides. What was refused or failed is not proposed again unless somebody asks for it.

## Consequences

A new venue can do without selectors written by hand, and after one click without a model. It costs one or two questions per source, which count towards the daily limit and the weekly budget. If the model does not help, the wait doubles, so that one page cannot use up the day.

Sources that are read with special rules (several houses on the road, pictures, sorting that is still open) are left out. A programme on several pages gets a recipe for the first one only if that page holds nearly everything. A recipe that breaks in part is still not noticed. Sharing recipes between instances is left for the registry in phase 4.
