# 48. Plugins put a word and a pictogram on the sheet

- Status: accepted
- Date: 2026-12-28
- Changes: the plugin section of [DESIGN.md](../../DESIGN.md), where a plugin only had its band

## Context

What a plugin says stood only on the page of an event. On the wall and in lists, where people decide, nobody saw it.

## Decision

- A note may carry a badge: up to 20 characters and the name of a pictogram. The app shows it on the sheet and in the row, in the colours of the event.
- Pictograms are outlines in the manifest, on our 24px grid, in one colour. Only the letters and numbers of an SVG path are taken. They are data, no markup and no files.
- There is always a word. A picture alone is a riddle, and nothing to read aloud.
- One badge per plugin and two per event, in the order of the plugins' names.

## Consequences

- Plugins stay visible without a look of their own. Logos in several colours are not possible.
- A plugin that puts a badge on everything makes the wall noisy. It can be switched off, and the docs ask for restraint.
- Versions before this one refuse a plugin with icons, because they do not know the field.
