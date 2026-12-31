<p align="center"><img src="docs/images/header.png" alt="happenings: a wall of event posters, each in the look of its venue" width="100%"></p>

<h3 align="center">What is on around you, on your own server.</h3>

<p align="center">
<a href="https://github.com/federated-happenings/happenings/actions/workflows/ci.yml"><img src="https://github.com/federated-happenings/happenings/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
<img src="https://img.shields.io/badge/status-alpha-ff4f00" alt="Status: alpha">
<a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-000000" alt="License: AGPL-3.0"></a>
<img src="https://img.shields.io/badge/interface-German-000000" alt="Interface: German">
</p>

<p align="center"><a href="#start">Start</a> &nbsp; <a href="#how-a-venue-gets-on-the-wall">Venues</a> &nbsp; <a href="#agents">Agents</a> &nbsp; <a href="#network">Network</a> &nbsp; <a href="#where-it-stands">Status</a> &nbsp; <a href="#documentation">Docs</a></p>

Events are scattered across venue websites, Instagram and ticket shops. Happenings reads the places you care about, hangs what is on as posters on one wall, and puts what you say yes to into your calendar. It runs in one container, belongs to you, and shares with others only if you want.

<table>
<tr>
<td width="33%"><img src="docs/images/phone-wall.png" alt="The wall: posters for the coming days"></td>
<td width="33%"><img src="docs/images/phone-venue.png" alt="A venue's page in the venue's own colours and typeface"></td>
<td width="33%"><img src="docs/images/phone-agent.png" alt="A venue without a feed, read by a language model"></td>
</tr>
<tr>
<td><b>One wall.</b> The better it fits you, the larger the poster. Tear off yes, maybe or no.</td>
<td><b>Their look.</b> Colours, typeface and logo come from the venue's website.</td>
<td><b>No feed? No problem.</b> A language model or your own agent reads the page.</td>
</tr>
</table>

<sub>All events in the pictures are invented sample data.</sub>

## Start

You need Docker, nothing else.

```sh
git clone https://github.com/federated-happenings/happenings.git && cd happenings
cp .env.example .env      # set HAPPENINGS_ADMIN_TOKEN; HAPPENINGS_DEMO=true brings sample venues to follow
docker compose up -d --build
```

Open <http://localhost:4277> and sign in with the token. Three questions later the wall is yours.

Curious whether a venue works? This reads an address once and saves nothing:

```sh
docker compose exec happenings happenings venue test https://example.org/programm
```

**On your phone and desktop:** with HTTPS, Happenings installs as an app on iOS, Android, macOS and Windows and shows the last state without a network. Shared events open for everybody, with the poster as preview.

**Not hosting yourself?** One instance can serve a whole group: people join by invitation, sign in with a passkey, and can take everything along to their own instance later. See [docs/community.md](docs/community.md).

HTTPS, calendar mail, test people, backup and updates are in [docs/deployment.md](docs/deployment.md).

## How a venue gets on the wall

You enter an address. Happenings tries the cheap and exact ways first and stops at the first that works:

```mermaid
flowchart LR
    A[Address of a venue] --> B{Calendar feed?}
    B -- yes --> W[Matching]
    B -- no --> C{Event data<br>on the page?}
    C -- yes --> W
    C -- no --> D{Language model<br>set up?}
    D -- yes --> E[Built-in agent finds<br>the programme and reads it]
    D -- no --> F[Waits for<br>your agent]
    E --> W
    F --> W
    W --> G[Wall, feeds,<br>invitations]
```

Matching merges what several sources say about the same event and remembers where every fact came from. Happenings respects `robots.txt`, reads a page every three days by default, and leaves pages alone that a followed instance has just read.

## Agents

**Built in.** Point Happenings at any server with the OpenAI chat API, such as Ollama at home, in the app on the page *Sprachmodell* or in `.env`:

