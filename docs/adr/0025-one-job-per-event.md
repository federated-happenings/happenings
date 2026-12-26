# 25. One job per event finds out more

- Status: accepted
- Date: 2026-12-26

## Context

A programme page names events, but says little about them. The text about an event, and its genre, are on a page of its own. Reading that takes a question to a language model per event. A small model at home needs minutes for a programme and would need half an hour for the pages of 35 events. The same event may come from a venue, a tour or another instance, and other instances may have read its page already.

## Decision

**The stored event is the start, not the source.** Every upcoming event with a page of its own is a job, whoever brought it. There is no queue to fill: an event without a row in `research` has not begun. The soonest event comes first. Other dates of the same event on the same page share the result.

**Others first.** Details travel in the event's record, signed like the rest. An index answers `GET /net/v1/details?url=` with records of events that have this page. What others say is checked against the page, as in ADR 0022: what is not printed there does not count. Only if nobody knows anything is our own model asked. An event that only came from another instance waits a day for that instance.

**Details are not event fields.** They live in `research` with their page, model, hash and origin. The event itself stays as its source tells it; the page shows whichever text says more. Only matching writes events (ADR 0007).

**One question at a time** by default (`HAPPENINGS_LLM_PARALLEL`), for programmes and details together. Waiting for a turn does not use up the time an answer may take. Each event is a question of its own, not one long conversation: a conversation grows with every page, gets slow and mixes events up. The instructions are the same each time and come first, so servers that cache the beginning of a prompt read them only once.

**Programmes come first.** A quarter of the day's questions is kept for them.

**Everything can be seen** under *Jobs*: what runs, waits, is done or went wrong, and why.

## Consequences

Events are on the wall at once, details follow over hours. An index learns which public event page an instance looks at, as it does with wishes. Old indexes and instances ignore the new field and address.

Only text is read. Artists, a look for single events and posters are separate steps.
