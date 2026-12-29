# 64. How was it: one tap after an evening

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0009](0009-local-embeddings-for-learning.md)

## Context

Everything learned about somebody comes from answers they gave before an evening. A yes says what they hoped for, not whether it was any good. Later a look back at the year should be possible, and for that somebody has to have said it at the time.

## Decision

- **One question, three answers.** After an event with a yes the wall asks "Wie war's?": *Gut*, *Nicht so*, *War nicht da*. It asks for a week and only about the last evening. Under *Dabei* and on the event's page it can be said, changed and taken back at any time. The switch for reminders turns the question on the wall off.
- **It is kept where exhibitions already are,** in `seen`: been there, and liked or not. No second table for the same fact. The archive of museums and "you liked an exhibition here" go on looking at exhibitions only.
- **It outweighs the yes.** An evening somebody liked counts like two they said yes to. One they did not like counts like a no, not like a yes. Reasons say so in words: "Ein Abend mit Jana Beispiel hat dir gefallen."
- **Whom they saw on a bad evening** does not hang higher for it, unless there was a good one, too.
- **"War nicht da" takes the yes back.** It would go on saying that they went.
- **Only they see it.** Not friends, circles, venues, plugins or other instances. It goes along when somebody moves to another instance.

## Consequences

- Events with a yes are kept anyway, so what somebody said stays for a look back.
- Exhibitions with a yes and an opinion from before count for taste, too, from the update on.
- One bad evening says little: except for a name, two are needed before anything is learned.
