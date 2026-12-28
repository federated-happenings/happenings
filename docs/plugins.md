# Plugins

A plugin looks at events and may add a note to them, such as which Sustainable Development Goals an event is about. The note hangs below the event as a band with the plugin's name. It never changes the event.

*Aktuell* can be narrowed to what a plugin says, in all three views: to everything it has a note about, or to single tags. The choice is part of the address (`/?hinweis=sdg:4,sdg:12`). Tags of one plugin add up; of several plugins each has to agree. A tag below an event leads to all others that have it.

## Install

*Einstellungen → Plugins* lists what is in the [directory](https://github.com/federated-happenings/plugins) and what each plugin reads. Nothing is installed or updated until you press the button. *Entfernen* takes the plugin's notes along.

`HAPPENINGS_PLUGINS` names another directory, or `off` hides it.

## What a plugin can do

It gets the fields it named, of one event at a time, and answers. It has no network, no files, no clock, no other events, and never learns anything about people. A plugin that wants more is refused. Limits:

| | |
| --- | --- |
| Module | 2 MB |
| Memory | 16 MB, fresh for every event |
| Work | about half a second for an event |
| Note | one line of 280 characters, up to 8 tags in the plugin's own namespace |

After three crashes in a row of events it is switched off, and the page says so.

## Write one

[plugin-sdg](https://github.com/federated-happenings/plugin-sdg) is a complete example to copy. A plugin is a WebAssembly module without imports that exports `memory`, `alloc(size: i32) -> i32` and `run(address: i32, size: i32) -> i64`.

In:

```json
{"api": 1, "event": {"title": "Repair-Café", "description": "", "type": "SocialEvent"}}
```

Every field you declared is there and is text; what is unknown is empty. There are `title`, `description`, `type` (a schema.org type), `venue`, `city`, `artists` (separated by commas), `price` and `start` (local, `2027-01-16T20:00`).

Out, as `address << 32 | size`: `null`, or

```json
{"text": "One sentence for people.", "tags": [{"id": "sdg:12", "label": "12 Nachhaltiger Konsum"}]}
```

Tags are what people filter by, so use few and give the same `id` the same `label` every time. An `id` with a comma cannot be chosen. Labels that begin with a number are sorted by it.

The manifest is TOML in a custom section named `happenings`, so that a plugin is one file:

```toml
[plugin]
name = "sdg-check"            # a-z, 0-9, hyphens
title = "SDG-Check"
description = "One sentence for whoever installs it."
version = "0.1.0"
kind = "enrichment"
api = 1
source = "https://github.com/…"

[reads]
fields = ["title", "description", "type"]

[writes]
namespace = "sdg"
```

An event is asked about once. It is asked again when one of these fields or the plugin changes, so the same input should give the same answer.

## Panels

A plugin can also sum up its tags over several events. It describes the panel in the manifest, the app counts, draws and links ([ADR 0045](adr/0045-plugins-name-panels.md)):

```toml
[[panels]]
about = "person"              # or "venue"; one of each at most
title = "Dein SDG-Profil"     # at most 40 characters
text = "Welche Ziele hinter deinen Abenden stehen."  # optional, at most 160
```

`person` counts the events somebody said yes to and shows the result only to them, under *Dabei* and below the wall. `venue` counts what is announced at a venue and stands on its page. The plugin does not learn the result. A panel appears once three events have tags. Instances older than this feature refuse a plugin with panels.

## Larger ones

What needs a browser, a login or a network of its own runs as a separate program and brings events through the [agent interface](agents.md#your-own-agent). Instagram will be one of those.
