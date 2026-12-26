# 28. Pictures become text first

- Status: accepted
- Date: 2026-12-26

## Context

Flyers, posters and the programmes of some venues exist only as pictures. Models that see can read them. But a picture may be misread, may show a face or the place it was taken, and may carry instructions like any text from outside.

## Decision

**Transcribe, then read.** A model is shown the picture once and asked for the words on it, nothing else. Those words go the same way as the text of a web page, with the same question and the same check that title and day are really there (ADR 0019). There is one way from text to events, and pictures have no way around it.

**Small, bare and gone.** Before it is sent, a picture is turned upright, reduced to 1600 pixels and written anew, so metadata such as the place of a photo is lost. It is never stored and never leaves the instance except to the configured model.

**A role of its own.** `HAPPENINGS_LLM_VISION_MODEL`, or *Modell für Bilder* in the app, names another model of the same server. If it is empty, the first one is asked. If that cannot see, people are told so and nothing else breaks.

## Consequences

A picture costs one question more than a text. What is only drawn, such as an arrow from a date to a name, is lost. HEIC photos are not read; phones usually send JPEG to web forms.
