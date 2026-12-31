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
# Everything is made in a hidden folder next to the target and moved to its
# place when it is complete and checked. A script that stops leaves the
# target as it was. Exit 2 on a usage error, 1 on any other failure.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
template="$root/app/bundle/Info.plist.in"
icon="$root/app/src-tauri/icons/icon.icns"

app_name=Notedown
app_id=io.github.jordiboehme.notedown
gui_name=notedown-app
cli_name=notedown
# Not the bundle id with an ending: 0.3.1 has the inner program like this.
cli_id=notedown
# The 32 bytes of com.apple.FinderInfo with the one flag "has its own icon".
custom_icon="0000000000000000 0400 00000000000000000000000000000000000000000000"

identity="${CODESIGN_IDENTITY:--}"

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

cleanup() {
  if [ -n "$volume" ]; then hdiutil detach -quiet -force "$volume" || true; fi
  if [ -n "$work" ]; then rm -rf "$work"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# work_in <folder>: the hidden folder in it, on the same disk as the target,
# so that the last move is a rename.
work_in() {
  mkdir -p "$1"
  work="$(mktemp -d "$1/.macos-app.XXXXXX")"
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
  local app="${1%/}" contents seen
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

make_app() {
  local gui="$1" cli="$2" notices="$3" out="${4%/}" installed app contents
  for installed in /Applications "$HOME/Applications"; do
    if [ "$out" -ef "$installed" ]; then
      die "$out is where installed apps live. Take another folder"
    fi
  done
  check_program "$gui"
  check_program "$cli"
  if [ "$(basename "$gui")" = "$cli_name" ]; then
    die "the programs are the wrong way round: first the app, then $cli_name"
  fi
  check_notices "$notices"

  # Not the rights of whoever runs this: the app is for every user of a Mac.
  umask 022
  work_in "$out"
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

  if [ -e "$out/$app_name.app" ]; then mv "$out/$app_name.app" "$work/old"; fi
  if ! mv "$app" "$out/"; then
    if [ -e "$work/old" ]; then mv "$work/old" "$out/$app_name.app"; fi
    die "could not move the app to $out"
  fi
  echo "made $out/$app_name.app"
}

make_dmg() {
  local app="${1%/}" file="$2" stage size_mb
  case "$file" in *.dmg) ;; *) die "the name of the disk image must end in .dmg: $file" ;; esac
  check_app "$app"
  work_in "$(dirname "$file")"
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
  mv -f "$work/packed.dmg" "$file"
  echo "made $file"
}

make_archive() {
  local app="${1%/}" file="$2" names
  case "$file" in *.app.tar.gz) ;; *) die "the name of the archive must end in .app.tar.gz: $file" ;; esac
  check_app "$app"
  work_in "$(dirname "$file")"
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
  mv -f "$work/packed.app.tar.gz" "$file"
  echo "made $file"
}

[ "$(uname -s)" = Darwin ] || die "this needs a Mac"
[ $# -ge 1 ] || usage
command="$1"
shift
case "$command:$#" in
  app:4) make_app "$@" ;;
  check:1) check "$@" ;;
  dmg:2) make_dmg "$@" ;;
  pack:2) make_archive "$@" ;;
  sign:[1-9]*) sign "$@" ;;
  *) usage ;;
esac
