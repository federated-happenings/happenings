# 58. The app copies the database to another disk and out of the house

- Status: accepted
- Date: 2026-12-29

## Context

Copies made before an update lie beside the database. When the disk breaks, both are gone. A script and a line for cron would do, but then nobody sees that it stopped working months ago.

## Decision

**Whoever installs the program names the folder, the app does the rest.** `HAPPENINGS_BACKUP_DIR` says where the other disk is. On or off and how many copies stay (7, 14, 30) is a setting for admins. The app never asks for a path: nobody who takes over an account may choose where on the server something is written.

**Once a day from 3:00, or as soon as the program runs again.** A copy is whole and checked before an old one goes.

**It has to be another disk.** Switching on compares the disks, makes a first copy and leaves a mark in the folder. Without the mark the disk is not there, and nothing is written into the empty folder beside the database.

**Failing is loud.** The page says why, and after two days without a copy admins see it on their wall.

**What leaves the house is encrypted, for a key only the admin has.** The app makes an [age](https://age-encryption.org) key, shows the secret half once and keeps the public one. So a cloud, a link that got around or a copy of the settings opens nothing. The standard tool decrypts, nobody needs Happenings for it. A password would have to be kept on the server, because it copies at night. There is no way out for a lost key, and the page says so. The copy on the disk stays plain, so that going back is easy.

**Setting up a way out takes a fresh sign-in.** A new key, a cloud and a link need a session that began at most ten minutes ago, and so does what would get around it: an admin adding another way to sign in or making somebody an admin. An installed app counts from when its browser signed in. A new key ends the link, and the page says when the key was made. Without `HAPPENINGS_ADMIN_TOKEN` everybody is the owner and nothing is asked.

**Three ways out, on the same page:**

- *A cloud with WebDAV*, once a day, the last 14 stay. WebDAV because Nextcloud and many storage boxes speak it, so there is no module per vendor. Only files we put there ourselves are deleted. It needs https and a public address, unless the installer allowed private ones. Redirects are not followed, because the password would go along.
- *A link* for another computer, which fetches a fresh copy whenever it likes. This is the safer direction: whoever breaks into the server cannot delete what lies there. We keep only a digest of the link.
- *A download* for admins.

## Consequences

- An admin can take the whole database along, by making a new key and downloading a copy. A device left signed in is not enough, but whoever can sign in as an admin can do so too, including addresses and keys that no page shows. Before this, that took access to the server.
- The password for the cloud lies in the database. An app password that can be revoked is better than the one of the account.
- For a moment an encrypted copy needs room beside the database, about twice its size.
- `happenings backup` and `scripts/fetch-backup.sh` stay for whoever prefers SSH.
- Deleted accounts live on in copies until these are gone.
- The index node has no such copies.
