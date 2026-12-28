# 39. One field for every link

- Status: accepted
- Date: 2026-12-27

## Context

Whoever added something had to know our words first: is it a venue, an organiser at changing places, a museum with several houses ([ADR 0038](0038-one-website-several-houses.md)) or an artist? Each had its own form or a checkbox in a corner. People have a link and want it to work.

## Decision

**There is one field, and we look what the link is.** In this order:

1. Platforms where people have profiles are known by their address and are not opened. MusicBrainz is asked whose profile it is, if the instance uses it.
2. What the page declares about itself (schema.org types). Types within its events do not count: they name places and artists, too.
3. A language model, if there is one, and only if the page does not declare it. It sees the page and answers with one of four words.
4. Addresses with names above them mean several houses. The imprint is left out, because it also names whoever made the website.

**The answer is a proposal, and a person confirms it.** One tap if it is right. If nobody knows, nothing is chosen, and the form asks. A guess that has to be corrected is worse than a question.

**Nothing is stored before that.** Looking at a link opens at most a handful of pages of that website, with the usual pauses, robots.txt and reservations.

## Consequences

The model and the search for houses run at the same time, and a model that does not answer within twelve seconds is left alone for two minutes: a person is waiting.

Adding a venue takes one more step, and that step opens pages. Without a model many links end in a question, which is what every link did before. The address of the form stays `/orte/neu`, because phones that installed the app share links there.
