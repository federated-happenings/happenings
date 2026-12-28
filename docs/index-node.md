# Running an index node

An index is where instances meet that nobody can reach from outside. They call it, leave their events and pick up those of others. It needs a small server with a public address and a domain; the smallest VPS on offer is enough for a region.

## Start

1. Point a domain at the server (A record, and AAAA if it has IPv6). Open ports 80 and 443 there, nothing else.
2. Install Docker, then:

```sh
git clone https://github.com/federated-happenings/happenings.git && cd happenings/deploy/index
cp .env.example .env      # domain, name, token
docker compose up -d --build
```

Caddy gets the certificate by itself. Open `https://your-domain`: the index's page with its numbers.

The build needs about 2 GB of memory. On a smaller server, build elsewhere: `docker compose build index` on your computer, `docker save happenings:local | ssh server docker load`, then `docker compose up -d --no-build` there.

## Let instances in

In an instance: *Einstellungen → Netzwerk*, enter the domain as *Index*, tick *Meine Events teilen*, save. It then says that it is waiting and shows its fingerprint.

On the index's page, sign in with the token under *Betreiben*, compare the fingerprint and press *Freischalten*. From then on the instance delivers by itself. Others find it under *Auch in deiner Gegend* and follow with one tap.

`INDEX_OPEN=true` skips the waiting. Do that only if you are ready to block spam.

## What goes where

```text
instance at home ──POST what changed──►  index  ◄──GET what changed── instance at home
                 (no open port)       (443 only)      (no open port)
```

Instances also ask once a day which venues there are in their rough area and what is on there, to suggest some to their people. Whom these follow they do not tell.

## Shared links

Every event on the index has a page that anybody can open, with a preview picture for messengers. That is what people share from their instance. The address in the previews is `INDEX_DOMAIN`; outside this setup set `HAPPENINGS_PUBLIC_URL`.

## The Fediverse

With `INDEX_FEDIVERSE=true` and a contact in `INDEX_CONTACT` every venue gets an account that people follow from Mastodon, GoToSocial or Gancio, for example `@hof_12_inoffiziell@index.example.org` ([ADR 0049](adr/0049-activitypub-in-a-module.md)). Only venues whose instance agrees: *Einstellungen → Netzwerk → Auch im Fediverse zeigen*. The names stand on the page of the instance in the index.

- **Mastodon and others:** search for the name, follow.
- **Gancio:** *Admin → Federation → Add trusted node*, enter the name, then follow it there.

These accounts are not the venues' own, and say so. **If a venue objects**, open the page of its account (`/k/hof_12_inoffiziell`) while signed in as the operator and press *Abschalten*. The account and its events disappear from the servers that follow it, and no other instance brings them back. Better still, write to the venues before you start.

Think about the domain first. Accounts cannot move, and what other servers have copied cannot be fetched back with certainty. A new event is told within a minute or two, at most five a day for each venue.

## Look after it

- **Backup:** `docker compose exec` is not needed; the volume `index` holds everything: `index.db`, and with the Fediverse `activitypub.db` with the key and all followers. If they are lost, instances only deliver again what changes and nobody follows any more, so keep a copy: `docker compose stop index && docker run --rm -v index_index:/data -v "$PWD":/backup alpine sh -c 'cp /data/*.db* /backup/' && docker compose start index`.
- **Update:** `git pull && docker compose up -d --build`.
- **Legal:** a public index publishes announcements by others. Put an imprint and a privacy notice on it, and answer requests from artists and venues to be removed. Blocking an instance deletes everything it delivered.
