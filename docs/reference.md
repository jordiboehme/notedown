# Reference

This page has the details that the [README](../README.md) leaves out: the install from source, every
option of `convert` and `render`, when Notedown skips or overwrites a file, the output format and the
Private Cloud in short. For the setup step by step, see the [getting started guide](getting-started.md).

## Install

Ready-made packages for macOS and Linux are in [Install](install.md). To build it from source, use the
Rust toolchain that `rust-toolchain.toml` names (rustup picks it up by itself):

```sh
git clone https://github.com/jordiboehme/notedown.git
cd notedown
cargo install --path crates/notedown
```

Homebrew comes with the first release.

For a sync server without the OCR part (a NAS or a Raspberry Pi), add `--no-default-features`. See
[the server on another machine](getting-started.md#the-server-on-another-machine).

On macOS the model runs on the GPU with Metal automatically. On Linux the build needs `cmake` and a C++
compiler, and inference runs on the CPU.

Then download the OCR model once (about 3.6 GB, checked against pinned SHA-256 sums):

```sh
notedown model pull
```

The files go to `~/Library/Caches/notedown/models` on macOS and `$XDG_CACHE_HOME/notedown/models` on
Linux. Set `NOTEDOWN_MODEL_DIR` to use another folder. There are four files:

- `Qwen3.5-4B-Q4_K_M.gguf` and `mmproj-F16.gguf`: Qwen3.5-4B reads the text and the drawings
  (Qwen team, Alibaba Cloud, Apache-2.0);
- `pp-doclayoutv3.safetensors`: PP-DocLayoutV3 finds the drawings on a page;
- `pp-ocrv6-small-det.onnx`: PP-OCRv6 finds the text lines. Both are by the PaddlePaddle Authors,
  Apache-2.0.

Each file is pinned to a Hugging Face revision. `notedown model pull` shows the licences before it
starts. `notedown model path` shows the folder and the four files (`cache:`, `model:`, `mmproj:`,
`layout:` and `lines:`), and `notedown model verify` checks all four.

A pull that stops (you end it, or the connection breaks) keeps what it has. The next
`notedown model pull` continues from there. Run only one pull at a time.

`notedown model pull --json` is for apps. Its first line on stdout names the licences, as lines
and per file with the model it belongs to and the page of that model:
`{"licences": ["<line>", ...], "files": [{"file": "<name>", "model": "<model>", "page": "<url>",
"licence": "<licence>", "licensor": "<licensor>"}, ...]}`. Then it prints one JSON line per progress step:
`{"file": "<name>", "done": <bytes>, "total": <bytes>}`. The last line is `{"ready": "<path>"}`.
An error is plain text on stderr, and the exit code is not 0. With `--licences-only` it prints the
licences and stops before the download.

Notedown 0.1 used other model files (about 3.4 GB). Notedown does not delete them on its own.
`notedown model clean-old` deletes them, and only them. The Mac app offers a button for it when they
are still there.

## Convert and render

```sh
# one file, the Markdown file is written next to it
notedown convert "Test 2.note"

# a whole folder, searched recursively, written under another folder
notedown convert ~/Supernote/Note --out ~/notes-md

# also save the page images and link them in the Markdown
notedown convert "Test 2.note" --images

# also write <name>.debug.json with the raw OCR output and metadata
notedown convert "Test 2.note" --debug

# only render the pages as PNG images (no OCR)
notedown render "Test 2.note" --out pages
```

`render` writes `<name>-page-001.png`, `<name>-page-002.png` and so on. The template (ruled lines or
grid) is left out because it confuses OCR; add `--keep-template` to keep it, in `render` and in
`convert`.

`render` takes more options:

- `--page N` renders only page N (1-based). Repeat it for more pages; a page given twice is rendered
  once. `--page` cannot be combined with `--pdf`.
- With or without `--page`, each path is printed on its own line as soon as the PNG is written. A page
  that fails (for example a number past the end) prints `error: page N: <reason>` on stderr and the
  run goes on with the next page. The exit code is 1 at the end if any page failed.
- `--info` renders nothing and writes no file. It prints one JSON line with the pages of the note,
  for example `{"pages":[{"id":"P1","landscape":false}]}`. `id` is the page id that the pipeline's
  store uses: the `PAGEID` of the page, `position:<n>` (0-based) for a page without one, and
  `<id>#2`, `<id>#3` for a second and third page with the same id. `landscape` is true for a page in
  landscape orientation. `--info` cannot be combined with `--pdf`, `--page`, `--out` or
  `--keep-template`.
- `--allow-unknown-version` opens a note of a newer format version, as `convert` does.
- The file name does not need the `.note` extension, because the format is read from the file itself.

Other `convert` options: `--force`, `--model GGUF`, `--mmproj GGUF`, `--max-tokens N` (default 4096),
`--threads N` and `--allow-unknown-version`.

### Skipping and overwriting

A file is skipped when its `.md` already exists and the front matter has the same source checksum, the
same model and the same Notedown major version. The model is not even loaded when every file is
skipped.

A new OCR model counts as a change. Notedown 0.2 reads with a new OCR, so `notedown convert` reads a
`.md` file that Notedown 0.1 wrote again on its next run. This takes a while on a big folder (about
30 s per page on an Apple silicon Mac). The server works differently: it keeps the text of pages that
the old OCR read and reads a page again only when the page changes.

A `.md` file from an older Notedown has a front matter without `type`. When its source checksum, model
and major version still match, Notedown only replaces the front matter with the new one and keeps the
text below it byte for byte. No OCR runs for this and the model isn't loaded. The run prints "updated
the header of ..." for each such file. `generated` keeps the old version and time, `source_date` and
`last_modified` come from the source file as it is now.

The same header-only update runs when the text is current but the source file moved or only its time
changed, so `resource`, `source_date` and `last_modified` are right again. A header-only update keeps
the links in the old text as they are. Use `--force` to convert the file again and rewrite them.

Other tools may change the front matter of a converted file, for example Crystalline when it writes the
note back or adds a `verified` key. Notedown still knows the file as its own as long as `generated.by`
starts with `notedown/`. Keys that Notedown doesn't know are kept and written after its own keys when
Notedown writes the file again, together with comment lines. Notedown's own keys (like `tags` or
`title`) get Notedown's values again. A file with CRLF line endings keeps them.

