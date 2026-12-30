//! Save as PDF, with the server, the fake sidecar and the folders of the review's tests.

use super::*;
use crate::library::{CHANGED as OTHER_BINDING, Which};
use crate::review::pdf::*;
use std::thread::JoinHandle;

const OLD: &[u8] = b"the PDF of last week";

fn which() -> Which {
    Which::At {
        path: NOTE.to_owned(),
        kind: EntryKind::File,
    }
}

/// A folder of the user, with the place for the PDF.
struct Target {
    dir: tempfile::TempDir,
}

impl Target {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// With a PDF of an earlier save.
    fn with_old() -> Self {
        let target = Self::new();
        fs::write(target.path(), OLD).unwrap();
        target
    }

    fn path(&self) -> PathBuf {
        self.dir.path().join("Plan.pdf")
    }

    fn names(&self) -> Vec<String> {
        let read = fs::read_dir(self.dir.path()).unwrap();
        let mut names: Vec<_> = read
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Nothing but the old PDF, as it was.
    fn is_untouched(&self) -> bool {
        self.names() == ["Plan.pdf"] && fs::read(self.path()).unwrap() == OLD
    }
}

fn pdf_of(bytes: &[u8]) -> Vec<u8> {
    [b"%PDF-1.7 of ", bytes].concat()
}

/// A server that answers for the note `times` times and sends its bytes once.
fn ready(times: usize) -> Setup {
    let mut routes: Vec<_> = (0..times).map(|_| (look(NOTE), entry())).collect();
    routes.push((FILE.to_owned(), bytes_of(BYTES)));
    let s = setup(routes);
    s.info(&[("P0", false)]);
    s
}

impl Setup {
    fn of(&self) -> u64 {
        self.review.library().binding().generation
    }

    fn save(&self, target: &Target) -> Result<(), String> {
        self.review.save_pdf(self.of(), &which(), &target.path())
    }

    /// The same on a thread of its own.
    fn saving(&self, target: &Target) -> JoinHandle<Result<(), String>> {
        let (review, of, path) = (self.review.clone(), self.of(), target.path());
        std::thread::spawn(move || review.save_pdf(of, &which(), &path))
    }

    fn pdf_calls(&self) -> Vec<String> {
        let calls = self.calls().into_iter();
        calls.filter(|call| call.contains("--pdf")).collect()
    }

