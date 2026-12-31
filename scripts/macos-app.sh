#!/bin/bash
# Makes, signs and packs Notedown.app on a Mac.
#
# usage:
#   macos-app.sh app <gui-binary> <cli-binary> <notices> <out-dir>
#       make <out-dir>/Notedown.app around the two built programs, sign and
#       check it. <notices> is the THIRD-PARTY-NOTICES.txt of the app
#   macos-app.sh check <app>
#       check a made app: files and rights, Info.plist, programs, signature.
#       It changes and starts nothing. A stapled app passes too
#   macos-app.sh dmg <app> <file.dmg>
#       make the disk image with the app and a link to Applications
#   macos-app.sh pack <app> <file.app.tar.gz>
#       make the archive that the updater of the app downloads
#   macos-app.sh sign <path>...
#       codesign with several tries, for anything else. codesign takes the
#       identifier from the file name
#
# For a release: app, notarize and staple the app, then dmg and pack, so that
# both hold the ticket. The disk image is notarized and stapled on its own.
#
# Environment:
#   CODESIGN_IDENTITY  the signing identity. "-" (the default) signs ad hoc,
#                      which needs no certificate and no network
#   CODESIGN_KEYCHAIN  the keychain that holds the identity, if not the
#                      default one
#
# The app is an update of the released ones, so for macOS and for the old
# updater it has to look the same: names, bundle id, Info.plist, icon and the
# identifiers of the signatures are those of 0.3.1. Only the version changes.
#
# Everything is made in a hidden folder next to the target (.macos-app.*) and
# renamed to its place when it is complete and checked. A disk image and an
# archive replace the old file in one step. An app needs two: the old one
# becomes Notedown.app.old, then the new one gets the name. A failure or a
# signal between the two puts the old app back. After kill -9 or a power cut
# just there, Notedown.app is missing and Notedown.app.old is the old app: the
# next run puts it back. Anything else with one of the two names stops the run
# and stays as it is. The hidden folder of a killed run stays and can be
# deleted.
#
# Nothing is written to /Applications or ~/Applications. Exit 2 on a usage
# error, 1 on any other failure.
set -euo pipefail
# Not the rights of whoever runs this: the app is for every user of a Mac.
umask 022

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
template="$root/app/bundle/Info.plist.in"
icon="$root/app/src-tauri/icons/icon.icns"
# shellcheck source=/dev/null
. "$root/scripts/ci/remove-made.sh"

app_name=Notedown
app_id=io.github.jordiboehme.notedown
gui_name=notedown-app
cli_name=notedown
# Not the bundle id with an ending: 0.3.1 has the inner program like this.
cli_id=notedown
# The 32 bytes of com.apple.FinderInfo with the one flag "has its own icon".
custom_icon="0000000000000000 0400 00000000000000000000000000000000000000000000"

# Only when it is not set. Set and empty is a search that found nothing.
identity="${CODESIGN_IDENTITY--}"

die() {
  echo "error: $*" >&2
  exit 1
}

usage() {
  sed -n '/^# usage:/,/^#$/s/^# \{0,1\}//p' "${BASH_SOURCE[0]}" >&2
  exit 2
}

# ------------------------------------------------------------ work folder

work=""
volume=""
# While an app is replaced: its place, and the old app beside it.
place=""
old=""
finished=""

