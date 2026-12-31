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
# shellcheck source=/dev/null
. "$here/remove-made.sh"
# On a line of its own: without a folder the test stops here, before there is
# anything to delete.
base="$(make_made)"
base="$(cd "$base" && pwd -P)"
# The space in the name is on purpose: every path of the script gets one.
tmp="$base/notedown bundle"
mkdir "$tmp"
# Every delete of this test: only in its own folder.
remove() { remove_made "$base" "$1"; }

stop() {
  hdiutil detach -quiet -force "$tmp/volume" 2>/dev/null || true
  remove "$base"
}
trap stop EXIT
# The test starts itself once with a mktemp that fails, see below.
[ -z "${MACOS_APP_TEST_INNER:-}" ] || exit 0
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

# ----------------------------------------------------------------- deletes

mkdir "$tmp/deletes" "$tmp/deletes/outside" "$tmp/deletes/not-marked" "$tmp/deletes/empty-mark"
: >"$tmp/deletes/empty-mark/.made-by"
cd "$tmp/deletes"
made="$(make_made "$tmp/deletes/made.XXXXXX")"
too="$made-too"
mkdir "$made/in" "$made/deep" "$too"
: >"$tmp/deletes/outside/keep"
: >"$tmp/deletes/not-marked/keep"
ln -s "$made" "$tmp/deletes/link"
ln -s "$tmp/deletes/outside" "$made/out"
ln -s "$tmp/deletes/outside" "$made/deep/out"
# A folder that another run made, with its own mark, and one with a link to
# our mark.
others="$(bash -c '. "$1"; make_made "$2"' _ "$here/remove-made.sh" "$tmp/deletes/others.XXXXXX")"
: >"$others/keep"
mkdir "$tmp/deletes/borrowed"
ln -s "$made/.made-by" "$tmp/deletes/borrowed/.made-by"
before="$(find . | LC_ALL=C sort)"
# not_deleted <name> <made> <path>
not_deleted() {
  expect "remove_made refuses $1" 1 "not deleted" remove_made "$2" "$3"
}
not_deleted "an empty path" "$made" ""
not_deleted "a path that is not full" "$made" "${made##*/}/in"
not_deleted "a way out with dots" "$made" "$made/../outside"
not_deleted "dots at the end" "$made" "$made/in/.."
not_deleted "a neighbour with the same beginning" "$made" "$too"
not_deleted "the folder above" "$made" "$tmp/deletes"
not_deleted "without a folder" "" "$made/in"
not_deleted "a path through a link" "$made" "$made/out/keep"
not_deleted "a path through a deeper link" "$made" "$made/deep/out/keep"
not_deleted "a path through a link, with a slash" "$made" "$made/out/keep/"
not_deleted "a path through a link, with two slashes" "$made" "$made//out//keep"
for slashes in "" / //; do
  not_deleted "a link$slashes as the folder" "$tmp/deletes/link$slashes" "$tmp/deletes/link/in"
  not_deleted "a link$slashes as both" "$tmp/deletes/link$slashes" "$tmp/deletes/link$slashes"
done
not_deleted "a folder without a mark" "$tmp/deletes/not-marked" "$tmp/deletes/not-marked/keep"
not_deleted "the folder of another run" "$others" "$others"
not_deleted "a file of another run" "$others" "$others/keep"
not_deleted "a link to our mark" "$tmp/deletes/borrowed" "$tmp/deletes/borrowed"
expect "remove_made refuses when it has no mark" 1 "not deleted" \
  bash -c '. "$1"; made_mark=""; remove_made "$2" "$2"' _ "$here/remove-made.sh" "$tmp/deletes/empty-mark"
expect "the mark never comes from the environment" 0 "" \
  env made_mark=known bash -c '. "$1"; [ "${#made_mark}" = 32 ]' _ "$here/remove-made.sh"
