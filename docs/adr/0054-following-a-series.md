# 54. A series can be followed by its words

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0053](0053-what-people-and-places-are-known-for.md)

## Context

Many people like one evening of a club and nothing else there. Until now they could follow the whole venue and hide the rest, or miss it. ADR 0053 already recognises series: what titles of one venue or organiser share, from three dates on. But a series is counted anew every ten minutes and has no number of its own.

## Decision

**A series is a venue and some words.** "Kellerklang" at Hof 12 are all events there, or organised by it, whose title has this word. These are the rules for hiding, too, so both always mean the same events. Following remembers the words, not the count: a series that pauses is still followed, and the next date is found by its title.

**It has a page** at `/ort/<venue>/reihe/<words>`: coming dates, how often it comes if nearly all dates agree, genres, who was part of it, evenings that are over, and a calendar feed. The page exists for any words a title there has. Private events count only for those who may see them.

**Following it counts more than following the venue** (34 points, a venue 24, an artist 42), because somebody chose it among all evenings there. Like followed artists it may be up to 40 km away. Of a series a reminder names only the next date, once: a whole season is often announced at one time.

**Following and hiding the same words at one venue exclude each other.** The last word counts.

**"Konzert" is no series,** and neither are other words that only say what kind of evening it is, when it is or how it stands, alone or together: "Release Party", "Tour 2027". They can be hidden, not followed. Behind them the name is still found: "Konzert: Kellerklang" belongs to Kellerklang. What only stands between two names, such as "feat." and "presents", is neither. A name is never cut out of the middle of quotes. Words that are part of a longer name are a series beside it only with three dates of their own: "Clubnight" next to "Extended Clubnight". "und" and "&" are the same. The words and rules are in `core/src/repeats.rs`.

## Consequences

- If a venue renames a series, it has to be followed again.
- If a title happens to contain the words, it belongs to the series.
- The words are personal data. They are part of the file somebody takes to another instance, and never of what instances tell each other.
