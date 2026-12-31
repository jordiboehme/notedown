#!/usr/bin/env bash
# Runs the packed Mac app for real, on a clean Mac of GitHub (.github/workflows/app-try.yml).
#
# usage:
#   app-try.sh machine <out>
#       what this Mac allows a script: rights, screen, Keychain, launchd
#   app-try.sh run <packed> <out>
#       the whole try. <packed> has Notedown.app.tar.gz and Notedown.dmg of
#       scripts/macos-app.sh. It goes on after a failure and exits 1 at the end when something
#       was not right. IDLE_SECONDS is the length of the idle measurement (600)
#
# <out> gets screenshots, the trees of the windows, logs and summary.md.
#
# It starts Notedown with the real folders and the real Keychain of the user, so it runs only on a
# hosted runner of GitHub, and only when there is nothing of Notedown yet. All data is made up. The
# notes are the two of tests/fixtures/notes, their text is written here.
#
# shellcheck disable=SC2329 # `check` and `within` call the functions by their names
set -uo pipefail

usage() {
  sed -n '/^# usage:/,/^#$/s/^# \{0,1\}//p' "${BASH_SOURCE[0]}" >&2
  exit 2
}

die() {
  echo "error: $*" >&2
  exit 1
}

case "${1:-}:$#" in
  machine:2) out="$2" ;;
  run:3) out="$3" ;;
  *) usage ;;