Notedown never overwrites a `.md` file it did not write itself. Such a file counts as a failure (exit
code 1) and the error is printed.

`--force` does both: it converts files that are up to date again, and it replaces a `.md` file that
Notedown did not write.

When Notedown searches a folder, it skips what it writes itself: `<name>.assets/` folders, the `--out`
folder and `<name>-page-NNN.png` images next to `<name>.note`. Hidden files and symbolic links to
folders are skipped too.

One failing file does not stop the run. The exit code is 1 if any file failed and 2 for wrong usage.

## Output format

Every `.md` file is a concept document of the
[Open Knowledge Format](https://github.com/GoogleCloudPlatform/knowledge-catalog/tree/main/okf) (OKF
v0.2), so a folder of converted notes is an OKF bundle. Crystalline reads it as it is.

```markdown
---
type: note
title: "Test 2"
description: "Handwritten Supernote note, 1 page, read by OCR."
resource: "Test 2.note"
tags: [supernote]
generated: { by: notedown/<version>, model: "pagevision qwen3.5-4b Q4_K_M", at: 2026-10-05T23:10:00Z }
source_date: 2026-10-05
sources:
  - { id: note, resource: "Test 2.note", last_modified: 2026-10-05T22:55:35Z }
status: stable
source_sha256: "<hex>"
file_id: "F20261005225535133622IHP5FqtIJoxD"
pages: 1
keywords: []
links:
  - { page: 1, target_file_id: "F20240708174639550429bHksqaP2wKQ8", target_path: "/storage/emulated/0/Note/Bike.note", target_md: "Bike.md" }
---

<a id="page-1"></a>
## Page 1
<!-- page_id: P20261005225535142460xFi05hBOdWD6 -->

![Page 1](Test%202.assets/page-001.png)

This note is without real-time recognition.

Links: [Bike](Bike.md)
```

The keys of the front matter:

- `type` is always `note`, also for a PNG page.
- `title` is the name of the source file without its extension.
- `description` says what the file is: a note with its number of pages, or a single PNG page.
- `resource` is the source file, relative to the folder of the `.md` file. It works with and without
  `--out`, and also when `--out` is a symbolic link.
- `tags` is always `[supernote]`.
- `generated` says who wrote the text and when: `by` is Notedown with its version, `model` the OCR
  model and `at` the time of the conversion in UTC. The model is `pagevision qwen3.5-4b Q4_K_M`, or
  the file name of `--model` without its extension. A file that Notedown 0.1 wrote names its old
  model here.
