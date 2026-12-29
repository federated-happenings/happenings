# Plan

Happenings is built in five phases. Every phase ends at a **gate**: if the gate is not met, the phase is improved before the next one starts. Each phase is a GitHub milestone, with one tracking issue and one sub-issue per task.

Estimates assume one person working alongside a day job, with AI help for coding.

All tasks are listed in [docs/roadmap/issues.tsv](docs/roadmap/issues.tsv). `scripts/bootstrap-github.sh` turns them into labels, milestones, tracking issues and sub-issues on GitHub (needs the GitHub CLI).

| Phase | Effort | Goal | Gate |
| --- | --- | --- | --- |
| 1 · MVP | 4–8 weekends | A personal instance that reads iCal and JSON-LD sources, exports iCal and sends calendar invitations | Runs stable for 4 weeks with your 10 key venues |
| 2 · Agent | 4–6 weekends | Agents and LLMs can deliver events; duplicates are merged; first enrichment plugins | Spot checks show hardly any duplicates in the feed |
| 3 · Personal | 4–8 weekends | Music taste, explainable scoring, embeddings, learning from calendar answers, UI plugins | More accepts than declines on invitations |
| 4 · Network | 2–4 months | Protocol decision, index nodes, recipe registry, circles, friends, Fediverse bridge | A second instance syncs in both directions |
| 5 · Instagram | ongoing, optional | Opt-in channel plugin in its own repository | – |

## Phase 1 · MVP

> Built, waiting for its gate: four weeks with ten real venues. Known gaps: the extractor fixtures imitate real feeds and should be joined by saved ones from the ten venues; events of a feed all count for its venue, even if the feed names another place.

- Data model and SQLite migrations, including genres
- Plugin API: traits and manifest format
- Extractors for iCal and JSON-LD (schema.org `Event`)
- Venues configured in TOML, with a test run
- Scheduler with an interval per channel
- iCal export per venue, artist and tag
- Invitations via iMIP to Gmail and Outlook, replies via IMAP
- Minimal web UI: home page with "next weekend"
- Radius filter by distance
- docker-compose for one instance
- Dogfooding: 10 venues for 4 weeks

> Also here: installable app and shared links with preview pictures (ADR 0020).

## Phase 2 · Agent

> Built (ADR 0019): HTTP API, MCP server, language model with OpenAI-compatible endpoints, cost brake with a daily limit and a weekly budget. Matching stage 2 (ADR 0032), enrichment plugins (ADR 0023) and declarative recipes (ADR 0040), also proposed by the model (ADR 0041), followed. Open: reading flyers, local before cloud. The built-in agent has to prove itself with real venues and real models.

- HTTP API `submit_candidates` for external agents
- MCP server: search events, follow venues, submit candidates, answer invitations
- LLM extractor via `genai` with roles (extraction, vision, matching); Ollama, Melli and any OpenAI-compatible endpoint
- Declarative recipe format, recipe extractor, test pages
- Agent-assisted recipe creation
- Matching stage 1 (blocking in code) and stage 2 (LLM for unclear pairs), decision log
- Enrichment plugin interface and annotation storage
- LLM cost brake: raw-hash cache, local before cloud, weekly budget

## Phase 3 · Personal

- Music plugins: ListenBrainz, Last.fm, Spotify, later Apple Music
- Entity resolution: MusicBrainz IDs for artists, OSM/Wikidata for venues
- Genre tree with inheritance rule
- Explainable scoring
- Local embeddings, compared in the app (ADR 0046)
- Learning from calendar answers
- Artist alert within travel radius, presale alert
- Exhibitions with running times
- UI plugin system (sidebar panels, home cards) with an SDG profile example
- SDG-check enrichment plugin as reference

## Phase 4 · Network

> Built early to test with people (ADR 0016, 0017): signed venues, events, looks and "recently read", following with or without an index, index node with admission. Venues as accounts in the Fediverse (ADR 0049). Friends and circles on one instance (ADR 0050, 0051), how many go without names (ADR 0061). Open: all three across instances, unlisted events, indexes that copy from each other.

- Protocol decision (done: ActivityPub, ADR 0049)
- Record types: observation, annotation, recipe (proposed to Lexicon Community or as an FEP)
- Index node (done with SQLite, ADR 0017)
- Recipe registry: versions, health, orphaned sources
- Trust: follow and mute instances, namespace subscriptions
- Visibility levels and circles (circles done on one instance, ADR 0051)
- Friends and RSVP sharing (done on one instance, ADR 0050)
- Fediverse: accounts for venues (first version, ADR 0049), then artists, moderation
- Venue suggestions (done, ADR 0033)

## Phase 5 · Instagram

- Separate repository `happenings-instagram`
- Public posts, logged out, with vision extraction
- Stories as explicit opt-in with a secondary account and clear warnings
