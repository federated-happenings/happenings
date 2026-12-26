# 16. Signed records and a simple exchange before the protocol decision

- Status: accepted
- Date: 2026-12-26

## Context

ADR 0011 leaves the network protocol open until phase 4, but how instances share, trust and merge has to be tried out with people early. Doing that on top of AT Protocol or ActivityPub would decide the question by accident; waiting would build phases 2 and 3 on guesses.

## Decision

`happenings-network` defines signed records (venue, event, source) and nothing about how they travel. Every instance has an ed25519 key; the key is its identity, the address may change. The signature covers the exact text of the record.

Until ADR 0011 is decided, records travel over a deliberately simple exchange: an instance that shares answers `GET /.well-known/happenings` (name, key) and `GET /net/v1/records` (a snapshot of everything it shares, with an ETag). Others fetch it on their own schedule. This is a test bed, not a third protocol: no push between instances, no inboxes. Index nodes are described in [ADR 0017](0017-index-nodes-sqlite-push.md).

Rules that stay whatever the protocol:

- Sharing is off until the owner turns it on, and can be turned off per venue.
- An instance shares only what it read itself. What peers told it is never passed on under its own name.
- An instance accepts only records signed by the peer it follows. The key is pinned at first contact.
- Records pass the same matching as a website. Own readings lead; a peer fills gaps, and cannot rename, move or cancel an event we read ourselves.
- If a followed peer has read an address within our interval, we do not read it again.
- Nothing personal is in a record: no answers, follows, profiles or feed keys.

## Consequences

Two instances can be tested today (`docker-compose.network.yml`). Index nodes can later pass on records without having to be trusted, because authors sign them. Switching the transport replaces `server/src/network.rs`, not the records or the merging. Snapshots are fine for hundreds of venues; an index sends changes instead. Records that disappear from a snapshot stay with those who already have them; an index passes on withdrawals.