esac
[ "$(uname -s)" = Darwin ] || die "this needs a Mac"
if [ "${GITHUB_ACTIONS:-}" != true ] || [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
  die "this runs only on a hosted runner of GitHub: it uses the real folders of the user"
fi
support="$HOME/Library/Application Support/io.github.jordiboehme.notedown"
[ ! -e "$support" ] || die "Notedown was here already"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
mkdir -p "$out" || die "could not make $out"
out="$(cd "$out" && pwd)"
tools="$(mktemp -d)" || die "could not make a folder"
ui="$tools/app-try-ui"
swiftc -O -swift-version 5 -o "$ui" "$root/scripts/ci/app-try-ui.swift" || die "could not build the helper"

# ---------------------------------------------------------------- the machine

machine() {
  sw_vers
  sysctl -n hw.model hw.memsize hw.ncpu
  csrutil status
  spctl --status
  id -un
  launchctl managername
  "$ui" rights
  echo "--- rights that are given (kind, program, answer)"
  local file
  for file in "/Library/Application Support/com.apple.TCC/TCC.db" "$HOME/Library/Application Support/com.apple.TCC/TCC.db"; do
    sudo sqlite3 "$file" 'select service, client, auth_value from access'
  done
  echo "--- Keychain"
  security default-keychain
  security show-keychain-info
  echo "--- a picture"
  screencapture -x "$out/screen.png"
  sips -g pixelWidth -g pixelHeight "$out/screen.png"
  echo "--- windows"
  "$ui" screen
  "$ui" tree "$(pgrep -x Finder)" | head -20
}

if [ "$1" = machine ]; then
  machine 2>&1 | tee "$out/machine.txt"
  exit 0
fi

# ----------------------------------------------------------------- the checks

packed="$(cd "$2" && pwd)" || die "there is no folder $2"
machine >"$out/machine.txt" 2>&1
idle="${IDLE_SECONDS:-600}"
apps=/Applications
app="$apps/Notedown.app"
gui="$app/Contents/MacOS/notedown-app"
cli="$app/Contents/MacOS/notedown"
socket=/tmp/io_github_jordiboehme_notedown_si.sock
login_file="$HOME/Library/LaunchAgents/Notedown.plist"
service=io.github.jordiboehme.notedown
data="$HOME/made-up-notes"
address=http://127.0.0.1:19072
email=mia@example.com
# Only in this variable and on stdin, never in an argument.
password="$(openssl rand -hex 12)"
table="$out/table.txt"
numbers="$out/numbers.txt"
: >"$table"
: >"$numbers"
failed=0
shots=0

part() {
  echo
  echo "=== $(date +%T) $*"
}

row() {
  echo "$1: $2${3:+ ($3)}"
  printf '| %s | %s | %s |\n' "$2" "$1" "${3:-}" >>"$table"
}

# check <what> <command>...: ok when the command says so. Its last line is the detail.
check() {
  local what="$1" said
  shift
  if said="$("$@" 2>&1)"; then
    row ok "$what" "$(tail -n 1 <<<"$said" | cut -c 1-160)"
  else
    failed=1
    row FAIL "$what" "$(tail -n 1 <<<"$said" | cut -c 1-160)"
    shot failed
    return 1
  fi
}

not() { ! "$@"; }

# limited <seconds> <command>...: macOS has no `timeout`.
limited() { perl -e 'alarm shift; exec @ARGV or exit 127' "$@"; }

# note <what> <words>: something to know, neither right nor wrong.
note() { row note "$1" "$2"; }

# within <seconds> <command>...: until it says yes.
within() {
  local until=$((SECONDS + $1))
  shift
  until "$@" >/dev/null 2>&1; do
    if [ "$SECONDS" -ge "$until" ]; then
      echo "not in time: $*"
      return 1
    fi
    sleep 0.2
  done
}

shot() {
  shots=$((shots + 1))
  screencapture -x "$out/$(printf '%02d' "$shots")-$1.png"
}

tree() { "$ui" tree "$(pid)" >"$out/tree-$1.txt" 2>&1; }

# The app that runs, whichever copy it is.
pid() { pgrep -x notedown-app | head -n 1; }
pids() { pgrep -x notedown-app | wc -l | tr -d ' '; }
runs() { [ -n "$(pid)" ]; }
one_runs() { [ "$(pids)" = 1 ] && echo "process $(pid)"; }
is_other() { runs && [ "$(pid)" != "$1" ]; }
is_gone() { ! kill -0 "$1" 2>/dev/null; }

# What the app says goes into a file, as macOS throws it away.
open_app() {
  open --stdout "$out/app-stdout.log" --stderr "$out/app-stderr.log" "$@"
}

says() { "$ui" wait "$(pid)" "$1" "${2:-10}"; }
press() { "$ui" press "$(pid)" "$@"; }

# seek <words>: turns the wheel until the words are in the window, from the top down.
seek() {
  local steps
  says "$1" 2 2>/dev/null && return
  "$ui" scroll "$(pid)" -9000
  sleep 0.5
  for ((steps = 0; steps < 14; steps++)); do
    says "$1" 0.5 2>/dev/null && return
    "$ui" scroll "$(pid)" 200
    sleep 0.5
  done
  says "$1" 1
}

# fill <words> [beside|below]: the first line of stdin becomes the text of the field.
fill() {
  "$ui" focus "$(pid)" "$@" || return 1
  sleep 0.3
  "$ui" key 0 cmd
  "$ui" type
  sleep 0.3
}

# in_tree <expression>: a line of the tree is so.
in_tree() { grep -Eq "$1" <<<"$("$ui" tree "$(pid)")"; }
is_focused() { grep -Eq "$1" <<<"$("$ui" focused "$(pid)")"; }

window() { grep -q "^seen \"$1\"" <<<"$("$ui" windows "$(pid)")"; }
no_window() { ! grep -Eq '^seen "Notedown( Library| Settings)?"' <<<"$("$ui" windows "$(pid)")"; }

click_icon() {
  local at
  at="$("$ui" icon "$(pid)")" || return 1
  # shellcheck disable=SC2086 # two numbers
  "$ui" click $at "$@"
}

# The programs with which macOS asks something.
no_question() {
  local seen
  seen="$("$ui" screen | grep -E '^(SecurityAgent|UserNotificationCenter|CoreServicesUIAgent|universalAccessAuthWarn|Problem Reporter)')"
  [ -z "$seen" ] || {
    echo "macOS asks: $(tr '\n' ' ' <<<"$seen")"
    return 1
  }
}

# close_questions: Escape for what macOS asks, so that the rest can go on.
close_questions() {
  local tries=0
  while ! no_question >/dev/null && [ "$tries" -lt 5 ]; do
    "$ui" key 53
    sleep 1
    tries=$((tries + 1))
  done
}

# allow_network <when>: macOS asks once whether the app may use the local network, and that is the only
# question that may come.
allow_network() {
  local asks
  asks="$(pgrep -x UserNotificationCenter)"
  if [ -n "$asks" ] && "$ui" wait "$asks" "*devices on local networks*" 10; then
    note "$1: macOS asks for the local network" "Allow is pressed"
    shot question-of-macos
    "$ui" press "$asks" Allow
    sleep 1
  fi
  check "$1: macOS asks nothing else" no_question
  close_questions
}

server_answers() {
  local code
  code="$(curl -s -o /dev/null -m 3 -w '%{http_code}' "$address/rest/v1/")"
  [ "$code" != 000 ] && echo "HTTP $code"
}

# Every program of Notedown, with its age and arguments.
ours() { pgrep -lf 'Notedown.app/Contents/MacOS/'; }
nothing_left() {
  local left
  left="$(ours)"
  [ -z "$left" ] || {
    echo "still there: $(tr '\n' ';' <<<"$left")"
    return 1
  }
}

in_json() { plutil -extract "$2" raw -o - "$1" 2>/dev/null; }
json_is() {
  local value
  value="$(in_json "$1" "$2")"
  [ "$value" = "$3" ] && echo "$2 is $value"
}

megabytes() { footprint "$1" 2>/dev/null | sed -n 's/.*Footprint: \(.*\) (.*/\1/p' | head -n 1; }
measure() { echo "$1: $(megabytes "$(pid)")" | tee -a "$numbers"; }

# quit_with <how>...: asks the app to end and waits for it. $took is the time.
took=0
quit_with() {
  local old start
  old="$(pid)"
  start="$(perl -MTime::HiRes=time -e 'print time')"
  "$@" || return 1
  within 30 is_gone "$old" || return 1
  took="$(perl -MTime::HiRes=time -e 'printf "%.1f", time - $ARGV[0]' "$start")"
  echo "after $took s"
}
ask_to_quit() { "$ui" ask-to-quit "$(pid)"; }
ask_for_log_out() { "$ui" ask-to-quit "$(pid)" logout; }

start_again() {
  open_app "$app"
  within 15 runs && within 15 test -S "$socket" && within 30 server_answers && sleep 2
}

ended() {
  check "$1: no program of Notedown is left" within 5 nothing_left
  check "$1: the socket is gone" test ! -e "$socket"
  check "$1: the server is gone" not server_answers
}

open_library() {
  open -n "$app" # a second start shows the small window
  says "Open Library" && press "Open Library" && within 10 window "Notedown Library"
}

# close_window: as Cmd+W does it, for the window in front.
close_window() { "$ui" key 13 cmd; }

# ------------------------------------------------------------------- the try

first_start() {
  part "First start"
  check "the unpacked app is whole" bash "$root/scripts/macos-app.sh" check "$app"
  open_app "$app"
  check "first start: it runs" within 15 one_runs
  check "first start: the icon is in the menu bar" within 10 "$ui" icon "$(pid)"
  check "first start: the settings open by themselves" within 10 window "Notedown Settings"
  sleep 2
  shot first-start
  "$ui" tree "$(pid)" >/dev/null # the first question gets an empty window
  sleep 0.5
  tree first-start
  check "VoiceOver reads the settings" in_tree 'AXButton "General"'
  press OCR
  check "VoiceOver can press a button there" within 5 in_tree '"Model"'
  shot page-ocr
  press Setup
  check "first start: macOS asks nothing" no_question
  check "first start: the config is there" within 5 json_is "$support/config.json" setup.setupShown true
  check "first start: the socket is there" test -S "$socket"
  check "first start: no server without a place" not server_answers
}

# The icon as a person clicks it: the button is down for as long as a finger is.
icon_clicks() {
  part "Clicks on the icon"
  local ms watcher
  close_window
  check "Cmd+W closes the settings" within 5 no_window
  for ms in 0 60 100; do
    "$ui" watch "$(pid)" 4 >"$out/click-$ms-ms.txt" &
    watcher=$!
    sleep 1
    click_icon "$ms"
    check "a click of $ms ms opens the small window" within 2 window Notedown
    shot "click-$ms-ms"
    wait "$watcher"
    check "$ms ms: it stays open" window Notedown
    if window Notedown; then
      click_icon "$ms"
      check "$ms ms: a second click closes it" within 2 no_window
      # At once after it closed.
      click_icon "$ms"
      check "$ms ms: a click right after that opens it" within 2 window Notedown
      "$ui" click 300 400
      check "$ms ms: a click beside it closes it" within 2 no_window
      click_icon "$ms"
      check "$ms ms: and one on the icon right after that opens it" within 2 window Notedown
      "$ui" key 53
      within 2 no_window
    fi
    sleep 1
  done
}

this_mac() {
  part "This Mac, on the page Setup"
  open -n "$app"
  says "Set up" && press "Set up"
  check "Set up opens the page" within 10 window "Notedown Settings"
  check "the folder can be typed" says "Data folder" 10
  printf '%s\n' "$data" | fill "Data folder" below
  shot setup-folder
  press Save
  check "this Mac: the server answers" within 30 server_answers
  check "this Mac: the config names the folder" within 5 json_is "$support/config.json" dataDir "$data"
  check "this Mac: Start at login is on" within 5 test -s "$login_file"
  sleep 3
  allow_network "this Mac"
  shot setup-server
  tree setup-server
}

# made_account: the account is there, whatever way made it, so that the rest can go on.
made_account() { [ -d "$data/accounts/mia" ]; }

log_in() {
  part "Account and login"
  check "the page asks for the account" seek "Create an account"
  press "Create an account"
  sleep 1
  printf '%s\n' "$email" | fill "E-mail" beside
  seek "Repeat the password"
  printf '%s\n' "$password" | fill "Password" beside
  printf '%s\n' "$password" | fill "Repeat the password" beside
  shot setup-account
  seek "Create account"
  press "Create account"
  check "login: the page says so" says "*Logged in as mia*" 20 || seek "*Logged in as mia*"
  shot setup-logged-in
  check "the account is on the disk" made_account
  check "login: the Keychain has it" security find-generic-password -s "$service" -a "local|mia"
  check "login: macOS asks nothing" no_question
  close_questions
  check "the connection is checked" seek "*The server answers, and the login works*"
  shot setup-connection
  "$ui" listen "$(pid)" 8 >"$out/said-settings.txt" 2>&1 &
  local listener=$!
  sleep 1
  press "Check again"
  wait "$listener"
  check "VoiceOver says the result once" once "$out/said-settings.txt" "Checked. The answers above are new."
  check "the OCR runs" within 10 test -n "$(pgrep -f "$cli pipeline")"
}

once() {
  local times
  times="$(grep -cF "$2" "$1")"
  echo "$times times"
  [ "$times" = 1 ]
}

# back_up <name>: a backup of the made-up Supernote, until the page says what it has.
back_up() {
  seek "Make a backup" && press "Make a backup"
  if says "Check the backup" 10 2>/dev/null; then press "Check the backup"; fi
  check "$1: the backup is made and checked" seek "*Backup made today*"
  shot "$1"
}

import() {
  part "Import from a made-up Supernote"
  local device="$tools/supernote" server
  mkdir -p "$device"/{Note,MyStyle,Document,EXPORT,SCREENSHOT,INBOX}
  /usr/bin/python3 -I "$root/scripts/ci/made-up-supernote.py" "$device" 8089 >/dev/null 2>"$out/supernote.log" &
  server=$!
  check "the page asks for the Supernote" seek "Supernote address"
  printf 'http://127.0.0.1:8089\n' | fill "Supernote address"
  shot setup-address
  back_up empty-supernote
  check "an empty Supernote has a button of its own" seek "My Supernote is empty"
  press "My Supernote is empty"
  check "it asks for the digests" seek "My Supernote has no digests"
  shot setup-digests
  press "My Supernote has no digests"
  check "the empty Supernote is imported" seek "*The Supernote is imported*"
  check "the server answers after it" within 30 server_answers
  shot setup-imported

  cp "$root/tests/fixtures/notes/test2.note" "$device/Note/Two drawings.note"
  # Its head opens the step when it is done.
  seek "Import again" || press "*Back up and import the Supernote"
  check "it can be done again" seek "Import again"
  press "Import again"
  sleep 1
  back_up supernote-with-a-note
  check "it says what it found" seek "*Note: 1 file*"
  seek Import && press Import
  check "it asks for the digests again" seek "My Supernote has no digests"
  press "My Supernote has no digests"
  check "the note of the Supernote is imported" seek "*The Supernote is imported*"
  check "it is on the server" test -n "$(find "$data" -name 'Two drawings.note' | head -n 1)"
  check "the server answers after the import" within 30 server_answers
  allow_network import
  shot setup-done
  tree setup-done
  kill "$server"
  if ! made_account; then
    printf '%s\n' "$password" |
      "$cli" cloud account --data "$data" add mia --email "$email" --password-stdin >"$out/account.txt" 2>&1
  fi
  close_window
  check "the settings close" within 5 no_window
}

# put <file> <name>: as a person pushes a note with the program.
put() {
  "$cli" cloud put "$root/tests/fixtures/notes/$1" --data "$data" --account mia \
    --to NOTE/Note --name "$2" >>"$out/put.txt" 2>&1
}

# The model of the OCR has 3.6 GB, so the text comes from here. The file is the one that the pipeline
# made for the note, which stands still in a pause.
give_text() {
  /usr/bin/python3 -I - "$data/pipeline/mia/notes" "$1" "$2" <<'PY'
import json, os, pathlib, sys

folder, title, text = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3]
for file in folder.glob("*.json"):
    note = json.loads(file.read_text())
    if note["title"] != title:
        continue
    page = note["pages"][0]
    page["blocks"] = [{"id": "b1", "label": "Text", "bbox": [100, 100, 900, 300], "text": text}]
    page["seq"], page["state"] = 1000, "done"
    new = file.with_suffix(".tmp")
    new.write_text(json.dumps(note))
    os.replace(new, file)
    sys.exit()
sys.exit(f"the pipeline has no note {title}")
PY
}