    fn has_temp(&self) -> bool {
        let is_temp = |file: &String| file.contains(".tmp-") || file.ends_with(".part");
        self.cached().iter().any(is_temp)
    }
}

#[test]
fn the_file_name_is_the_title_with_safe_characters() {
    assert_eq!(file_name("Plan"), "Plan.pdf");
    assert_eq!(file_name("a/b:c"), "a-b-c.pdf");
    assert_eq!(file_name(""), "Note.pdf");
}

#[test]
fn a_note_is_saved_as_a_pdf() {
    let s = ready(2);
    let target = Target::with_old();
    s.save(&target).unwrap();
    assert_eq!(fs::read(target.path()).unwrap(), pdf_of(BYTES));
    assert_eq!(target.names(), ["Plan.pdf"]);
    // The pages are pictures without the template, as the window shows them.
    let md5 = md5_hex(BYTES);
    let note = s.cache().join("notes").join(format!("{md5}.note"));
    let calls = s.pdf_calls();
    assert_eq!(calls.len(), 1);
    let wanted = format!(
        "render {} --pdf --allow-unknown-version --out ",
        note.display()
    );
    let out = calls[0].strip_prefix(&wanted).expect(&calls[0]);
    assert_eq!(Path::new(out).parent(), Some(&*s.cache().join("pages")));
    let kept = ["notes/".to_owned(), format!("notes/{md5}.note")];
    assert_eq!(
        s.cached(),
        [kept.as_slice(), &["pages/".to_owned()]].concat()
    );
    // The bytes of the note are loaded once.
    s.save(&target).unwrap();
    assert_eq!(s.downloads(), 1);
}

#[test]
fn a_note_that_nobody_read_is_saved_too() {
    let s = setup(vec![
        (look(NEW), entry()),
        (FILE.to_owned(), bytes_of(BYTES)),
    ]);
    s.info(&[("X", false)]);
    let target = Target::new();
    let which = Which::At {
        path: NEW.to_owned(),
        kind: EntryKind::File,
    };
    s.review.save_pdf(s.of(), &which, &target.path()).unwrap();
    assert_eq!(fs::read(target.path()).unwrap(), pdf_of(BYTES));
}

#[test]
fn a_note_of_another_binding_is_not_saved() {
    let s = ready(1);
    let target = Target::with_old();
    for of in [s.of() - 1, s.of() + 1] {
        let saved = s.review.save_pdf(of, &which(), &target.path());
        assert_eq!(saved.unwrap_err(), OTHER_BINDING);
    }
    assert!(target.is_untouched() && s.calls().is_empty());
    assert_eq!(s.server.received().len(), 0);
}

#[test]
fn a_note_that_was_deleted_says_so() {
    let s = setup(vec![(look(NOTE), not_found())]);
    let target = Target::with_old();
    assert_eq!(
        s.save(&target).unwrap_err(),
        "This file is not there anymore."
    );
    assert!(target.is_untouched() && s.calls().is_empty());
}

#[test]
fn an_md5_that_is_none_never_becomes_a_path() {
    let s = setup(vec![(look(NOTE), entry_of(json!("../../x"), "file"))]);
    let target = Target::new();
    assert_eq!(s.save(&target).unwrap_err(), NO_MD5);
    assert!(target.names().is_empty() && s.cached().is_empty());
}

#[test]
fn a_broken_note_leaves_the_old_pdf() {
    let s = ready(3);
    let target = Target::with_old();
    // It cannot be read at all.
    s.flag("info", "no json");
    assert_eq!(s.save(&target).unwrap_err(), NOT_READ);
    assert!(s.pdf_calls().is_empty());
    // One of its pages is broken. What the program says is not for the user.
    s.info(&[("P0", false)]);
    s.flag("fail", "error: cannot render the PDF: /x/y.note: bad block");
    assert_eq!(s.save(&target).unwrap_err(), NO_PDF);
    s.flag("fail", "error: cannot write x: gone (os error 28)");
    assert_eq!(s.save(&target).unwrap_err(), NO_SPACE);
    assert!(target.is_untouched() && !s.has_temp());
}

/// Preview calls a PDF without a page damaged.
#[test]
fn a_note_without_pages_gives_no_pdf() {
    let s = ready(1);
    s.info(&[]);
    let target = Target::with_old();
    assert_eq!(s.save(&target).unwrap_err(), NO_PAGES);
    assert!(target.is_untouched() && s.pdf_calls().is_empty());
}

#[test]
fn only_a_pdf_from_the_folder_of_the_run_is_taken() {
    let s = ready(3);
    let target = Target::with_old();
    let foreign = s.root.path().join("foreign.pdf");
    fs::write(&foreign, pdf_of(b"another one")).unwrap();
    s.flag("prints", &foreign.display().to_string());
    assert_eq!(s.save(&target).unwrap_err(), NO_PDF);
    s.flag("prints", "");
    assert_eq!(s.save(&target).unwrap_err(), NO_PDF);
    assert!(target.is_untouched());
}

#[test]
fn only_what_begins_as_a_pdf_is_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Plan.pdf");
    let mut opened = |bytes: &[u8]| {
        fs::write(&path, bytes).unwrap();
        crate::review::pdf::open_pdf(&path).is_ok()
    };
    assert!(opened(&pdf_of(BYTES)));
    assert!(!opened(b"error: no PDF") && !opened(b"%PD") && !opened(b""));
}

/// A long PDF on a slow disk.
#[test]
fn a_stop_comes_into_the_copy_too() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("from"), pdf_of(BYTES)).unwrap();
    let mut from = fs::File::open(dir.path().join("from")).unwrap();
    let mut to = fs::File::create(dir.path().join("to")).unwrap();
    let slot = Slot::default();
    stop(&mut lock(&slot.state), QUITTING);
    assert!(crate::review::pdf::copy(&mut from, &mut to, &slot).is_err());
    assert_eq!(to.metadata().unwrap().len(), 0);
}