is "a refused delete deletes nothing" "$(find . | LC_ALL=C sort)" "$before"
expect "what is not there is fine" 0 "" remove_made "$made" "$made/none/x"
expect "remove_made deletes a link, not its target" 0 "" remove_made "$made" "$made/out/"
if [ -L "$made/out" ]; then fail "the link is gone"; else pass "the link is gone"; fi
expect "remove_made deletes what is in the folder" 0 "" remove_made "$made" "$made/in/"
if [ -e "$made/in" ]; then fail "it is gone"; else pass "it is gone"; fi
expect "remove_made deletes the folder" 0 "" remove_made "$made/" "$made"
is "the delete deletes only that" "$(find . | LC_ALL=C sort)" \
  "$({ grep -vF "./${made##*/}" <<<"$before"; echo "./${too##*/}"; } | LC_ALL=C sort)"

# This test with a mktemp that fails, started in a folder of its own: the
# folder must still be there.
mkdir -p "$tmp/no-mktemp" "$tmp/started-here/checkout"
printf '#!/bin/bash\nexit 1\n' >"$tmp/no-mktemp/mktemp"
chmod +x "$tmp/no-mktemp/mktemp"
cd "$tmp/started-here/checkout"
expect "without a temp folder the test stops" 1 "" \
  env MACOS_APP_TEST_INNER=1 PATH="$tmp/no-mktemp:$PATH" bash "$here/test-macos-app.sh"
cd "$root"
is "and deletes nothing" "$(cd "$tmp/started-here" && find .)" $'.\n./checkout'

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
      case "$prev" in
        --options) if [ ! -e "$STUB_DIR/no-runtime" ]; then args+=("$prev" "$arg"); fi ;;
        --identifier) args+=("$prev" "$arg") ;;
      esac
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
printf '%s\n' "$*" >>"$STUB_DIR/hdiutil-calls"
prev=""
for last in "$@"; do
  case "$prev" in -srcfolder) echo "$last" >"$STUB_DIR/source" ;; -mountpoint) mounted="$last" ;; esac
  prev="$last"
done
# The forced detach of the cleanup counts on its own.
case " $* " in *" -force "*) echo "$1 -force" >>"$STUB_DIR/hdiutil"; exit 0 ;; esac
echo "$1" >>"$STUB_DIR/hdiutil"
case "$1" in create | convert) echo half >"$last" ;; esac
wants="$(cat "$STUB_DIR/hdiutil-fails" 2>/dev/null)"
if [ "$wants" = "$1" ] || { [ "$wants" = "$1:once" ] && [ "$(grep -cx "$1" "$STUB_DIR/hdiutil")" = 1 ]; }; then
  echo "hdiutil: $1 failed - Resource busy" >&2
  exit 1
fi
# The "volume" is a folder. With $STUB_DIR/no-files it stays empty.
if [ "$1" = attach ] && [ ! -e "$STUB_DIR/no-files" ]; then cp -R "$(cat "$STUB_DIR/source")/." "$mounted/"; fi
exit 0
STUB
# The script renames with perl. $STUB_DIR/rename-<n> says what happens at the
# n-th rename: "fail", "term" and "kill" (a signal to the script, after and
# instead of the rename), "fill" (another run puts its app there first),
# "lose" (the new app is gone from the work folder).
cat >"$tmp/bin/perl" <<'STUB'
#!/bin/bash
case "$*" in
  *rename*)
    echo rename >>"$STUB_DIR/renames"
    for last in "$@"; do :; done
    case "$(cat "$STUB_DIR/rename-$(grep -c . "$STUB_DIR/renames")" 2>/dev/null)" in
      fail) echo "Input/output error" >&2; exit 1 ;;
      term) /usr/bin/perl "$@"; kill -TERM "$PPID"; exit 0 ;;
      kill) kill -KILL "$PPID"; exit 1 ;;
      fill) mkdir "$last"; echo other >"$last/other" ;;
      lose) mv "${@:$#-1:1}" "$STUB_DIR/lost" ;;
    esac
    ;;
esac
exec /usr/bin/perl "$@"
STUB
# tar that writes half a file and stops (tar-fails), leaves the notices out of
# the archive (tar-drops) or changes a file while it unpacks (tar-changes).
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
case " $* " in
  *" -T - "*) if [ -e "$STUB_DIR/tar-drops" ]; then grep -v NOTICES | /usr/bin/tar "$@"; exit; fi ;;
  *" -xzf "*)
    if [ -e "$STUB_DIR/tar-changes" ]; then
      for last in "$@"; do :; done
      /usr/bin/tar "$@"
      echo more >>"$last/Notedown.app/Contents/Resources/THIRD-PARTY-NOTICES.txt"
      exit
    fi
    ;;