# The tree has the number of the notes in the name, the picture has it beside it.
all_notes() { press "All notes,*" 2>/dev/null || press "All notes" left; }
new_notes() { press "New,*" 2>/dev/null || press New left; }

# What another program reads of the library, as VoiceOver does.
voice_over() {
  local cover
  check "VoiceOver reads the library" within 3 in_tree 'AXTextField "Search"'
  "$ui" focus "$(pid)" Search
  check "VoiceOver knows where the keyboard is" within 3 is_focused 'AXTextField "Search"'
  "$ui" dock "$(pid)" "Notedown Library" on
  check "the library is in the Dock" within 5 no_window
  new_notes
  check "VoiceOver can press there" within 5 in_tree '"New notes"'
  all_notes
  check "and reads what comes" within 5 not in_tree '"New notes"'
  "$ui" dock "$(pid)" "Notedown Library" off
  check "it comes back" within 5 window "Notedown Library"
  "$ui" cover 15 &
  cover=$!
  sleep 2
  new_notes
  check "VoiceOver can press in a covered window" within 5 in_tree '"New notes"'
  all_notes
  check "and reads what comes there" within 5 not in_tree '"New notes"'
  kill "$cover"
}

notes() {
  part "Notes"
  put test1.note "Garden plan.note"
  check "a note is pushed" grep -q . "$out/put.txt"
  click_icon
  check "a click on the icon opens the small window" says "Open Library" 5
  sleep 2
  shot small-window
  tree small-window
  click_icon
  check "the click after it closes the window" within 5 no_window

  click_icon right
  sleep 1
  shot icon-menu
  tree icon-menu
  press "Until I Resume"
  check "the menu of the icon pauses the OCR" within 10 test -n "$(within 10 has_pause && echo yes)"
  "$ui" key 53
  "$ui" key 53

  open_library
  check "the library opens" within 10 window "Notedown Library"
  all_notes
  sleep 2
  shot library
  tree library
  voice_over
  press Note left
  check "the pushed note is in the library" says "Garden plan*" 15
  check "so is the one of the import" says "Two drawings*" 5
  put test1.note "Old list.note"
  check "another one comes while the library is open" says "Old list*" 30
  shot library-notes
  tree library-notes

  check "the pipeline knows the note" within 60 give_text "Garden plan" "Plant the tomatoes beside the shed"
  new_notes
  check "a note with text is new" says "Garden plan*" 15
  printf 'tomatoes\n' | fill Search
  check "the search finds the text" says "*beside*" 15
  sleep 1
  shot search
  tree search
  press "Garden plan*" left
  check "the note opens" says "Page 1 of*" 10
  sleep 3
  shot note
  tree note
  measure "memory with the library and a note open"

  press More
  says "Save as PDF..." 5
  press "Save as PDF..."
  check "the dialog for the PDF opens" within 15 has_sheet
  check "VoiceOver reads the window below it too" in_tree 'AXTextField "Search"'
  sleep 1
  shot save-dialog
  "$ui" key 36
  check "the PDF is written" within 30 is_pdf
  shot after-pdf
  check "notes: macOS asks nothing" no_question
  close_questions
  close_window
  check "the library closes" within 5 no_window
  sleep 10
  measure "memory 10 s after the library closed"
}

