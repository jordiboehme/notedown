#!/usr/bin/env bash
# Test of scripts/macos-app.sh with two small programs that it compiles
# itself. Nothing in the app is started. The signatures are ad hoc: where the
# script would use a real identity, a stub `codesign` on PATH notes the
# arguments and signs ad hoc. Failures come from stubs too, and a stub
# `sleep` skips the waits between the tries.
#
# fixtures/app-0.3.1-Info.plist is the Info.plist of the released 0.3.1. The
# new app is an update of it, so only the version may differ.
#
# Usage: scripts/ci/test-macos-app.sh   (needs a Mac with the command line tools)
#
# The lines that break a copy of the app are single-quoted on purpose.
# shellcheck disable=SC2016
set -euo pipefail

if [ "$(uname -s)" != Darwin ]; then
  echo "test-macos-app.sh needs a Mac" >&2
  exit 1
fi

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"
script="$root/scripts/macos-app.sh"
version="$(bash "$here/workspace-version.sh")"
# The space in the name is on purpose: every path of the script gets one.
tmp="$(cd "$(mktemp -d)" && pwd -P)/notedown bundle"
mkdir "$tmp"

stop() {
  hdiutil detach -quiet -force "$tmp/volume" 2>/dev/null || true
  rm -rf "$(dirname "$tmp")"
}
trap stop EXIT
unset CODESIGN_IDENTITY CODESIGN_KEYCHAIN

fails=0
pass() { echo "ok   $1"; }
fail() { echo "FAIL $1" >&2; fails=$((fails + 1)); }

# is <name> <got> <want>
is() {
  if [ "$2" = "$3" ]; then
    pass "$1"
  else
    fail "$1"
    diff <(printf '%s\n' "$3") <(printf '%s\n' "$2") >&2 || true
  fi
}

# has <name> <text> <part>
has() {
  if grep -qF -- "$3" <<<"$2"; then pass "$1"; else fail "$1: '$3' is not in: $2"; fi
}

# lacks <name> <text> <part>
lacks() {
  if grep -qF -- "$3" <<<"$2"; then fail "$1: '$3' is in: $2"; else pass "$1"; fi
}

# expect <name> <exit> <text in the output> <command>...
expect() {
  local name="$1" want="$2" text="$3" rc=0
  shift 3
  out="$("$@" 2>&1)" || rc=$?
  if [ "$rc" != "$want" ]; then
    fail "$name: exit $rc, want $want: $out"
  elif ! grep -qF -- "$text" <<<"$out"; then
    fail "$name: the output lacks '$text': $out"
  else
    pass "$name"
  fi
}

run() { bash "$script" "$@"; }

# ---------------------------------------------------------------- programs

program() {
  # program <file> <arch> <minimum macOS> <text>
  printf '#include <stdio.h>\nint main(void) { puts("%s"); return 0; }\n' "$4" |
    cc -arch "$2" -mmacosx-version-min="$3" -x c -o "$1" -
}
mkdir "$tmp/in" "$tmp/old" "$tmp/bin"
gui="$tmp/in/notedown-gui"
cli="$tmp/in/notedown"
notices="$tmp/in/notices.txt"
program "$gui" arm64 13.0 "the window"
program "$cli" arm64 13.0 "the program"
program "$tmp/in/gui-14" arm64 14.0 "needs too much"
program "$tmp/in/gui-intel" x86_64 13.0 "for Intel"
lipo -create "$gui" "$tmp/in/gui-intel" -output "$tmp/in/gui-both"
mkdir "$tmp/in/cli-14" "$tmp/in/cli-intel"
cp "$tmp/in/gui-14" "$tmp/in/cli-14/notedown"
cp "$tmp/in/gui-intel" "$tmp/in/cli-intel/notedown"
printf 'Third-party notices of the test\n' >"$notices"
: >"$tmp/in/empty.txt"
printf ' \n\n' >"$tmp/in/blank.txt"
# What a download or an editor leaves on a file must not reach the app.
xattr -w com.example.left-over yes "$gui"
xattr -w com.example.left-over yes "$notices"
chmod 600 "$notices"

