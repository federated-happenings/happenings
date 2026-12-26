# 22. Instances at home lend their language model

- Status: accepted
- Date: 2026-12-26
- Extends: [ADR 0017](0017-index-nodes-sqlite-push.md), [ADR 0019](0019-agents-come-last-and-are-checked.md)

## Context

Reading feeds is cheap, a language model is not. Shared instances run on small servers without one, while others have a graphics card at home that is idle most of the day. People could donate API keys, but then a stranger's server holds a key that costs its owner money.

## Decision

**Work is lent, not keys.** An instance without a model leaves a *wish* at the index: the address of a page and the venue's name. An instance with a model picks it up, reads the page with its own agent, and leaves an *answer*. Both call the index, so neither needs an open port. An *offer* tells who helps.

**A wish is an address, never a question.** The helper asks its own fixed question. A lent model cannot be used for anything else.

**Both sides choose.** Helping is off until switched on, with a limit of questions a day that also counts towards the helper's own. Who asks names the helpers it accepts; the index shows a wish only to them, and answers by others do not count. Everybody's first wish comes before anybody's second.

**Answers are checked.** The instance that asked opens the pages itself and keeps only events whose title and day are printed there, the same rule as for its own model. Links, prices, descriptions and names count only if they are on the page, too. This costs a page view and no model. If the page is the same as last time, nobody is asked at all.

**Little is said.** A wish holds what is public anyway. Addresses in private networks are never sent. Nothing stays with the helper.

## Consequences

An answer takes up to an hour, because both sides look at the index a few times an hour. After three days without one, the venue shows a problem and is asked for again.

The index can see which venues an instance reads with help, and so can its helpers. A helper can leave events out or call a real one cancelled; provenance names the model and the helper. The page is read by both, so `robots.txt` counts twice.

Older indexes refuse these records. Then nobody offers help, and everything else goes on.