esac
exec /usr/bin/tar "$@"
STUB
chmod +x "$tmp/bin/"*

# stubbed [NAME=value]... <arguments of the script>
fresh_stubs() {
  remove "$tmp/stub"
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
  if [ -e "$tmp/refused" ]; then fail "app refuses $1: it left something"; remove "$tmp/refused"; fi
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
homed() { env HOME="$tmp/home" bash "$script" "$@"; }
mkdir "$tmp/home/Applications/Some.app"
cp "$gui" "$tmp/home/Applications/Some.app/tool"
ln -s "$tmp/home/Applications/Some.app" "$tmp/home/link"
expect "app does not touch an installed app" 1 "is where installed apps live" \
  homed app "$gui" "$cli" "$notices" "$tmp/home/Applications"
for place in "$tmp/home/Applications/Some.app/tool" "$tmp/home/Applications/Some.app" "$tmp/home/link/tool" "$tmp/home/link"; do
  expect "sign does not touch ${place#"$tmp"/}" 1 "is where installed apps live" homed sign "$place"
done
for file in x.dmg x.app.tar.gz; do
  case "$file" in *.dmg) command=dmg ;; *) command=pack ;; esac
  expect "$command writes nothing there" 1 "is where installed apps live" \
    homed "$command" "$app" "$tmp/home/Applications/new/$file"
done
# Paths that are there only when a part of them was made first.
roundabout="$tmp/home/nope/../Applications"
expect "app does not take a way around" 1 "goes back with .." homed app "$gui" "$cli" "$notices" "$roundabout"
expect "dmg does not take a way around" 1 "goes back with .." homed dmg "$app" "$roundabout/x.dmg"
expect "pack does not take a way around" 1 "goes back with .." homed pack "$app" "$roundabout/x.app.tar.gz"
expect "sign does not take a way around" 1 "there is no" homed sign "$roundabout/Some.app/tool"
if [ -e "$tmp/home/nope" ]; then fail "and no folder was made for it"; else pass "and no folder was made for it"; fi
ln -s "$tmp/home/Applications/none" "$tmp/home/nowhere"
expect "app does not take a link to nowhere" 1 "is a link to nowhere" homed app "$gui" "$cli" "$notices" "$tmp/home/nowhere/new"
expect "a way back through a folder that is there is fine" 0 "made" \
  homed app "$gui" "$cli" "$notices" "$tmp/home/Applications/../back"
# A home that has no Applications yet.
mkdir "$tmp/empty-home"
for place in Applications applications/new; do
  expect "app does not make ~/$place" 1 "is where installed apps live" \
    env HOME="$tmp/empty-home" bash "$script" app "$gui" "$cli" "$notices" "$tmp/empty-home/$place"
done
is "and it is not there" "$(ls -A "$tmp/empty-home")" ""
# The folder turns into a link to the installed apps after the first look: a
# stub `mkdir` does it when the script makes the folder.
mkdir "$tmp/late-link"
cat >"$tmp/late-link/mkdir" <<'STUB'
#!/bin/bash
if [ "$1" = -p ] && [ "$2" = "$LINK_AT" ]; then exec ln -s "$HOME/Applications" "$2"; fi
exec /bin/mkdir "$@"
STUB
chmod +x "$tmp/late-link/mkdir"
# late_link <command and its arguments>, the folder is $tmp/turned
late_link() {
  remove "$tmp/turned"
  expect "$1 looks again when the folder is there" 1 "is where installed apps live" \
    env HOME="$tmp/home" LINK_AT="$tmp/turned" PATH="$tmp/late-link:$PATH" bash "$script" "$@"
}
late_link app "$gui" "$cli" "$notices" "$tmp/turned"
late_link dmg "$app" "$tmp/turned/x.dmg"
late_link pack "$app" "$tmp/turned/x.app.tar.gz"
is "nothing changed there" "$(cd "$tmp/home/Applications" && find . | LC_ALL=C sort)" $'.\n./Some.app\n./Some.app/tool'

