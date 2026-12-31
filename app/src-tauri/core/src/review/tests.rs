//! The review against a routed server on loopback, a fake sidecar that writes PNG files and a
//! temp data folder and cache. Nothing real sleeps to decide a result: a test waits for a
//! condition (a file, a count, a process) with a bound.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use md5::Md5;
use serde_json::{Value, json};

use super::*;
use crate::config::{AppConfig, Mode};
use crate::library::LibraryState;
use crate::process::spawn_program;
use crate::rest::test_http::{Act, Routed, answer, file_answer};
use crate::serve_info::ServeInfo;
use crate::test_procs::{HANG_GUARD, gone, kill_in, left_in, runs_in, tagged_sleep};
use crate::token::{MemoryStore, Token, TokenStore, token_key};

mod pdf;

const ACCOUNT: &str = "jordi";
const NOTE: &str = "NOTE/Note/Plan.note";
const BYTES: &[u8] = b"the bytes of the note";
/// How long a test waits for a condition before it fails.
const WAIT: Duration = HANG_GUARD;

fn md5_hex(bytes: &[u8]) -> String {
    crate::login::hex(&Md5::digest(bytes))
}

/// `"GET /rest/v1/entries?path=<path>"` as the client encodes it.
fn look(path: &str) -> String {
    let mut url = reqwest::Url::parse("http://h/rest/v1/entries").unwrap();
    url.query_pairs_mut().append_pair("path", path);
    format!("GET {}?{}", url.path(), url.query().unwrap())
}

const FILE: &str = "GET /rest/v1/files/41";

fn entry_of(md5: Value, kind: &str) -> Act {
    Act::Answer(answer(
        "200 OK",
        &json!({"id": 41, "path": NOTE, "name": "Plan.note", "kind": kind,
                "size": BYTES.len(), "md5": md5, "mtimeMs": 1, "writable": true})
        .to_string(),
    ))
}

fn entry() -> Act {
    entry_of(json!(md5_hex(BYTES)), "file")
}

fn bytes_of(body: &[u8]) -> Act {
    Act::Raw(file_answer(
        "200 OK",
        &[("etag", &format!("\"{}\"", md5_hex(body)))],
        body,
    ))
}

/// The fake `notedown`: every call goes to `calls`. `render <file> --info ...` prints the
/// file `info` of the test folder (the pages of the note), fails with what is in `fail-info`, or runs
/// this test's own sleep of the length in `slow-info`. `render <file> ... --page N --out D`
/// writes a PNG `D/Plan-page-00N.png` that holds the page and the note's bytes, and prints its
/// path. With `--pdf` in the place of `--page` that is `D/Plan.pdf`, or it prints what is in
/// `prints`. With `fork` it forks this test's own sleep without a break (each round starts one
/// and ends the one before) and writes `forking` after the first. With `fail` it reports what is in
/// that file, or the page as failed when it is empty; with `hold` it waits for `release` or
/// `release-<N>` (120 s at
/// most, a guard against a hang) before it writes; with `linger` it writes, prints and then runs this test's own sleep
/// of the length in `linger`.
fn sidecar(dir: &Path) -> SpawnFn {
    let d = dir.display();
    let s = tagged_sleep(dir);
    let s = s.display();
    let script = format!(
        r#"#!/bin/sh
S="{s}"
echo "$*" >> "{d}/calls"
[ "$1" = render ] || exit 2
for a in "$@"; do
  if [ "$a" = --info ]; then
    if [ -f "{d}/fail-info" ]; then cat "{d}/fail-info" >&2; exit 1; fi
    if [ -f "{d}/slow-info" ]; then exec "$S" "$(cat "{d}/slow-info")"; fi
    cat "{d}/info"; exit 0
  fi
done
file="$2"
page=""
pdf=""
out=""
shift 2
while [ $# -gt 0 ]; do
  case "$1" in
  --page) page="$2"; shift 2 ;;
  --out) out="$2"; shift 2 ;;
  --pdf) pdf=yes; shift ;;
  *) shift ;;
  esac
done
if [ -s "{d}/fail" ]; then cat "{d}/fail" >&2; exit 1; fi
if [ -f "{d}/fail" ]; then
  echo "error: page $page: the note has 1 page and pages count from 1" >&2
  exit 1
fi
if [ -f "{d}/fork" ]; then
  "$S" 3231 &
  old=$!
  touch "{d}/forking"
  while :; do
    "$S" 3231 &
    new=$!
    kill $old 2>/dev/null
    old=$new
  done
fi
if [ -f "{d}/hold" ]; then
  i=0
  while [ ! -f "{d}/release" ] && [ ! -f "{d}/release-$page" ] && [ "$i" -lt 12000 ]; do
    sleep 0.01; i=$((i + 1))
  done
fi
if [ "$pdf" ]; then
  made="$out/Plan.pdf"
  printf '%%PDF-1.7 of %s' "$(cat "$file")" > "$made"
  if [ -f "{d}/prints" ]; then made="$(cat "{d}/prints")"; fi
  echo "$made"
  if [ -f "{d}/linger" ]; then exec "$S" "$(cat "{d}/linger")"; fi
  exit 0
fi
png="$out/Plan-page-$(printf %03d "$page").png"
printf '\211PNG\r\n\032\npage %s of %s' "$page" "$(cat "$file")" > "$png"
echo "$png"
if [ -f "{d}/linger" ]; then exec "$S" "$(cat "{d}/linger")"; fi
"#
    );
    let path = dir.join("notedown");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    spawn_program(path)
}

/// The PNG the fake writes for `page` (1-based) of a note with `bytes`.
fn png_of(page: usize, bytes: &[u8]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend_from_slice(format!("page {page} of ").as_bytes());
    png.extend_from_slice(bytes);
    png
}

fn data_url(png: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    )
}

struct Setup {
    server: Routed,
    review: Review,
    /// The fake sidecar, its calls and its sleep.
    bin: tempfile::TempDir,
    /// The data folder with the pipeline's store.
    data: tempfile::TempDir,
    _config: tempfile::TempDir,
    /// The app cache (`<root>/cache`).
    root: tempfile::TempDir,
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.review.quit();
        self.review.join();
        kill_in(self.bin.path());
    }
}

fn setup(routes: Vec<(String, Act)>) -> Setup {
    setup_with_limit(routes, CACHE_LIMIT)
}

