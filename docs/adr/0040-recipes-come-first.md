# 40. A recipe comes first and stands aside when it breaks

- Status: accepted
- Date: 2026-12-27

## Context

[ADR 0006](0006-declarative-recipes-only.md) says that recipes are data. It does not say when a recipe is used, for which addresses, and what happens when the website changes. Pages without feed and event data need a language model so far, and some cannot be read at all: the start page of the first venue we tried has pictures inside and is larger than what we load.

## Decision

**Recipes come with the program.** Every folder in `recipes/` is built in. Nothing is loaded from the network, and nobody has to choose a recipe: it belongs to an address.

**It leads to the page with the programme.** A recipe names the page it reads (`source_url`), further pages built the same way (`also_for`), and addresses people type instead (`instead_of`). This also holds when a venue is added.

**It comes before everything else.** Somebody has looked at this very page and written down what is right, so that beats a feed that may hold half of it. robots.txt and reservations count as always.

**If it finds nothing, it does not exist.** Then the page is read as if there were no recipe: feed, event data, model. An entry without a title or a day is no event. A page that only lists what is over was still read well.

**Changing the way of reading doubles nothing.** Two entries of one source are two events, because a source tells its own events apart. That only holds while it is read the same way: a recipe and a model give different names to the same entry. So when a page changes between the two, its events are compared by title and day like those of another source.

**A programme may be on several pages.** A recipe can name up to three more on the same host (`more_pages`). They are read together with the first as one programme. If one of them fails, the rest counts, and what is known from it stays. (Added 2026-12-31.)

## Consequences

A website with a recipe costs no questions for its programme. A recipe that breaks is noticed only in the log and by the way of reading shown on the page of the venue; one that breaks in part, such as a price that is no longer found, is not noticed at all. New recipes need a new version of the program. Storing recipes on an instance is left for those an agent proposes (issue 23).
