#!/usr/bin/env bash
# Runs the packed Mac app for real, on a clean Mac of GitHub (.github/workflows/app-try.yml).
#
# usage:
#   app-try.sh machine <out>
#       what this Mac allows a script: rights, screen, Keychain, launchd
#
# It starts Notedown with the real folders and the real Keychain of the user, so it runs only on a
# hosted runner of GitHub, and only when there is nothing of Notedown yet.
set -euo pipefail

die() {
  echo "error: $*" >&2
  exit 1
}

[ $# -eq 2 ] || die "usage: app-try.sh machine <out>"
[ "$(uname -s)" = Darwin ] || die "this needs a Mac"
[ "${GITHUB_ACTIONS:-}" = true ] && [ "${RUNNER_ENVIRONMENT:-}" = github-hosted ] ||
  die "this runs only on a hosted runner of GitHub: it uses the real folders of the user"
support="$HOME/Library/Application Support/io.github.jordiboehme.notedown"
[ ! -e "$support" ] || die "Notedown was here already"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
mkdir -p "$2"
out="$(cd "$2" && pwd)"
ui="$out/app-try-ui"
swiftc -O -swift-version 5 -o "$ui" "$here/app-try-ui.swift"

machine() {
  sw_vers
  sysctl -n hw.model hw.memsize hw.ncpu
  csrutil status || true
  spctl --status || true
  id -un
  launchctl managername
  "$ui" rights || true
  echo "--- rights that are given (kind, program, answer)"
  local file
  for file in "/Library/Application Support/com.apple.TCC/TCC.db" "$HOME/Library/Application Support/com.apple.TCC/TCC.db"; do
    sudo sqlite3 "$file" 'select service, client, auth_value from access' || true
  done
  echo "--- Keychain"
  security default-keychain || true
  security show-keychain-info || true
  echo "--- a picture"
  screencapture -x "$out/screen.png" || true
  sips -g pixelWidth -g pixelHeight "$out/screen.png" || true
  echo "--- the Finder"
  "$ui" windows "$(pgrep -x Finder)" || true
  "$ui" tree "$(pgrep -x Finder)" | head -20 || true
  osascript -e 'tell application "System Events" to get name of every process whose background only is false' || true
  find /Applications -maxdepth 1 -name "*.app" | wc -l
}

machine 2>&1 | tee "$out/machine.txt"