fn setup_with_limit(routes: Vec<(String, Act)>, limit: u64) -> Setup {
    let server = Routed::start_with(routes, |_| {});
    let bin = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let config_dir = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let config = AppConfig {
        mode: Mode::Remote,
        server_url: Some(format!("http://127.0.0.1:{}", server.port)),
        account: Some(ACCOUNT.to_owned()),
        data_dir: data.path().to_path_buf(),
        ..AppConfig::default()
    };
    let store = Arc::new(MemoryStore::new());
    store
        .set(&token_key(&config).unwrap(), &Token::new("secret"))
        .unwrap();
    let time = Arc::new(AtomicU64::new(0));
    let clock: Clock = {
        let time = time.clone();
        Arc::new(move || time.load(Ordering::SeqCst))
    };
    let place = config.clone();
    let library = Library::with_timing(
        store,
        Arc::new(move || (place.clone(), ServeInfo::default())),
        Arc::new(|_| {}),
        clock.clone(),
        Arc::new(|_| {}),
    );
    library.refresh();
    assert_eq!(library.state().unwrap().state, LibraryState::Ready);
    let data_dir = data.path().to_path_buf();
    let notes = Notes::new(
        Arc::new(move || (data_dir.clone(), Some(ACCOUNT.to_owned()))),
        config_dir.path().to_path_buf(),
        Arc::new(|_| {}),
    );
    fs::create_dir_all(store_dir(data.path())).unwrap();
    let review = Review::new(
        library,
        notes,
        sidecar(bin.path()),
        root.path().join("cache"),
        clock,
        limit,
    );
    let s = Setup {
        server,
        review,
        bin,
        data,
        _config: config_dir,
        root,
    };
    // The store has both notes with 12 pages, so page indexes up to 11 are in the note.
    s.store(&stored(&md5_hex(BYTES), pages(12)));
    s.store(&stored_at("F_other", OTHER, pages(12)));
    // The index knows them, as after `note_open` or a scan.
    s.review.inner.notes.refresh();
    s
}

const OTHER: &str = "NOTE/Note/Other.note";

/// `n` pages without text.
fn pages(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| page(&format!("P{i}"), i, "done", vec![]))
        .collect()
}

fn store_dir(data: &Path) -> PathBuf {
    data.join("pipeline").join(ACCOUNT).join("notes")
}

impl Setup {
    fn cache(&self) -> PathBuf {
        self.root.path().join("cache")
    }

    /// Writes the store file of a note as the pipeline does.
    fn store(&self, note: &Value) {
        let key = note["key"].as_str().unwrap();
        let dir = store_dir(self.data.path());
        let temp = dir.join(format!(".{key}.json.1.1.tmp"));
        fs::write(&temp, note.to_string()).unwrap();
        fs::rename(&temp, dir.join(format!("{key}.json"))).unwrap();
    }

    /// The calls of the fake sidecar, one line each.
    fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.bin.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn flag(&self, name: &str, value: &str) {
        fs::write(self.bin.path().join(name), value).unwrap();
    }

    /// Every file under the cache, relative to it, sorted.
    fn cached(&self) -> Vec<String> {
        let mut found = Vec::new();
        walk(&self.cache(), &self.cache(), &mut found);
        found.sort();
        found
    }

    fn wait_until(&self, what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(
                start.elapsed() < WAIT,
                "waited in vain for {what}; still running: {}",
                left_in(self.bin.path())
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            found.push(format!(
                "{}/",
                path.strip_prefix(root).unwrap().to_string_lossy()
            ));
            walk(root, &path, found);
        } else {
            found.push(path.strip_prefix(root).unwrap().to_string_lossy().into());
        }
    }
}

fn block(id: &str, text: &str) -> Value {
    json!({"id": id, "label": "text", "bbox": [0, 0, 10, 10], "text": text})
}

/// A store file with the real field names (strokes and the device's recognition included).
fn stored(md5: &str, pages: Vec<Value>) -> Value {
    json!({
        "key": "F20241104", "path": NOTE, "title": "Plan", "size": BYTES.len(), "md5": md5,
        "meta": {"keywords": [], "titles": [], "links": [], "stars": [],
                 "recognition": {"P1": "device text"}, "digests": []},
        "pages": pages, "deleted": false, "successors": {}, "nextBlock": 4, "logSeq": 9,
    })
}

/// A store file of another note.
fn stored_at(key: &str, path: &str, pages: Vec<Value>) -> Value {
    let mut note = stored(&md5_hex(BYTES), pages);
    note["key"] = json!(key);
    note["path"] = json!(path);
    note["title"] = json!("");
    note
}

fn page(id: &str, position: usize, state: &str, blocks: Vec<Value>) -> Value {
    json!({"pageId": id, "position": position, "pageHash": "h", "strokesHash": "s",
           "layersHash": "l", "seq": 3, "state": state,
           "strokeList": [{"id": 1}], "blocks": blocks})
}

#[test]
fn note_open_gives_the_markdown_per_page() {
    let s = setup(vec![(look(NOTE), entry()), (look(OTHER), entry())]);
    let mut landscape = page("P2", 1, "done", vec![block("b3", "| a | b |")]);
    landscape["landscape"] = json!(true);
    s.store(&stored(
        &md5_hex(BYTES),
        vec![
            page(
                "P1",
                0,
                "done",
                vec![
                    block("b1", "# Plan\n"),
                    block("b2", "first line\nsecond  \n"),
                ],
            ),
            landscape,
            page("P3", 2, "failed", vec![]),
            page(
                "P4",
                3,
                "truncated",
                vec![block("b4", "cut <script>x</script>")],
            ),
        ],
    ));
    let view = s.review.open(NOTE).unwrap();
    assert_eq!(view.key.as_deref(), Some("F20241104"));
    assert_eq!(
        view.md5,
        Some(md5_hex(BYTES)),
        "the version the pages are of"
    );
    assert_eq!(view.path, NOTE);
    assert_eq!(view.title, "Plan");
    assert!(!view.catching_up, "the store has the md5 of the entry");
    let pages: Vec<(usize, PageState, &str, bool)> = view
        .pages
        .iter()
        .map(|p| (p.index, p.state, p.markdown.as_str(), p.landscape))
        .collect();
    assert_eq!(
        pages,
        vec![
            (0, PageState::Done, "# Plan\n\nfirst line\nsecond", false),
            (1, PageState::Done, "| a | b |", true),
            (2, PageState::Failed, "", false),
            (3, PageState::Truncated, "cut <script>x</script>", false),
        ]
    );
    // Each page has its id and its blocks with their ids.
    assert_eq!(view.pages[0].page_id, "P1");
    assert_eq!(
        view.pages[0].blocks,
        vec![
            BlockView {
                id: "b1".to_owned(),
                text: "# Plan".to_owned()
            },
            BlockView {
                id: "b2".to_owned(),
                text: "first line\nsecond".to_owned()
            },
        ]
    );
    assert!(view.pages[2].blocks.is_empty());
    // The answer is camelCase, as the window reads it.
    let wire = serde_json::to_value(&view).unwrap();
    assert_eq!(wire["key"], json!("F20241104"));
    assert_eq!(wire["pages"][1]["pageId"], json!("P2"));
    assert_eq!(wire["pages"][1]["blocks"][0]["id"], json!("b3"));
    assert_eq!(wire["catchingUp"], json!(false));
    assert_eq!(wire["pages"][1]["landscape"], json!(true));
    assert_eq!(wire["pages"][2]["state"], json!("failed"));
    // The title of a note without one is its file name.
    assert_eq!(s.review.open(OTHER).unwrap().title, "Other");
    // Reading the note renders nothing and downloads nothing.
    assert!(s.calls().is_empty());
    assert!(
        s.server
            .received()
            .iter()
            .all(|r| !r.target.contains("/files/"))
    );
}

