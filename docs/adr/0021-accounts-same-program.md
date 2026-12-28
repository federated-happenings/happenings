# 21. Accounts for shared instances, in the same program

- Status: accepted
- Date: 2026-12-26
- Extended by: [ADR 0050](0050-friends.md)
- Extends: [ADR 0014](0014-profiles-by-link.md)

## Context

Not everybody wants to host. They need an instance run by others, as in Mastodon: with accounts, people who look after it, and somebody who answers for it. Hosting at home is the heart of the project and must not become the lesser version of a hosted one.

## Decision

**One program.** A shared instance is the ordinary one with joining switched on (`closed`, `invite`, `open`). The default is `closed`; an instance at home does not change. The index remains a separate service without accounts.

**No passwords.** People sign in with a passkey or a link by mail. We check passkeys ourselves (`passkey.rs`): no attestation, user verification required, ES256 and RS256, and the browser hands us the key without CBOR. That is about 200 lines instead of a dependency on OpenSSL.

**Sessions.** The cookie holds a random token for each device, the database its digest. Older cookies and personal links hold the profile's secret and keep working; a personal link ends when its person has a way in of their own. An installed app starts with a key derived from the token and becomes a device of its own.

**Three roles.** Members, curators (venues), admins (everything). Whoever has the admin token stays admin, so nobody can lock the door for good. Members suggest venues instead of adding them: every venue costs the server something.

**The door has requirements.** Open joining needs confirmed addresses and a named operator. Calendar invitations go only to the member's confirmed address, or the instance could be used to pester others. Replies never tell whether an address is known.

**People own their data.** Everybody can download, move and delete everything themselves. Another instance recognises venues by website, then by name and city, and answers by title, time and venue.

## Consequences

Whoever opens an instance to others has legal duties; the program helps with a page for imprint, rules and privacy but cannot take them over.

Passkeys belong to a domain. Changing it means new passkeys, so a mailbox is worth having. Without one, a member who loses all devices needs a new invitation.

Shared instances have no language model of their own. Instances at home can lend them theirs ([ADR 0022](0022-lending-a-model.md)).
