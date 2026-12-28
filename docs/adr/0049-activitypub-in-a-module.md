# 49. ActivityPub, spoken by the index, in a module of its own

- Status: accepted, replaces [ADR 0011](0011-protocol-decided-in-phase-4.md)
- Date: 2026-12-28

## Context

ADR 0011 left the choice between AT Protocol and ActivityPub to a prototype of both. The comparison is dropped: event calendars such as Gancio and Mobilizon speak ActivityPub, and so does Mastodon, where people already are. AT Protocol stays possible next to it, but is not planned.

What had to be found out was where the accounts live. A server in the Fediverse has to be reachable at any time, under a name that never changes, over HTTPS. Most instances are at home without an open port (ADR 0017), and their address is never handed on (ADR 0020).

Outputs shall be modules that can be changed and replaced one by one. Plugins from the directory cannot do this: they have no network, on purpose (ADR 0023).

## Decision

**The index speaks, instances do not.** Instances deliver signed records as before and make outgoing calls only. An index that wants to (`HAPPENINGS_FEDIVERSE=true`) gives every venue an account: `@hof_12_inoffiziell@index.example`. ActivityPub does not replace the signed records of ADR 0016 between instances and indexes. It carries less: no provenance, no signature of the author, no "recently read".

**Both have to agree.** The index offers it, and every instance says for itself whether its venues may appear there (*Einstellungen → Netzwerk*, off by default). The agreement travels in the signed `instance` record as a list of networks. Copies on other servers cannot be fetched back with certainty; the switch says so.

**Unofficial, and it shows.** The venue has not asked for the account, so nobody may take it for the venue's own.

- The name says so twice: `@hof_12_inoffiziell`, "Hof 12 (inoffiziell)". Some apps show only one of them. The plain `hof_12` is never given away. A name once given never passes to another venue.
- The type is `Service`, which Mastodon marks as automated. The picture is that of happenings, never the venue's logo.
- The profile says that the venue has nothing to do with it, and links to the source and to a page where the venue can object.
- Every event names its source, because a post that is shared travels without the profile. It says `organizers: null`, which in FEP-8a8e forbids to take us for the organiser.

**A venue can have it closed.** The page of the account (`/k/<name>`) names a contact, and without `HAPPENINGS_CONTACT` an index does not start with the Fediverse. Whoever runs the index closes the account there. Its events are withdrawn, then the account itself is deleted on the servers that follow it. This holds for every instance that reads the same place (same name and city), also for those that come later. The venue does not have to give a reason.

**One account for each venue, not for each city.** An account for a city would look less like the venue. But nobody could follow just one venue, Gancio could not take in a single one, five events a day are far too few for a city, and a venue could neither leave nor take over what is its own. The danger of confusion is met by the names above. An account for a city can come later and share what the venues' accounts tell.

**Events are `Event` objects as in FEP-8a8e.** Their id is the address of the shared page (ADR 0020): people get the poster, servers the data. So a shared link pasted into Mastodon's search finds the event.

**Few posts.**

- A calendar with followers tells at most five new events a day, soonest first. A new follower gets the next ten events, dated when they were first told.
- A change is an `Update`, a cancellation too.
- An event that is missing is withdrawn after a day, because readers lose one now and then and other servers may refuse it under the same id afterwards. If the instance stops sharing the venue or takes back its agreement, that happens at once.

**Little to listen to.** Follow, unfollow and deleted accounts are understood. Answers and likes are dropped unread. How many follow is public, who follows is not.

**The seam.** `happenings-outlet` describes what an index and a module for a network have to do with each other:

| Index | Outlet |
| --- | --- |
| who agreed, names of calendars, what is new, changed or withdrawn, how much a day | how the network is told: documents, accounts, keys, followers, delivery |
| `index.db` | a file of its own, here `activitypub.db` |

`happenings-output-activitypub` is the first outlet. One for AT Protocol would be a second crate that implements `Outlet`, and one line in `main.rs`. It would share the names, the agreement and the rules above. Calendar feeds and invitations (`happenings-output-ical`, `happenings-output-imip`) are crates already. They answer one person rather than a network and stay as they are.

## Proposal: a venue takes over

Not built. A venue that wants to speak for itself needs no access to the index:

1. It has an account of its own, on any server, and enters ours there as a former one (`alsoKnownAs`). Only the venue can do that, so it proves who asks.
2. Whoever runs the index enters the new account on `/k/<name>`. The index checks the entry, sends `Move`, and Mastodon moves the followers over by itself.
3. Our account closes and its page leads to the new one.

A venue that has no account can run an instance of its own, or have ours confirmed: the same account, without "inoffiziell" in its display name, once the venue's website links to it with `rel="me"`. The first way should come first, because it leaves the venue in charge.

## Consequences

- Venues are asked for forgiveness, not for permission: accounts exist until somebody objects. Whoever runs an index does well to write to the venues before switching it on.
- Closing goes by name and city. An instance that spells the venue differently gets it an account again, which has to be closed as well.
- What has been deleted elsewhere may not come back: after opening a calendar again people have to follow anew. Mastodon allows that, GoToSocial does not.

- Whoever runs no index and uses none has nothing of it. An index needs a domain it keeps: accounts cannot move.
- `activitypub.db` holds the key and the followers. If it is lost, all of them are.
- Outlets are compiled in and updated with happenings. To update one alone it would have to run as a program of its own, next to the index. The seam is narrow enough for that, but then it needs a versioned interface over HTTP and a second container, which is not worth it for one outlet.
- Two instances that read the same venue make two accounts, `hof_12_inoffiziell` and `hof_12_inoffiziell_2`.
- Signatures follow draft-cavage-12 with RSA, which all of them accept. RFC 9421 can follow.
- Tried with Mastodon 5.0.4, Gancio 1.28.2 and GoToSocial, in containers: following, new, changed, cancelled and withdrawn events; closing an account with Mastodon and GoToSocial only. GoToSocial shows date and place as a content warning and the title only on the poster. Mobilizon is not tried.
- Not there yet: accounts for artists, taking over, events from the Fediverse as a source, blocking single servers, moderation.