#[test]
fn a_note_with_pending_pages_says_so() {
    let other = md5_hex(b"a newer version");
    let s = setup(vec![
        // 1: the store has the version of the server, but a page waits for OCR.
        (look(NOTE), entry()),
        // 2: every page is done, but the server has a newer version that cannot be downloaded
        // now (no answer for its bytes): an error, never the store's text next to the pages
        // of another version.
        (look(NOTE), entry_of(json!(other), "file")),
        // 3: every page is done and the md5 is the same.
        (look(NOTE), entry()),
        // 4: the server does not answer as it should: only the pages decide.
        (
            look(NOTE),
            Act::Answer(answer("500 Internal Server Error", "{}")),
        ),
    ]);
    let md5 = md5_hex(BYTES);
    s.store(&stored(
        &md5,
        vec![
            page("P1", 0, "done", vec![block("b1", "x")]),
            page("P2", 1, "pending", vec![]),
        ],
    ));
    let view = s.review.open(NOTE).unwrap();
    assert!(view.catching_up);
    assert_eq!(view.pages[1].state, PageState::Pending);

    s.store(&stored(
        &md5,
        vec![page("P1", 0, "done", vec![block("b1", "x")])],
    ));
    let error = s.review.open(NOTE).unwrap_err();
    assert!(!error.is_empty());
    assert_ne!(error, crate::notes::NOTE_GONE);
    assert!(s.calls().is_empty(), "nothing to count without the file");
    assert!(!s.review.open(NOTE).unwrap().catching_up, "all caught up");
    assert!(
        !s.review.open(NOTE).unwrap().catching_up,
        "no answer: the pages decide"
    );
}

#[test]
fn an_md5_that_is_no_md5_never_becomes_a_path() {
    let bad = [
        json!("../../x"),
        json!("../../../../tmp/evil"),
        json!(null),
        json!(md5_hex(BYTES).to_uppercase()),
        json!(&md5_hex(BYTES)[..31]),
        json!(format!("{}0", md5_hex(BYTES))),
        json!(format!("{}/", &md5_hex(BYTES)[..31])),
    ];
    let mut routes: Vec<(String, Act)> = bad
        .iter()
        .map(|md5| (look(NOTE), entry_of(md5.clone(), "file")))
        .collect();
    // A folder with a valid md5 is no note either.
    routes.push((look(NOTE), entry_of(json!(md5_hex(BYTES)), "folder")));
    let s = setup(routes);
    for md5 in &bad {
        assert_eq!(s.review.page_image(NOTE, 0).unwrap_err(), NO_MD5, "{md5}");
    }
    assert_eq!(
        s.review.page_image(NOTE, 0).unwrap_err(),
        "This is a folder, not a file."
    );
    // No bytes were asked for, nothing was rendered, and nothing was made in the cache's
    // folder or next to it.
    assert!(
        s.server
            .received()
            .iter()
            .all(|r| !r.target.contains("/files/"))
    );
    assert!(s.calls().is_empty());
    assert!(s.cached().is_empty(), "{:?}", s.cached());
    let beside: Vec<_> = fs::read_dir(s.root.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .filter(|n| n != "cache")
        .collect();
    assert!(beside.is_empty(), "{beside:?}");
}

#[test]
fn a_note_whose_bytes_do_not_match_the_md5_is_not_rendered() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        // Other bytes of the same size under the ETag of the entry.
        (
            FILE.to_owned(),
            Act::Raw(file_answer(
                "200 OK",
                &[("etag", &format!("\"{md5}\""))],
                b"the bytes of the NOTE",
            )),
        ),
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    assert_eq!(s.review.page_image(NOTE, 0).unwrap_err(), NOT_WHOLE);
    assert!(s.calls().is_empty(), "nothing is rendered");
    assert_eq!(s.cached(), vec!["notes/"], "no note and no temp file");

    // The right bytes are cached and rendered.
    assert_eq!(
        s.review.page_image(NOTE, 0).unwrap(),
        data_url(&png_of(1, BYTES))
    );
    let note = s.cache().join("notes").join(format!("{md5}.note"));
    assert_eq!(fs::read(&note).unwrap(), BYTES);

    // A cached note that changed on disk since it was checked (in an earlier run) is checked
    // again before it is used: its bytes go and the right ones are fetched.
    let review = s.review.clone();
    let fresh = Review::new(
        review.library(),
        review.notes(),
        sidecar(s.bin.path()),
        s.cache(),
        Arc::new(|| 0),
        CACHE_LIMIT,
    );
    fs::write(&note, b"damaged").unwrap();
    assert_eq!(
        fresh.page_image(NOTE, 1).unwrap(),
        data_url(&png_of(2, BYTES))
    );
    assert_eq!(fs::read(&note).unwrap(), BYTES);
    fresh.join();
}

#[test]
fn a_page_is_given_as_its_png_and_as_its_url() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    let want = png_of(1, BYTES);
    // Rendered, then from the cache.
    assert_eq!(*s.review.page_png(NOTE, 0).unwrap(), *want);
    assert_eq!(*s.review.page_png(NOTE, 0).unwrap(), *want);
    // The other form is of the same render.
    assert_eq!(s.review.page_image(NOTE, 0).unwrap(), data_url(&want));
    assert_eq!(s.calls().len(), 1);
    assert_eq!(s.review.page_png(NOTE, 99).unwrap_err(), NO_SUCH_PAGE);
}