# ------------------------------------------------------------------- stubs

# With $STUB_DIR/sign-fails holding N, the first N signatures fail. With
# $STUB_DIR/hang the signature waits, for the test that stops the script.
# STUB_SEEN changes what a look at the signature shows.
cat >"$tmp/bin/codesign" <<'STUB'
#!/bin/bash
for last in "$@"; do :; done
case " $* " in
  *" --sign "*)
    printf '%s\n' "$*" >>"$STUB_DIR/signed"
    if [ -e "$STUB_DIR/hang" ]; then : >"$STUB_DIR/hangs"; /bin/sleep 1; fi
    if [ "$(wc -l <"$STUB_DIR/signed")" -le "$(cat "$STUB_DIR/sign-fails" 2>/dev/null || echo 0)" ]; then
      echo "A timestamp was expected but was not found." >&2
      exit 1
    fi
    case "$last" in *.dmg) exit 0 ;; esac
    args=(--force --sign - --timestamp=none)
    prev=""
    for arg in "$@"; do
      case "$prev" in --options | --identifier) args+=("$prev" "$arg") ;; esac
      prev="$arg"
    done
    exec /usr/bin/codesign "${args[@]}" "$last"
    ;;
  *" --display "*)
    [ -n "${STUB_SEEN:-}" ] || exec /usr/bin/codesign "$@"
    team=TEAM1
    if [ "$STUB_SEEN" = two-teams ]; then case "$last" in */notedown) team=TEAM2 ;; esac; fi
    authority="Authority=Developer ID Application: Stub (TEAM1)"
    if [ "$STUB_SEEN" = development ]; then authority="Authority=Apple Development: Stub"; fi
    stamp="Timestamp=today"
    if [ "$STUB_SEEN" = no-timestamp ]; then stamp="Signed Time=today"; fi
    /usr/bin/codesign "$@" 2>&1 | awk -v team="$team" -v authority="$authority" -v stamp="$stamp" '
      /^Signature=adhoc/ { print authority; print stamp; next }
      /^TeamIdentifier=/ { print "TeamIdentifier=" team; next }
      { print }' >&2
    ;;
  *)
    case "$last" in *.dmg) exit 0 ;; esac
    exec /usr/bin/codesign "$@"
    ;;
esac
STUB
cat >"$tmp/bin/sleep" <<'STUB'
#!/bin/bash
echo "$1" >>"$STUB_DIR/waits"
STUB
# hdiutil without a disk image: the verbs in $STUB_DIR/hdiutil-fails fail,
# with ":once" only the first time.
cat >"$tmp/bin/hdiutil" <<'STUB'
#!/bin/bash
echo "$1" >>"$STUB_DIR/hdiutil"
for last in "$@"; do :; done
case "$1" in create | convert) echo half >"$last" ;; esac
wants="$(cat "$STUB_DIR/hdiutil-fails" 2>/dev/null)"
if [ "$wants" = "$1" ] || { [ "$wants" = "$1:once" ] && [ "$(grep -cx "$1" "$STUB_DIR/hdiutil")" = 1 ]; }; then
  echo "hdiutil: $1 failed - Resource busy" >&2
  exit 1
fi
STUB
# tar that writes half a file and stops, when the test asks for it.
cat >"$tmp/bin/tar" <<'STUB'
#!/bin/bash
if [ -e "$STUB_DIR/tar-fails" ]; then
  prev=""
  for arg in "$@"; do
    case "$prev" in *f) echo half >"$arg"; break ;; esac
    prev="$arg"
  done
  echo "tar: No space left on device" >&2
  exit 1
fi
exec /usr/bin/tar "$@"
STUB
chmod +x "$tmp/bin/"*

