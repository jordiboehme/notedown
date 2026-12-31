#!/usr/bin/env bash
# Sourced by scripts that make a folder of their own and delete it again.
#
# made="$(make_made [template])"
#   Makes a new folder (mktemp -d) and prints its path. A file in it, .made-by,
#   holds a random mark that only this run knows.
#
# remove_made <made> <path>
#   Deletes <path>, which must be <made> or something inside it. A <path> that
#   is a link goes away itself, its target stays. A path that does not exist
#   is fine. Else nothing is deleted, a line on stderr says why, and the exit
#   status is 1.
#
# It protects against mistakes in the script that calls it:
#   - an empty path, one that is not absolute, one with ".."
#   - a path outside of <made>
#   - a link as <made>, or a link on the way from <made> to <path>
#   - a folder that this run did not make: one that was there before, or one
#     of another run
# It does not protect against another program of the same user that changes the
# folder or puts a link into it between the look and the delete, or that reads
# the mark and copies it. It cannot tell what somebody else put into <made>:
# that is deleted with it. A disk that is mounted in <made> has to be detached
# first.

# Set here and never taken from the environment.
made_mark="$(od -An -N 16 -t x1 /dev/urandom | tr -d ' \n')"

make_made() {
  local made
  made="$(mktemp -d "$@")" || return 1
  [ -n "$made" ] || return 1
  if ! printf '%s\n' "$made_mark" >"$made/.made-by"; then
    rm -f -- "$made/.made-by"
    rmdir "$made"
    return 1
  fi
  printf '%s\n' "$made"
}

remove_made() {
  local made="${1:-}" path="${2:-}" each
  # "link/" is the target of the link, "link" is the link.
  while [[ "$made" == */ ]]; do made="${made%/}"; done
  while [[ "$path" == */ ]]; do path="${path%/}"; done
  for each in "$made" "$path"; do
    case "$each" in
      '') echo "error: not deleted, the path is empty" >&2; return 1 ;;
      */../* | */..) echo "error: not deleted, there is a .. in it: $each" >&2; return 1 ;;
      /?*) ;;
      *) echo "error: not deleted, not a full path: $each" >&2; return 1 ;;
    esac
  done
  if [ -L "$made" ] || [ ! -d "$made" ]; then
    echo "error: not deleted, there is no folder $made" >&2
    return 1
  fi
  each="$made/.made-by"
  if [ -z "$made_mark" ] || [ -L "$each" ] || [ ! -f "$each" ] || [ "$(cat "$each")" != "$made_mark" ]; then
    echo "error: not deleted, this run did not make $made" >&2
    return 1
  fi
  case "$path" in
    "$made" | "$made"/?*) ;;
    *) echo "error: not deleted, $path is not in $made" >&2; return 1 ;;
  esac
  each="$path"
  while [ "${#each}" -gt "${#made}" ]; do
    each="$(dirname "$each")"
    if [ "${#each}" -gt "${#made}" ] && [ -L "$each" ]; then
      echo "error: not deleted, $each is a link on the way to $path" >&2
      return 1
    fi
  done
  rm -rf -- "$path"
}