/// The calls that wait for one render get the same bytes, not copies.
#[test]
fn the_calls_for_one_page_share_its_bytes() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
    ]);
    s.flag("hold", "");
    let ask = || {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_png(NOTE, 2))
    };
    let first = ask();
    s.wait_until("the first render", || s.calls().len() == 1);
    let second = ask();
    s.wait_until("the second call to join", || s.review.joined() == 1);
    s.flag("release", "");
    let (first, second) = (first.join().unwrap(), second.join().unwrap());
    assert!(Arc::ptr_eq(&first.unwrap(), &second.unwrap()));
}

#[test]
fn a_page_is_rendered_alone() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    // Page index 4 is page 5 of the note.
    assert_eq!(
        s.review.page_image(NOTE, 4).unwrap(),
        data_url(&png_of(5, BYTES))
    );
    let calls = s.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].contains(" --page 5 "), "{calls:?}");
    assert_eq!(calls[0].matches("--page").count(), 1, "{calls:?}");
    assert_eq!(
        s.cached(),
        vec![
            "notes/".to_owned(),
            format!("notes/{md5}.note"),
            "pages/".to_owned(),
            format!("pages/{md5}/"),
            format!("pages/{md5}/4.png"),
        ]
    );
    // Asked again, the page comes from the cache: no render, no download.
    assert_eq!(
        s.review.page_image(NOTE, 4).unwrap(),
        data_url(&png_of(5, BYTES))
    );
    assert_eq!(s.calls().len(), 1);

    // A page that fails says why, and nothing is cached for it.
    s.flag("fail", "");
    let error = s.review.page_image(NOTE, 6).unwrap_err();
    assert!(
        error.contains("page 7: the note has 1 page and pages count from 1"),
        "{error}"
    );
    assert!(!s.cache().join("pages").join(&md5).join("6.png").exists());
    let downloads = s
        .server
        .received()
        .iter()
        .filter(|r| r.target.contains("/files/"))
        .count();
    assert_eq!(downloads, 1, "the note is downloaded once");
    // No temp folder is left.
    assert!(
        s.cached().iter().all(|f| !f.contains(".tmp-")),
        "{:?}",
        s.cached()
    );
}

#[test]
fn two_calls_for_one_page_start_one_render() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
    ]);
    s.flag("hold", "");
    let first = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 2))
    };
    s.wait_until("the first render", || s.calls().len() == 1);
    let second = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 2))
    };
    // The second call joined the running render before it ends.
    s.wait_until("the second call to join", || s.review.joined() == 1);
    s.flag("release", "");
    let want = data_url(&png_of(3, BYTES));
    assert_eq!(first.join().unwrap().unwrap(), want);
    assert_eq!(second.join().unwrap().unwrap(), want);
    assert_eq!(s.calls().len(), 1, "one render: {:?}", s.calls());
    assert!(s.cache().join("pages").join(&md5).join("2.png").exists());
}

#[test]
fn a_killed_render_leaves_no_cache() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    // The render writes its PNG and prints the path, then hangs.
    s.flag("linger", "321");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 0))
    };
    let tmp_png = || {
        fs::read_dir(s.cache().join("pages"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|d| {
                fs::read_dir(d.path())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|f| f.file_name().to_string_lossy().ends_with(".png"))
            })
    };
    s.wait_until("the printed page", tmp_png);
    // The render is past its `exec` into the sleep: a kill now cannot meet a process in the
    // middle of an exec, whose command line `pgrep` may not read.
    s.wait_until("the lingering render", || {
        runs_in(s.bin.path(), "sleep 321")
    });
    // Killed from outside: its page, printed and written, is no answer.
    kill_in(s.bin.path());
    let error = call.join().unwrap().unwrap_err();
    assert!(error.starts_with(NO_IMAGE), "{error}");
    assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
    assert_eq!(
        s.cached(),
        vec![
            "notes/".to_owned(),
            format!("notes/{md5}.note"),
            "pages/".to_owned()
        ],
        "no page and no temp folder"
    );

    // A render that Quit kills, and nothing starts after Quit.
    s.flag("linger", "322");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 1))
    };
    s.wait_until("the printed page", tmp_png);
    s.wait_until("the lingering render", || {
        runs_in(s.bin.path(), "sleep 322")
    });
    s.review.quit();
    assert_eq!(call.join().unwrap().unwrap_err(), QUITTING);
    assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
    assert_eq!(s.review.page_image(NOTE, 1).unwrap_err(), QUITTING);
    assert_eq!(s.calls().len(), 2);
    s.review.join();
    assert_eq!(
        s.cached(),
        vec![
            "notes/".to_owned(),
            format!("notes/{md5}.note"),
            "pages/".to_owned()
        ]
    );
}

#[test]
fn quit_leaves_nothing_of_a_render_that_keeps_forking() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    s.flag("fork", "");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 0))
    };
    s.wait_until("the forking render", || {
        s.bin.path().join("forking").exists()
    });
    s.review.quit();
    assert_eq!(call.join().unwrap().unwrap_err(), QUITTING);
    // The render's thread ends once its group is empty: nothing of it may be left now.
    s.review.join();
    assert_eq!(
        crate::test_procs::pids_in(s.bin.path()),
        Vec::<i32>::new(),
        "{}",
        left_in(s.bin.path())
    );
}

#[test]
fn closing_the_review_stops_its_renders() {
    let other = "NOTE/Note/Other.note";
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(other), entry()),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    s.flag("linger", "323");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 0))
    };
    s.wait_until("the render", || s.calls().len() == 1);
    s.review.close(NOTE);
    assert_eq!(call.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
    s.review.join();
    assert!(!s.cache().join("pages").join(&md5).exists());
    assert!(
        s.cached().iter().all(|f| !f.contains(".tmp-")),
        "{:?}",
        s.cached()
    );

    // A render that another review still waits for goes on when one of them closes.
    fs::remove_file(s.bin.path().join("linger")).unwrap();
    s.flag("hold", "");
    let mine = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 1))
    };
    s.wait_until("the second render", || s.calls().len() == 2);
    let theirs = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(other, 1))
    };
    s.wait_until("the other review to join", || s.review.joined() == 1);
    s.review.close(NOTE);
    assert_eq!(mine.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    s.flag("release", "");
    assert_eq!(theirs.join().unwrap().unwrap(), data_url(&png_of(2, BYTES)));

    // A closed review opens again: its calls work.
    assert_eq!(
        s.review.page_image(NOTE, 1).unwrap(),
        data_url(&png_of(2, BYTES))
    );

    // Closing the library window closes every review.
    fs::remove_file(s.bin.path().join("hold")).unwrap();
    s.flag("linger", "324");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 5))
    };
    s.wait_until("the last render", || s.calls().len() == 3);
    s.review.close_all();
    assert_eq!(call.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
}