# stubbed [NAME=value]... <arguments of the script>
fresh_stubs() {
  rm -rf "$tmp/stub"
  mkdir "$tmp/stub"
}
stubbed() {
  local set=()
  while [[ "$1" == *=* ]]; do set+=("$1"); shift; done
  env STUB_DIR="$tmp/stub" PATH="$tmp/bin:$PATH" ${set[@]+"${set[@]}"} bash "$script" "$@"
}

# ----------------------------------------------------------------- the app

out_dir="$tmp/out"
app="$out_dir/Notedown.app"
contents="$app/Contents"
expect "app makes the app" 0 "made $app" run app "$gui" "$cli" "$notices" "$out_dir"
if [ ! -d "$app" ]; then
  echo "there is no app, so nothing else can be checked" >&2
  exit 1
fi
is "the folder holds the app and nothing else" "$(ls -A "$out_dir")" Notedown.app
is "the files and rights of 0.3.1" \
  "$(cd "$app" && find . -exec stat -f '%Sp %N' {} + | LC_ALL=C sort -k 2)" \
  'drwxr-xr-x .
drwxr-xr-x ./Contents
-rw-r--r-- ./Contents/Info.plist
drwxr-xr-x ./Contents/MacOS
-rwxr-xr-x ./Contents/MacOS/notedown
-rwxr-xr-x ./Contents/MacOS/notedown-app
drwxr-xr-x ./Contents/Resources
-rw-r--r-- ./Contents/Resources/THIRD-PARTY-NOTICES.txt
-rw-r--r-- ./Contents/Resources/icon.icns
drwxr-xr-x ./Contents/_CodeSignature
-rw-r--r-- ./Contents/_CodeSignature/CodeResources'
cp "$here/fixtures/app-0.3.1-Info.plist" "$tmp/want.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$tmp/want.plist"
plutil -replace CFBundleVersion -string "$version" "$tmp/want.plist"
is "the Info.plist of 0.3.1 with this version" \
  "$(plutil -convert xml1 -o - "$contents/Info.plist")" "$(plutil -convert xml1 -o - "$tmp/want.plist")"
# As long as the old app is built too, a changed text goes into both files.
old_plist="$root/app/src-tauri/Info.plist"
if [ -f "$old_plist" ]; then
  for key in $(plutil -convert xml1 -o - "$old_plist" | sed -n 's|.*<key>\(.*\)</key>.*|\1|p'); do
    is "$key as in the old app" "$(plutil -extract "$key" raw "$contents/Info.plist")" \
      "$(plutil -extract "$key" raw "$old_plist")"
  done
fi
if cmp -s "$contents/Resources/icon.icns" "$root/app/src-tauri/icons/icon.icns"; then
  pass "the icon is our icon"
else
  fail "the icon is our icon"
fi
if cmp -s "$contents/Resources/THIRD-PARTY-NOTICES.txt" "$notices"; then
  pass "the notices are the given ones"
else
  fail "the notices are the given ones"
fi
is "notedown-app is the window" "$("$contents/MacOS/notedown-app")" "the window"
is "notedown is the program" "$("$contents/MacOS/notedown")" "the program"
lacks "no left-over attributes" "$(xattr -lr "$app")" com.example.left-over

expect "the signature is valid, deep and strict" 0 "valid on disk" \
  codesign --verify --deep --strict --verbose=2 "$app"
seen="$(codesign --display --verbose=4 "$app" 2>&1)" || true
has "the app is signed with its bundle id" "$seen" "Identifier=io.github.jordiboehme.notedown"
has "the app has the hardened runtime" "$seen" "(adhoc,runtime)"
seen="$(codesign --display --verbose=4 "$contents/MacOS/notedown" 2>&1)" || true
is "the inner program keeps its identifier of 0.3.1" "$(grep '^Identifier=' <<<"$seen")" "Identifier=notedown"
has "the inner program has the hardened runtime" "$seen" "(adhoc,runtime)"
is "no entitlements, as in 0.3.1" \
  "$(codesign --display --entitlements - "$app" 2>/dev/null)$(codesign --display --entitlements - "$contents/MacOS/notedown" 2>/dev/null)" ""