has_pause() { in_json "$support/config.json" ocrPause >/dev/null; }
has_sheet() { grep -Eq 'AXSheet|AXSavePanel|"Save As:"' <<<"$("$ui" tree "$(pid)")"; }
is_pdf() {
  local file
  file="$(find "$HOME/Downloads" "$HOME/Documents" "$HOME/Desktop" -name '*.pdf' | head -n 1)"
  [ -n "$file" ] && [ "$(head -c 5 "$file")" = "%PDF-" ] && echo "${file#"$HOME"/}"
}

second_start() {
  part "Second start"
  local first
  first="$(pid)"
  open -n "$app"
  check "a second start shows the small window" says "Open Library" 10
  check "and ends" within 10 one_runs
  check "the first one stays" test "$(pid)" = "$first"
  "$ui" key 53
  check "Escape closes the small window" within 5 no_window
  check "a start in the Terminal ends well" limited 20 "$gui"
  "$ui" key 53
  open "$app"
  check "a click in the Finder shows the small window" says "Open Library" 10
  "$ui" key 53
}

quit_and_start() {
  part "Quit"
  check "quit" quit_with ask_to_quit
  ended quit
  start_again
  check "it starts again" one_runs
  check "the login is still there" has_login
  check "start: macOS asks nothing" no_question

  local old
  old="$(pid)"
  ask_to_quit
  "$gui" >>"$out/app-stdout.log" 2>>"$out/app-stderr.log" &
  check "a start while the first one quits takes its place" within 30 is_other "$old"
  check "only one runs then" within 20 one_runs
  check "its server answers" within 30 server_answers

  old="$(pid)"
  kill -9 "$old"
  check "after a kill the server ends too" within 20 nothing_left
  start_again
  check "it starts after a kill" one_runs
  check "its server answers" within 30 server_answers
}