/// Sets the mtime of `path` to `secs` after a fixed time.
fn age(path: &Path, secs: u64) {
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(at)
        .unwrap();
}

#[test]
fn the_cache_is_trimmed_past_its_limit() {
    assert_eq!(CACHE_LIMIT, 1024 * 1024 * 1024);
    let md5 = md5_hex(BYTES);
    let (a, b) = (md5_hex(b"a"), md5_hex(b"b"));
    let s = setup_with_limit(
        vec![(look(NOTE), entry()), (FILE.to_owned(), bytes_of(BYTES))],
        200,
    );
    let cache = s.cache();
    let put = |rel: &str, len: usize, secs: u64| {
        let path = cache.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![b'x'; len]).unwrap();
        age(&path, secs);
    };
    put(&format!("notes/{a}.note"), 60, 1);
    put(&format!("pages/{a}/0.png"), 60, 2);
    put(&format!("pages/{b}/3.png"), 60, 3);
    put(&format!("notes/{b}.note"), 60, 4);
    // Not the cache's: never counted or removed.
    put("pages/other/x.png", 500, 0);

    let png = png_of(1, BYTES);
    assert_eq!(s.review.page_image(NOTE, 0).unwrap(), data_url(&png));
    // 240 old bytes and the new note and page are past 200: the oldest go first, until the
    // cache fits.
    let new = BYTES.len() + png.len();
    assert!(new + 120 <= 200 && new + 180 > 200, "the test's sizes");
    let mut want = vec![
        "notes/".to_owned(),
        format!("notes/{b}.note"),
        format!("notes/{md5}.note"),
        "pages/".to_owned(),
        format!("pages/{b}/"),
        format!("pages/{b}/3.png"),
        format!("pages/{md5}/"),
        format!("pages/{md5}/0.png"),
        "pages/other/".to_owned(),
        "pages/other/x.png".to_owned(),
    ];
    want.sort();
    assert_eq!(s.cached(), want, "the empty folder of {a} goes too");
}

/// A render that was stopped stays in the table until its worker sees it (here: while it waits
/// for another page's download of the same note). A review opened again in that time gets a
/// render of its own, never the stopped one.
#[test]
fn a_review_opened_again_gets_its_pages() {
    let other = "NOTE/Note/Other.note";
    let (arrived, downloading) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel();
    let file = String::from_utf8(file_answer(
        "200 OK",
        &[("etag", &format!("\"{}\"", md5_hex(BYTES)))],
        BYTES,
    ))
    .unwrap();
    let s = setup(vec![
        (look(other), entry()),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
        (
            FILE.to_owned(),
            Act::Hold {
                answer: file,
                arrived,
                go: held,
            },
        ),
    ]);
    let first = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(other, 0))
    };
    downloading.recv_timeout(WAIT).unwrap();
    let closed = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 1))
    };
    // Its worker waits for the download of the other page.
    s.wait_until("the second render job", || s.review.running() == 2);
    s.review.close(NOTE);
    assert_eq!(closed.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    let again = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 1))
    };
    s.wait_until("the new render job", || s.review.running() == 3);
    go.send(()).unwrap();
    assert_eq!(first.join().unwrap().unwrap(), data_url(&png_of(1, BYTES)));
    assert_eq!(again.join().unwrap().unwrap(), data_url(&png_of(2, BYTES)));
    s.review.join();
    let renders = s.calls();
    assert_eq!(
        renders.len(),
        2,
        "the stopped job renders nothing: {renders:?}"
    );
    assert!(
        s.cached().iter().all(|f| !f.contains(".tmp-")),
        "{:?}",
        s.cached()
    );
}

#[test]
fn the_render_always_has_out() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
    ]);
    s.review.page_image(NOTE, 0).unwrap();
    s.review.page_image(NOTE, 9).unwrap();
    let cache = s.cache();
    let note = cache.join("notes").join(format!("{md5}.note"));
    for (call, page) in s.calls().iter().zip([1, 10]) {
        let args: Vec<&str> = call.split(' ').collect();
        assert_eq!(args.len(), 7, "{call}");
        assert_eq!(args[0], "render");
        assert_eq!(Path::new(args[1]), note, "the note by its absolute path");
        assert_eq!(
            args[2..5],
            ["--page", &page.to_string(), "--allow-unknown-version"]
        );
        assert_eq!(args[5], "--out");
        let out = Path::new(args[6]);
        assert!(out.is_absolute(), "{call}");
        assert_eq!(out.parent(), Some(cache.join("pages").as_path()), "{call}");
        let name = out.file_name().unwrap().to_string_lossy();
        assert!(name.starts_with(&format!("{md5}.tmp-")), "{call}");
    }
    assert_eq!(s.calls().len(), 2);
}

const NEW: &str = "NOTE/Note/New.note";

fn not_found() -> Act {
    Act::Answer(answer(
        "404 Not Found",
        &json!({"error": "not_found"}).to_string(),
    ))
}

impl Setup {
    /// The pages the fake sidecar's `render --info` prints: `(id, landscape)` each.
    fn info(&self, pages: &[(&str, bool)]) {
        let pages: Vec<Value> = pages
            .iter()
            .map(|(id, landscape)| json!({"id": id, "landscape": landscape}))
            .collect();
        self.flag("info", &format!("{}\n", json!({ "pages": pages })));
    }

    /// The `render --info` calls of the fake sidecar.
    fn info_calls(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.contains("--info"))
            .collect()
    }

    /// The downloads since the last look at the server's requests.
    fn downloads(&self) -> usize {
        self.server
            .received()
            .iter()
            .filter(|r| r.target.contains("/files/"))
            .count()
    }
}

fn rows(view: &NoteView) -> Vec<(&str, PageState, &str, bool)> {
    view.pages
        .iter()
        .map(|p| {
            (
                p.page_id.as_str(),
                p.state,
                p.markdown.as_str(),
                p.landscape,
            )
        })
        .collect()
}

