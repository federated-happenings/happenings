# 17. Index nodes: instances call, one SQLite file is enough

- Status: accepted, replaces the index part of ADR 0004
- Date: 2026-12-26

## Context

Most instances run at home, without an open port and often behind carrier-grade NAT. They cannot be asked for their records. At the same time the number of artists and events grows with every region and every discipline: music, theatre, readings, workshops. ADR 0004 planned PostgreSQL with PostGIS for index nodes.

## Decision

**Direction.** Instances only make outgoing calls. They `POST /net/v1/deliver` what changed to an index and `GET` what others changed since last time. An index never connects to an instance.

**Trust.** The index stores signed records word for word (ADR 0016). Its addresses contain the author's key (`/i/<key>`), and receivers check every signature, so an index can leave things out but not invent or change them. New instances wait until the operator lets them in; quotas and blocking are per author.

**Storage.** One SQLite file, same program (`happenings index`), one container. Measured with `crates/index/examples/load.rs` on two cores: a million upcoming events with three million different artists take 1.6 GB, 6,600 records per second are checked and written, a page of 500 records takes 8 ms and a call without news 0.2 ms. That is more than all public events in Germany at any one time. PostgreSQL becomes worth its upkeep when several machines have to write, not before.

**Size at home.** An instance asks only for its area (rounded to ten kilometres, at least 100 km around) and forgets events after three months and artists nobody plays, follows or dressed. The big catalogue lives in the index, an instance has its region.

**Withdrawal.** A record is taken back with a signed `gone`. The index keeps it for 14 months so that old versions cannot be played back.

## Consequences

An index is a small server with a domain; anybody can run one for a region, and an instance can move to another. An instance uses one index at a time for now. Indexes do not talk to each other yet; because records are signed, they can copy from each other later without new trust.

The index sees IP addresses and which authors and which area somebody asks for. It sees no answers, follows of venues, names of people or calendars.

Artists are recognised by name for now. Identities across spellings and disciplines (MusicBrainz for music, Wikidata for theatre and everything else) follow in phase 3 as part of the artist record. Artists are people: only what a venue announces publicly is stored, and the operator of an index can remove an author's records.
