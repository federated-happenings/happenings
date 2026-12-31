# Architecture

One Rust service in Docker: source plugins deliver event candidates, a matching stage merges them with what is stored, and personal scoring, outputs and later the network sit on top. Every candidate keeps its provenance.

```text
 Source plugins ──┐                         ┌── Music plugins (taste)
 External agents ─┼─► Matching ─► Database ─┼─► Scoring ─► Outputs
                  │      ▲                  │              ├─ Home page, iCal feeds
       LLM interface ────┘                  │              ├─ Invitations (iMIP)
                                 Enrichment ┘              └─ Event network (phase 4)
```

## Components

1. **Source plugins** (trait `Source`): ics, jsonld, recipe, llm, instagram. Each returns an `EventCandidate` with source, timestamp and raw-data hash.
2. **External agents:** HTTP/MCP interface `submit_candidates`. Agents (Hermes, opencode …) handle browsers and logins; Happenings validates and stores. This is the project's most important contract. The other way round, Happenings gives jobs that need a browser to an agent that runs already ([ADR 0071](adr/0071-hard-jobs-go-to-an-agent.md)).
3. **LLM interface** (trait `ExtractionModel`): text and image extraction against a JSON schema derived from Rust types (`schemars`). Providers via configuration: OpenAI, Anthropic, Ollama or any OpenAI-compatible endpoint (vLLM, Melli). Roles map to models: `extraction`, `vision`, `matching`; `auto` lets a router like Melli decide.
4. **Matching:** stage 1 in code merges while reading what is clear (same venue, day and similar title). Stage 2 looks for pairs among the stored events that may be one and lets an LLM or a person decide ([ADR 0032](adr/0032-pairs-are-compared.md)). Every decision is logged and can be undone.
5. **Entities:** artists get MusicBrainz IDs, venues OSM or Wikidata IDs.
6. **Enrichment:** plugins attach annotations in their own namespace (e.g. `sdg`).
7. **Scoring:** explainable features (artist affinity, genre, followed venue, distance, friends who go there, past answers) plus similarity to events you answered, by a local embedding model (`similar.rs`, [ADR 0046](adr/0046-similar-events.md)).
   Past answers count per kind of event, genre, venue and artist (`core/src/learning.rs`): yes and no strongly, maybe weakly, old ones less. How an evening was counts more than the yes to it. People see what was learned under *Einstellungen, Dein Geschmack* and can turn each point up or down.
   Venues to follow are suggested the same way, by what is on there ([ADR 0033](adr/0033-suggested-venues.md)) and by how alike whole programmes are. Venues known from a tour get one look for their colours and logo (`looks.rs`); their programme is only read when a curator asks for it ([ADR 0052](adr/0052-a-first-look.md)). The first reading of a new link is held if its events are at many places, until a person says what it is ([ADR 0063](adr/0063-links-that-do-not-fit.md)).
8. **Outputs:** home page, iCal feeds, invitations via iMIP, accounts in the Fediverse through an index.
9. **Configuration:** `.env` plus TOML for the instance, settings in the database for each person. The owner signs in with the admin token, others with a personal link ([ADR 0014](adr/0014-profiles-by-link.md)). Shared instances can switch on accounts with roles, passkeys and links by mail ([ADR 0021](adr/0021-accounts-same-program.md)).
10. **Web UI:** server-rendered components ([ADR 0015](adr/0015-server-rendered-components.md)), designed after [DESIGN.md](../DESIGN.md).

## Code or agent

Whatever runs the same way every week is code. Whatever looks different every time is handled by an LLM or an agent.

| Task | Approach |
| --- | --- |
| iCal, invitations, IMAP, JSON-LD, network protocols | Code |
| Matching stage 1, scoring, scheduling | Code |
| Unstructured websites, flyers, story images | LLM via the interface |
| Unclear duplicates, genres of unknown artists | LLM |
| Setting up a new venue, finding a feed, login pages | Agent |

**Recipe instead of a permanent agent:** a page is worked out once and written down as a declarative recipe. Code runs the recipe on schedule without an LLM. The agent returns only when the recipe breaks ([ADR 0040](adr/0040-recipes-come-first.md)). [Recipes](../recipes/README.md) written by people come with the program. For other pages the model proposes one after it has read them, a test run checks it, and a person takes it over ([ADR 0041](adr/0041-a-model-proposes-recipes.md)).