expect "a second run replaces the app" 0 "made $app" run app "$gui" "$cli" "$notices" "$out_dir"
is "the replaced app leaves nothing behind" "$(ls -A "$out_dir")" Notedown.app
expect "a strict umask changes no rights" 0 "made" \
  bash -c 'umask 077; exec bash "$@"' _ "$script" app "$gui" "$cli" "$notices" "$tmp/umask"

# ------------------------------------------------------- what app refuses

# refuses <name> <text> <gui> <cli> <notices>
refuses() {
  expect "app refuses $1" 1 "$2" run app "$3" "$4" "$5" "$tmp/refused"
  if [ -e "$tmp/refused" ]; then fail "app refuses $1: it left something"; rm -rf "$tmp/refused"; fi
}
refuses "missing notices" "there is no notices file" "$gui" "$cli" "$tmp/in/none.txt"
refuses "empty notices" "is empty" "$gui" "$cli" "$tmp/in/empty.txt"
refuses "blank notices" "is empty" "$gui" "$cli" "$tmp/in/blank.txt"
refuses "a missing program" "there is no program" "$tmp/in/none" "$cli" "$notices"
refuses "a program for Intel" "is built for x86_64, not for arm64 only" "$tmp/in/gui-intel" "$cli" "$notices"
refuses "a program for both" "is built for x86_64 arm64, not for arm64 only" "$tmp/in/gui-both" "$cli" "$notices"
refuses "an inner program for Intel" "is built for x86_64" "$gui" "$tmp/in/cli-intel/notedown" "$notices"
refuses "a program that needs macOS 14" "needs macOS 14.0, not 13.0" "$tmp/in/gui-14" "$cli" "$notices"
refuses "an inner program that needs macOS 14" "needs macOS 14.0" "$gui" "$tmp/in/cli-14/notedown" "$notices"
refuses "a text as a program" "is not a Mac program" "$notices" "$cli" "$notices"
refuses "the programs the wrong way round" "wrong way round" "$cli" "$gui" "$notices"
# Only with a home folder of the test: a script without this check would
# replace the Notedown of whoever runs the test in the real /Applications.
mkdir -p "$tmp/home/Applications"
expect "app does not touch an installed app" 1 "is where installed apps live" \
  env HOME="$tmp/home" bash "$script" app "$gui" "$cli" "$notices" "$tmp/home/Applications"
expect "no command" 2 "usage:" run
expect "an unknown command" 2 "usage:" run pakc
expect "too few arguments" 2 "usage:" run app "$gui" "$cli" "$notices"

# ------------------------------------------------------------------- check

expect "check accepts the app" 0 "is fine" run check "$app"
# broken <name> <text> <command that breaks the copy $copy>
copy="$tmp/broken/Notedown.app"
broken() {
  rm -rf "$tmp/broken"
  mkdir "$tmp/broken"
  cp -R "$app" "$copy"
  eval "$3" || fail "check finds $1: the copy could not be changed"
  expect "check finds $1" 1 "$2" run check "$copy"
}
resign='codesign --force --options runtime --sign - "$copy" 2>/dev/null'
inner='"$copy/Contents/MacOS/notedown"'
broken "a file too much" "has other files or rights" 'touch "$copy/Contents/Resources/index.html"'
broken "a missing program" "has other files or rights" "rm $inner"
broken "wrong rights" "has other files or rights" "chmod 700 $inner"
broken "another version" "Info.plist is not the one of" \
  "plutil -replace CFBundleShortVersionString -string 9.9.9 \"\$copy/Contents/Info.plist\"; $resign"
broken "a change after the signature" "signature of the app is not valid" \
  'echo more >>"$copy/Contents/Resources/THIRD-PARTY-NOTICES.txt"'