cleanup() {
  local status=$?
  if [ -n "$volume" ]; then hdiutil detach -quiet -force "$volume" 2>/dev/null || true; fi
  if [ -n "$old" ] && [ -d "$old" ]; then
    if [ ! -e "$work/$app_name.app" ] && [ -e "$place" ]; then
      # The new app has its place already, so the old one goes.
      rename "$old" "$work/old" || echo "error: could not remove the old app $old" >&2
    elif [ ! -e "$place" ] && rename "$old" "$place"; then
      echo "the old app is back at $place" >&2
    else
      echo "error: the old app is now $old" >&2
    fi
  fi
  if [ -n "$work" ]; then remove_made "$work" "$work" || true; fi
  # bash 3.2 comes here with 0 after "unbound variable".
  if [ "$status" = 0 ] && [ -z "$finished" ]; then
    echo "error: the script broke off" >&2
    exit 1
  fi
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# rename <from> <to>: mv would move an app into a folder that has the name
# already. rename(2) replaces a file and refuses a folder with something in it.
rename() {
  perl -e 'rename($ARGV[0], $ARGV[1]) or die "$!\n"' "$1" "$2"
}

# not_installed <path>: stops when the path is in a folder of installed apps,
# through a link too. The path does not have to exist yet, but then the part
# that is missing must say plainly where it will be.
not_installed() {
  local path="$1" installed name
  while [ ! -e "$path" ]; do
    [ ! -L "$path" ] || die "$path is a link to nowhere"
    name="$(basename "$path")"
    [ "$name" != .. ] || die "$1 goes back with .. from a folder that does not exist"
    # The Applications of a home folder that has none yet.
    if [ "$(tr '[:upper:]' '[:lower:]' <<<"$name")" = applications ] && [ "$(dirname "$path")" -ef "${HOME:-}" ]; then
      die "$path is where installed apps live. Take another folder than $1"
    fi
    path="$(dirname "$path")"
  done
  path="$(perl -MCwd=abs_path -e 'print abs_path($ARGV[0])' "$path")"
  [[ "$path" == /* ]] || die "could not find out where $1 is"
  while :; do
    for installed in /Applications "${HOME:-}/Applications"; do
      if [ "$path" -ef "$installed" ]; then die "$installed is where installed apps live. Take another folder than $1"; fi
    done
    [ "$path" != / ] || return 0
    path="$(dirname "$path")"
  done
}

# go_to <folder>: makes the folder of the target when it is missing. $folder is
# its real path, and everything is written there. The look before this one was
# at a path that perhaps was not there yet, this one is at the real folder.
folder=""
go_to() {
  mkdir -p "$1"
  folder="$(cd "$1" && pwd -P)"
  not_installed "$folder"
}

# work_in_folder: the hidden folder in $folder, on the same disk as the target,
# so that the last move is a rename.
work_in_folder() {
  work="$(make_made "$folder/.macos-app.XXXXXX")" || die "could not make a folder in $folder"
}

# five_tries <command>...: hdiutil fails with "Resource busy" on a busy
# machine, and Apple's timestamp service does not always answer.
five_tries() {
  bash "$root/scripts/ci/retry.sh" 5 "$@"
}

# ---------------------------------------------------------------- signing

# codesign_path <path> [more arguments of codesign]
codesign_path() {
  local path="$1" args
  shift
  if [ "$identity" = - ]; then
    # Ad hoc has no timestamp and no network, so a second try cannot help.
    codesign --force --timestamp=none --sign - "$@" "$path" || die "could not sign $path"
    return
  fi
  args=(--force --timestamp --sign "$identity")
  if [ -n "${CODESIGN_KEYCHAIN:-}" ]; then args+=(--keychain "$CODESIGN_KEYCHAIN"); fi
  five_tries codesign "${args[@]}" "$@" "$path" || die "could not sign $path"
}

sign() {
  local path
  for path in "$@"; do
    [ -e "$path" ] || die "there is no $path to sign"
    not_installed "$path"
    case "$path" in
      *.dmg) codesign_path "$path" ;;
      *) codesign_path "$path" --options runtime ;;
    esac
    codesign --verify --strict "$path" || die "the new signature of $path is not valid"
    echo "signed $path"
  done
}

# ----------------------------------------------------------------- checks

min_macos() {
  plutil -extract LSMinimumSystemVersion raw "$template"
}

# info_plist: the Info.plist of this version.
info_plist() {
  local version
  version="$(bash "$root/scripts/ci/workspace-version.sh")"
  # macOS takes only numbers and dots.
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "the version $version is not like 1.2.3"
  sed "s/@VERSION@/$version/" "$template"
}

check_notices() {
  [ -f "$1" ] || die "there is no notices file $1"
  grep -q '[^[:space:]]' "$1" || die "the notices file $1 is empty"
}

check_program() {
  local program="$1" archs minos want
  [ -f "$program" ] || die "there is no program $program"
  archs="$(lipo -archs "$program" 2>/dev/null)" || die "$program is not a Mac program"
  [ "$archs" = arm64 ] || die "$program is built for $archs, not for arm64 only"
  minos="$(otool -l "$program" | awk '$1 == "minos" { print $2 }')"
  want="$(min_macos)"
  [ "$minos" = "$want" ] || die "$program needs macOS ${minos:-(it does not say)}, not $want (MACOSX_DEPLOYMENT_TARGET)"
}

# signature <path>: what codesign shows. A variable gets it before grep looks,
# because grep -q ends early and pipefail takes that as a failure.
signature() {
  codesign --display --verbose=4 "$1" 2>&1 || die "$1 is not signed"
}

# check_signature <path> <identifier>
check_signature() {
  local path="$1" want="$2" seen id entitlements
  seen="$(signature "$path")"
  id="$(sed -n 's/^Identifier=//p' <<<"$seen")"
  [ "$id" = "$want" ] || die "$path is signed as $id, not as $want"
  grep -q '^CodeDirectory .*flags=.*[(,]runtime[,)]' <<<"$seen" || die "$path has no hardened runtime"
  entitlements="$(codesign --display --entitlements - "$path" 2>/dev/null)"
  [ -z "$entitlements" ] || die "$path has entitlements, the released app has none: $entitlements"
  if grep -q '^Signature=adhoc' <<<"$seen"; then
    [ "$identity" = - ] || die "$path is only signed ad hoc"
    return
  fi
  grep -q '^Authority=Developer ID Application: ' <<<"$seen" || die "$path is not signed with a Developer ID"
  grep -q '^Timestamp=' <<<"$seen" || die "the signature of $path has no timestamp"
}

team() {
  local seen
  seen="$(signature "$1")"
  sed -n 's/^TeamIdentifier=//p' <<<"$seen"
}

# layout: the files and rights of the app, as in 0.3.1.
layout() {
  cat <<LAYOUT
drwxr-xr-x .
drwxr-xr-x ./Contents
-rw-r--r-- ./Contents/Info.plist
drwxr-xr-x ./Contents/MacOS
-rwxr-xr-x ./Contents/MacOS/$cli_name
-rwxr-xr-x ./Contents/MacOS/$gui_name
drwxr-xr-x ./Contents/Resources
-rw-r--r-- ./Contents/Resources/THIRD-PARTY-NOTICES.txt
-rw-r--r-- ./Contents/Resources/icon.icns
drwxr-xr-x ./Contents/_CodeSignature
-rw-r--r-- ./Contents/_CodeSignature/CodeResources
LAYOUT
}

check_app() {
  local app="$1" contents seen
  # A packed link would be an archive without an app.
  [ ! -L "$app" ] || die "$app is a link, not the app itself"
  if [ "$(basename "$app")" != "$app_name.app" ] || [ ! -d "$app" ]; then
    die "$app is not a $app_name.app"
  fi
  contents="$app/Contents"
  # Contents/CodeResources is Apple's ticket, it comes with the stapling.
  seen="$(cd "$app" && find . ! -path ./Contents/CodeResources -exec stat -f '%Sp %N' {} + | LC_ALL=C sort -k 2)"
  if [ "$seen" != "$(layout)" ]; then
    diff <(layout) <(echo "$seen") >&2 || true
    die "$app has other files or rights than it should (< missing, > too much)"
  fi
  # Marks that macOS itself puts on a downloaded or opened app are fine.
  seen="$(xattr -r "$app" | grep -vE ': com\.apple\.(provenance|quarantine|macl|lastuseddate#PS)$' || true)"
  [ -z "$seen" ] || die "the app has attributes that do not belong there: $seen"
  if ! diff <(info_plist | plutil -convert xml1 -o - -) <(plutil -convert xml1 -o - "$contents/Info.plist") >&2; then
    die "the Info.plist is not the one of this version (< wanted, > found)"
  fi
  check_notices "$contents/Resources/THIRD-PARTY-NOTICES.txt"
  check_program "$contents/MacOS/$gui_name"
  check_program "$contents/MacOS/$cli_name"
  codesign --verify --deep --strict "$app" || die "the signature of the app is not valid: $app"
  check_signature "$contents/MacOS/$cli_name" "$cli_id"
  check_signature "$app" "$app_id"
  if [ "$(team "$contents/MacOS/$cli_name")" != "$(team "$app")" ]; then
    die "the app and the program in it are signed by two teams"
  fi
}

check() {
  check_app "$1"
  echo "$1 is fine"
}

# --------------------------------------------------------------- commands

# not_a_folder <file>: a rename to a folder fails too, but only at the end.
not_a_folder() {
  [ ! -d "$1" ] || die "$1 is a folder"
}

# our_app <path>: a real folder with our bundle id. Nothing else is replaced or
# taken for the old app.
our_app() {
  local id
  if [ -L "$1" ] || [ ! -d "$1" ]; then return 1; fi
  id="$(plutil -extract CFBundleIdentifier raw "$1/Contents/Info.plist" 2>/dev/null)" || return 1
  [ "$id" = "$app_id" ]
}

# find_old_app: what a killed run left between its two renames.
find_old_app() {
  if [ ! -e "$place.old" ] && [ ! -L "$place.old" ]; then return 0; fi
  our_app "$place.old" || die "$place.old is not an old $app_name.app, so nothing was changed. Move it away first"
  if [ -e "$place" ]; then
    die "$place and $place.old are both there. Another run is at work, or one was stopped: delete the one you do not need"
  fi
  rename "$place.old" "$place" || die "could not put $place.old back"
  echo "a stopped run left the old app as $place.old, it is $place again"
}

# replace_app <new app>: puts it at $place. See the top for what can happen.
replace_app() {
  if [ -e "$place" ]; then
    old="$place.old"
    rename "$place" "$old" || die "could not rename the old app $place"
  fi
  rename "$1" "$place" || die "could not move the new app to $place"
  if [ -n "$old" ]; then
    # Into the work folder, which is deleted at the end.
    rename "$old" "$work/old" || die "could not remove $old, the new app is in place"
    old=""
  fi
}

make_app() {
  local gui="$1" cli="$2" notices="$3" out="$4" app contents
  not_installed "$out"
  check_program "$gui"
  check_program "$cli"
  if [ "$(basename "$gui")" = "$cli_name" ]; then
    die "the programs are the wrong way round: first the app, then $cli_name"
  fi
  check_notices "$notices"

  go_to "$out"
  place="$folder/$app_name.app"
  if [ -e "$place" ] || [ -L "$place" ]; then
    our_app "$place" || die "$place is not our $app_name.app, so nothing was changed. Move it away first"
  fi
  find_old_app
  work_in_folder
  app="$work/$app_name.app"
  contents="$app/Contents"
  mkdir -p "$contents/MacOS" "$contents/Resources"
  # -X: no attributes, codesign refuses some and the rest only confuses.
  cp -X "$gui" "$contents/MacOS/$gui_name"
  cp -X "$cli" "$contents/MacOS/$cli_name"
  cp -X "$icon" "$contents/Resources/icon.icns"
  cp -X "$notices" "$contents/Resources/THIRD-PARTY-NOTICES.txt"
  info_plist >"$contents/Info.plist"
  chmod 755 "$contents/MacOS/"*
  chmod 644 "$contents/Resources/"* "$contents/Info.plist"

  # From the inside out: the signature of the app seals the one of the
  # program in it.
  codesign_path "$contents/MacOS/$cli_name" --options runtime --identifier "$cli_id"
  codesign_path "$app" --options runtime
  check_app "$app"

  replace_app "$app"
  echo "made $place"
}

make_dmg() {
  local app="$1" file="$2" stage size_mb
  case "$file" in *.dmg) ;; *) die "the name of the disk image must end in .dmg: $file" ;; esac
  not_a_folder "$file"
  not_installed "$file"
  check_app "$app"
  go_to "$(dirname "$file")"
  file="$folder/$(basename "$file")"
  work_in_folder
  stage="$work/stage"
  mkdir "$stage"
  cp -RX "$app" "$stage/"
  ln -s /Applications "$stage/Applications"
  cp -X "$icon" "$stage/.VolumeIcon.icns"
  # hdiutil can guess too small a size, so it gets one: a quarter and 16 MB
  # more than the files. Empty space packs to nothing.
  size_mb="$(du -sm "$stage" | cut -f 1)"
  size_mb=$((size_mb + size_mb / 4 + 16))
  # First an image that can be written: only the mounted volume can be told
  # to use its icon.
  five_tries hdiutil create -quiet -ov -volname "$app_name" -srcfolder "$stage" -size "${size_mb}m" \
    -fs HFS+ -format UDRW "$work/writable.dmg" || die "could not make the disk image"
  mkdir "$work/volume"
  volume="$work/volume"
  five_tries hdiutil attach -quiet -nobrowse -noautoopen -mountpoint "$volume" "$work/writable.dmg" ||
    die "could not open the new disk image"
  check_app "$volume/$app_name.app"
  xattr -wx com.apple.FinderInfo "$custom_icon" "$volume"
  five_tries hdiutil detach -quiet "$volume" || die "could not close the new disk image"
  volume=""
  five_tries hdiutil convert -quiet -ov -format UDZO -imagekey zlib-level=9 "$work/writable.dmg" -o "$work/packed.dmg" ||
    die "could not pack the disk image"
  hdiutil verify -quiet "$work/packed.dmg" || die "the new disk image is broken"
  # 0.3.1 has no hardened runtime here, it is for programs. A disk image
  # takes no ad-hoc signature that would help anybody.
  if [ "$identity" != - ]; then
    codesign_path "$work/packed.dmg" --identifier "$(basename "$file" .dmg)"
    codesign --verify --strict "$work/packed.dmg" || die "the new signature of the disk image is not valid"
  fi
  rename "$work/packed.dmg" "$file" || die "could not move the disk image to $file"
  echo "made $file"
}

make_archive() {
  local app="$1" file="$2" names
  case "$file" in *.app.tar.gz) ;; *) die "the name of the archive must end in .app.tar.gz: $file" ;; esac
  not_a_folder "$file"
  not_installed "$file"
  check_app "$app"
  go_to "$(dirname "$file")"
  file="$folder/$(basename "$file")"
  work_in_folder
  # As 0.3.1: folders before their files (a sorted list, -n: nothing else),
  # owner 501:20 without names. The format and the two --no options keep the
  # ._ files of macOS out; tar -t would not show them, so the test looks.
  names="$(cd "$(dirname "$app")" && find "$app_name.app" | LC_ALL=C sort)"
  tar --format ustar --no-mac-metadata --no-xattrs --uid 501 --gid 20 --uname '' --gname '' \
    -czf "$work/packed.app.tar.gz" -C "$(dirname "$app")" -n -T - <<<"$names" || die "could not pack the app"
  if [ "$(tar -tzf "$work/packed.app.tar.gz" | sed 's|/$||')" != "$names" ]; then
    die "the archive does not hold exactly the files of the app"
  fi
  mkdir "$work/unpacked"
  tar -xzf "$work/packed.app.tar.gz" -C "$work/unpacked"
  check_app "$work/unpacked/$app_name.app"
  rename "$work/packed.app.tar.gz" "$file" || die "could not move the archive to $file"
  echo "made $file"
}

[ "$(uname -s)" = Darwin ] || die "this needs a Mac"
[ $# -ge 1 ] || usage
[ -n "$identity" ] || die "CODESIGN_IDENTITY is empty, so no identity was found. For an ad-hoc signature it is -"
command="$1"
shift
# Paths without slashes at the end, which hide a link, and none that looks
# like an option.
paths=()
for path in "$@"; do
  while [[ "$path" == ?*/ ]]; do path="${path%/}"; done
  if [[ "$path" == -* ]]; then path="./$path"; fi
  paths+=("$path")
done
set -- ${paths[@]+"${paths[@]}"}
case "$command:$#" in
  app:4) make_app "$@" ;;
  check:1) check "$@" ;;
  dmg:2) make_dmg "$@" ;;
  pack:2) make_archive "$@" ;;
  sign:[1-9]*) sign "$@" ;;
  *) usage ;;
esac
finished=1