#[test]
fn a_place_that_takes_no_file_says_why() {
    let s = ready(3);
    let target = Target::with_old();
    let mode = |mode| fs::set_permissions(target.dir.path(), fs::Permissions::from_mode(mode));
    mode(0o555).unwrap();
    let saved = s.save(&target);
    mode(0o755).unwrap();
    assert_eq!(saved.unwrap_err(), NOT_ALLOWED);
    assert!(target.is_untouched());
    let save = |path: &Path| s.review.save_pdf(s.of(), &which(), path);
    let gone = target.dir.path().join("gone").join("Plan.pdf");
    assert_eq!(save(&gone).unwrap_err(), NO_TARGET);
    // A folder stands at the place.
    let folder = target.dir.path().join("folder");
    fs::create_dir_all(folder.join("inside")).unwrap();
    assert_eq!(save(&folder).unwrap_err(), NOT_WRITTEN);
    assert_eq!(target.names(), ["Plan.pdf", "folder"]);
}

#[test]
fn a_full_disk_says_so() {
    let why = |code| crate::review::pdf::why_not_written(&io::Error::from_raw_os_error(code));
    assert_eq!(why(libc::ENOSPC), NO_SPACE);
    assert_eq!(why(libc::EDQUOT), NO_SPACE);
    assert_eq!(why(libc::EROFS), NOT_ALLOWED);
    assert_eq!(why(libc::EIO), NOT_WRITTEN);
}

#[test]
fn another_account_and_quit_end_a_save() {
    type End = fn(&Setup);
    let ends: [(End, &str); 3] = [
        (
            |s| s.review.downgrade().bound_for(Some("another")),
            OTHER_BINDING,
        ),
        (|s| s.review.downgrade().bound_for(None), OTHER_BINDING),
        (|s| s.review.quit(), QUITTING),
    ];
    for (end, why) in ends {
        let s = ready(2);
        let target = Target::with_old();
        s.flag("linger", "341");
        let saving = s.saving(&target);
        s.wait_until("the PDF", || runs_in(s.bin.path(), "sleep 341"));
        end(&s);
        assert_eq!(saving.join().unwrap().unwrap_err(), why);
        assert!(gone(s.bin.path()), "{}", left_in(s.bin.path()));
        assert!(target.is_untouched() && !s.has_temp());
    }
    let s = ready(1);
    s.review.quit();
    assert_eq!(s.save(&Target::new()).unwrap_err(), QUITTING);
    assert!(s.calls().is_empty());
}

/// The user leaves the note, the window or the network, and still wants the file.
#[test]
fn a_save_goes_on_without_its_note_and_its_window() {
    let s = ready(1);
    let target = Target::new();
    s.flag("hold", "");
    let saving = s.saving(&target);
    s.wait_until("the PDF", || s.pdf_calls().len() == 1);
    s.review.close(NOTE);
    s.review.close_all();
    let account = s.review.library().binding().account;
    s.review.downgrade().bound_for(account.as_deref());
    s.flag("release", "");
    saving.join().unwrap().unwrap();
    assert_eq!(fs::read(target.path()).unwrap(), pdf_of(BYTES));
}

#[test]
fn another_account_ends_the_download_for_a_save() {
    let (arrived, downloading) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel();
    let etag = format!("\"{}\"", md5_hex(BYTES));
    let file = file_answer("200 OK", &[("etag", &etag)], BYTES);
    let hold = Act::Hold {
        answer: String::from_utf8(file).unwrap(),
        arrived,
        go: held,
    };
    let s = setup(vec![(look(NOTE), entry()), (FILE.to_owned(), hold)]);
    let target = Target::with_old();
    let saving = s.saving(&target);
    downloading.recv_timeout(WAIT).unwrap();
    s.review.downgrade().bound_for(Some("another"));
    assert_eq!(saving.join().unwrap().unwrap_err(), OTHER_BINDING);
    go.send(()).unwrap();
    assert!(s.calls().is_empty() && target.is_untouched() && !s.has_temp());
}

#[test]
fn pages_are_drawn_while_a_pdf_is_made() {
    let s = ready(3);
    s.flag("hold", "");
    let target = Target::new();
    let saving = s.saving(&target);
    s.wait_until("the PDF", || s.pdf_calls().len() == 1);
    let page = |index| {
        let review = s.review.clone();
        std::thread::spawn(move || review.page_png(NOTE, index))
    };
    let pages = [page(0), page(1)];
    let is_page = |call: &String| call.contains("--page");
    s.wait_until("both pages", || {
        s.calls().iter().filter(|c| is_page(c)).count() == RUNS_AT_ONCE
    });
    s.flag("release-1", "");
    s.flag("release-2", "");
    for page in pages {
        page.join().unwrap().unwrap();
    }
    assert!(!saving.is_finished() && target.names().is_empty());
    s.flag("release", "");
    saving.join().unwrap().unwrap();
}

