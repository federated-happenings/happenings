# Running an instance

Everything is in one container and one SQLite file. It needs about 10 MB of memory and a few of disk.

## Start

```sh
cp .env.example .env
openssl rand -hex 24          # paste as HAPPENINGS_ADMIN_TOKEN
docker compose up -d --build  # the first build takes a few minutes
docker compose logs -f
```

Open the address, sign in with the token, answer three questions. Then add venues under *Orte*. All settings are explained in [.env.example](../.env.example).

## Which venues work

Phase 1 reads, in this order: iCal feeds (also ones it finds on the page), schema.org event data on the page, and the same on up to twelve event pages behind it. Everything else needs a language model or an agent: [agents.md](agents.md).

```sh
docker compose exec happenings happenings venue test https://example.org/programm
```

Venues can also be described in files, see [config/venues](../config/venues/open-ground.toml.example). They are read at every start.

## Give it to test people

1. Set `HAPPENINGS_ADMIN_TOKEN` and `HAPPENINGS_PUBLIC_URL`, restart.
2. *Einstellungen → Mitglieder*, *Ohne Konto*: add a name, copy the link, send it privately.
3. The person opens it and has their own wall, answers and calendar feed.

`HAPPENINGS_DEMO=true` fills the wall with invented events if you want to test the interface rather than the venues. Switching it off later keeps what is there; remove the sample venues under *Orte* or start with a fresh volume.

With accounts, invitations and roles: [community.md](community.md).

## Try the network

An index and two instances with different sample venues on one machine:

```sh
docker compose -f docker-compose.network.yml up -d --build
```

<http://localhost:4278> is Tal, <http://localhost:4279> is Berg, <http://localhost:4280> is the index. Tal and Berg cannot reach each other, only the index. Give them a minute, then:

1. In Berg open *Einstellungen → Netzwerk*. *Auch in deiner Gegend* lists Tal. Press *Folgen*.
2. *Orte* in Berg now lists Hof 12, which only Tal reads. Its page says *Aus dem Netzwerk*.
3. An event of the Kellerclub shows two sources: both read it, it hangs once.
4. Switch off sharing in Tal, save, and press *Abgleichen* in Berg: everything that only came from Tal is gone.

With real people you need an index that everybody can reach: [index-node.md](index-node.md). Your own instance needs no open port for it. Without an index, instances can follow each other directly if one can reach the other's address.

## Reachable from outside

Put a reverse proxy with HTTPS in front and set `HAPPENINGS_PUBLIC_URL=https://…`; the cookie is then sent over HTTPS only. With Caddy that is:

```text
happenings.example.org {
    reverse_proxy localhost:4277
}
```

Use a long `HAPPENINGS_ADMIN_TOKEN` as made above, and set up a passkey under *Einstellungen → Konto*. Too many wrong tokens from one address make it wait 15 minutes ([ADR 0059](adr/0059-the-door-counts-wrong-keys.md)). For that the proxy has to name the caller in `X-Forwarded-For`; Caddy and Tailscale do so by themselves.

## As an app

*Einstellungen → Darstellung → Als App* says how to install Happenings on the device at hand: home screen on iPhone and Android, dock on the Mac, start menu and taskbar on Windows. It needs HTTPS (or localhost); on a plain address in the home network the browser only makes a bookmark. A reverse proxy as above does it, or a private network such as Tailscale with its own certificates.

The installed app opens signed in, keeps what you last saw for times without a network, and offers shortcuts to weekend, discover and your dates. On Android and Windows you can share a website with the app to add or suggest it as a venue.

Shared events link to the index, not to your instance, see [index-node.md](index-node.md). Without an index the link is the venue's website, and the poster can always be shared as a picture.

## Calendar

- **Subscribe:** every person has a feed address under *Dabei*. Works with any calendar, needs no mail. Google refreshes such feeds only a few times a day.
- **Invitations:** give the instance a mailbox of its own (`HAPPENINGS_SMTP_URL`, `HAPPENINGS_IMAP_URL`). A yes then arrives as an invitation, changes and cancellations follow, and answers given in the calendar come back.

## Backup, update, remove

```sh
docker compose exec -T happenings happenings backup > happenings.db   # a copy, without stopping

git pull && docker compose up -d --build   # migrations run by themselves
docker compose down -v                     # removes everything, including the database
```

### Copies before an update

When a new version has to change the database, it first writes a copy to `backups/` in the data volume, for example `happenings-20261227T145239Z-schema-26.db`. That also covers updates that come by themselves at night. Without a copy nothing is changed: if there is no space for one, the program stops and its log says why.