has_login() {
  open_library >/dev/null || return 1
  press Note left
  says "Garden plan*" 15 || return 1
  close_window
  within 5 no_window
}

at_login() {
  part "Start at login"
  check "the file is a good one" plutil -lint "$login_file"
  check "it names this app" json_is "$login_file" ProgramArguments.0 "$gui"
  check "it starts at login" json_is "$login_file" RunAtLoad true
  quit_with ask_to_quit
  launchctl bootstrap "gui/$(id -u)" "$login_file"
  check "launchd starts the app" within 20 one_runs
  check "login: the server answers" within 30 server_answers
  check "login: no window opens" no_window
  sleep 30
  measure "memory before a window was open, 30 s after the start"
  check "login: macOS asks nothing" no_question
  part "$idle s of rest"
  rest
  check "launchd: quit" quit_with ask_to_quit
  sleep 5
  check "launchd does not start it again" not runs
  ended launchd
  launchctl bootout "gui/$(id -u)/Notedown"
}

rest() {
  local one measures=()
  for one in "app:$(pid)" "server:$(pgrep -f "$cli serve")" "OCR:$(pgrep -f "$cli pipeline")"; do
    if [ -n "${one#*:}" ]; then
      bash "$root/scripts/app-idle.sh" "${one#*:}" "$idle" >"$out/idle-${one%%:*}.txt" 2>&1 &
      measures+=($!)
    fi
  done
  [ "${#measures[@]}" = 0 ] || wait "${measures[@]}"
  for one in "$out"/idle-*.txt; do
    {
      echo "--- $(basename "$one" .txt)"
      cat "$one"
    } | tee -a "$numbers"
  done
}

