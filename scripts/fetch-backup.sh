#!/bin/sh
# Fetches a copy of the database from the machine Happenings runs on, over SSH.
#
#   fetch-backup.sh <SSH name> <folder with the compose file there> <target folder here> [how many to keep]
#
# See docs/deployment.md.
set -eu
[ $# -ge 3 ] || { sed -n 2,6p "$0" >&2; exit 2; }
host=$1 there=$2 here=$3 keep=${4:-14}
case $keep in ''|*[!0-9]*|0) echo "how many to keep: a number from 1" >&2; exit 2;; esac

umask 077
mkdir -p "$here"
part="$here/.arriving"
trap 'rm -f "$part"' EXIT
trap 'exit 1' HUP INT TERM

# The folder is quoted for the shell on the other side.
quoted=$(printf %s "$there" | sed "s/'/'\\\\''/g")
ssh -o BatchMode=yes -o ConnectTimeout=20 "$host" \
  "cd '$quoted' && docker compose exec -T happenings happenings backup" > "$part"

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
