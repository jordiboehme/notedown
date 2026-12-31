#!/usr/bin/env bash
# Fixture test of scripts/ci/app-size.sh: archives just below and above the
# limit that the script names.
#
# Usage: scripts/ci/test-app-size.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fails=0
pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; fails=$((fails + 1)); }

# expect <name> <exit> <text> [argument]...
expect() {
  local name="$1" want="$2" text="$3" rc=0 out
  shift 3
  out="$(bash "$here/app-size.sh" "$@" 2>&1)" || rc=$?
  if [ "$rc" != "$want" ]; then
    fail "$name: exit $rc, want $want; output: $out"
  elif ! grep -qF -- "$text" <<<"$out"; then
    fail "$name: the output does not say '$text'; output: $out"
  else
    pass "$name"
  fi
}

limits="$(grep -E '^LIMIT=' "$here/app-size.sh" || true)"
limit="${limits#LIMIT=}"
if [[ "$limit" =~ ^[1-9][0-9]*$ ]]; then
  pass "the limit is one number"
else
  echo "FAIL the script must name one limit in bytes, not '$limits'" >&2
  exit 1
fi

# An archive with a program of random bytes, which do not get smaller. gzip
# takes more bytes after its end, so both archives are filled up to the byte.
mkdir -p "$tmp/Notedown.app/Contents/MacOS"
head -c "$((limit - 100000))" /dev/urandom >"$tmp/Notedown.app/Contents/MacOS/notedown-app"
tar -C "$tmp" -czf "$tmp/fits.app.tar.gz" Notedown.app
size="$(wc -c <"$tmp/fits.app.tar.gz" | tr -d '[:space:]')"
head -c "$((limit - size))" /dev/zero >>"$tmp/fits.app.tar.gz"
cp "$tmp/fits.app.tar.gz" "$tmp/big.app.tar.gz"
printf '\0' >>"$tmp/big.app.tar.gz"

expect "an archive as big as the limit passes" 0 "packed app: $limit bytes" "$tmp/fits.app.tar.gz"
expect "one byte more fails" 1 "over the limit" "$tmp/big.app.tar.gz"
expect "the failure names the files in it" 1 "Contents/MacOS/notedown-app" "$tmp/big.app.tar.gz"
expect "the failure says what to do" 1 "raise LIMIT in scripts/ci/app-size.sh" "$tmp/big.app.tar.gz"

expect "a missing file fails" 1 "does not exist" "$tmp/missing.app.tar.gz"
: >"$tmp/empty.app.tar.gz"
expect "an empty file fails" 1 "is not an archive of an app" "$tmp/empty.app.tar.gz"
echo "Not Found" >"$tmp/text.app.tar.gz"
expect "a text file fails" 1 "is not an archive of an app" "$tmp/text.app.tar.gz"
expect "no file is a mistake" 2 "usage:"
expect "two files are a mistake" 2 "usage:" "$tmp/fits.app.tar.gz" "$tmp/big.app.tar.gz"

if [ "$fails" -gt 0 ]; then
  echo "$fails check(s) failed" >&2
  exit 1
fi
echo "all app-size checks passed"