#[test]
fn a_note_the_store_does_not_know_opens_with_all_its_pages() {
    let s = setup(vec![
        (look(NEW), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    s.info(&[("X", false), ("Y", true), ("Z", false)]);
    let view = s.review.open(NEW).unwrap();
    assert_eq!(view.key, None);
    assert_eq!(view.md5, Some(md5_hex(BYTES)));
    assert_eq!(view.path, NEW);
    assert_eq!(view.title, "New");
    assert!(view.catching_up);
    assert_eq!(
        rows(&view),
        vec![
            ("X", PageState::Pending, "", false),
            ("Y", PageState::Pending, "", true),
            ("Z", PageState::Pending, "", false),
        ]
    );
    assert!(view.pages.iter().all(|p| p.blocks.is_empty()));
    assert_eq!(
        view.pages.iter().map(|p| p.index).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(serde_json::to_value(&view).unwrap()["key"], Value::Null);
    // One count of the cached note by its absolute path, read-only.
    let note = s
        .cache()
        .join("notes")
        .join(format!("{}.note", md5_hex(BYTES)));
    let calls = s.calls();
    assert_eq!(
        calls,
        vec![format!(
            "render {} --info --allow-unknown-version",
            note.display()
        )]
    );
    assert_eq!(fs::read(&note).unwrap(), BYTES);
}

#[test]
fn a_page_image_of_an_unread_note_is_rendered() {
    let s = setup(vec![
        (look(NEW), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NEW), entry()),
    ]);
    s.info(&[("X", false), ("Y", false), ("Z", false)]);
    s.review.open(NEW).unwrap();
    assert_eq!(
        s.review.page_image(NEW, 2).unwrap(),
        data_url(&png_of(3, BYTES))
    );
    assert_eq!(s.downloads(), 1, "the note is downloaded once");
    // Past the pages of the last open: no request, no render.
    assert_eq!(s.review.page_image(NEW, 3).unwrap_err(), NO_SUCH_PAGE);
    assert!(s.server.received().is_empty());
    assert_eq!(s.info_calls().len(), 1);
    assert_eq!(s.calls().len(), 2, "{:?}", s.calls());
}

/// A page asked for of a note that was never opened and the store does not know: its pages
/// are counted as `note_open` counts them, once per md5.
#[test]
fn a_page_image_of_a_never_opened_note_counts_its_pages() {
    let s = setup(vec![
        (look(NEW), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NEW), entry()),
    ]);
    s.info(&[("X", false), ("Y", false), ("Z", false)]);
    assert_eq!(s.review.page_image(NEW, 3).unwrap_err(), NO_SUCH_PAGE);
    assert_eq!(s.info_calls().len(), 1);
    assert_eq!(s.calls().len(), 1, "no render past the end");
    assert_eq!(
        s.review.page_image(NEW, 2).unwrap(),
        data_url(&png_of(3, BYTES))
    );
    assert_eq!(s.info_calls().len(), 1, "the count is kept by md5");
    assert_eq!(s.downloads(), 1);
}

#[test]
fn store_text_follows_the_page_id_when_the_file_is_newer() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
    ]);
    // The store read an older version; a page was inserted at the front since.
    s.store(&stored(
        &md5_hex(b"the old bytes"),
        vec![
            page("A", 0, "done", vec![block("a1", "a")]),
            page("B", 1, "done", vec![block("b1", "b")]),
        ],
    ));
    s.info(&[("X", false), ("A", false), ("B", true)]);
    let view = s.review.open(NOTE).unwrap();
    assert_eq!(view.key.as_deref(), Some("F20241104"));
    assert_eq!(
        view.md5,
        Some(md5_hex(BYTES)),
        "the file's version, not the store's"
    );
    assert!(view.catching_up);
    assert_eq!(
        rows(&view),
        vec![
            ("X", PageState::Pending, "", false),
            ("A", PageState::Done, "a", false),
            ("B", PageState::Done, "b", true),
        ]
    );
    assert_eq!(view.pages[1].blocks[0].id, "a1");
    assert_eq!(s.info_calls().len(), 1);
    // The page guard follows the open, not the store's two pages.
    assert_eq!(
        s.review.page_image(NOTE, 2).unwrap(),
        data_url(&png_of(3, BYTES))
    );
    assert_eq!(s.downloads(), 1);
}

/// The store read an older version and the newer file cannot be read now: the open fails (the
/// user sees why and tries again). Store text never stands next to images of a file whose
/// pages were not matched to it.
#[test]
fn a_newer_file_that_cannot_be_read_is_an_error_and_can_be_tried_again() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (
            FILE.to_owned(),
            Act::Answer(answer("500 Internal Server Error", "{}")),
        ),
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    s.store(&stored(
        &md5_hex(b"the old bytes"),
        vec![
            page("A", 0, "done", vec![block("a1", "a")]),
            page("B", 1, "done", vec![block("b1", "b")]),
        ],
    ));
    s.info(&[("X", false), ("A", false), ("B", false)]);
    let error = s.review.open(NOTE).unwrap_err();
    assert!(!error.is_empty());
    assert_ne!(error, crate::notes::NOTE_GONE);
    assert!(s.info_calls().is_empty());
    // Tried again, the file decides and the text follows the page ids.
    let view = s.review.open(NOTE).unwrap();
    assert_eq!(
        rows(&view),
        vec![
            ("X", PageState::Pending, "", false),
            ("A", PageState::Done, "a", false),
            ("B", PageState::Done, "b", false),
        ]
    );
}

#[test]
fn a_closed_review_forgets_its_page_count() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    s.store(&stored(
        &md5_hex(b"the old bytes"),
        vec![page("A", 0, "done", vec![]), page("B", 1, "done", vec![])],
    ));
    s.info(&[("X", false), ("A", false), ("B", false)]);
    assert_eq!(s.review.open(NOTE).unwrap().pages.len(), 3);
    assert_eq!(lock(&s.review.inner.opened).len(), 1);
    s.review.close(NOTE);
    // Without an open the index decides again: the store has two pages.
    assert_eq!(s.review.page_image(NOTE, 2).unwrap_err(), NO_SUCH_PAGE);
    assert!(lock(&s.review.inner.opened).is_empty());
    // Hiding the window keeps the counts: its reviews ask for their pages again on a show.
    lock(&s.review.inner.opened).insert(OTHER.to_owned(), 1);
    s.review.close_all();
    assert_eq!(lock(&s.review.inner.opened).len(), 1);
}

