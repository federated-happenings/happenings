# AGENTS.md

Instructions for AI coding agents (Claude Code, opencode, Hermes, Codex and others) working on Happenings. Humans are welcome to read it too.

## Read first

1. [README.md](README.md) – what Happenings is and its principles
2. [PLAN.md](PLAN.md) – phases and gates; work on the current phase only
3. [docs/architecture.md](docs/architecture.md) – components, data model, plugin system
4. [docs/development.md](docs/development.md) – where things are and how to add one
5. [docs/adr/](docs/adr/) – decisions already taken; do not silently contradict them

## Workflow

- One issue per change, one pull request per issue. Reference the issue in the PR (`Closes #12`).
- Keep pull requests small and focused. Split when a change touches more than one crate without need.
- If you have to deviate from an ADR, write a new ADR that supersedes it and say so in the PR.
- If an issue is unclear, ask in the issue instead of guessing large design questions.

## Commands

```sh
cargo fmt --all              # format
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
HAPPENINGS_DEMO=true cargo run -p happenings-server   # http://localhost:4277 with sample data
```

All three must pass before a pull request. CI runs the same.

## Code conventions

- Language: English for code, comments, docs, commits and issues.
- Rust stable, edition 2021. No `unsafe` without an ADR.
- Errors: `thiserror` in libraries, `anyhow` only in binaries.
- Async runtime: tokio. Web: axum. Database: sqlx with SQLite (instance), also in the index node (ADR 0017).
- Field and type names follow schema.org where a schema.org term exists (`startDate`, `doorTime`, `eventStatus` …), mapped to snake_case in Rust.
- Every crate has a crate-level doc comment explaining its purpose in two or three sentences.
- Tests next to the code; fixtures (saved HTML pages, iCal files) under `tests/fixtures/`.

## Architecture rules (do not break)

1. **Provenance:** Every stored fact links to an `observation` (source, time, raw hash, extractor, model). Never store an event without it.
2. **Annotate, never overwrite:** Enrichment plugins write annotations in their own namespace. They never change core event fields.
3. **Only matching writes events:** Sources and agents deliver candidates; the matching stage is the only writer of `event` rows.
4. **No code from the network, with one exception:** What peers, indexes and shared recipes send is data and never run. The exception are plugins an admin installs; they run in `plugin-host` without imports and with limits (ADR 0023), and the app asks the language model for them (ADR 0047). Never give them more than that without a new ADR.
5. **Manifests:** Every plugin declares what it reads, writes and needs. The core enforces the declaration.
6. **Privacy:** Circle and private events never reach an index node. An event for a circle is `private` with a `circle_id` (ADR 0051), so leave out private ones wherever nobody in particular is asking. Images (flyers, story screenshots) are deleted after extraction and never shared. The one exception is the preview picture an exhibition's page offers for links, or else the one right below its title: kept small, shown with its source, never handed on (ADR 0035, 0037).
7. **Respect sources:** Honor robots.txt and machine-readable text-and-data-mining reservations. Keep fetch intervals polite (default: once every three days per page).
8. **LLMs are optional:** Everything in phase 1 works without any model. LLM calls go through the `ExtractionModel` trait and the configured provider roles, never a hard-coded vendor.

## Crate map

| Crate | Purpose |
| --- | --- |
| `happenings-core` | Data model (schema.org), matching, scoring |
| `happenings-extract-llm` | Page to text, model answer to checked candidates; no I/O |
| `happenings-index` | Index node: keeps signed records of others and hands them on (ADR 0017) |
| `happenings-network` | Signed records between instances (ADR 0016), no transport |
| `happenings-poster` | Draws events as pictures; German words and dates shared with the index |
| `happenings-store` | SQLite storage and migrations; the only crate with SQL, the only writer of events |
| `happenings-plugin-api` | Traits and manifest types for all plugin kinds |
| `happenings-plugin-host` | Runs installed plugins as WebAssembly, without I/O (ADR 0023) |
| `happenings-extract-ical` | iCal/ICS extractor |
| `happenings-extract-jsonld` | schema.org JSON-LD extractor |
| `happenings-extract-recipe` | Declarative CSS recipe extractor |
| `happenings-outlet` | Traits between an index and modules for other networks (ADR 0049) |
| `happenings-output-activitypub` | Venues as accounts in the Fediverse; keeps its own SQLite file |
| `happenings-output-ical` | iCal feeds |
| `happenings-output-imip` | Calendar invitations and reply handling |
| `happenings-output-push` | Web Push: seals and signs notifications, no I/O (ADR 0060) |
| `happenings-server` | Binary: web UI, scheduler, calendar mail, agents, MCP server and API |

## Commit messages

Conventional style: `feat(extract-ical): parse RRULE`, `fix(store): …`, `docs: …`, `chore: …`.

## Design

[DESIGN.md](DESIGN.md) is binding for the web UI and for UI plugins.

- HTML comes from askama templates in `crates/server/templates`. A component is a struct in `present.rs` plus a file in `templates/components`; pages and partial answers use the same one.
- Every page works without JavaScript: links for navigation and filters, forms for changes. `static/app.js` only makes it nicer.
- `static/happenings.css` and `static/happenings.js` are the design system. Colours only as tokens, small and body text only as `--small` and `--body`.
- The interface speaks German; its words live in templates, `labels.rs` and `poster/src/words.rs`, never in the core.
