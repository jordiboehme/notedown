#!/usr/bin/env bash
# Usage: released-app-workspace.sh cut <app>
#        released-app-workspace.sh check <app> <old lock file>
#
# The workspace in app/src-tauri holds the released app, its core and crates
# that are not in a release yet. cargo metadata joins the features of all
# members, so an SBOM made with all of them names crates that the released app
# does not have. The release therefore takes the others out for a moment.
#
# cut:   sets the workspace members in <app>/Cargo.toml to the core alone,
#        whatever else is listed. Fails when the app or its core uses one of
#        the crates taken out (a path in its Cargo.toml): then it is part of
#        the release and belongs into `released` below.
# check: after cargo ran, compares <app>/Cargo.lock with the lock file from
#        before. Crates may be gone, but no crate or version may be new.
#
# Exit 1 with an ::error:: line for each problem. Needs perl.
set -euo pipefail

# The members that are part of the released app.
released=(core)

die() {
  echo "::error::$1" >&2
  exit 1
}

cut_members() {
  local app="$1" list crate path dir bad=0
  app="$(cd "$app" && pwd -P)"
  list="$(printf '"%s", ' "${released[@]}")"
  LIST="${list%, }" perl -0pi -e '
    s/^(\[workspace\][^\n]*\n(?:(?!\[)[^\n]*\n)*?)members\s*=\s*\[[^\]]*\]/$1members = [$ENV{LIST}]/m or exit 1
  ' "$app/Cargo.toml" || die "$app/Cargo.toml has no list of workspace members"
  for crate in "${released[@]}"; do
    [ -f "$app/$crate/Cargo.toml" ] || die "$app/$crate/Cargo.toml is missing"
  done

  for crate in . "${released[@]}"; do
    while IFS= read -r path; do
      dir="$(cd "$app/$crate/$path" 2>/dev/null && pwd -P)" || continue
      case "$dir" in
        "$app") continue ;;
        "$app"/*) ;;
        *) continue ;;
      esac
      [ -f "$dir/Cargo.toml" ] || continue
      if ! printf '%s\n' "${released[@]/#/$app/}" | grep -xF "$dir" >/dev/null; then
        echo "::error::$crate/Cargo.toml uses ${dir#"$app"/}, so it is part of the released app: add it to \`released\` in released-app-workspace.sh" >&2
        bad=1
      fi
    done < <(sed -nE 's/^[^#]*path[[:space:]]*=[[:space:]]*"([^"]*)".*/\1/p' "$app/$crate/Cargo.toml")
  done
  return "$bad"
}

# "name version" of every crate in a lock file.
crates() {
  awk '
    /^name = / { name = $3 }
    /^version = / && name != "" { print name, $3; name = "" }
  ' "$1" | LC_ALL=C sort -u
}

check_lock() {
  local new
  [ -n "$(crates "$2")" ] || die "$2 lists no crate"
  [ -n "$(crates "$1/Cargo.lock")" ] || die "$1/Cargo.lock lists no crate"
  new="$(LC_ALL=C comm -13 <(crates "$2") <(crates "$1/Cargo.lock"))"
  [ -z "$new" ] || die "$1/Cargo.lock has crates that were not in it before: ${new//$'\n'/, }"
}

case "${1:-} $#" in
  "cut 2") cut_members "$2" ;;
  "check 3") check_lock "$2" "$3" ;;
  *) die "usage: released-app-workspace.sh cut <app> | check <app> <old lock file>" ;;
esac
