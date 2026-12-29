# 58. The app copies the database to another disk

- Status: accepted
- Date: 2026-12-29

## Context

Copies made before an update lie beside the database. When the disk breaks, both are gone. A script and a line for cron would do, but then nobody sees that it stopped working months ago.

## Decision

**Whoever installs the program names the folder, the app does the rest.** `HAPPENINGS_BACKUP_DIR` says where the other disk is. On or off and how many copies stay (7, 14, 30) is a setting for admins. The app never asks for a path: nobody who takes over an account may choose where on the server something is written.

**Once a day from 3:00, or as soon as the program runs again.** A copy is whole and checked before an old one goes.

**It has to be another disk.** Switching on compares the disks, makes a first copy and leaves a mark in the folder. Without the mark the disk is not there, and nothing is written into the empty folder beside the database.

**Failing is loud.** The page says why, and after two days without a copy admins see it on their wall.

**A copy cannot be downloaded in the app.** It holds everything, also keys that no page shows again. Who wants one elsewhere uses `happenings backup` on the server.

## Consequences

- The disk beside the server does not help after a fire or a theft. `docs/deployment.md` says how another machine fetches copies.
- Deleted accounts live on in copies until these are gone.
- The index node has no such copies.