## Calendar output

Invitations are ordinary iMIP emails (`METHOD:REQUEST`) to your calendar address, so they work with Gmail, Outlook and CalDAV alike. Replies (`REPLY`) arrive at Happenings' mailbox and are read via IMAP. Changes reuse the UID with a higher `SEQUENCE`; cancellations use `METHOD:CANCEL`. Only events above a score threshold become invitations, with a weekly cap; the rest goes to a digest. Accept counts strongly, decline strongly negative, maybe weakly, no answer is no signal.

Besides invitations there are reminders (`reminders.rs`): two weeks before an exhibition somebody wants to see closes, two days before a sale, and when an artist they follow has a new date within reach. The wall and the personal feed show closing exhibitions and sales. One switch turns off the wall, the feed and the mail, also where no mail is set up. By mail all of it comes as one plain letter a day at most, only to the calendar address and only by day.

Notifications (`push.rs`, [ADR 0060](adr/0060-notifications.md)) reach phones and computers by Web Push, without mail: sales, events that are cancelled or have a new date, friends who go, and the other reminders for whoever wants them. Each kind has its own switch, and each device agrees by itself. What a notification said is not said again by mail.

## Data model

| Table | Key fields |
| --- | --- |
| `venue` | id, name, address, city, region, state, country, address_source, geo, osm_id, wikidata_id (ADR 0043), opening_hours (ADR 0044), profile_id: a private place (ADR 0027), part_of: the venue whose website speaks for this house (ADR 0038), floor: it is a floor of that venue, no house (ADR 0072), look_due: when to open its website for its colours (ADR 0052) |
| `artist` | id, name, mbid, wikidata_id, aliases, links |
| `event` | id, title, schema_type, start, end, venue_id, status, short_description, url, ticket_url, offers, door_time, sales (ADR 0030), network_id, visibility, profile_id: who entered it (ADR 0027), circle_id: a private event for a circle (ADR 0051), created_at |
| `event_artist` | event_id, artist_id, role |
| `tag`, `event_tag` | free tags (outdoor, family, free) |
| `source` / `channel` | id, venue_id, kind, url, extractor, recipe, interval, last_run, tdm_reservation, share; rules of the people who look after it: only_with, cities, hint, roams, pictures (ADR 0029), exhibitions (ADR 0067). Kind `gone`: a link taken away, kept for its observations and never read (ADR 0074) |
| `channel_recipe` | channel_id, used, proposal, state (again, open, refused, failed), events and missing of the test run, note, model (ADR 0041) |
| `observation` | id, channel_id, event_id, raw_hash, extract_json, extractor, model, confidence, observed_at, echo: a second entry of the same source, was: event before a merger (ADR 0032) |
| `annotation` | id, event_id, namespace, body_json, plugin, plugin_version, model, created_at |
| `research` | event_id, url, state, description, genres, sales, lineup, source, model, raw_hash, via, links (ADR 0025, 0030), poster (ADR 0031), again: somebody asked (ADR 0070), slots: who plays when and on which floor, late: read again shortly before (ADR 0072) |
| `event_look` | event_id, channel_id (the peer who said so), paper, ink, face, motif |
| `artist_alias` | name, artist_id; nobody if a person removed the name (ADR 0073) |
| `tour` | artist_id, url: one row per page of an artist that is read (ADR 0024, 0074) |
| `venue_link` | venue_id, url: profiles of a venue, only shown (ADR 0074) |
| `artist_unlinked` | artist_id, url: a website somebody took away, not found again by a search (ADR 0074) |
| `artist_match` | artist_id, state, mbid, how, genres, url, links, options, via (ADR 0026) |
| `past_evening`, `past_act` | venue_id, organiser_id, title, schema_type, day, genres, source, and who was on: what is left of a public event when it is forgotten (ADR 0053) |
| `dedupe_decision` | event_id, candidate, decision (same, two, split), decided_by, reason |
| `pair` | a, b: two events that may be one, state, reason, note, decided_by (ADR 0032) |
| `merged` | old_id, event_id: where the number of a merged event leads |
| `profile` | name, secret, is_owner, settings; `follow`, `feedback`, `weight` and `invitation` belong to one |
| `follow` | target_type (venue, artist, tag, area), target_id, priority |
| `embedding` | hash of model and text, vector: what a model made of the texts of public events (ADR 0046) |
| `taste_source` | plugin (the music service), account, next_at, read_at, error |
| `taste` | plugin, place (0 is whom they hear most), name, mbid, listens |
| `feedback` | event_id, answer, channel, answered_at |
| `mute` | words in titles one person does not want to see, at a venue_id or everywhere |
| `reminded` | event_id, what (last day, sale, artist, friend), sent_at, push: what one person was told by mail or by a notification |
| `push_device` | profile_id, cookie (digest), endpoint, p256dh, auth, device, failing_since: a browser that shows notifications. Goes with its session |
| `counted_on` | event_id, start_date, all_day, cancelled: an event as somebody with such a browser last knew it |
| `purchase` | event_id, bought_at: has a ticket |
| `seen` | event_id, liked, seen_at: exhibitions, and evenings they said something about ([ADR 0064](adr/0064-how-was-it.md)) |
| `saw` | event_id, artist_id: whom somebody saw on stage |
| `friend` | profile_id looks, friend_id is shown: wants, allowed (ADR 0050). Names show only if both rows of a pair are allowed (ADR 0062) |
| `discreet` | event_id: whatever one person answers there, friends do not see it and it is not counted |
| `headcount` | who was counted last night for how many go; only sums leave the store (ADR 0061) |
| `headcount_state` | since when answers count, day of the last count |
| `circle` | name, profile_id: who looks after it, code of its link (ADR 0051) |
| `circle_member` | circle_id, profile_id, shows: shares where they go with the others who do the same |
| `peer` | actor_id, kind (friend, instance), trust, muted |