for command in "sign $tmp/none" "check $app" "app a b c d"; do
  # shellcheck disable=SC2086 # the words are the arguments, a space in $tmp does no harm here
  expect "an empty identity is a mistake: ${command%% *}" 1 "CODESIGN_IDENTITY is empty" \
    env CODESIGN_IDENTITY= bash "$script" $command
done
expect "it works without HOME" 0 "is fine" env -u HOME bash "$script" check "$app"
# bash 3.2 ends with 0 after a variable that is not set, when there is an
# EXIT trap. BASH_ENV puts such a mistake into the script.
echo 'codesign() { : "$there_is_no_such_variable"; }' >"$tmp/in/mistake.sh"
expect "a script that breaks off does not end with 0" 1 "" env BASH_ENV="$tmp/in/mistake.sh" bash "$script" check "$app"
cd "$tmp"
expect "a folder name may start with a dash" 0 "made" run app "$gui" "$cli" "$notices" -dash
cd "$root"
# A version that macOS does not take, in a copy of what the script needs.
other="$tmp/other version"
mkdir -p "$other/scripts" "$other/app/src-tauri/icons"
cp -R "$root/scripts/macos-app.sh" "$root/scripts/ci" "$other/scripts/"
cp -R "$root/app/bundle" "$other/app/"
cp "$root/app/src-tauri/icons/icon.icns" "$other/app/src-tauri/icons/"
printf '[workspace.package]\nversion = "1.2.3-rc.1"\n' >"$other/Cargo.toml"
expect "app refuses a version with letters" 1 "is not like 1.2.3" \
  bash "$other/scripts/macos-app.sh" app "$gui" "$cli" "$notices" "$tmp/rc"
expect "no command" 2 "usage:" run
expect "an unknown command" 2 "usage:" run pakc
expect "too few arguments" 2 "usage:" run app "$gui" "$cli" "$notices"

# ------------------------------------------------------------------- check

expect "check accepts the app" 0 "is fine" run check "$app"
# broken <name> <text> <command that breaks the copy $copy>
copy="$tmp/broken/Notedown.app"
broken() {
  remove "$tmp/broken"
  mkdir "$tmp/broken"
  cp -R "$app" "$copy"
  eval "$3" || fail "check finds $1: the copy could not be changed"
  expect "check finds $1" 1 "$2" run check "$copy"
}
resign='codesign --force --options runtime --sign - "$copy" 2>/dev/null'
inner='"$copy/Contents/MacOS/notedown"'
broken "a file too much" "has other files or rights" 'touch "$copy/Contents/Resources/index.html"'
broken "a missing program" "has other files or rights" "remove $inner"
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
broken "attributes that do not belong there" "com.example.left-over" \
  'xattr -w com.example.left-over yes "$copy/Contents/Resources/icon.icns"'
mkdir "$tmp/linked"
ln -s "$app" "$tmp/linked/Notedown.app"
for slashes in "" / //; do
  expect "check refuses a link$slashes" 1 "is a link" run check "$tmp/linked/Notedown.app$slashes"
done
# Apple's ticket is stapled into the app as one more file, which codesign
# leaves out of the seal. A real one needs Apple, so this is a made-up one.
# The attribute is one that macOS puts on an app that was opened.
stapled="$tmp/stapled/Notedown.app"
mkdir "$tmp/stapled"
cp -R "$app" "$stapled"
head -c 1674 /dev/urandom >"$stapled/Contents/CodeResources"
chmod 644 "$stapled/Contents/CodeResources"
mark='com.apple.lastuseddate#PS'
xattr -w "$mark" yes "$stapled" "$stapled/Contents/Resources/icon.icns"
expect "a ticket does not break the seal" 0 "valid on disk" codesign --verify --deep --strict --verbose=2 "$stapled"
expect "check accepts a stapled ticket" 0 "is fine" run check "$stapled"
same_ticket() {
  if cmp -s "$2/Contents/CodeResources" "$stapled/Contents/CodeResources"; then pass "$1"; else fail "$1"; fi
}