#[test]
fn the_page_lists_of_files_are_kept_up_to_a_limit() {
    let s = setup(vec![]);
    let pages = Arc::new(Vec::new());
    for n in 0..INFOS_KEPT + 10 {
        s.review.inner.keep_info(format!("{n:032x}"), pages.clone());
    }
    let infos = lock(&s.review.inner.infos);
    assert_eq!(infos.len(), INFOS_KEPT);
    assert!(
        infos.contains_key(&format!("{:032x}", INFOS_KEPT + 9)),
        "the newest stays"
    );
}

#[test]
fn a_note_in_the_store_at_the_same_md5_needs_no_download() {
    let s = setup(vec![(look(NOTE), entry())]);
    s.info(&[("X", false)]);
    let view = s.review.open(NOTE).unwrap();
    assert_eq!(view.pages.len(), 12);
    assert_eq!(view.pages[3].page_id, "P3");
    assert!(s.info_calls().is_empty(), "{:?}", s.calls());
    assert_eq!(s.downloads(), 0);
}

#[test]
fn a_gone_note_says_so() {
    let folder = "NOTE/Note/Folder";
    let s = setup(vec![
        (look(NEW), not_found()),
        (look(folder), entry_of(json!(null), "folder")),
        (look(NEW), not_found()),
        (look(NOTE), not_found()),
        (
            look(NEW),
            Act::Answer(answer("500 Internal Server Error", "{}")),
        ),
    ]);
    assert_eq!(s.review.open(NEW).unwrap_err(), crate::notes::NOTE_GONE);
    assert_eq!(s.review.open(folder).unwrap_err(), crate::notes::NOTE_GONE);
    assert_eq!(
        s.review.page_image(NEW, 0).unwrap_err(),
        crate::notes::NOTE_GONE
    );
    // The store still has its text, but the server has no file there anymore.
    assert_eq!(s.review.open(NOTE).unwrap_err(), crate::notes::NOTE_GONE);
    // Another answer of the server says what went wrong.
    let error = s.review.open(NEW).unwrap_err();
    assert_ne!(error, crate::notes::NOTE_GONE);
    assert!(!error.is_empty());
    assert!(s.calls().is_empty());
    assert_eq!(s.downloads(), 0);
}

#[test]
fn a_close_during_the_download_of_an_open_ends_it() {
    let (arrived, downloading) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel();
    let file = String::from_utf8(file_answer(
        "200 OK",
        &[("etag", &format!("\"{}\"", md5_hex(BYTES)))],
        BYTES,
    ))
    .unwrap();
    let s = setup(vec![
        (look(NEW), entry()),
        (
            FILE.to_owned(),
            Act::Hold {
                answer: file,
                arrived,
                go: held,
            },
        ),
    ]);
    s.info(&[("X", false)]);
    let open = {
        let review = s.review.clone();
        std::thread::spawn(move || review.open(NEW))
    };
    downloading.recv_timeout(WAIT).unwrap();
    // Another review closing is no reason to stop it.
    s.review.close(OTHER);
    s.review.close(NEW);
    assert_eq!(open.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    go.send(()).unwrap();
    assert!(s.calls().is_empty(), "nothing is counted");
    assert!(
        s.cached().iter().all(|f| !f.ends_with(".part")),
        "{:?}",
        s.cached()
    );
}

#[test]
fn closing_every_review_ends_the_download_of_an_open() {
    let (arrived, downloading) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel();
    let file = String::from_utf8(file_answer(
        "200 OK",
        &[("etag", &format!("\"{}\"", md5_hex(BYTES)))],
        BYTES,
    ))
    .unwrap();
    let s = setup(vec![
        (look(NEW), entry()),
        (
            FILE.to_owned(),
            Act::Hold {
                answer: file,
                arrived,
                go: held,
            },
        ),
    ]);
    let open = {
        let review = s.review.clone();
        std::thread::spawn(move || review.open(NEW))
    };
    downloading.recv_timeout(WAIT).unwrap();
    s.review.close_all();
    assert_eq!(open.join().unwrap().unwrap_err(), REVIEW_CLOSED);
    go.send(()).unwrap();
    s.review.quit();
    assert_eq!(s.review.open(NEW).unwrap_err(), QUITTING);
}

#[test]
fn a_page_past_the_end_is_refused() {
    let s = setup(vec![]);
    for index in [12, 13, usize::MAX] {
        assert_eq!(s.review.page_image(NOTE, index).unwrap_err(), NO_SUCH_PAGE);
    }
    // No entry, no bytes, no render.
    assert!(s.server.received().is_empty());
    assert!(s.calls().is_empty());
    assert!(s.cached().is_empty(), "{:?}", s.cached());
}

/// The page check uses the notes index as it is: a page image does not scan the store (the
/// review's `note_open` and the scanner keep the index fresh).
#[test]
fn a_page_image_does_not_scan_the_store() {
    let s = setup(vec![]);
    // The note grew to 20 pages in the store since the last scan: the index still says 12.
    s.store(&stored(&md5_hex(BYTES), pages(20)));
    assert_eq!(s.review.page_image(NOTE, 15).unwrap_err(), NO_SUCH_PAGE);
    assert!(s.server.received().is_empty());
    assert!(s.calls().is_empty());
}

#[test]
fn at_most_two_renders_run_at_once_newest_first() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    s.flag("hold", "");
    let ask = |index: usize| {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, index))
    };
    let first = ask(0);
    s.wait_until("the first render", || s.calls().len() == 1);
    let second = ask(1);
    s.wait_until("the second render", || s.calls().len() == 2);
    // A third page waits for a free run.
    let third = ask(2);
    s.wait_until("the third page to queue", || s.review.queued() == 1);
    assert_eq!(s.calls().len(), 2);
    let fourth = ask(3);
    s.wait_until("the fourth page to queue", || s.review.queued() == 2);
    assert_eq!(s.calls().len(), 2);
    // One run ends: the newest request goes first.
    s.flag("release-1", "");
    assert_eq!(first.join().unwrap().unwrap(), data_url(&png_of(1, BYTES)));
    s.wait_until("the next render", || s.calls().len() == 3);
    assert!(s.calls()[2].contains(" --page 4 "), "{:?}", s.calls());
    s.flag("release", "");
    assert_eq!(second.join().unwrap().unwrap(), data_url(&png_of(2, BYTES)));
    assert_eq!(fourth.join().unwrap().unwrap(), data_url(&png_of(4, BYTES)));
    assert_eq!(third.join().unwrap().unwrap(), data_url(&png_of(3, BYTES)));
    assert!(s.calls()[3].contains(" --page 3 "), "{:?}", s.calls());
}

