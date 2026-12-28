# 46. Similar events are found in the app, and close is relative

- Status: accepted
- Date: 2026-12-28
- Changes: sqlite-vec in [ADR 0009](0009-local-embeddings-for-learning.md) and [ADR 0004](0004-sqlite-instance-postgres-index.md)

## Context

[ADR 0009](0009-local-embeddings-for-learning.md) wants new events compared with accepted ones by the vectors of a local embedding model, stored in sqlite-vec. sqlite-vec is an extension in C that has to be loaded into SQLite, while an instance has a few thousand events at most.

Embedding models do not agree on what is close. We tried a small multilingual one (multilingual-e5-small) with 46 invented German events in 14 themes: any two were 0.8 alike on average, those of one theme hardly more. A fixed threshold fits one model at best.

In that test the genre and the kind of an event helped most: the closest event was one of the same theme in three of four cases, against one in two with title and description alone. With the venue in the text it got worse, because everything in one house looked alike.

## Decision

- The model is asked over the OpenAI embeddings API, which Ollama, LM Studio, vLLM and most routers have. It has a setting of its own, because it is another model than the one that reads pages and may run elsewhere. Without an address it is asked where the language model is.
- It gets title, kind, genres, names of the artists and the description. The venue is left out, it is a reason of its own. So is the date, so evenings of a series share one vector.
- It only gets public events. Answers are never sent.
- Vectors are plain rows in SQLite. The app compares each with each in the background, 3000 different texts at most, and keeps only who is close to whom in memory.
- What all vectors have in common is subtracted first. Two events are alike if they are closer than the average pair by 2.5 standard deviations. Below 30 different texts nothing is compared.
- The answers to similar events give one reason, "Ähnlich wie …, da hast du Ja gesagt", with at most 20 points either way. Like any other reason it can be read, turned up and switched off.

## Consequences

- Nothing to load into SQLite, and any model can be used without tuning.
- About one pair in a hundred counts as alike, however varied or uniform a town is.
- Another model means that all texts are read again.
- Everything works as before without such a model.
