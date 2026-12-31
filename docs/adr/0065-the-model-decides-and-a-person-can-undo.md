# 65. The model answers most questions, and a person can undo it

- Status: accepted
- Date: 2026-12-30
- Supersedes parts of: [ADR 0026](0026-artists-at-musicbrainz.md), [ADR 0032](0032-pairs-are-compared.md), [ADR 0034](0034-artists-on-the-web.md), [ADR 0038](0038-one-website-several-houses.md), [ADR 0041](0041-a-model-proposes-recipes.md)
- Adds to: [ADR 0063](0063-links-that-do-not-fit.md)
- Changed by: [ADR 0069](0069-no-proof-is-not-no.md)

## Context

Whatever rules could not settle waited under *Jobs* for a person. Each of these questions is small, but an instance with many venues asks dozens a week: which of two artists of that name, in which house, one event or two, is this recipe good. Whoever looks after an instance at home does not want a second job. Most answers stand on pages the model has read anyway.

A wrong answer does different harm. A second entry for one event is a nuisance. An event that disappeared in a wrong merger, a stranger's profile, or a whole city's events at one venue is worse.

## Decision

**The model decides where a mistake is small or an answer can be proven.** A person is asked only about the rest.

| Question | Who answers |
| --- | --- |
| Are these two one event? | The model. If it is not sure, they stay two. |
| Which artist is it, at MusicBrainz and on the web? | The model, with a proof. Without one the profile stays empty. |
| Is this recipe good? | Nobody has to: it is used if the test run missed nothing. Otherwise the model goes on reading. |
| In which house is this event? | The model, with a line that names the house. Without one a person. |
| Does this link fit? | A person. The model proposes an answer. |

**A proof is words that are there.** The model has to copy them, and code looks them up. For an artist it needs two: what our events say and what the entry says. The name alone does not count. For a house it is a line of the event's page or description with the name or street of that house, and of no other one than the answer names. What is not found word for word is no answer.

**Everything it decides is written down** in `verdict`: answer, reason, proof, model and how it was before. *Jobs* shows it under *Von der KI entschieden*, and one press takes it back. After that the question belongs to people and the model is not asked about it again. What a person says always counts more, wherever they say it.

**What a model believes stays here.** An artist's identifier travels to other instances only if a link, a genre or a person proved it, not if a model chose it.

**Without a model nothing changes.** The questions wait for people as before. If there is one but it is away or its questions are used up, they wait under *Wartet*, and the page of the event or artist still takes an answer.

## Consequences

Each question costs one question to the model, within the share that details have. Only what rules leave open is asked, and it is asked once. If the model answers with nonsense three times, that counts as no proof.

Two shared words are a weak proof for an artist: a namesake may play the same style in the same city. We accept that for the sake of filled profiles, because the page shows who made the choice and one press undoes it.

A model can be wrong in the same way when it reads a page and when it writes the recipe for it. Until now a person looked at the test run for that reason. Now the run has to find everything the model had read, not two thirds of it, and the decision can be undone.