broken "empty notices" "is empty" ": >\"\$copy/Contents/Resources/THIRD-PARTY-NOTICES.txt\"; $resign"
broken "a program for macOS 14" "needs macOS 14.0" \
  "cp \"\$tmp/in/gui-14\" \"\$copy/Contents/MacOS/notedown-app\"; $resign"
broken "an app without the hardened runtime" "has no hardened runtime" \
  'codesign --force --sign - "$copy" 2>/dev/null'
broken "another identifier of the inner program" "is signed as io.github.jordiboehme.notedown.cli, not as notedown" \
  "codesign --force --options runtime --identifier io.github.jordiboehme.notedown.cli --sign - $inner 2>/dev/null; $resign"
printf '%s\n' '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>' \
  >"$tmp/in/debug.plist"
broken "entitlements" "has entitlements" \
  'codesign --force --options runtime --entitlements "$tmp/in/debug.plist" --sign - "$copy" 2>/dev/null'
expect "check wants the name Notedown.app" 1 "is not a Notedown.app" run check "$tmp/in"
# Apple's ticket is stapled into the app as one more file.
rm -rf "$tmp/broken"; mkdir "$tmp/broken"; cp -R "$app" "$copy"
echo ticket >"$copy/Contents/CodeResources"
chmod 644 "$copy/Contents/CodeResources"
expect "check accepts a stapled ticket" 0 "is fine" run check "$copy"

# -------------------------------------------------------------------- pack

archive="$tmp/pack/notedown-app-v$version-macos.app.tar.gz"
xattr -w com.example.left-over yes "$app"
expect "pack makes the archive" 0 "made $archive" run pack "$app" "$archive"
xattr -d com.example.left-over "$app" || true
is "the folder holds the archive and nothing else" "$(ls -A "$tmp/pack")" "$(basename "$archive")"
# Read with Python, because the tar of macOS hides the ._ files. The old
# updater drops the first part of each name and writes the files in this order.
is "the archive holds one Notedown.app, folders first, as 0.3.1" \
  "$(python3 -I - "$archive" <<'PY'
import sys, tarfile
seen = {""}
for m in tarfile.open(sys.argv[1]):
    parent = m.name.rpartition("/")[0]
    print(m.name, oct(m.mode), m.uid, m.gid, repr(m.uname), "dir" if m.isdir() else "file" if m.isreg() else "other",
          "" if parent in seen else "BEFORE ITS FOLDER", *m.pax_headers)
    if m.isdir():
        seen.add(m.name)
PY
  )" "$(python3 -I - <<'PY'
c = "Notedown.app/Contents"
d, f, x = ("0o755", "dir"), ("0o644", "file"), ("0o755", "file")
for name, (mode, kind) in [
    ("Notedown.app", d), (c, d), (c + "/Info.plist", f), (c + "/MacOS", d), (c + "/MacOS/notedown", x),
    (c + "/MacOS/notedown-app", x), (c + "/Resources", d), (c + "/Resources/THIRD-PARTY-NOTICES.txt", f),
    (c + "/Resources/icon.icns", f), (c + "/_CodeSignature", d), (c + "/_CodeSignature/CodeResources", f)]:
    print(name, mode, 501, 20, "''", kind, "")
PY
  )"
mkdir "$tmp/unpacked"
tar -xzf "$archive" -C "$tmp/unpacked" || fail "the archive opens"
expect "the unpacked app is fine" 0 "is fine" run check "$tmp/unpacked/Notedown.app"
if diff -r "$app" "$tmp/unpacked/Notedown.app" >/dev/null; then
  pass "the unpacked app is the same"
else
  fail "the unpacked app is the same"
