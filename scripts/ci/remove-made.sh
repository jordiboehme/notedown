#!/usr/bin/env bash
# Sourced by scripts that make a folder of their own and delete it again.
#
# remove_made <made> <path>
#   Deletes <path>, which must be <made>, the folder that the script made
#   itself (mktemp -d), or something inside it. An empty path, a path that is
#   not absolute, one with "..", and one anywhere else is refused with a line
#   on stderr and exit status 1, and nothing is deleted. A path that does not
#   exist is fine.
remove_made() {
  local made="${1:-}" path="${2:-}" each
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
  case "$path" in
    "$made" | "$made"/?*) rm -rf -- "$path" ;;
    *) echo "error: not deleted, $path is not in $made" >&2; return 1 ;;
  esac
}
