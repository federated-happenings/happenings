# 59. The door counts wrong keys

- Status: accepted
- Date: 2026-12-29
- Extends: [ADR 0021](0021-accounts-same-program.md)

## Context

Instances at home become reachable from everywhere, through a reverse proxy or a tunnel. Drawn keys, links and tokens are too long to guess, but the admin token and the agent key can also be made up by a person.

## Decision

- **Wrong keys count, right ones do not.** After ten wrong ones within 15 minutes the place they came from has to wait, after 500 within an hour everybody does. While somebody waits, their key is not looked at. The right key forgives earlier slips. Admin token and agent key are counted apart, in memory only.
- **The place is an address.** `X-Forwarded-For` counts only if the caller is in the local network, as a proxy is, and only its last entry. For IPv6 the first 64 bits count.
- **Short keys are named.** Under 16 characters the log and *Einstellungen → Instanz* ask for a longer one.
- **A personal link signs in a device like any other way.** It gets a session of its own instead of the profile's secret. When a person gets a passkey or an address of their own, the link ends; the device they do it on stays signed in.
- **Questions for passkeys are signed, not kept.** Only answered ones are remembered, for five minutes. However many somebody asks for, nobody else loses theirs.

## Consequences

Whoever has very many addresses can keep the admin token from working for as long as they go on. Passkeys and devices that are signed in are not affected, so an admin should have a passkey.

Somebody in the local network can invent an `X-Forwarded-For`. The common limit holds for them, too.

Some people have to sign in once after the update.