#[test]
fn one_pdf_is_made_at_a_time() {
    let s = ready(3);
    s.flag("hold", "");
    let targets = [Target::new(), Target::new()];
    let saving = targets.each_ref().map(|target| s.saving(target));
    s.wait_until("the saves", || s.review.saves() == 2);
    s.wait_until("the first PDF", || !s.pdf_calls().is_empty());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(s.pdf_calls().len(), 1);
    // The one that waits ends too.
    s.review.downgrade().bound_for(None);
    for saving in saving {
        assert_eq!(saving.join().unwrap().unwrap_err(), OTHER_BINDING);
    }
    assert_eq!(s.pdf_calls().len(), 1);
    // And the next one has its turn.
    s.flag("release", "");
    s.save(&targets[0]).unwrap();
    assert_eq!(s.review.saves(), 0);
}

#[test]
fn a_pdf_that_takes_too_long_is_ended() {
    let s = ready(1);
    s.flag("linger", "342");
    let target = Target::with_old();
    let limit = Duration::from_millis(300);
    let saved = s
        .review
        .save_pdf_within(limit, s.of(), &which(), &target.path());
    assert_eq!(saved.unwrap_err(), PDF_TOO_LONG);
    assert!(target.is_untouched() && !s.has_temp());
    s.wait_until("the end of the run", || gone(s.bin.path()));
}

#[test]
fn the_cache_is_trimmed_after_a_save_but_not_below_it() {
    let s = setup_with_limit(
        vec![(look(NOTE), entry()), (FILE.to_owned(), bytes_of(BYTES))],
        1,
    );
    s.info(&[("P0", false)]);
    let old = format!("notes/{}.note", md5_hex(b"another note"));
    fs::create_dir_all(s.cache().join("notes")).unwrap();
    fs::write(s.cache().join(&old), b"another note").unwrap();
    s.save(&Target::new()).unwrap();
    let own = format!("notes/{}.note", md5_hex(BYTES));
    let cached = s.cached();
    assert!(
        !cached.contains(&old) && cached.contains(&own),
        "{cached:?}"
    );
}

/// With the real program and a real note:
/// `NOTEDOWN=<program> cargo test -p notedown-app-core --lib real_program -- --ignored --nocapture`.
/// `NOTE` names another note.
#[test]
#[ignore = "needs the notedown program, by hand"]
fn the_real_program_makes_a_pdf_of_a_real_note() {
    let program = std::env::var_os("NOTEDOWN").expect("NOTEDOWN");
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/notes/test2.note"
    );
    let note = std::env::var_os("NOTE").unwrap_or_else(|| fixture.into());
    let bytes = fs::read(note).unwrap();
    let entry = json!({"id": 41, "path": NOTE, "name": "Plan.note", "kind": "file",
                       "size": bytes.len(), "md5": md5_hex(&bytes), "mtimeMs": 1, "writable": true});
    let entry = Act::Answer(answer("200 OK", &entry.to_string()));
    let s = setup(vec![
        (look(NOTE), entry),
        (FILE.to_owned(), bytes_of(&bytes)),
    ]);
    fs::remove_file(s.bin.path().join("notedown")).unwrap();
    std::os::unix::fs::symlink(program, s.bin.path().join("notedown")).unwrap();
    let target = Target::new();
    let start = Instant::now();
    s.save(&target).unwrap();
    let pdf = fs::read(target.path()).unwrap();
    let pages = s.review.inner.infos.lock().unwrap()[&md5_hex(&bytes)].len();
    println!("{pages} pages, {} bytes, {:?}", pdf.len(), start.elapsed());
    let count = format!("/Count {pages}");
    assert!(pages > 0 && String::from_utf8_lossy(&pdf).contains(&count));
    assert!(pdf.trim_ascii_end().ends_with(b"%%EOF") && !s.has_temp());
}
