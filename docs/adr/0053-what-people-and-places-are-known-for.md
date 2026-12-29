# 53. What artists and venues are known for grows with every evening

- Status: accepted
- Date: 2026-12-29

## Context

Many events name people and no genre. Whoever opens the page of an artist wants to know what they do, and an event should have the genres of those on stage. Venues have a character, too: a jazz cellar, a techno club. Until now an event took the genres of one artist only, and only from MusicBrainz. Musicians MusicBrainz knows never got a text about them. Nothing could be learned over time, because events are forgotten 90 days after they end.

## Decision

**Everybody on a programme here is looked up**, first at MusicBrainz, then on the web, also those MusicBrainz knows: it lists genres but does not say who somebody is. They come last. Whoever is opened on a page and has not been looked up is next. Searching without being asked still uses at most half of the questions, and it still stops there: where somebody plays elsewhere does not lead to new artists or venues being read.

**An artist's genres** come from the best source that has some: MusicBrainz, then pages about them (only words in our tree of genres, as pages name subjects, too), then their own evenings here. Of evenings only what their own page names counts, not what they were given, if at most three people were on and it was no festival. A genre has to be named by at least half of these evenings.

**An event's genres** are its own, or else those of everybody on stage: what several share comes first, then the order of the bill, at most four. Painting does not get into a concert, nor punk into a reading. The event's page names the source for each person. "Konzert" is no genre.

**Art has two sides.** The tree has techniques (street photography is photography, a media installation is media art) and styles by their time (cubism is classical modernism). An exhibition can have one of each, so a museum may be known for painting and for impressionism. "Barock" means painting in a museum and music in a concert.

**A series helps its own dates.** What titles of one venue or organiser share makes a series, from three dates on. If at least two of them name genres themselves, or one while the title is always the same, those most of them agree on are given to dates that have neither genres nor known artists. "Konzert" is not a series. The venue's page shows the genres beside what comes again and again.

**A venue's genres** are worked out from all its public evenings, past and coming, from three on. Evenings count half after a year and a half, a long run counts as the root of its length, and a genre passed on from artists counts 0.7 of one that is printed. An exhibition is as new as its last day, so what is on now counts in full, however long it has been on. Organisers without a place of their own are counted by their evenings elsewhere. Small parts are added to what they belong to in the tree. The venue's page shows the result and how many evenings it stands on. Suggestions of venues compare these evenings as well.

**No circles.** Venues give nothing to events or artists. Artists and series learn from evenings only what these name themselves. So a guess never becomes its own proof.

**Evenings outlive events.** When an event is forgotten, a `past_evening` keeps venue, title, kind, day, the genres it named itself, where it was read, and who was on. It also keeps who organised it, if they have no place of their own. It keeps no text and no picture, nothing about who went there, and nothing of private events. After three years it goes, too. Results are not stored, and series are counted anew every ten minutes: learning about an artist today also improves what we say about a venue for last year.

## Consequences

- The first venues need three evenings with a genre, and events forgotten before this version are gone.
- Artists stay as long as an evening names them, so they are not looked up again each time.
- More questions go to the language model, because known musicians are searched for as well. The limit is the same, so with many artists it takes days.
- Genres from MusicBrainz stay out of our signed records, as before (ADR 0026). So do venue profiles, which contain them.
