#!/bin/sh
# Keeps copies of the database on another disk or on another machine.
#
#   keep-backup.sh - <folder with the compose file> <folder on the other disk> [how many to keep]
#   keep-backup.sh <SSH name> <folder with the compose file there> <folder here> [how many to keep]
#
# See docs/deployment.md.
set -eu
[ $# -ge 3 ] || { sed -n 2,7p "$0" >&2; exit 2; }
host=$1 there=$2 here=$3 keep=${4:-14}
case $keep in ''|*[!0-9]*|0) echo "how many to keep: a number from 1" >&2; exit 2;; esac

umask 077
if [ "$host" = - ]; then
  # Without the disk its folder is an empty one beside the database, and copies there help nobody.
  # So it has to exist, and on another disk.
  disk() { df -P "$1" | awk 'NR == 2 { print $1 }'; }
  [ -d "$here" ] || { echo "$here is not there: is the disk connected?" >&2; exit 1; }
  for own in / "$there"; do
    [ "$(disk "$here")" != "$(disk "$own")" ] ||
      { echo "$here is on the same disk as $own: is the other one connected?" >&2; exit 1; }
  done
else
  mkdir -p "$here"
fi
part="$here/.arriving"
trap 'rm -f "$part"' EXIT
trap 'exit 1' HUP INT TERM

# The folder is quoted for the shell on the other side.
quoted=$(printf %s "$there" | sed "s/'/'\\\\''/g")
copy="cd '$quoted' && docker compose exec -T happenings happenings backup"
if [ "$host" = - ]; then sh -c "$copy"; else
  ssh -o BatchMode=yes -o ConnectTimeout=20 "$host" "$copy"
fi > "$part"

# An old version answers with something else, and a line may break.
[ "$(head -c 15 "$part")" = "SQLite format 3" ] || { echo "what arrived is no database" >&2; exit 1; }
if command -v sqlite3 >/dev/null; then
  state=$(sqlite3 "$part" 'PRAGMA quick_check(1)')
  [ "$state" = ok ] || { echo "the copy is damaged: $state" >&2; exit 1; }
fi

mv "$part" "$here/happenings-$(date -u +%Y%m%dT%H%M%SZ).db"
# The names sort by time. Only our own are deleted, and only after a new one arrived.
ls "$here" | grep -E '^happenings-[0-9]{8}T[0-9]{6}Z\.db$' | sort -r | tail -n "+$((keep + 1))" |
  while read -r old; do rm -f "$here/$old"; done