fi
expect "pack wants the ending of a release file" 1 "must end in .app.tar.gz" run pack "$app" "$tmp/pack/x.tgz"
fresh_stubs
: >"$tmp/stub/tar-fails"
echo old >"$tmp/old/old.app.tar.gz"
expect "pack stops when tar fails" 1 "No space left on device" stubbed pack "$app" "$tmp/old/old.app.tar.gz"
is "a failed pack keeps the old archive and leaves nothing" \
  "$(ls -A "$tmp/old"; cat "$tmp/old/old.app.tar.gz")" $'old.app.tar.gz\nold'
broken "a changed app before pack" "signature of the app is not valid" \
  'echo more >>"$copy/Contents/Resources/THIRD-PARTY-NOTICES.txt"'
expect "pack refuses a changed app" 1 "signature of the app is not valid" run pack "$copy" "$tmp/pack/changed.app.tar.gz"
expect "dmg refuses a changed app" 1 "signature of the app is not valid" run dmg "$copy" "$tmp/pack/changed.dmg"
is "a refused app leaves no file" "$(ls -A "$tmp/pack")" "$(basename "$archive")"

# --------------------------------------------------------------------- dmg

image="$tmp/image/notedown-app-v$version-macos.dmg"
expect "dmg makes the disk image" 0 "made $image" run dmg "$app" "$image"
is "the folder holds the disk image and nothing else" "$(ls -A "$tmp/image")" "$(basename "$image")"
mkdir "$tmp/volume"
if hdiutil attach -quiet -nobrowse -noautoopen -readonly -mountpoint "$tmp/volume" "$image"; then
  is "the disk image holds the app, the link and its icon" "$(cd "$tmp/volume" && find . -maxdepth 1 | LC_ALL=C sort)" \
    $'.\n./.VolumeIcon.icns\n./Applications\n./Notedown.app'
  is "the link goes to Applications" "$(readlink "$tmp/volume/Applications")" /Applications
  is "the volume uses its icon" "$(xattr -px com.apple.FinderInfo "$tmp/volume" | tr -d ' \n' | cut -c 17-20)" 0400
  has "the volume has the name and file system of 0.3.1" \
    "$(diskutil info "$tmp/volume" | tr -s ' ')" "Volume Name: Notedown"
  has "the volume is HFS+" "$(diskutil info "$tmp/volume")" "HFS+"
  if cmp -s "$tmp/volume/.VolumeIcon.icns" "$contents/Resources/icon.icns"; then
    pass "the icon of the volume is our icon"
  else
    fail "the icon of the volume is our icon"
  fi
  expect "the app in the disk image is fine" 0 "is fine" run check "$tmp/volume/Notedown.app"
  hdiutil detach -quiet "$tmp/volume" || hdiutil detach -quiet -force "$tmp/volume"
else
  fail "the disk image opens"
fi
expect "dmg wants the ending .dmg" 1 "must end in .dmg" run dmg "$app" "$tmp/image/x.img"

echo old >"$tmp/old/old.dmg"
for verb in create attach convert; do
  fresh_stubs
  echo "$verb" >"$tmp/stub/hdiutil-fails"
  expect "dmg stops when hdiutil $verb always fails" 1 "could not" stubbed dmg "$app" "$tmp/old/old.dmg"
  is "hdiutil $verb is tried 5 times" "$(grep -cx "$verb" "$tmp/stub/hdiutil")" 5
  is "a failed $verb keeps the old disk image and leaves nothing" \
    "$(ls -A "$tmp/old"; cat "$tmp/old/old.dmg")" $'old.app.tar.gz\nold.dmg\nold'
done
fresh_stubs
echo create:once >"$tmp/stub/hdiutil-fails"
expect "dmg tries again when hdiutil is busy" 0 "made" \
  stubbed CODESIGN_IDENTITY="Developer ID Application: Stub (TEAM1)" STUB_SEEN=good dmg "$app" "$tmp/stub/x.dmg"
is "it waits before the second try" "$(cat "$tmp/stub/waits")" 5
signed="$(cat "$tmp/stub/signed")" || true
is "a disk image gets one signature" "$(grep -c -- --sign <<<"$signed")" 1
has "the disk image is signed with a timestamp" "$signed" "--timestamp --sign Developer ID Application: Stub (TEAM1)"
lacks "the disk image has no hardened runtime, as in 0.3.1" "$signed" runtime

