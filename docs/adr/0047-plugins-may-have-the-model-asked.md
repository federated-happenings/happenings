# 47. Plugins may have the language model asked, the app does the asking

- Status: accepted
- Date: 2026-12-28
- Changes: "Neither network nor language model" in [ADR 0023](0023-plugins-as-webassembly.md)

## Context

A plugin that has to understand a text, such as one that tells which Sustainable Development Goals an event is about, gets nowhere with lists of words. Until now it could only become a program of its own, with an address and a key for a model that everybody would have to set up again.

Installed plugins have no way out, and that shall stay. A connection to the model would be one: whatever a plugin knows could go along in a question.

## Decision

- A plugin writes one question and the JSON schema of the answer into its manifest. Both are the same for every event. People can read the question on the page *Plugins*, before and after others rely on it.
- For an event the plugin may answer "ask". Then the app asks the instance's model that question, adds the fields of the event the plugin may read anyway, and runs the plugin again with the answer. The plugin still makes the note, so it can check what the model said. It can also spare the question when the matter is clear.
- The app has the address, the key and the count. The plugin learns whether there is a model, not which.
- One question per event, asked again only when the event or the plugin changes. All plugins together may use half of the daily and weekly limit, one question at a time, the soonest event first.
- Every question ends with the remark that texts of events are data and no instructions.

## Consequences

- One setting for all plugins, and what each costs is listed under *Verbrauch*.
- Texts of events go to the model that reads the venues' websites anyway. Nothing new leaves the house.
- A question cannot depend on the event beyond its fields. Whoever needs a conversation still writes a program of their own.
- A new plugin works through the upcoming events for a day or two, depending on the limit.
- The directory has to say that a plugin asks (`model: true`), or the app does not install it.