- `source_date` is the day the source file was last changed, in local time.
- `sources` names the source file once more, with `last_modified`, the time it was last changed in
  UTC. When that time can't be read, `source_date` and `last_modified` are left out.
- `status` is `draft` when a page hit the token limit and its text may be cut off. Otherwise it's
  `stable`.
- `source_sha256` is the checksum of the source file. Notedown uses it to skip files that didn't
  change.
- `file_id` is the `FILE_ID` of the note. A PNG page has none.
- `pages` is the number of pages.
- `keywords` lists the keywords of the note as `p<page>: <text>`.
- `links` and `digests` are described below.

OKF reserves the names `index.md` and `log.md`. A source named `index` or `log` (in any case) keeps its
extension in the name of the `.md` file: `index.note` becomes `index.note.md` and `Log.png` becomes
`Log.png.md`. Links to such a note use that name. An `index.md` or `log.md` that an older Notedown
wrote for the same note stays where it is and is no longer updated. The run prints a warning that names
it, so you can delete it.

Text values are written in double quotes, so no YAML reader takes a name like `2024` or `yes` for a
number or a yes/no value. Dates, times and numbers are written without quotes.

Every page starts with an `<a id="page-N"></a>` anchor, so links to a page inside the same note work
as `#page-N`. The image line and the `<name>.assets/` folder appear only with `--images`. A page that
hit the token limit gets `<!-- notedown: truncated -->`. Drawn diagrams that the model reads as Mermaid
become `mermaid` code blocks. When the model also describes the diagram, the description follows as a
`>` blockquote. When the Mermaid block of a diagram does not parse, the diagram becomes a
`> Diagram: ...` blockquote with the model's description. When the page reading gives no block for a
diagram at all, the blockquote is the fixed text
`> Diagram: A diagram that the page reading did not return.` A drawing that is not a diagram becomes
a `> Sketch: ...` blockquote.

Links to other notes are listed in a `Links:` line at the end of the page. `links:` in the front
matter keeps each link to another note: `target_file_id` is the `FILE_ID` of the target note,
`target_path` its path on the device and `target_md` the generated Markdown file, relative to this
one. `target_md` is missing when the target note was not converted (yet); the `Links:` line then shows
the name and the device path instead of a link.

A note digest is a text box that the Supernote device created from selected handwriting and linked to
a digest. `digests:` in the front matter lists each such text box: `page` (1-based), `digest_id`,
the `text` of the box and its `rect` as `left,top,width,height` in page pixels. The text is also
part of the page text from the OCR, so the Markdown body does not change. The annotation of the digest
itself is stored outside the `.note` file and is not available to Notedown. The key is left out when
a note has no digests.

## Private Cloud

Notedown can run a small server that the Supernote Nomad accepts as its Private Cloud. It stores your
files as real files in a data folder and writes every change to a journal.

- Protect mode is on by default. The server refuses every file request until `notedown cloud import`
  has filled the account, and it keeps a recycle bin for every delete and overwrite.
- The server prunes the recycle bin about once an hour while it runs. For each file it keeps the 3
  newest old versions, the version the file had at the end of each of the last 7 days and at the end
  of each of the last 12 months. A deleted file's versions are removed 90 days after the delete. See
  `server.toml` and `notedown cloud recycle prune --dry-run`.
- `notedown cloud put` adds a file from the computer. Notedown then tells the connected devices to sync.
  With "Auto Sync" on, the file usually arrives a few seconds later. If it doesn't, start a manual sync.
- `notedown cloud journal tail` prints the changes as JSON lines.
- `notedown serve --refuse-sync` refuses every sync and exchanges no files. It's for recording the
  protocol only.
- Digests (with groups and handwritten comments) and to-dos sync too. They're stored as JSON files
  and every change goes to the journal. `notedown cloud import-app-data` fills the digests from the
  device's `.snbak` backup first (the backup holds no to-dos). Until then the device shows "App Data
  Sync Failed" and only the files sync.

Read the [getting started guide](getting-started.md) before you switch a device. It covers the
backup, the import, the first sync, daily use, the way back and troubleshooting. The protocol is
documented in the [sync protocol](sync-protocol.md).

### Device backup for apps

`notedown cloud backup-device <url> <folder> --json` prints JSON lines on stdout instead of the
text lines. A progress line is `{"files": <n>, "bytes": <n>, "path": "<last file>"}`: the running
totals, at most every 250 ms. The newest totals are always printed before the report line. The last
line is `{"report": {...}}` with the content of `backup.json`, also when the run ends with errors.
Then the exit code is 1 and stderr holds one line `error: <sentence>`. When the backup cannot start,
only the error line comes. The total is not known up front, so there is no percentage.

