//! The lines of a made-up account. The ink is that of the public fixture `test1.note`, the
//! texts are made up.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use notedown_cloud::appdata::Digest;
use notedown_hand::{Collected, Error, Stroke, collect, ink_lines};
use notedown_note::{Notebook, VersionPolicy};
use notedown_pipeline::model::{Block, NoteState, PageOcrState, PageState};
use notedown_pipeline::page::stroke_list;
use notedown_pipeline::records::{Record, Records};
use notedown_pipeline::source::{JournalBatch, NoteBytes, ServerAccount, ServerData};
use notedown_pipeline::store::{TextStore, WriterLock};

const SLUG: &str = "me";

/// A server that only has note files, by path.
#[derive(Default)]
struct Server(BTreeMap<String, Vec<u8>>);

/// A server that fails as a whole after its first note. It counts how often it is asked.
struct Failing {
    error: fn() -> notedown_pipeline::Error,
    asked: AtomicUsize,
}

fn no<T>() -> notedown_pipeline::Result<T> {
    Err(notedown_pipeline::Error::Read("not in this test".into()))
}

impl ServerData for Server {
    fn describe(&self) -> String {
        "a test server".into()
    }
    fn accounts(&self) -> notedown_pipeline::Result<Vec<ServerAccount>> {
        no()
    }
    fn records(&self, _: &str) -> notedown_pipeline::Result<Records> {
        no()
    }
    fn record(&self, _: &str, _: &str) -> notedown_pipeline::Result<Option<Record>> {
        no()
    }
    fn note(&self, slug: &str, path: &str) -> notedown_pipeline::Result<NoteBytes> {
        assert_eq!(slug, SLUG);
        match path {
            "offline.note" => no(),
            _ => Ok(self
                .0
                .get(path)
                .map_or(NoteBytes::Missing, |b| NoteBytes::Found(b.clone()))),
        }
    }
    fn note_exists(&self, _: &str, _: &str) -> notedown_pipeline::Result<Option<bool>> {
        no()
    }
    fn digests(&self, _: &str) -> notedown_pipeline::Result<Vec<Digest>> {
        no()
    }
    fn journal(&self, _: &str, _: u64, _: usize) -> notedown_pipeline::Result<JournalBatch> {
        no()
    }
}

impl ServerData for Failing {
    fn describe(&self) -> String {
        "a failing server".into()
    }
    fn accounts(&self) -> notedown_pipeline::Result<Vec<ServerAccount>> {
        no()
    }
    fn records(&self, _: &str) -> notedown_pipeline::Result<Records> {
        no()
    }
    fn record(&self, _: &str, _: &str) -> notedown_pipeline::Result<Option<Record>> {
        no()
    }
    fn note(&self, _: &str, _: &str) -> notedown_pipeline::Result<NoteBytes> {
        match self.asked.fetch_add(1, Ordering::Relaxed) {
            0 => Ok(NoteBytes::Found(fixture())),
            _ => Err((self.error)()),
        }
    }
    fn note_exists(&self, _: &str, _: &str) -> notedown_pipeline::Result<Option<bool>> {
        no()
    }
    fn digests(&self, _: &str) -> notedown_pipeline::Result<Vec<Digest>> {
        no()
    }
    fn journal(&self, _: &str, _: u64, _: usize) -> notedown_pipeline::Result<JournalBatch> {
        no()
    }
}

fn fixture() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/notes/test1.note");
    std::fs::read(path).unwrap()
}

fn open(bytes: &[u8]) -> Notebook {
    Notebook::from_bytes(bytes.to_vec(), VersionPolicy::AllowUnknown).unwrap()
}

/// The fixture saved once more with an empty page `P-blank` before its own page.
fn with_a_blank_page_first() -> Vec<u8> {
    with_a_page_first("<PAGEID:P-blank><ORIENTATION:1000><TOTALPATH:0>")
}

