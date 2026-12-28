# 42. A small tree of genres, written by hand

- Status: accepted
- Date: 2026-12-28

## Context

Genres come as words: from the page of an event, from its text, from an artist's entry at MusicBrainz. "Hip Hop" and "Hip-Hop", "electronic" and "Elektronische Musik" mean the same, and somebody who likes techno probably likes electronic music. Without knowing that, answers teach little and a search for electronic music finds no techno.

The plan was a table `genre` in the database, with the genres of MusicBrainz below the types of schema.org. MusicBrainz has about two thousand genres, but which one belongs to which is not part of its web service, and its tags are CC BY-NC-SA, which we keep apart from our own data (ADR 0026).

## Decision

- The tree is a list in `core/src/genre.rs`: about a hundred names in German, what each belongs to, and other words for it. It is code, so a test checks it and a pull request changes it.
- What is not in it stays a genre of its own, by its letters.
- Genres of an event are worked out when they are needed, not stored: those its page names, else those its text says in plain words, else those of its artists. The event's page names the source of each, as before.
- A venue's usual genre is not passed on to its events. It would be a guess, and answers already count per venue (`core/src/learning.rs`).

## Consequences

- No migration, and a better tree works at once for old events.
- Rare genres have no parent until somebody adds a line.
- Every genre has one parent. Fusion is jazz here, though it is rock as well.
- If other instances ever exchange genres, they exchange words, not places in this tree.
