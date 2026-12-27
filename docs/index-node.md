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

In an instance: *Einstellungen → Betreiben → Netzwerk*, enter the domain as *Index*, tick *Meine Events teilen*, save. It then says that it is waiting and shows its fingerprint.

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

## Look after it

- **Backup:** `docker compose exec` is not needed; the volume `index` holds one file. If it is lost, instances only deliver again what changes, so keep a copy: `docker run --rm -v index_index:/data -v "$PWD":/backup alpine cp /data/index.db /backup/`.
- **Update:** `git pull && docker compose up -d --build`.
- **Legal:** a public index publishes announcements by others. Put an imprint and a privacy notice on it, and answer requests from artists and venues to be removed. Blocking an instance deletes everything it delivered.