# The library as it is without VoiceOver: nothing asks for its tree.
open_at_rest() {
  part "The library at rest"
  start_again
  export APP_TRY_NO_TREE=1
  click_icon
  says "Open Library" 5 && press "Open Library"
  check "the library opens without VoiceOver" within 10 window "Notedown Library"
  sleep 15
  measure "memory with the library open"
  {
    echo "--- idle-library"
    bash "$root/scripts/app-idle.sh" "$(pid)" 60 2>&1
  } | tee -a "$numbers"
  unset APP_TRY_NO_TREE
  quit_with ask_to_quit
}

log_out_of_mac() {
  part "Log out"
  start_again
  open_library
  check "log out with the library open" quit_with ask_for_log_out
  ended "log out"
  start_again
  open_library
  press Note left
  says "Garden plan*" 15
  press "Garden plan*" left
  says "Page 1 of*" 10
  press More
  says "Save as PDF..." 5
  press "Save as PDF..."
  within 15 has_sheet
  sleep 1
  shot log-out-with-a-dialog
  check "log out with an open dialog" quit_with ask_for_log_out
  ended "log out with a dialog"
}

other_places() {
  part "Disk image"
  local volume="$tools/volume" away="$HOME/Downloads/Notedown.app"
  mkdir "$volume"
  hdiutil attach -quiet -nobrowse -mountpoint "$volume" "$packed/Notedown.dmg"
  open_app "$volume/Notedown.app"
  check "it starts out of the disk image" within 20 one_runs
  within 30 server_answers
  check "the file for the login still names the other copy" json_is "$login_file" ProgramArguments.0 "$gui"
  shot disk-image
  check "disk image: quit" quit_with ask_to_quit
  hdiutil detach -quiet "$volume"

  part "Downloads, with the mark of a browser"
  ditto "$app" "$away"
  xattr -w com.apple.quarantine "0083;$(printf '%x' "$(date +%s)");Safari;$(uuidgen)" "$away"
  note "what macOS says of the marked app" "$(spctl --assess --type execute -vv "$away" 2>&1 | tr '\n' ' ' | sed "s|$HOME|~|g")"
  # It does not come back as long as macOS asks.
  limited 20 open "$away" 2>"$out/open-marked.txt"
  shot downloads
  note "windows after the start of the marked app" "$("$ui" screen | sort -u | tr '\n' ' ')"
  note "the marked app runs" "$(runs && echo yes || echo no)"
  if runs; then
    note "from" "$(ps -o comm= -p "$(pid)" | sed -E 's|/private/var/folders/.*/AppTranslocation/|AppTranslocation/|')"
    quit_with ask_to_quit
  fi
  close_questions
}

