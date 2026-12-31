# 69. A missing proof is not a no, and a title says the house

- Status: accepted
- Date: 2026-12-31
- Changes: [ADR 0065](0065-the-model-decides-and-a-person-can-undo.md)
- Adds to: [ADR 0038](0038-one-website-several-houses.md)

## Context

After the first day with real data we looked at what the model had decided. What it had accepted held up. But for 16 artists it had named an entry, its two quotes were not found word for word, and we took that as "nobody": the profile stayed empty. At least 13 of these entries were the right ones.

Houses had the opposite trouble. Most questions never reached the model, because the page of the event names no house. Yet the title did, or another date with the same page was placed already.

## Decision

**Three answers about an artist, not two.** A proof that holds: the entry is used, as before. No entry fits, says the model: the profile stays empty, as before. An entry without a proof that holds: the question stays open and goes to a person, with the entry the model named and its reason. What it claimed to have copied is kept in `verdict`, so that we can see why it did not hold. The check itself stays as strict as it was. If the question changes later, for example because the page of an event told us more, the model is asked once more.

**A title names a house.** That holds for the house itself and for one of its rooms: the *Museumsfoyer* is in the only house whose name ends in *Museum*. If several do, nobody guesses.

**The same page, the same house.** If all other events with the same web address are in one house, this one is, too, also after a person has said it for one of them. The start page and the address of a source do not count, they speak of many events. A street address does not count either: a museum often has the same one as one of its houses.

These two rules need no model. What they decide stands with its reason among the other decisions and can be undone. An answer that was taken back is not given again by a rule, a page or a source.

## Consequences

People are asked about more artists than before, a few at a time. The migration opens the questions again that had ended for lack of a proof, and forgets which houses the model was unsure about. Each of them costs one more question to the model at most.

A page that lists many events under one address can put an event in the wrong house, if all others we know there are in the same one. One press undoes it.
