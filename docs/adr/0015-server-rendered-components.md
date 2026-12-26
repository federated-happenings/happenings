# 15. Server-rendered components with askama

- Status: accepted
- Date: 2026-12-26

## Context

The web UI must stay light, work without JavaScript and be easy to extend. The same ticket appears on the wall, in search, on the venue page and as the answer to a click.

## Decision

Pages are Rust structs with askama templates, checked at compile time. A component is a struct plus a template and prints itself wherever it is used. State that narrows a page lives in its address. Changes are forms; with JavaScript the server answers with the same component in its new state, and the script swaps it in.

## Consequences

One place defines what a ticket looks like. A misspelled field breaks the build, not the page. There is no client-side state to keep in step, and no build step for the frontend. UI plugins (phase 3) add web components next to it.