# -------------------------------------------------------------------- pack

archive="$tmp/pack/notedown-app-v$version-macos.app.tar.gz"
expect "pack makes the archive" 0 "made $archive" run pack "$stapled" "$archive"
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
    ("Notedown.app", d), (c, d), (c + "/CodeResources", f), (c + "/Info.plist", f), (c + "/MacOS", d), (c + "/MacOS/notedown", x),
    (c + "/MacOS/notedown-app", x), (c + "/Resources", d), (c + "/Resources/THIRD-PARTY-NOTICES.txt", f),
    (c + "/Resources/icon.icns", f), (c + "/_CodeSignature", d), (c + "/_CodeSignature/CodeResources", f)]:
    print(name, mode, 501, 20, "''", kind, "")
PY
  )"
mkdir "$tmp/unpacked"
tar -xzf "$archive" -C "$tmp/unpacked" || fail "the archive opens"
expect "the unpacked app is fine" 0 "is fine" run check "$tmp/unpacked/Notedown.app"
same_ticket "the ticket is in the archive" "$tmp/unpacked/Notedown.app"
if diff -r "$stapled" "$tmp/unpacked/Notedown.app" >/dev/null; then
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
for wrong in tar-drops:"does not hold exactly" tar-changes:"signature of the app is not valid"; do
  fresh_stubs
  : >"$tmp/stub/${wrong%%:*}"
  expect "pack notices a wrong archive (${wrong%%:*})" 1 "${wrong#*:}" stubbed pack "$app" "$tmp/old/old.app.tar.gz"
done
is "a wrong archive keeps the old one" "$(cat "$tmp/old/old.app.tar.gz")" old
mkdir -p "$tmp/folders/x.app.tar.gz" "$tmp/folders/x.dmg"
expect "pack does not write into a folder" 1 "is a folder" run pack "$app" "$tmp/folders/x.app.tar.gz"
expect "dmg does not write into a folder" 1 "is a folder" run dmg "$app" "$tmp/folders/x.dmg"
is "the folders stay empty" "$(find "$tmp/folders" -mindepth 2)" ""
broken "a changed app before pack" "signature of the app is not valid" \
  'echo more >>"$copy/Contents/Resources/THIRD-PARTY-NOTICES.txt"'
expect "pack refuses a changed app" 1 "signature of the app is not valid" run pack "$copy" "$tmp/pack/changed.app.tar.gz"
expect "dmg refuses a changed app" 1 "signature of the app is not valid" run dmg "$copy" "$tmp/pack/changed.dmg"
is "a refused app leaves no file" "$(ls -A "$tmp/pack")" "$(basename "$archive")"

# --------------------------------------------------------------------- dmg

image="$tmp/image/notedown-app-v$version-macos.dmg"
expect "dmg makes the disk image, also with a strict umask" 0 "made $image" \
  bash -c 'umask 077; exec bash "$@"' _ "$script" dmg "$stapled" "$image"
is "the disk image is packed as in 0.3.1" "$(hdiutil imageinfo -format "$image" 2>/dev/null)" UDZO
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
  same_ticket "the ticket is in the disk image" "$tmp/volume/Notedown.app"
  lacks "no attributes in the disk image" "$(xattr -r "$tmp/volume/Notedown.app")" "$mark"
  is "everybody can open the volume" "$(stat -f %Sp "$tmp/volume")" drwxr-xr-x
  hdiutil detach -quiet "$tmp/volume" || hdiutil detach -quiet -force "$tmp/volume"
else
  fail "the disk image opens"
fi
expect "dmg wants the ending .dmg" 1 "must end in .dmg" run dmg "$app" "$tmp/image/x.img"

echo old >"$tmp/old/old.dmg"
for verb in create attach detach convert; do
  fresh_stubs
  echo "$verb" >"$tmp/stub/hdiutil-fails"
  expect "dmg stops when hdiutil $verb always fails" 1 "could not" stubbed dmg "$app" "$tmp/old/old.dmg"
  is "hdiutil $verb is tried 5 times" "$(grep -cx "$verb" "$tmp/stub/hdiutil")" 5
  is "a failed $verb keeps the old disk image and leaves nothing" \
    "$(ls -A "$tmp/old"; cat "$tmp/old/old.dmg")" $'old.app.tar.gz\nold.dmg\nold'
