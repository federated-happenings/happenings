# An instance for several people

For everybody who does not want to host at home: one instance on a small server, where people sign in. It is the same program as at home. The only difference is a switch that says who may join, and it is off unless you turn it.

## Start

1. Point a domain at the server. Open ports 80 and 443, nothing else.
2. Install Docker, then:

```sh
git clone https://github.com/federated-happenings/happenings.git && cd happenings/deploy/community
cp .env.example .env      # domain, token, mailbox
docker compose up -d --build
```

3. Sign in with the token. *Einstellungen → Konto → Passkey einrichten*, then you need the token only in emergencies.
4. *Einstellungen → Instanz*: enter who runs this and how to reach them, and write rules if you want some. Then choose under *Einstellungen → Mitglieder* who may join.

The build needs about 2 GB of memory; [index-node.md](index-node.md#start) says how to build elsewhere.

An index can run on the same server under a second domain: fill in `INDEX_DOMAIN`, `INDEX_NAME` and `INDEX_TOKEN` and start with `--profile index`. It stays a separate service with a separate file and knows nothing about the accounts.

## Who may join

| | |
| --- | --- |
| **Niemand** (`closed`) | Default. You, and people with a personal link |
| **Mit Einladung** (`invite`) | Whoever has a link you made. It names a role, counts its uses and ends after 14 days |
| **Alle** (`open`) | Everybody with a confirmed e-mail address. Needs a mailbox and an operator with contact |

If a requirement is missing, the door is less open than asked for, and the page says why.

## Signing in

There are no passwords. A passkey (fingerprint, face or screen lock) or a link by mail that works once within 15 minutes. Every device is listed under *Konto* and can be signed out there. Passkeys need HTTPS and a domain, and they belong to that domain: choose one you will keep.

## Roles

| Role | May |
| --- | --- |
| **Mitglied** | Have a wall, follow, answer, suggest venues |
| **Kurator*in** | Also add venues, change their looks, decide about suggestions |
| **Admin** | Also members, network, agents. Whoever has the token is always admin |

## What it costs the server

Reading feeds and event data is cheap, and every venue is read once for all members. Only a language model is expensive. Do not run one on a small server: leave the language model off and let instances at home [lend you theirs](agents.md#lend-your-model-or-borrow-one). For that, both need the same index.

## Moving

*Konto → Alles herunterladen* gives a file with settings, follows and answers. Another instance takes it under *Einräumen* and lists the venues it does not know. The way home is the same as the way here.

## Your duties

You keep data about people now. */ueber* shows your imprint, your rules and a text about privacy that follows from what the program does and how it is set up. It is a draft, not legal advice: read it, and add what is special on your side, such as the hosting company and your backups. Members can download and delete everything themselves.

Our Caddyfile writes no access log. Keep backups short: a deleted account lives on in old ones. That includes the last three copies the program makes itself [before an update](deployment.md#copies-before-an-update), in `backups/` beside the database. They can be deleted at any time.

```sh
docker compose stop happenings
docker run --rm -v community_instance:/data -v "$PWD":/backup alpine cp /data/happenings.db /backup/
docker compose start happenings
```