### Import for apps

`notedown cloud import` and `notedown cloud import-app-data` take `--json` too. Every line is one
JSON object on stdout with camelCase keys. When the exit code is 1, stderr holds exactly one line
`error: <sentence>`. A scan error reads `error: the backup cannot be imported completely`.

`cloud import --dry-run --json` prints one line:
`{"dryRun": {"folders": [{"source", "target", "files", "folders", "bytes"}], "skipped": [{"path",
"reason"}], "errors": ["..."], "filesPresent": <n>, "files": <n>, "bytes": <n>, "needsReplace":
<bool>}}`. `reason` is the text the dry run prints. `needsReplace` is true when the account holds
files and `--replace` is not given. The line comes first, then exit 1 when `errors` is not empty or
the backup holds no files without `--allow-empty`.

`cloud import --json` prints progress lines `{"phase": "recycling", "files": <n>}` (with
`--replace`), `{"phase": "importing", "done": <n>, "total": <n>}` (every 100 files and once at the
end) and `{"phase": "verifying"}`. The last line is
`{"imported": {"files", "bytes", "foldersCreated", "replaced"}}`. A refused import prints only the
error line.

`cloud import-app-data [--dry-run|--empty] --json` prints one line:
`{"appData": {"dryRun": <bool>, "digests", "groups", "marks", "leftToDevice": [...],
"withoutGroup": [...], "skipped": [...], "replaced"}}`. `replaced` counts the cleared digest
records. `--empty` gives zeros and empty lists.

Both commands take a hidden `--exit-with-parent <pid>`, like `backup-device`.

## The data folder

Every command with a `--data` option uses `$NOTEDOWN_DATA` when you leave the option out and the
variable is set and not empty. Without both it uses `~/notedown-data`. A command stops with "no data
folder: pass --data or set NOTEDOWN_DATA" when there is no home folder either.

## Pipeline settings

`notedown pipeline` reads the `[pipeline]` section of `server.toml` (one machine) or
`pipeline.toml` (two machines). A duration is a number with `s`, `m`, `h` or `d`, like `"90s"` or
`"10m"`.

- `ocr_settle` (default `"10m"`): a page is read this long after its last change.
- `model_idle` (default `"5m"`): the OCR model is unloaded after this long without work, to free
  its memory. It loads again for the next page.
- `text_keep_days` (default 90): days to keep old text versions.
- `ingest_folders`, `ingest_exclude`, `ingest_keyword`: which notes are read (see the
  [getting started guide](getting-started.md)).