**Genre inheritance:** genres named by the page or the text of an event apply; otherwise those of all its artists that suit this kind of event, otherwise those other dates of its series name. What a venue is known for is counted from its evenings and passed on to nobody ([ADR 0053](adr/0053-what-people-and-places-are-known-for.md)). Genres are worked out when needed, and which genre belongs to which is a list in the code ([ADR 0042](adr/0042-a-small-tree-of-genres.md)).

## Plugin system

| Kind | Does | Examples |
| --- | --- | --- |
| Source | Fetches candidates, often via a shared recipe | venue website, university department, Instagram |
| Enrichment | Attaches annotations, and may name panels that sum them up ([ADR 0045](adr/0045-plugins-name-panels.md)) | SDG check, accessibility, family suitability |
| Output | Passes events on | invitations, Fediverse, Home Assistant sensor |

Pipeline: source → extraction → matching → enrichment → scoring → output.

Every plugin ships a manifest:

```toml
[plugin]
name = "sdg-check"
version = "0.1.0"
kind = "enrichment"

[reads]
fields = ["title", "description", "venue"]
types = ["ExhibitionEvent", "EducationEvent"]

[writes]
namespace = "sdg"
schema = "sdg-result.json"

[needs]
llm_role = "extraction"
network = false

[sharing]
default = "public"
```

Built-in plugins are Rust traits. Enrichment plugins by others are WebAssembly modules that an admin installs in the app ([ADR 0023](adr/0023-plugins-as-webassembly.md), [plugins.md](plugins.md)); A plugin may have the instance's language model asked about an event, with `[model]` ([ADR 0047](adr/0047-plugins-may-have-the-model-asked.md)). `types`, `schema`, `llm_role` and `sharing` are for later. Plugins that need a network or a browser run as separate programs and use the same HTTP interface as agents.

## Network model (phase 4)

Every instance keeps its own signed records; open index nodes collect the public ones and make them searchable. Anyone may run an index; nobody owns the data.

Record types: **event**, **observation**, **annotation**, **recipe**, **RSVP**. Precedence on conflict: the venue's own record, then multiply confirmed observations, then single observations. Before fetching, an instance asks the index whether a trusted instance read the source recently and reuses that observation.

Visibility levels: public (in the index), unlisted (link only), circle (members only, never indexed), private (own instance). Public school events are found via topic-and-area subscriptions; internal ones live in circles.

Instances and indexes exchange signed records ([ADR 0016](adr/0016-signed-records-before-protocol.md)). To others an index can speak ActivityPub with FEP-8a8e: every venue whose instance agrees becomes an account that Mastodon and Gancio can follow. This is an outlet, a module behind the traits in `crates/outlet`; further networks fit in next to it ([ADR 0049](adr/0049-activitypub-in-a-module.md)).