# No password and no token, neither here nor in what macOS keeps.
no_secret() {
  local found
  found="$(grep -rlaE -f "$tools/secrets" "$@")"
  [ -z "$found" ] || {
    echo "a secret is in: $(tr '\n' ' ' <<<"$found")"
    return 1
  }
}

logs() {
  part "Logs"
  limited 150 log show --last 90m --style compact --predicate 'process == "notedown-app" OR process == "notedown"' >"$out/macos.log" 2>&1
  check "no crash report" no_crash
  printf '%s\n%s\nndt1\\.[A-Za-z0-9_-]+\n' "$password" "$(md5 -q -s "$password")" >"$tools/secrets"
  printf 'x%sx\n' "$password" >"$tools/planted"
  check "the search for secrets finds one" not no_secret "$tools/planted"
  # A file with one does not go into the artifact.
  check "no secret in the logs of this run" no_secret "$out" ||
    grep -rlaE -f "$tools/secrets" "$out" | while IFS= read -r one; do rm "$one"; done
  check "no secret in the logs of Notedown" no_secret "$HOME/Library/Logs" "$support"
  if [ -d "$data/logs" ]; then check "no secret in the logs of the server" no_secret "$data/logs"; fi
}

no_crash() {
  local found
  found="$(find "$HOME/Library/Logs/DiagnosticReports" /Library/Logs/DiagnosticReports -iname '*notedown*' 2>/dev/null)"
  [ -z "$found" ] || {
    while IFS= read -r one; do cp "$one" "$out/"; done <<<"$found"
    echo "$found"
    return 1
  }
}

summary() {
  {
    echo "## The app on a Mac of GitHub"
    echo
    echo "macOS $(sw_vers -productVersion), $(sysctl -n hw.model)"
    echo
    echo "| What | Result | |"
    echo "|---|---|---|"
    cat "$table"
    echo
    echo '```'
    cat "$numbers"
    echo '```'
  } >"$out/summary.md"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then cat "$out/summary.md" >>"$GITHUB_STEP_SUMMARY"; fi
}

tar -xzf "$packed/Notedown.app.tar.gz" -C "$apps" || die "could not unpack the app"
first_start
icon_clicks
this_mac
log_in
import
notes
second_start
quit_and_start
at_login
open_at_rest
log_out_of_mac
other_places
logs
summary
exit "$failed"