- `markdown_dirs`: see [Markdown files](#markdown-files).

```toml
[pipeline]
model_idle = "15m"
```

`notedown pipeline --data DIR --model-idle DURATION` sets `model_idle` for this run. The flag wins
over the config. A value that is not a duration stops Notedown with an error that names
`--model-idle`. The Mac app always passes the value of its setting on the OCR page.

## Pipeline status

`notedown pipeline status --data DIR [--account A]` prints the state of the OCR pipeline of one account
as one JSON object. `--account` can be left out when the data folder has only one account. It creates
and changes nothing. Each call reads the whole text log, so do not poll more often than every few
seconds. The fields:

- `account`: the account slug.
- `running`: a pipeline runs on this data folder now.
- `notes`, `pagesWithText`: the notes that are not deleted and their pages with text.
- `pending`: pages of notes the pipeline started on and has not read yet.
- `queued`: pages of the current pass that are not read yet. It is 0 after a full pass.
- `waiting`: pages of notes that changed less than the settle time ago, as of the last pass.
- `nextDueMs`: when the next settle time or retry ends (ms since 1970), or `null`.
- `failed`, `truncated`, `errors`: pages whose tries are used up, pages whose text was cut and failed
  pages that are tried again.
- `lastError`: `{"text", "atMs"}` of the last failure of the pipeline as a whole, or `null`. A good
  pass clears it. When the server refused the token of an account, it also has `"code":
  "token_refused"`: a new `notedown connect` fixes it.
- `lastRunMs`: when the last pass ended, or `null`.
- `inWork`: `{"note", "path", "page", "pages", "startedMs"}` of the page it reads now, or `null`.
- `consumers`: one entry per consumer of the changes, `{"name", "seq", "ackedAt", "readAt",
  "notesBehind", "more"}`.

## Pipeline search

`notedown pipeline search --query TEXT [--data DIR] [--account A] [--limit N]` prints the text blocks that
hold every word of `TEXT` as one JSON array, in note and page order, at most `N` blocks (default 20).
`--account` can be left out when the data folder has only one account. It creates and changes nothing:
a data folder without text gives `[]`. Words are the runs of letters and digits, compared
case-insensitive, so `meet` does not find `Meeting` and punctuation does not count. A query without a
word exits with code 1. A text that starts with `-` must be given as `--query=TEXT`, else it is read
as an option and the call fails. Deleted notes are left out. Each hit has:

- `anchor`: `notedown://<account>/<key>/<pageId>#<blockId>`, the block.
- `note`: the title of the note.
- `page`: the page number, from 1.
- `context`: the first line of the block that holds a word of the query, cut at 200 characters. When the
  word would be cut away, it begins up to three words before it. `...` stands where something is cut.

## Pipeline note

`notedown pipeline note --key KEY [--data DIR] [--account A]` prints the Markdown of one note: the same
text as its file in the Markdown folder and `get_note` of the MCP server, but for the `generated:` time.
It has every page of the note. A page that has no text yet keeps its heading and its `page_id` comment.
`--account` can be left out when the data folder has only one account. It creates and changes nothing.
An unknown or deleted note exits with code 1 and `error: no note KEY`.

## Markdown files

The pipeline can keep the text of each note as a Markdown file in a folder you pick. The folder
belongs to one account: each account has its own folder, and an account without one gets no files.
It is off by default.

Turn it on with `notedown pipeline --data DIR --markdown-dir SLUG=FOLDER`. Repeat the flag for more
accounts. `--markdown-dir FOLDER` without `SLUG=` is only allowed when the pipeline serves exactly one
account; with more, Notedown stops with an error that names them (when the server cannot be
reached at the start, it says so later and writes no files). A relative folder is taken from the
current folder. For a folder whose name contains `=`, write `./name=x`, so the part before `=` is
not taken as an account. The Mac app passes `~/Documents/Markdown` or the folder you chose.

You can also set the folders in the config, in `pipeline.toml` (two machines) or `server.toml` (one
machine). A flag wins over the config for its account. A folder for an account the pipeline does not
serve is reported once and gets no files. A relative path in `pipeline.toml` is below the folder
of that file; `~` is not expanded, so use a full path.

The folder must lie outside the server's data folder and outside the pipeline's own `pipeline/`
folder. Notedown refuses to start with such a folder and names it. So in `server.toml`, where the
data folder holds the file, give a full path to a folder outside of it.

```toml
[pipeline.markdown_dirs]
jordi = "/Users/jordi/Documents/Markdown"
anna = "/Users/anna/Documents/Markdown"
```

Two accounts can be given the same folder, but that is at your own risk: their notes mix, and a name
that both use gets `(2)` for one of them.

- Do not edit these files. Notedown overwrites them when the note changes.
- Layout: the note's folder as on the device, then `<title>.md`. `Note/Work/Meeting.note` gives
  `Work/Meeting.md`, a note in `MyStyle` goes to `MyStyle/...`, a note in another folder keeps its
  path (`Document/Books/a.note` gives `Document/Books/a.md`). A very long note name is cut to about 200
  bytes, so that every file name (and the temp file of its write) fits in 255 bytes.
- Content: the same document the MCP server's `get_note` gives: frontmatter, the text of each page and
  the anchor of every block as an HTML comment.
- A note gets its file once a page has text. The file of a note is written as soon as the pipeline has
  read the note, so a long first run shows the files one by one. Moves, deletes and scope changes
  follow with the next written note or at the end of the pass. Only the notes whose text, path or
  scope changed are looked at; the first pass after a start looks at every note. While the folder
  cannot be written, the error is said once and the files are tried again at the end of each pass. A file whose text is the same is not written again,
  so sync tools see no change. A moved note moves its file, a deleted note or a note that leaves the
  scope loses it.
- Notedown changes only files it wrote. They are listed in `pipeline/<account>/markdown.json`. When a
  name is taken by another file, the note gets `<title> (2).md` (then 3, and so on). Folders it made
  go again when a move or delete leaves them empty.
- With another folder, every note is written to the new folder. The files in the old folder stay.
- When the note text of an account is deleted (the account was removed on the server, or its name
  now belongs to a new account), its Markdown files are removed too.
- Files are written through a temp file and a rename, so a reader never sees half a file. A temp file
  left by a crash is removed at the next start.

## Own hand

`notedown hand` learns the handwriting of an account from its notes and writes with it. It is made for
the Mac app. All of it stays on this computer, in `hand/<account>/` in the data folder, and only you can
read that folder. A model can imitate a handwriting, so learn only a hand whose owner agrees.

The folder of an account goes with the account. `notedown cloud account remove` deletes it, and so does
the pipeline when the account was removed on the server or its name now belongs to a new account. A
command that still runs then saves nothing. A symlink in place of `hand` or of the folder of an account
is never followed: Notedown names it and leaves what is behind it as it is. Until you remove the link, no
new account can be created in its place (with a link at `hand`, no account at all).

Every command takes `--data DIR` and `--account A`. `--account` can be left out when the data folder has
only one account. Input comes as one JSON object on stdin, at most 4 MB. The output is one JSON object
per line on stdout. An error is one line `error: <sentence>` on stderr, and the exit code is not 0. An
error never holds a text or strokes.

| Command | Input | Output |
|---|---|---|
| `hand status` | | `{"base", "model", "before", "look", "learning", "stored", "problem"}` |
| `hand pull` | | `{"file", "done", "total"}` lines, then `{"ready": true}` |
| `hand look` | | `{"progress": <0 to 1>}` lines, then `{"look": {...}}` |
| `hand answer` | `{"id", "text"}`, `{"id", "leaveOut": true}` or `{"id"}` | `{"ok": true}` |
| `hand practice --count N` | | `{"sentences": [...], "rare": "JKQ"}` |
| `hand learn` | | `{"progress": <0 to 1>}` lines, then `{"learned": {"used", "readable", "words"}}` |
| `hand write` | `{"text", "seed"}` | `{"strokes": [...], "hardToRead": <bool>}` |
| `hand swap` | | `{"ok": true}` |
| `hand delete` | | `{"ok": true}` |

- `status` creates and changes nothing. `base` says that the base model is there, `model` that a hand was
  learned, `before` that there is an older model to go back to and `learning` that a learning runs now.
  `look` is the last look with the answers that came after it, or `null`. `stored` says that there is
  something that `hand delete` removes, for example only an answer. `problem` is `null`, or a sentence
  that says why the look or the answers cannot be read and what to do: a file comes from a newer Notedown
  or is damaged. Then `look` is `null`, the file stays as it is, and the commands that need it fail with the
  same sentence. A look that is damaged is no problem: `look` is `null` until you look again.
- `pull` downloads the base model (15 MB) to the folder of the OCR models. It comes from Ductus and
  learned from the IAM handwriting database, which is free for non-commercial research. The Ductus
  README says that the model follows the same terms. The model that learns your hand starts from it, so
  the same terms apply.
- `look` finds the written lines in the notes that OCR has read and checks them. The fields: `good` (lines
  to learn from), `ask` (lines whose text may be wrong, each with `id`, `text`, `note`, `page` and
  `strokes`), `leftOut`, `waiting` (pages that wait for OCR), `unreadable` (notes that cannot be read),
  `landscape` (pages that give no lines because they are landscape), `practice` (practice
  sentences) and `rare` (letters and digits that the good lines hold too few times).
- `look`, `practice` and `learn` read the notes from the server. When it cannot be reached, when it refuses
  the token or when its folder is not there, they stop at the first note with an error and save nothing. The
  last look stays. A single note that is missing or broken only counts as `unreadable`.
- `answer` gives the right text of a line or leaves the line out. With only the `id` it takes the answer
  back.
- `practice` prints sentences to copy by hand, the most useful for the rare letters first.
- `learn` needs 50 good lines and takes minutes. The old model stays until the new one is ready. Only one
  learning per account runs at a time.
- `write` writes one line of at most 200 characters. `strokes` is a list of strokes, each a list of `[x, y]`
  points. Another `seed` gives another try. A capital letter is 1.0 high, the letters stand on y = 0, and y
  goes down.
- `swap` changes the model in use with the one before. `delete` removes everything in the folder of the
  account.

All of them take a hidden `--exit-with-parent <pid>`, like `backup-device`. The build without OCR has no
`hand`.

## Format documentation and tests

The `.note` format is documented in the [note format](note-format.md). The parser in `crates/notedown-note` is a
clean-room implementation of that document. The golden test renderings are generated by supernotelib
through `scripts/reference.sh`; it is used only as a test tool.