/// The fixture saved once more with the page block `page` before its own page.
fn with_a_page_first(page: &str) -> Vec<u8> {
    let mut bytes = fixture();
    let nb = open(&bytes);
    let mut append = |text: String| {
        let at = bytes.len();
        bytes.extend_from_slice(&u32::try_from(text.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(text.as_bytes());
        at
    };
    let first = append(page.into());
    let mut footer = format!("<PAGE1:{first}><PAGE2:{}>", nb.pages[0].address);
    for (key, value) in nb.footer.iter().filter(|(key, _)| *key != "PAGE1") {
        footer.push_str(&format!("<{key}:{value}>"));
    }
    let at = append(footer);
    bytes.extend_from_slice(b"tail");
    bytes.extend_from_slice(&u32::try_from(at).unwrap().to_le_bytes());
    bytes
}

/// The lines of ink on the page of the fixture.
fn fixture_ink() -> Vec<Vec<Stroke>> {
    let strokes: Vec<Stroke> = open(&fixture())
        .strokes(0)
        .unwrap()
        .into_iter()
        .filter(|r| r.is_live_ink())
        .map(|r| {
            r.points_px
                .iter()
                .map(|p| [f64::from(p.0), f64::from(p.1)])
                .collect()
        })
        .collect();
    ink_lines(&strokes)
}

/// As many made-up lines as the page of the fixture has.
fn texts() -> Vec<String> {
    (1..=fixture_ink().len())
        .map(|n| format!("Made-up line {n}"))
        .collect()
}

fn block(label: &str, text: &str) -> Block {
    Block {
        id: "b1".into(),
        label: label.into(),
        bbox: [0, 0, 1000, 1000],
        text: text.into(),
        replaces: Vec::new(),
    }
}

/// The page of the fixture as it was read, with one block around its ink.
fn page() -> PageState {
    let nb = open(&fixture());
    PageState {
        page_id: nb.pages[0].id.clone().unwrap(),
        state: PageOcrState::Done,
        stroke_list: stroke_list(&nb, 0).unwrap(),
        blocks: vec![block("Text", &texts().join("\n"))],
        ..PageState::default()
    }
}

fn note(key: &str, pages: Vec<PageState>) -> NoteState {
    NoteState {
        key: format!("F{key}"),
        path: format!("{key}.note"),
        title: format!("Title of {key}"),
        pages,
        ..NoteState::default()
    }
}

/// Collects from `notes`. A note without an entry in `server` has the fixture as its file.
fn run_with(
    mut server: Server,
    notes: &[NoteState],
    progress: &mut dyn FnMut(usize, usize),
) -> Collected {
    let data = tempfile::tempdir().unwrap();
    let lock = WriterLock::take(data.path()).unwrap();
    let store = TextStore::open_writer(data.path(), SLUG, &lock).unwrap();
    for note in notes {
        store.save_note(&lock, note).unwrap();
        server.0.entry(note.path.clone()).or_insert_with(fixture);
    }
    let store = TextStore::at(data.path(), SLUG).unwrap();
    collect(&server, &store, SLUG, progress).unwrap()
}

fn run(notes: &[NoteState]) -> Collected {
    run_with(Server::default(), notes, &mut |_, _| {})
}

fn run_page(page: PageState) -> Collected {
    run(&[note("a", vec![page])])
}

/// Lines, pages, waiting, unreadable.
fn counts(c: &Collected) -> [usize; 4] {
    [c.lines.len(), c.pages, c.waiting, c.unreadable]
}

#[test]
fn a_page_with_a_block_around_its_ink_gives_its_lines() {
    let found = run_page(page());
    let ink = fixture_ink();
    assert!(ink.len() > 1);
    assert_eq!(counts(&found), [ink.len(), 1, 0, 0]);
    for ((line, text), strokes) in found.lines.iter().zip(texts()).zip(ink) {
        assert_eq!(line.text, text);
        assert_eq!(line.strokes, strokes);
        assert_eq!(line.id, notedown_hand::line_id(&strokes));
        assert_eq!((line.note.as_str(), line.page), ("Title of a", 1));
    }
}

#[test]
fn the_marks_of_the_ocr_are_not_in_the_lines() {
    let mut page = page();
    let marked: Vec<String> = texts().iter().map(|t| format!("- **{t}**")).collect();
    for between in ["\n", "<br>"] {
        page.blocks = vec![block("Text", &marked.join(between))];
        let found = run_page(page.clone());
        let kept: Vec<_> = found.lines.into_iter().map(|line| line.text).collect();
        assert_eq!(kept, texts(), "{between:?}");
    }
}

#[test]
fn a_page_with_other_strokes_than_its_text_waits() {
    let mut changed = page();
    changed.stroke_list.pop();
    assert_eq!(counts(&run_page(changed)), [0, 0, 1, 0]);
}

#[test]
fn only_pages_that_were_read_to_the_end_give_lines() {
    for state in [
        PageOcrState::Pending,
        PageOcrState::Failed,
        PageOcrState::Truncated,
    ] {
        let page = PageState { state, ..page() };
        assert_eq!(counts(&run_page(page)), [0, 0, 1, 0], "{state:?}");
    }
}

#[test]
fn a_page_without_text_waits_only_for_ocr() {
    let without = |state| PageState {
        state,
        blocks: Vec::new(),
        ..page()
    };
    let waiting = |state| counts(&run_page(without(state)));
    assert_eq!(waiting(PageOcrState::Pending), [0, 0, 1, 0]);
    assert_eq!(waiting(PageOcrState::Failed), [0, 0, 0, 0]);
    assert_eq!(waiting(PageOcrState::Truncated), [0, 0, 0, 0]);
}

#[test]
fn an_empty_page_counts_nowhere() {
    for state in [PageOcrState::Done, PageOcrState::Pending] {
        let blank = PageState {
            page_id: "P-blank".into(),
            state,
            ..PageState::default()
        };
        let server = Server([("a.note".to_string(), with_a_blank_page_first())].into());
        let found = run_with(server, &[note("a", vec![blank])], &mut |_, _| {});
        assert_eq!(counts(&found), [0, 0, 0, 0], "{state:?}");
    }
}

#[test]
fn deleted_and_unscoped_notes_are_left_out() {
    let deleted = NoteState {
        deleted: true,
        ..note("a", vec![page()])
    };
    let unscoped = NoteState {
        unscoped: true,
        ..note("b", vec![page()])
    };
    assert_eq!(counts(&run(&[deleted, unscoped])), [0, 0, 0, 0]);
}

#[test]
fn only_blocks_of_written_text_give_lines() {
    let lines = |label: &str| {
        let mut page = page();
        page.blocks[0].label = label.into();
        run_page(page).lines.len()
    };
    for label in ["Text", "List-Group", "Section-Header"] {
        assert_eq!(lines(label), texts().len(), "{label}");
    }
    for label in ["Table", "Picture", "Equation-Block", "text", ""] {
        assert_eq!(lines(label), 0, "{label}");
    }
}

#[test]
fn a_text_of_more_than_130_characters_gives_no_line() {
    let mut texts = texts();
    // Characters, not bytes.
    texts[0] = "ä".repeat(130);
    texts[1] = "ä".repeat(131);
    let mut page = page();
    page.blocks[0].text = texts.join("\n");
    let found = run_page(page);
    let kept: Vec<_> = found.lines.iter().map(|l| l.text.clone()).collect();
    texts.remove(1);
    assert_eq!(kept, texts);
}

#[test]
fn a_note_that_cannot_be_read_does_not_stop_the_others() {
    let server = Server([("a.note".to_string(), b"no note".to_vec())].into());
    let notes = ["a", "offline", "z"].map(|key| note(key, vec![page()]));
    let found = run_with(server, &notes, &mut |_, _| {});
    assert_eq!(counts(&found), [texts().len(), 1, 0, 2]);
    assert_eq!(found.lines[0].note, "Title of z");
}

/// Collects from five notes of `server`. Gives the error and how often it was asked.
fn stopped(error: fn() -> notedown_pipeline::Error) -> (Error, usize) {
    let data = tempfile::tempdir().unwrap();
    let lock = WriterLock::take(data.path()).unwrap();
    let store = TextStore::open_writer(data.path(), SLUG, &lock).unwrap();
    for key in ["a", "b", "c", "d", "e"] {
        store.save_note(&lock, &note(key, vec![page()])).unwrap();
    }
    let asked = AtomicUsize::new(0);
    let server = Failing { error, asked };
    let found = collect(&server, &store, SLUG, &mut |_, _| {});
    (found.unwrap_err(), server.asked.into_inner())
}

#[test]
fn a_server_that_fails_as_a_whole_stops_at_the_first_note() {
    use notedown_pipeline::Error as Server;
    let private = "http://secret.example.org";
    for (error, wanted) in [
        (
            (|| Server::NoAnswer("http://secret.example.org: no answer".into())) as fn() -> Server,
            "The server cannot be reached. Try again when it is on.",
        ),
        (
            || Server::TokenRefused("http://secret.example.org refused it".into()),
            "The server no longer accepts the OCR's login. Connect the OCR again, then try again.",
        ),
        (
            || Server::NotConnected("no token for http://secret.example.org".into()),
            "The OCR has no login for this account. Connect the OCR again, then try again.",
        ),
        (
            || Server::NoFolder("/Volumes/secret".into()),
            "The folder with the notes is not there. Connect it and try again.",
        ),
    ] {
        let (error, asked) = stopped(error);
        assert_eq!(error.to_string(), wanted);
        assert!(!format!("{error:?}").contains(private));
        assert_eq!(asked, 2, "{wanted}");
    }
}

#[test]
fn a_note_without_pages_is_not_opened() {
    let server = Server([("a.note".to_string(), b"no note".to_vec())].into());
    let notes = ["a", "offline"].map(|key| note(key, Vec::new()));
    let mut seen = Vec::new();
    let found = run_with(server, &notes, &mut |done, total| {
        seen.push((done, total));
    });
    assert_eq!(counts(&found), [0, 0, 0, 0]);
    assert_eq!(seen, [(1, 2), (2, 2)]);
}

#[test]
fn a_page_with_broken_strokes_does_not_stop_the_others() {
    let mut broken = fixture();
    let at = open(&broken).pages[0].totalpath.as_ref().unwrap().address as usize;
    // The number of records, after the length of the block.
    broken[at + 4..at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(open(&broken).strokes(0).is_err());
    let server = Server([("a.note".to_string(), broken)].into());
    let notes = ["a", "b"].map(|key| note(key, vec![page()]));
    let found = run_with(server, &notes, &mut |_, _| {});
    assert_eq!(counts(&found), [texts().len(), 1, 1, 0]);
}

#[test]
fn a_page_is_found_by_its_id_after_pages_were_reordered() {
    let server = Server([("a.note".to_string(), with_a_blank_page_first())].into());
    // The store still has the page at the first position.
    let found = run_with(server, &[note("a", vec![page()])], &mut |_, _| {});
    assert_eq!(counts(&found), [texts().len(), 1, 0, 0]);
    assert!(found.lines.iter().all(|l| l.page == 2));
}

#[test]
fn a_landscape_page_gives_no_lines() {
    // The same ink on a landscape page `P-wide`, then the page of the fixture.
    let ink = open(&fixture()).pages[0]
        .totalpath
        .as_ref()
        .unwrap()
        .address;
    let bytes = with_a_page_first(&format!(
        "<PAGEID:P-wide><ORIENTATION:1090><TOTALPATH:{ink}>"
    ));
    assert!(open(&bytes).pages[0].landscape);
    let wide = |state| PageState {
        page_id: "P-wide".into(),
        state,
        ..page()
    };
    let run = |pages| {
        let server = Server([("a.note".to_string(), bytes.clone())].into());
        run_with(server, &[note("a", pages)], &mut |_, _| {})
    };
    let found = run(vec![wide(PageOcrState::Done), page()]);
    assert_eq!(counts(&found), [texts().len(), 1, 0, 0]);
    assert!(found.lines.iter().all(|l| l.page == 2));
    assert_eq!(found.landscape, 1);
    // One that is not up to date waits like any other.
    let found = run(vec![wide(PageOcrState::Pending)]);
    assert_eq!(counts(&found), [0, 0, 1, 0]);
    assert_eq!(found.landscape, 0);
}

#[test]
fn a_page_that_is_not_in_the_note_waits() {
    let gone = PageState {
        page_id: "P-gone".into(),
        ..page()
    };
    assert_eq!(counts(&run_page(gone)), [0, 0, 1, 0]);
}

#[test]
fn the_same_ink_is_one_line_and_the_first_block_wins() {
    let mut page = page();
    page.blocks
        .push(block("Text", &texts().join("\n").to_uppercase()));
    let found = run_page(page);
    let kept: Vec<_> = found.lines.iter().map(|l| l.text.clone()).collect();
    assert_eq!(kept, texts());
}

#[test]
fn notes_are_in_the_order_of_their_paths() {
    // The files of the store are in the order of the keys.
    let mut notes = ["a", "b"].map(|key| note(key, vec![page()]));
    notes[0].path = "z.note".into();
    assert_eq!(run(&notes).lines[0].note, "Title of b");
}

#[test]
fn progress_counts_every_note() {
    let mut notes = ["a", "b", "offline"].map(|key| note(key, vec![page()]));
    notes[0].deleted = true;
    let mut seen = Vec::new();
    run_with(Server::default(), &notes, &mut |done, total| {
        seen.push((done, total));
    });
    assert_eq!(seen, [(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn an_error_of_the_store_has_no_text() {
    let data = tempfile::tempdir().unwrap();
    let notes = data.path().join("pipeline").join(SLUG).join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("a.json"),
        r#"{"key":"a","path":"a.note","title":"t","pages":"secret words"}"#,
    )
    .unwrap();
    let store = TextStore::at(data.path(), SLUG).unwrap();
    let error = collect(&Server::default(), &store, SLUG, &mut |_, _| {})
        .err()
        .unwrap();
    assert!(matches!(error, Error::Corrupt { .. }));
    assert!(!format!("{error} {error:?}").contains("secret"));
}