```sh
HAPPENINGS_LLM_URL=http://host.docker.internal:11434/v1
HAPPENINGS_LLM_MODEL=qwen3:8b
```

It clicks its way to the programme, remembers the page, and asks the model only when the page has changed. Events whose title and day are not on the page are thrown away. A daily limit caps the cost.

A second, small model can compare events, so that the wall also finds what resembles the evenings you said yes to. [How to set it up](docs/agents.md#similar-events)

**Your own.** Agents with a browser (Hermes, Claude, opencode …) can read the rest. They connect to the MCP server at `/mcp` or use plain HTTP:

| Tool | Does |
| --- | --- |
| `list_venues` | Which venues wait for an agent |
| `submit_events` | Hand in a venue's programme |
| `add_venue` | Add a venue |
| `search_events` | "What is on this weekend?" |

The key and a ready-made task to copy are in the app under *Einstellungen → Sprachmodell*. Everything else is in [docs/agents.md](docs/agents.md).

**No model?** Instances with one can read for those without. They get the address of a venue, never your key or a question. [How that works](docs/agents.md#lend-your-model-or-borrow-one)

## Plugins

Small programs that add a note to events, like the [SDG check](https://github.com/federated-happenings/plugin-sdg). Install them in the app with one tap from the [directory](https://github.com/federated-happenings/plugins). They run sealed off, without network and without knowledge about people. [Write your own](docs/plugins.md)

## Network

Instances can follow each other, so not everybody has to read the same websites. They meet at an index that anybody can run on a small server. Your instance calls it; you need no open port.

```mermaid
flowchart LR
    A[Your instance<br>at home] -- sends what changed --> I[(Index)]
    I -- what others changed --> A
    B[Another instance] -- sends what changed --> I
    I --> B
```

Everything is signed by its author: an index can leave things out, but not make them up. Answers, names and whom you follow never leave your instance. [Try it on one machine](docs/deployment.md#try-the-network) or [run an index](docs/index-node.md).

## Where it stands

| | |
| --- | --- |
| **Works** | Feeds, event data, recipes for single websites, also proposed by the model, language model and agents, duplicates also under different names, answers, calendar feeds and invitations, looks of venues and artists, network with index, installable app, sharing, accounts for shared instances, lending a language model, plugins |
| **Next** | Flyers as pictures |
| **Planned** | Taste from Spotify and Apple Music, artists linked to Wikidata, circles and friends, artists in the Fediverse |
| **Not yet proven** | Four weeks with ten real venues. Tell us which ones are read wrongly |

[PLAN.md](PLAN.md) has the phases and what has to be true before the next one starts.

## Principles

- **Yours first.** One container, one SQLite file. No account needed at home, no passwords anywhere.
- **Every fact knows its source.** Nothing is overwritten; plugins add notes.
- **No code from other instances.** What they share is data. Plugins are your choice and cannot get out.
- **Standards.** schema.org, iCalendar, iMIP, MCP, ActivityPub (first version).
- **Respect.** Facts are shared; flyers, photos and anything about people are not.

## Documentation

| | |
| --- | --- |
| **Run it** | [Deployment](docs/deployment.md), [agents](docs/agents.md), [for several people](docs/community.md), [index node](docs/index-node.md), [security](SECURITY.md) |
| **Build on it** | [Finding your way in the code](docs/development.md), [architecture](docs/architecture.md), [design](DESIGN.md), [decisions](docs/adr/) |
| **Take part** | [Contributing](CONTRIBUTING.md), [plan](PLAN.md), [research](docs/research.md), [instructions for coding agents](AGENTS.md) |

```sh
HAPPENINGS_DEMO=true cargo run -p happenings-server    # http://localhost:4277
cargo test --workspace
```

## License

[AGPL-3.0-or-later](LICENSE). If you run a modified Happenings as a network service, you share your changes. Fonts: SIL Open Font License, see [OFL.txt](crates/server/static/fonts/OFL.txt).
