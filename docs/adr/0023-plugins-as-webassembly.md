# 23. Installed plugins are WebAssembly without a way out

- Status: accepted
- Date: 2026-12-26
- Changes: the rule "no executable code from the network" in [ADR 0006](0006-declarative-recipes-only.md) and AGENTS.md; "third-party plugins run as separate processes" in the architecture

## Context

People should be able to add plugins without rebuilding the program, and plugins should be able to release without us. Until now code from the network was forbidden altogether, for good reason: instances run in people's homes.

## Decision

**What can happen decides, not where it comes from.** A plugin is a WebAssembly module without imports. It is handed the fields of one event it declared and may answer with a note. There is nothing else it could call. A module that asks for imports is not loaded.

**An interpreter with limits.** `wasmi` runs it with limited memory and fuel, a fresh instance for every event. It uses the slower loop dispatch on purpose: the faster one relies on tail calls that debug builds do not make, and an endless plugin then overflowed the stack of the whole program.

**A person presses the button.** Nothing installs or updates itself. Peers, indexes and recipes still cannot bring code; that part of ADR 0006 stays.

**A reviewed directory.** `federated-happenings/plugins` holds the files and their SHA-256. The app takes a file only if digest, name, version and declared fields are the ones listed.

**Notes, not changes.** Results are annotations in the plugin's namespace (ADR 0007), shown as a band, and stay on this instance for now.

**Only enrichment for now.** Neither network nor language model. Plugins that need those run as separate programs behind the agent interface.

## Consequences

A plugin can still say something wrong or silly; its name stands in front of it. Reviewing the source does not prove that the file was built from it. For that, builds would have to be reproduced by the directory.

The interpreter becomes part of what has to be kept up to date. JSON through memory is slow compared to native code and fast enough for some thousand events.
