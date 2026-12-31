# Finding your way

```text
crates/core            pure rules: matching, scoring, colours, distances. No I/O.
crates/extract-*       text in, event candidates out
crates/network         signed records instances exchange. No I/O.
crates/index           index node: store, HTTP, its page. `happenings index`
crates/poster          events as pictures, German words and dates
crates/store           all SQL; events.rs holds the matching stage
crates/output-*        calendars, invitations, the Fediverse, notifications
crates/outlet          what an index and a module for another network ask of each other
crates/server/src
  recipes.rs           asks the model for a recipe and tries it out
  recognise.rs         what a link is, and whether it fits (ADR 0039, 0063)
  reader.rs            web address → candidates (recipe, feed, page, event pages)
  agent.rs             the built-in agent: opens pages, asks the model
  area.rs              how far somebody looks around, from the city to the continent
  auth.rs              who is asking: sessions, roles, cookies
  door.rs              counts wrong keys
  community.rs         who may join, limits (ADR 0021)
  passkey.rs           checks passkeys
  plugins.rs           installs plugins and shows them the events (ADR 0023)
  lend.rs              asking others to read, and reading for them (ADR 0022)
  errands.rs           gives hard jobs to an agent system and checks what it brings (ADR 0071)
  seek.rs              lets it look for artists our search has not found (ADR 0076)
  hermes.rs            speaks to Hermes, the only file that knows how
  desk.rs              what agents from outside can do; doors in pages/agents.rs
  taste.rs             what somebody's answers say they like, for scoring
  similar.rs           which events are alike, by an embedding model (ADR 0046)
  listens.rs           whom somebody listens to, from ListenBrainz and Last.fm
  tour.rs              artists' websites: which dates are near, and at which venue (ADR 0024)
  network.rs           who we are, and reading those we follow
  publish.rs           what we say, and telling an index
  share.rs             which link is handed on
  style.rs             a website's colours, typeface and logo
  looks.rs             fetches them once for venues nobody reads (ADR 0052)
  backups.rs           daily copies of the database on another disk (ADR 0058)
  elsewhere.rs         encrypted copies for a cloud, another computer or a download (ADR 0058)
  schedule.rs          when to read, and what happens with what was found
  musicbrainz.rs       who an artist is, for genres and links (ADR 0026)
  profile.rs           who an artist is, from pages on the web (ADR 0034)
  search.rs            asks a search engine and Wikipedia, for whoever needs it
  reminders.rs         what somebody would be sorry to miss: strips, calendar days, one mail a day
  push.rs              notifications on phones: what is worth one, and sending it (ADR 0060)
  research.rs          one job per event: what its own page says (ADR 0025)
  preview.rs           picture and first sentences an exhibition's page offers for links (ADR 0035, 0037)
  progress.rs          what is being read right now, so nobody reads it twice
  present.rs           events → tickets, rows, wall
  pages/               one file per area: handler + page struct
  picture.rs           photos and pictures of programmes, made small and turned into text (ADR 0028)
  whereabouts.rs       address, region and country of venues, their ids and hours on the map
  opening.rs           when a museum is open, in words
  pages/weekend.rs     a plan around what is settled; its rules are in core/src/weekend.rs (ADR 0056)
  pages/kin.rs         artists like another one who play soon; its rules are in core/src/kin.rs (ADR 0057)
  tests/               one file per topic, for what goes the whole way
  labels.rs            German words, pictograms, dates
crates/server/templates
  components/          ticket, row, stack, macros
  pages/               one file per page
crates/server/static   design system (happenings.*), page layout (app.*)
recipes/               how to read single websites, with a saved page and what it must give
```

The way of an event: `reader` → `Store::observe` (recognise, match or add) → `World` + `Person` → `Presenter` → template.

In debug builds static files are read from disk: reload to see a change in CSS or JavaScript. Templates are compiled in, so they need a rebuild.

## Adding things

**A category.** Add the variant with its paper in `core/src/model.rs`. The compiler then asks for a word and a pictogram in `labels.rs`. Words to recognise it by go into `classify.rs`.

**A network events go to.** Implement `Outlet` from `crates/outlet` in a crate `output-<name>`, with its own file for what it has to remember, and add it to `outlets` in `server/src/main.rs`. What is told and when is the index's business (ADR 0049). `index/src/tests_outlets.rs` shows both together.

**A way to read sources.** Implement `Extractor` in its own crate, with fixtures. Call it at the right step in `Reader::read` (cheap and precise first) and give it a name in `labels::extractor`.

**A website that is hard to read.** Write a [recipe](../recipes/README.md): a folder in `recipes/`, no code. The program takes in every folder there. On a running instance the model proposes one itself (`extract-recipe/src/draft.rs`, `server/src/recipes.rs`).
**A website that is hard to read.** Write a [recipe](../recipes/README.md): a folder in `recipes/`, no code. The program takes in every folder there.
**A genre.** A line in `TREE` in `core/src/genre.rs`: the German name, what it belongs to, other words for it. Words to recognise it by in plain text go into `server/src/genres.rs`.

**A reason for the wall.** Add a `Cause` and its points in `core/src/scoring.rs`, the data it needs in `Person::reasons`, the sentence in `labels::cause`. It appears on tickets and on the event page, and people can turn it up and down.

**A page.** Struct with `#[derive(Template)]` and a handler in `pages/`, a file in `templates/pages` that extends `layout.html`, a line in `pages::router`. Take `Me` for the person, `Curator` if it changes venues, `Admin` if it is about running the instance.

**A kind of record for the network.** A variant of `Body` in `network/src/lib.rs` with its own `accept`, written in `publish::statements`, taken in `network::absorb`. Old instances cannot read it, so raise `FORMAT` only if they must not ignore it.

**A personal setting.** A field with a default in `store::Settings` (no migration needed), an input in `settings.html`, a line in `me::apply`.

**An area of the settings.** A line in `YOURS` or `INSTANCE` in `pages/mod.rs`, an icon in `labels::sign`, a branch in `settings.html` for its content and one in `me::standing` for its sentence in the list. A form with `data-auto` is sent as soon as something changes; what depends on it has an id and `data-live`. If it has a form, name it in `me::save_settings`. A page with its own address uses `Page::settings`.

**A table or column.** A new file in `crates/store/migrations`. Never change an old one.

**A new mark or new pictures.** `scripts/icons.py` draws all icons and start images, `scripts/pictures.py` takes header, share picture and screenshots from a running instance. Results are checked in.

## Tests

`crates/server/src/tests.rs` and `tests/` run the whole way against a small website on this machine. Extractors are tested with saved feeds and pages in `tests/fixtures`. If a real venue is read wrongly, save its page there first, then fix it.
