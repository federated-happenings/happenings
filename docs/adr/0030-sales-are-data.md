# 30. Sales are data, and festivals are read again

- Status: accepted
- Date: 2026-12-26

## Context

Tickets for festivals and congresses go on sale months ahead, in rounds, by lottery or after a registration. The line-up may come two days before. Writing a rule for each of them would need a pull request per event (issue 87).

## Decision

**A sale is a list of dates.** Each has a start, a name, perhaps an end, and one sentence on how it works. The model that reads an event's own page (ADR 0025) returns it, agents hand it in with `submit_events`, and people type it into the form. Every date has to be printed on the page, and a sentence that is not there is dropped. What a sale is like stays text for people. We never act on it.

**The page knows best.** Sales from the event's own page come before those from a programme.

**Pages of festivals are read again.** Once a week, daily in the last two weeks and every six hours in the last days. The model is asked only if the page has changed. New names join the line-up; none is removed. If the page is broken, what we know stays.

**Reminders for those who want to go.** Whoever said yes or maybe, or follows the place or organiser of a festival, sees the next round on the wall within a week and in their calendar, until they have a ticket.

**Seen is not the same as been.** After an event with several artists people can say whom they saw. Only those count as a reason later.

## Consequences

Tickets are not bought or reserved. A page that hides its dates in a shop needs a person or an agent. Instances of older versions ignore the new fields.