# --------------------------------------------------- with a real identity

identity="Developer ID Application: Stub (TEAM1)"
fresh_stubs
expect "app with an identity" 0 "made" stubbed CODESIGN_IDENTITY="$identity" \
  CODESIGN_KEYCHAIN="$tmp/no such.keychain-db" STUB_SEEN=good app "$gui" "$cli" "$notices" "$tmp/signed"
is "the inner program is signed first, then the app" \
  "$(awk '{ print $NF }' "$tmp/stub/signed" | sed 's|.*/||')" $'notedown\nNotedown.app'
has "the inner program gets its identifier" "$(sed -n 1p "$tmp/stub/signed")" "--identifier notedown "
for line in 1 2; do
  has "signature $line has everything" "$(sed -n "${line}p" "$tmp/stub/signed")" \
    "--force --timestamp --sign $identity --keychain $tmp/no such.keychain-db --options runtime"
done

fresh_stubs
echo 2 >"$tmp/stub/sign-fails"
expect "codesign fails twice, then works" 0 "made" stubbed CODESIGN_IDENTITY="$identity" STUB_SEEN=good \
  app "$gui" "$cli" "$notices" "$tmp/retried"
is "it waits longer each time" "$(tr '\n' ' ' <"$tmp/stub/waits")" "5 10 "

fresh_stubs
echo 99 >"$tmp/stub/sign-fails"
mkdir -p "$tmp/kept/Notedown.app"
echo old >"$tmp/kept/Notedown.app/old"
expect "codesign always fails" 1 "could not sign" stubbed CODESIGN_IDENTITY="$identity" STUB_SEEN=good \
  app "$gui" "$cli" "$notices" "$tmp/kept"
is "codesign is tried 5 times" "$(wc -l <"$tmp/stub/signed" | tr -d ' ')" 5
is "a failed signature keeps the old app and leaves nothing" \
  "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" $'.\n./Notedown.app\n./Notedown.app/old'

# seen <name> <what the signature shows> <text>
seen() {
  fresh_stubs
  expect "$1" 1 "$3" stubbed STUB_SEEN="$2" check "$app"
}
seen "check wants a Developer ID" development "is not signed with a Developer ID"
seen "check wants a timestamp" no-timestamp "has no timestamp"
seen "check wants one team" two-teams "signed by two teams"
expect "check with an identity refuses an ad-hoc signature" 1 "is only signed ad hoc" \
  env CODESIGN_IDENTITY="$identity" bash "$script" check "$app"

fresh_stubs
expect "sign takes several paths" 0 "signed" stubbed sign "$tmp/in/gui-14" "$tmp/in/gui-intel"
is "sign signs each path" "$(wc -l <"$tmp/stub/signed" | tr -d ' ')" 2
expect "sign names a missing path" 1 "there is no" run sign "$tmp/in/none"

# Stopped in the middle, as by a cancelled job.
fresh_stubs
: >"$tmp/stub/hang"
# exec: the signal goes to the script itself and not to a shell around it.
(exec env STUB_DIR="$tmp/stub" PATH="$tmp/bin:$PATH" bash "$script" app "$gui" "$cli" "$notices" "$tmp/stopped") \
  >/dev/null 2>&1 &
pid=$!
for _ in $(seq 100); do
  if [ -e "$tmp/stub/hangs" ] || ! kill -0 "$pid" 2>/dev/null; then break; fi
  sleep 0.05
done
kill -TERM "$pid" 2>/dev/null || true
rc=0
wait "$pid" || rc=$?
is "a stopped script says so" "$rc" 143
is "a stopped script leaves nothing" "$(ls -A "$tmp/stopped" 2>&1)" ""

if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed" >&2
  exit 1
fi
echo "all macos-app checks passed"