done
fresh_stubs
echo verify >"$tmp/stub/hdiutil-fails"
expect "dmg stops when the disk image is broken" 1 "is broken" stubbed dmg "$app" "$tmp/old/old.dmg"
fresh_stubs
: >"$tmp/stub/no-files"
expect "dmg looks at the app in the volume" 1 "is not a Notedown.app" stubbed dmg "$app" "$tmp/old/old.dmg"
is "after a failure the volume is closed" "$(tail -1 "$tmp/stub/hdiutil")" "detach -force"
is "the old disk image is still there" "$(cat "$tmp/old/old.dmg")" old
size="$(sed -n 's/^create .* -size \([0-9]*\)m .*/\1/p' "$tmp/stub/hdiutil-calls")"
if [ "${size:-0}" -ge $(($(du -sm "$app" | cut -f 1) + 16)) ]; then
  pass "the volume has room to spare"
else
  fail "the volume has room to spare: ${size:-no size}"
fi
fresh_stubs
echo create:once >"$tmp/stub/hdiutil-fails"
expect "dmg tries again when hdiutil is busy" 0 "made" \
  stubbed CODESIGN_IDENTITY="Developer ID Application: Stub (TEAM1)" STUB_SEEN=good dmg "$app" "$tmp/stub/x.dmg"
is "it waits before the second try" "$(cat "$tmp/stub/waits")" 5
signed="$(cat "$tmp/stub/signed")" || true
is "a disk image gets one signature" "$(grep -c -- --sign <<<"$signed")" 1
has "the disk image is signed with a timestamp" "$signed" "--timestamp --sign Developer ID Application: Stub (TEAM1)"
has "the disk image has its name as its identifier" "$signed" "--identifier x $tmp/stub/"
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
# old_app <folder> [bundle id]: what counts as an old app, and is easy to see.
old_app() {
  mkdir -p "$1/Contents"
  plutil -create xml1 "$1/Contents/Info.plist"
  plutil -insert CFBundleIdentifier -string "${2:-io.github.jordiboehme.notedown}" "$1/Contents/Info.plist"
  echo old >"$1/old"
}
old_app "$tmp/kept/Notedown.app"
old_files=$'.\n./Notedown.app\n./Notedown.app/Contents\n./Notedown.app/Contents/Info.plist\n./Notedown.app/old'
expect "codesign always fails" 1 "could not sign" stubbed CODESIGN_IDENTITY="$identity" STUB_SEEN=good \
  app "$gui" "$cli" "$notices" "$tmp/kept"
is "codesign is tried 5 times" "$(wc -l <"$tmp/stub/signed" | tr -d ' ')" 5
is "a failed signature keeps the old app and leaves nothing" \
  "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" "$old_files"

fresh_stubs
: >"$tmp/stub/no-runtime"
expect "app checks what it made" 1 "has no hardened runtime" stubbed app "$gui" "$cli" "$notices" "$tmp/kept"
kept="$(cd "$tmp/kept" && find . | LC_ALL=C sort)"
is "a wrong new app is not put in place" "$kept" "$old_files"

