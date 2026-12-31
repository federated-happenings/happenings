# 71. Hard jobs go to an agent that runs already

- Status: accepted
- Date: 2026-12-31
- Adds to: [ADR 0019](0019-agents-come-last-and-are-checked.md)

## Context

Some programmes appear only in a browser. The language model gets the text of a page and sees nothing there. An agent system such as Hermes has a browser and patience, and could already hand in events through MCP. But then somebody has to give it a daily task, and Happenings can only wait and hope that it comes.

Happenings knows best which venue is stuck. So it should be the one who asks.

An agent that reads websites of strangers can be tricked by them. It may also do more than read: people use the same agent for messages, files and their home.

## Decision

**Happenings gives the job.** Under *Einstellungen → Sprachmodell → Agent beauftragen* an admin enters address and key of an agent that runs already. Happenings never starts one of its own and does not care whose it is. The first system is Hermes, through the runs of its API server. `hermes.rs` is the only file that knows how it is spoken to, so another system can stand beside it. Agents that come by themselves through MCP or HTTP go on as before.

**Rules decide what is hard**, not a model: the page is empty without a browser, the model has never seen an event there, or a person presses *An Hermes geben*. If the model is away or its questions are used up, the job waits for the model. If `robots.txt` or a reservation keeps us out, nobody is sent.

**The agent gets a job, not a key.** The order has the address of the page, the name of the venue, a remark somebody made for the model, and the format of the answer. It has no address of this instance and nothing about people.

**What it says is checked like the answer of a model.** Happenings opens the pages it names. If at least half of the events are printed there, those are taken in and the rest is dropped. If not, the page needs a browser and we cannot tell. Then a person sees three of the events next to a link to the website and says whether they are right. After a yes, later deliveries of this source count without a question. If the agent finds a calendar on the same site, Happenings reads that itself from then on. A calendar on another site is always a question.

**One press takes it back.** *Jobs* lists what the agent brought. *Rückgängig* removes what this source told through the agent, and the agent is not sent there again until somebody says so. Events that others told of, too, stay as those others tell them.

**Little at a time.** One job at once, ten a day and 15 minutes each to start with. If the agent does not answer, it is left alone for an hour, then longer. If it gives nonsense, it is told once what was wrong. After three failures in a row a person has to say when to go on. If it asks for a permission, the job is stopped: Happenings never grants one.

## Consequences

What the agent may do is set at the agent. Its API has no field to limit the tools of a single job (looked up on 2026-12-31), so the order can only ask it to use nothing but web and browser. That is a request, not a barrier. A website could talk an agent with a terminal, files or messages into using them. *Verbindung testen* lists such tools, and [the guide](../agents.md#giving-hard-jobs-to-an-agent) shows how a profile in the same Hermes keeps them out.

Events that exist only in a browser are taken on trust after one yes. If the agent starts to invent things there, nobody notices until somebody looks. Every such event says that an agent brought it.

An agent often uses the same language model as Happenings. If that is away, the agent cannot work either.
