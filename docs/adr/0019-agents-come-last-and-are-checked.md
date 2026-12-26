# 19. Agents come last, and what they say is checked

- Status: accepted
- Date: 2026-12-26

## Context

Most venues have neither a feed nor structured data. Language models can read their pages, but they cost time or money, they misread and invent, and a page can contain text meant to steer them. Some pages need a real browser, which a small container should not carry.

## Decision

**Order.** Feed, then event data, then a language model, then an agent from outside. The first that works is used.

**Built-in agent.** `extract-llm` turns a page into text and an answer into candidates, without I/O. `server/src/agent.rs` opens pages and asks the model over the OpenAI chat API, which Ollama, vLLM, Melli and clouds all speak; this replaces the plan to use the `genai` crate. The model can do two things only: name events, and name link numbers on the same site. It never sees or writes an address.

**Checks.** An event counts only if most words of its title and its day are printed on the page. An unprinted time is dropped. Pages are read again only if their text has changed, and questions per day are limited.

**Agents from outside** work at one desk (`server/src/desk.rs`) with two doors: MCP and plain HTTP. They ask which venues wait and hand in events. One key opens the desk; it gives no access to anything about people. The MCP server is written by hand: four tools, JSON answers, no sessions.

## Consequences

A small model at home is enough for many venues. Checking against the page cannot find an event assigned to a wrong date that is also printed there; provenance with the model's name makes such mistakes traceable. We cannot check what an agent from outside read, so its key is a matter of trust.

Declarative recipes (ADR 0006) are still worth building: they make a page readable without a model at all, and can be shared.