# The old app is renamed, then the new one. What can go wrong between them:
# between <what> <at which rename> <exit> <text>
between() {
  fresh_stubs
  echo "$1" >"$tmp/stub/rename-$2"
  expect "$1 at rename $2" "$3" "$4" stubbed app "$gui" "$cli" "$notices" "$tmp/kept"
}
between fail 1 1 "could not"
is "the old app is still there" "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" "$kept"
between fail 2 1 "could not"
is "the old app is back after a failed move" "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" "$kept"
between lose 2 1 "is back"
is "the old app is back when the new one is lost" "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" "$kept"
between term 1 143 "is back"
is "the old app is back after a signal" "$(cd "$tmp/kept" && find . | LC_ALL=C sort)" "$kept"
between kill 2 137 ""
is "a killed script leaves the old app beside" "$(cat "$tmp/kept/Notedown.app.old/old")" old
if [ -e "$tmp/kept/Notedown.app" ]; then fail "and no app at its place"; else pass "and no app at its place"; fi
# Its first rename is the one that puts it back.
between fail 2 1 "a stopped run left the old app"
is "the next run puts the old app back" "$(cat "$tmp/kept/Notedown.app/old" 2>&1)" old
if [ -e "$tmp/kept/Notedown.app.old" ]; then fail "and only one is there"; else pass "and only one is there"; fi
between fill 2 1 "Notedown.app.old"
is "the app of another run stays as it is" "$(cd "$tmp/kept/Notedown.app" && find .)" $'.\n./other'
is "and the old app is beside it" "$(cat "$tmp/kept/Notedown.app.old/old")" old
remove "$tmp/kept/Notedown.app"
old_app "$tmp/kept/Notedown.app"
expect "two apps stop the next run" 1 "are both there" run app "$gui" "$cli" "$notices" "$tmp/kept"
# A signal when the new app is in place already.
old_app "$tmp/late/Notedown.app"
fresh_stubs
echo term >"$tmp/stub/rename-2"
expect "a signal after the second rename" 143 "" stubbed app "$gui" "$cli" "$notices" "$tmp/late"
is "then the new app stays alone" "$(ls -A "$tmp/late")" Notedown.app
expect "and it is the new one" 0 "is fine" run check "$tmp/late/Notedown.app"
# What has the name of an old app and is none stays as it is.
# not_old <what> <with or without an app at the place> <command that makes $odd>
# shellcheck disable=SC2034 # the commands below use it
odd="$tmp/odd/Notedown.app.old"
not_old() {
  local before
  remove "$tmp/odd"
  mkdir "$tmp/odd"
  if [ "$2" = with ]; then old_app "$tmp/odd/Notedown.app"; fi
  eval "$3"
  before="$(ls -lAR "$tmp/odd")"
  expect "$1 is no old app, $2 an app" 1 "is not an old Notedown.app" run app "$gui" "$cli" "$notices" "$tmp/odd"
  is "and it stays, $1 $2 an app" "$(ls -lAR "$tmp/odd")" "$before"
}
old_app "$tmp/real-old"
for with in with without; do
  not_old "a file" "$with" 'echo text >"$odd"'
  not_old "a link to an old app" "$with" 'ln -s "$tmp/real-old" "$odd"'
  not_old "a link to nowhere" "$with" 'ln -s "$tmp/none" "$odd"'
  not_old "an empty folder" "$with" 'mkdir "$odd"'
  not_old "another app" "$with" 'old_app "$odd" com.example.notes'
done
# The same for what has the name of the app itself. All of it is in $tmp/odd.
# not_ours <what> <command that makes $odd>
not_ours() {
  local before
  remove "$tmp/odd"
  mkdir "$tmp/odd"
  eval "$2"
  before="$(ls -lAR "$tmp/odd")"
  expect "$1 is not replaced" 1 "is not our Notedown.app" run app "$gui" "$cli" "$notices" "$tmp/odd"
  is "and it stays, $1" "$(ls -lAR "$tmp/odd")" "$before"
}
# shellcheck disable=SC2034 # the commands below use it
odd="$tmp/odd/Notedown.app"
not_ours "a file" 'echo text >"$odd"'
not_ours "a link to an app" 'ln -s "$tmp/real-old" "$odd"'
not_ours "a link to nowhere" 'ln -s "$tmp/none" "$odd"'
not_ours "an empty folder" 'mkdir "$odd"'
not_ours "another app" 'old_app "$odd" com.example.notes'
is "the target of the link stays too" "$(cat "$tmp/real-old/old")" old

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
echo image >"$tmp/in/some.dmg"
expect "sign takes several paths" 0 "signed" stubbed sign "$tmp/in/gui-14" "$tmp/in/some.dmg"
is "sign signs each path" "$(wc -l <"$tmp/stub/signed" | tr -d ' ')" 2
has "sign gives a program the hardened runtime" "$(sed -n 1p "$tmp/stub/signed")" "--options runtime"
lacks "sign gives a disk image none" "$(sed -n 2p "$tmp/stub/signed")" runtime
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