Starts that change nothing make no copy. The last three stay, older ones are deleted once an update went well. They hold everything the database holds, and have the same file permissions. They are on the same disk, so they help against a bad update, not against a broken disk: keep [copies elsewhere](#copies-on-another-disk), too.

**Going back** loses everything since the copy, and needs the version from before the update, because the new one would update the copy again. With the release image:

```sh
docker compose -f docker-compose.release.yml stop
docker run --rm -v happenings_data:/data alpine ls -l /data/backups                # choose one
docker run --rm -v happenings_data:/data alpine sh -ec '
  cp /data/happenings.db /data/backups/before-going-back.db
  if [ -e /data/happenings.db-wal ]; then cp /data/happenings.db-wal /data/backups/before-going-back.db-wal; fi
  cp /data/backups/happenings-20261227T145239Z-schema-26.db /data/happenings.db
  rm -f /data/happenings.db-wal /data/happenings.db-shm
  chown 65532:65532 /data/happenings.db'
HAPPENINGS_VERSION=0.12.0 docker compose -f docker-compose.release.yml up -d
```

The program runs as user 65532 and cannot write to a database that belongs to root, so do not leave out the `chown`. The two files that are removed belong to the database that is replaced and would damage the older one. Keep `HAPPENINGS_VERSION` in `.env` until a fixed version is out, or the next update brings the same one again. `before-going-back.db` is never deleted by the program; remove it when all is well.

### Copies on another disk

Settings > *Sicherung* makes a whole, checked copy of the running database once a day and keeps the last 7, 14 or 30. It needs a second disk, for example a USB disk, and somebody who connects it once:

```sh
lsblk -f                                         # find its UUID and file system. This formats nothing.
sudo mkdir -p /mnt/backup
echo 'UUID=<uuid> /mnt/backup ext4 nofail,noatime 0 2' | sudo tee -a /etc/fstab
sudo systemctl daemon-reload && sudo mount /mnt/backup
sudo install -d -o 65532 -g 65532 -m 700 /mnt/backup/happenings
```

`nofail` lets the server start without the disk. A disk with exFAT, NTFS or FAT knows no owners: mount it with `uid=65532,umask=077` instead and make the folder with `mkdir`.

Then add [docker-compose.backup.yml](../docker-compose.backup.yml), which hands the folder to the container, and switch it on in the app:

```sh
# in .env, so that it holds for every command:
COMPOSE_FILE=docker-compose.release.yml:docker-compose.backup.yml
HAPPENINGS_BACKUP=/mnt/backup/happenings

docker compose up -d
```

Switching on makes the first copy at once, or says why it cannot. It refuses a folder on the disk of the database. If the disk is missing later, nothing is written, the page says so, and after two days admins see it on their wall. Connect the disk, mount it and restart the container.

### Encrypted copies elsewhere

A disk beside the server does not help after a fire or a theft. Settings > *Sicherung* also sends copies out of the house, encrypted with [age](https://age-encryption.org). Make a key there first and keep it in a password manager: it is shown once, and without it the copies are worthless. Then there are three ways:

- **Cloud**: a folder with WebDAV, for example in Nextcloud. Once a day, the last 14 stay. Use an app password. The address needs https and must be public, or set `HAPPENINGS_ALLOW_PRIVATE_ADDRESSES=true` for one at home.
- **Link**: another computer fetches a fresh copy with `curl -fOJ <link>`, for example every night from cron. It has to delete old ones itself. A new link ends the old one.
- **Download**: a copy of now.

To open one, put the key into a file and use the `age` tool (`brew install age`, `apt install age`):

```sh
age -d -i key.txt -o happenings.db happenings-20270101T030000123Z.db.age
```

Going back to it works as above.

### Copies over SSH

`happenings backup` writes such a copy to its output, so it goes wherever a pipe goes. [scripts/fetch-backup.sh](../scripts/fetch-backup.sh) runs on the other machine, fetches it over SSH, checks what arrived and keeps the last 14: `scripts/fetch-backup.sh home-server happenings-docker ~/happenings-backup`.

Copies hold everything: mail addresses, answers, keys of services. Deleted accounts live on in old ones. These are not encrypted: keep them on an encrypted disk. Going back to one works as above, with the file from there.

### Without building: the release image

Every release (a tag like `v0.18.0`) publishes an image for amd64 and arm64 to `ghcr.io/federated-happenings/happenings`. [docker-compose.release.yml](../docker-compose.release.yml) runs it, so the machine never compiles anything:

```sh
docker compose -f docker-compose.release.yml up -d                       # newest release
HAPPENINGS_VERSION=0.18.0 docker compose -f docker-compose.release.yml up -d   # a fixed one
docker compose -f docker-compose.release.yml pull && docker compose -f docker-compose.release.yml up -d   # update
```

It uses the same `data` volume as the build variant, so switching keeps the database. Maintainers: raise `version` in `Cargo.toml`, merge, then publish a release with the new tag `v0.18.0` on GitHub, or `git tag v0.18.0 && git push origin v0.18.0`. The workflow refuses a tag that does not match the crate version.