#[test]
fn a_page_dropped_while_it_waits_for_a_run_leaves_the_queue() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
        (look(NOTE), entry()),
    ]);
    s.flag("hold", "");
    let ask = |index: usize| {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, index))
    };
    let first = ask(0);
    s.wait_until("the first render", || s.calls().len() == 1);
    let second = ask(1);
    s.wait_until("the second render", || s.calls().len() == 2);
    let third = ask(2);
    s.wait_until("the third page to queue", || s.review.queued() == 1);
    // It went far out of view before a run was free.
    s.review.drop_page(NOTE, 2);
    assert_eq!(third.join().unwrap().unwrap_err(), PAGE_DROPPED);
    // Its worker leaves the queue on its own thread, while both runs are still busy.
    s.wait_until("the dropped page to leave the queue", || {
        s.review.queued() == 0
    });
    assert_eq!(s.calls().len(), 2);
    s.flag("release", "");
    assert_eq!(first.join().unwrap().unwrap(), data_url(&png_of(1, BYTES)));
    assert_eq!(second.join().unwrap().unwrap(), data_url(&png_of(2, BYTES)));
    s.review.join();
    // No render ran for it.
    assert_eq!(s.calls().len(), 2, "{:?}", s.calls());
    assert!(
        s.calls().iter().all(|call| !call.contains(" --page 3 ")),
        "{:?}",
        s.calls()
    );
}

#[test]
fn a_dropped_page_stops_its_run() {
    let md5 = md5_hex(BYTES);
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
        (look(NOTE), entry()),
    ]);
    s.flag("linger", "325");
    let call = {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_image(NOTE, 4))
    };
    s.wait_until("the render", || s.calls().len() == 1);
    // Another page of the review is no reason to stop it.
    s.review.drop_page(NOTE, 3);
    s.review.drop_page(OTHER, 4);
    assert_eq!(s.review.running(), 1);
    assert!(!call.is_finished());
    s.review.drop_page(NOTE, 4);
    assert_eq!(call.join().unwrap().unwrap_err(), PAGE_DROPPED);
    assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
    s.review.join();
    assert!(!s.cache().join("pages").join(&md5).exists());
    assert!(
        s.cached().iter().all(|f| !f.contains(".tmp-")),
        "{:?}",
        s.cached()
    );
    // The page can be asked for again.
    fs::remove_file(s.bin.path().join("linger")).unwrap();
    assert_eq!(
        s.review.page_image(NOTE, 4).unwrap(),
        data_url(&png_of(5, BYTES))
    );
}

/// The library renamed the note on the server, and the pipeline did not write it again yet.
#[test]
fn a_renamed_note_has_its_text_from_where_the_store_has_it() {
    let s = setup(vec![(look(NEW), entry()), (look(NEW), entry())]);
    let md5 = md5_hex(BYTES);
    let one = page("P1", 0, "done", vec![block("b1", "x")]);
    s.store(&stored(&md5, vec![one]));
    let view = s.review.open_as(NEW, Some(NOTE)).unwrap();
    assert_eq!((view.path.as_str(), view.title.as_str()), (NEW, "New"));
    assert_eq!(rows(&view), [("P1", PageState::Done, "x", false)]);
    assert!(view.key.is_some() && !view.catching_up);
    assert!(
        s.calls().is_empty(),
        "the file is not read: {:?}",
        s.calls()
    );
    // Its pages count at the new path. The review at the old one is another one.
    s.review.close(NOTE);
    assert_eq!(s.review.page_image(NEW, 1).unwrap_err(), NO_SUCH_PAGE);
    s.review.close(NEW);
    assert_eq!(s.downloads(), 0);
}

/// It is renamed while its review is open, and not read again.
#[test]
fn a_renamed_review_keeps_its_page_count() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (look(NEW), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    s.info(&[("P1", false)]);
    let one = page("P1", 0, "done", vec![]);
    s.store(&stored(&md5_hex(BYTES), vec![one]));
    s.review.open(NOTE).unwrap();
    s.review.renamed(NOTE, NEW);
    assert_eq!(s.review.page_image(NEW, 1).unwrap_err(), NO_SUCH_PAGE);
    assert_eq!(
        s.review.page_image(NEW, 0).unwrap(),
        data_url(&png_of(1, BYTES))
    );
    // The old path keeps its count, because the note can come back to it.
    assert_eq!(s.review.page_image(NOTE, 1).unwrap_err(), NO_SUCH_PAGE);
    assert_eq!(lock(&s.review.inner.opened).len(), 2);
    assert!(s.info_calls().is_empty(), "its pages are counted already");
    // Each path is closed for itself.
    s.review.close(NOTE);
    assert_eq!(s.review.page_image(NEW, 1).unwrap_err(), NO_SUCH_PAGE);
    s.review.close(NEW);
    assert!(lock(&s.review.inner.opened).is_empty());
    // One that is not open has nothing to keep.
    s.review.renamed(NOTE, NEW);
    assert!(lock(&s.review.inner.opened).is_empty());
}

/// Another note was at this path when the pipeline read it.
#[test]
fn the_text_of_another_note_at_the_same_path_is_not_taken() {
    let s = setup(vec![
        (look(NOTE), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    let one = page("P1", 0, "done", vec![block("b1", "x")]);
    s.store(&stored(&md5_hex(BYTES), vec![one]));
    s.info(&[("P1", false)]);
    let view = s.review.open_as(NOTE, None).unwrap();
    assert_eq!(rows(&view), [("P1", PageState::Pending, "", false)]);
    assert_eq!(view.key, None);
}

/// A failed assertion or a log line must not have the text of a note.
#[test]
fn debug_has_no_handwriting() {
    let s = setup(vec![(look(NOTE), entry())]);
    let one = page("P1", 0, "done", vec![block("b1", "Dear diary")]);
    s.store(&stored(&md5_hex(BYTES), vec![one]));
    let view = s.review.open(NOTE).unwrap();
    assert_eq!(view.pages[0].markdown, "Dear diary");
    for text in [
        format!("{view:?}"),
        format!("{:?}", view.pages),
        format!("{:?}", view.pages[0].blocks),
    ] {
        assert!(!text.contains("diary"), "it has the text");
        assert!(!text.is_empty());
    }
}
