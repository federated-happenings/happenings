# 45. Plugins describe panels, the app counts and draws them

- Status: accepted
- Date: 2026-12-28
- Changes: "UI plugins (phase 3) add web components" in [ADR 0015](0015-server-rendered-components.md); the plugin kind "UI" in the architecture

## Context

Plugins should show more than a note below one event, such as a profile of the Sustainable Development Goals somebody's evenings are about, or what a venue cares for. The plan was a kind of its own: web components with access to a local API.

That would be foreign code in the browser of everybody here, signed in as them. It could read answers and send them away, and would look like whatever its author likes. Installed plugins so far learn nothing about people and have no way out ([ADR 0023](0023-plugins-as-webassembly.md)).

## Decision

- An enrichment plugin may describe panels in its manifest: whom they are about (`person` or `venue`), a title and one sentence. No code belongs to them, and there is no kind "UI".
- The app counts the plugin's own tags over the events in question and draws the result. The plugin never learns what came out.
- `person` is made from the events somebody said yes to, also past ones. It hangs under *Dabei* and, shorter, below the wall. Only they see it. `venue` is made from what is announced there, and hangs on the venue's page.
- A panel appears from three events on. Fewer say little.

## Consequences

- One look for all plugins, no script, and nothing new to keep in check.
- A plugin can only show what can be counted from its tags. Another form needs a change here, not in the plugin.
- Versions before this one refuse a plugin with panels, because they do not know the field.
