#!/usr/bin/env bash
# Usage: app-size.sh <file.app.tar.gz>
#
# Fails when the packed Mac app is bigger than the limit below. The archive is
# what the updater downloads, so its size is what a person waits for.
#
# The limit stands here and nowhere else.
#
# Exit 0 when the archive fits, 1 with an ::error:: line when it does not or
# is no archive, 2 on a usage error.
set -euo pipefail

# Bytes: 25362114, measured on 2026-12-31, plus 10 %.
LIMIT=27900000

[ "$#" -eq 1 ] || { echo "usage: $(basename "$0") <file.app.tar.gz>" >&2; exit 2; }
file="$1"

if [ ! -f "$file" ]; then
  echo "::error::$file does not exist"
  exit 1
fi
if ! parts="$(tar -tvzf "$file" 2>/dev/null)" || [ -z "$parts" ]; then
  echo "::error::$file is not an archive of an app"
  exit 1
fi

# In MB with one digit, as Finder counts: 1 MB is 1000000 bytes.
mb() { awk -v bytes="$1" 'BEGIN { printf "%.1f MB", bytes / 1000000 }'; }

size="$(wc -c <"$file" | tr -d '[:space:]')"
echo "packed app: $size bytes ($(mb "$size")), limit: $LIMIT bytes ($(mb "$LIMIT"))"
if [ "$size" -gt "$LIMIT" ]; then
  echo "::error::the packed app has $(mb "$size"), that is $(mb $((size - LIMIT))) over the limit of $(mb "$LIMIT")"
  echo "The files in it, not packed:"
  echo "$parts"
  echo "Look for a new crate, a new feature of a crate or a changed release profile."
  echo "If the app has to be this big, raise LIMIT in scripts/ci/app-size.sh to the new size plus 10 %."
  exit 1
fi
