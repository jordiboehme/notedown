#!/usr/bin/env bash
# Test of scripts/ci/released-app-workspace.sh with the real manifests of
# app/src-tauri in a temporary folder, so a pull request that adds a crate
# there sees a problem before the release does.
#
# Usage: scripts/ci/test-released-app-workspace.sh   (needs perl)
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
app="$(cd "$here/../../app/src-tauri" && pwd)"
script="$here/released-app-workspace.sh"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

fails=0
pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; fails=$((fails + 1)); }

# The members the script leaves, as it writes them.
left="[$(sed -nE 's/^released=\((.*)\)$/\1/p' "$script" | sed -E 's/[^ ]+/"&"/g; s/ /, /g')]"
[ "$left" != '[]' ] || { echo "FAIL no released=(...) in $script" >&2; exit 1; }

# A copy of the manifests in $tmp/<name>, with one more crate, not-released.
# No real crate has that name, so its manifest replaces none.
fixture() {
  local root="$tmp/$1" manifest dir
  mkdir -p "$root/not-released"
  cp "$app/Cargo.toml" "$app/Cargo.lock" "$root/"
  for manifest in "$app"/*/Cargo.toml; do
    dir="$(basename "$(dirname "$manifest")")"
    mkdir -p "$root/$dir"
    cp "$manifest" "$root/$dir/"
  done
  printf '[package]\nname = "not-released"\n' >"$root/not-released/Cargo.toml"
  echo "$root"
}

members() {
  perl -0ne 'print $1 if /^members\s*=\s*(\[[^\]]*\])/m' "$1/Cargo.toml"
}

# Sets the members of a fixture.
set_members() {
  NEW="$2" perl -0pi -e 's/^members\s*=\s*\[[^\]]*\]/members = $ENV{NEW}/m' "$1/Cargo.toml"
}

run() {
  rc=0
  out="$(bash "$script" "$@" 2>&1)" || rc=$?
}

expect_cut() {
  if [ "$rc" = 0 ] && [ "$(members "$2")" = "$left" ]; then
    pass "$1"
  else
    fail "$1: exit $rc, members $(members "$2"); output: $out"
  fi
}

expect_fail() {
  if [ "$rc" = 1 ] && grep -F "$2" <<<"$out" >/dev/null; then
    pass "$1"
  else
    fail "$1: exit $rc, want 1 with '$2'; output: $out"
  fi
}

root="$(fixture real)"
run cut "$root"
expect_cut "the workspace as it is" "$root"
if diff <(sed '/^members/d' "$app/Cargo.toml") <(sed '/^members/d' "$root/Cargo.toml") >/dev/null; then
  pass "nothing but the members changed"
else
  fail "more than the members changed"
fi

root="$(fixture three)"
set_members "$root" '["core", "model", "gui", "not-released"]'
run cut "$root"
expect_cut "one more crate" "$root"

root="$(fixture lines)"
set_members "$root" $'[\n    "not-released",\n    "core", # everything but the windows\n    "model",\n    "gui",\n]'
run cut "$root"
expect_cut "a list over some lines" "$root"

root="$(fixture alone)"
set_members "$root" "$left"
run cut "$root"
expect_cut "only what is released" "$root"

root="$(fixture none)"
perl -pi -e 's/^members/others/' "$root/Cargo.toml"
run cut "$root"
expect_fail "no members" "no list of workspace members"

root="$(fixture app-uses-it)"
perl -pi -e 's/^(\[dependencies\])$/$1\nnot-released = { path = "not-released" }/' "$root/Cargo.toml"
run cut "$root"
expect_fail "the app uses a crate that is taken out" "uses not-released"

root="$(fixture core-uses-it)"
perl -pi -e 's/^(\[dependencies\])$/$1\nnot-released = { version = "1", path = "..\/not-released" }/' "$root/core/Cargo.toml"
run cut "$root"
expect_fail "the core uses a crate that is taken out" "uses not-released"

root="$(fixture lock)"
run check "$root" "$app/Cargo.lock"
if [ "$rc" = 0 ]; then pass "the same lock file"; else fail "the same lock file: $out"; fi

perl -0pi -e 's/\[\[package\]\]\nname = "notedown-gui"\n.*?\n\n//s' "$root/Cargo.lock"
if cmp -s "$app/Cargo.lock" "$root/Cargo.lock"; then fail "no crate was removed for the test"; fi
run check "$root" "$app/Cargo.lock"
if [ "$rc" = 0 ]; then pass "a crate less"; else fail "a crate less: $out"; fi

perl -0pi -e 's/(\nname = "serde"\nversion = )"[^"]*"/$1"99.0.0"/' "$root/Cargo.lock"
run check "$root" "$app/Cargo.lock"
expect_fail "another version" '"serde" "99.0.0"'

: >"$root/Cargo.lock"
run check "$root" "$app/Cargo.lock"
expect_fail "an empty lock file" "lists no crate"

if [ "$fails" -gt 0 ]; then
  echo "$fails test(s) failed" >&2
  exit 1
fi
echo "released-app-workspace: all tests passed"
