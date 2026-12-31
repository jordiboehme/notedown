//! Save as PDF, with the server, the fake sidecar and the folders of the review's tests.

use super::*;
use crate::library::{CHANGED as OTHER_BINDING, LibraryEvent, Which};
use crate::review::pdf::*;
use std::sync::mpsc::{Receiver, Sender};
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
    let s = ready(4);
    let target = Target::with_old();
    // It cannot be read at all.
    s.flag("info", "no json");
    assert_eq!(s.save(&target).unwrap_err(), NOT_READ);
    assert!(s.pdf_calls().is_empty());
    // Its reason has the path of the cache in it.
    s.info(&[("P0", false)]);
    s.flag("fail-info", "error: /cache/notes/x.note: bad header");
    assert_eq!(s.save(&target).unwrap_err(), NOT_READ);
    fs::remove_file(s.bin.path().join("fail-info")).unwrap();
    // One of its pages is broken. What the program says is not for the user.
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
    let opened = |bytes: &[u8]| {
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
    let cache = |code| no_cache(&io::Error::from_raw_os_error(code));
    assert_eq!(cache(libc::ENOSPC), NO_SPACE);
    assert_eq!(cache(libc::EDQUOT), NO_SPACE);
    assert_eq!(cache(libc::EACCES), NO_CACHE);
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

/// Quit can come while the server says what the note is.
#[test]
fn a_save_that_comes_after_quit_does_not_begin() {
    let s = ready(0);
    let target = Target::new();
    let begin = || {
        let place = Place::of(&target.path()).unwrap();
        s.review.inner.begin_save(None, place)
    };
    let waits = begin().unwrap();
    s.review.quit();
    // Nor does one go on that the server answers late.
    assert_eq!(waits.has_note("late").unwrap_err(), QUITTING);
    drop(waits);
    assert_eq!(begin().err().as_deref(), Some(QUITTING));
    assert_eq!(s.review.saves(), 0);
}

/// The app ends right after it: nothing of a save may stay in the folder of the user.
#[test]
fn quit_waits_for_the_saves_but_not_for_long() {
    let s = ready(1);
    let target = Target::with_old();
    s.flag("linger", "344");
    let saving = s.saving(&target);
    s.wait_until("the PDF", || runs_in(s.bin.path(), "sleep 344"));
    let start = Instant::now();
    s.review.quit();
    assert_eq!(s.review.saves(), 0);
    assert!(start.elapsed() < QUIT_WAIT);
    assert_eq!(saving.join().unwrap().unwrap_err(), QUITTING);
    assert!(target.is_untouched() && !s.has_temp());
    // One that hangs does not hold the app up.
    let s = ready(0);
    s.review.hang_a_save(&target.path());
    let start = Instant::now();
    s.review.quit();
    let waited = start.elapsed();
    assert!(waited >= QUIT_WAIT && waited < QUIT_WAIT * 4, "{waited:?}");
    // The end of the core comes here once more.
    let start = Instant::now();
    s.review.quit();
    assert!(start.elapsed() < QUIT_WAIT / 2);
}

#[test]
fn a_stop_after_the_file_has_its_place_is_no_failure() {
    let failed = || Err(NOT_WRITTEN.to_owned());
    assert_eq!(outcome(Ok(()), Some(QUITTING)), Ok(()));
    assert_eq!(outcome(failed(), Some(QUITTING)), Err(QUITTING.to_owned()));
    assert_eq!(outcome(failed(), None), failed());
}

/// After a binding that failed the library does not say that the account is another one.
#[test]
fn another_account_ends_a_save_also_when_nobody_says_leave() {
    let s = ready(1);
    let target = Target::with_old();
    s.flag("linger", "345");
    let saving = s.saving(&target);
    s.wait_until("the PDF", || runs_in(s.bin.path(), "sleep 345"));
    let mut binding = s.review.library().binding();
    let relist = |binding: &crate::library::Binding| LibraryEvent::Relist {
        leave: false,
        binding: binding.clone(),
    };
    s.review.downgrade().heard(&relist(&binding));
    assert!(runs_in(s.bin.path(), "sleep 345") && !saving.is_finished());
    binding.account = Some("another".to_owned());
    s.review.downgrade().heard(&relist(&binding));
    s.wait_until("the end", || saving.is_finished());
    assert_eq!(saving.join().unwrap().unwrap_err(), OTHER_BINDING);
    assert!(target.is_untouched());
}

/// Nobody waits for the count of the pages of a large note.
#[test]
fn a_stop_ends_the_count_of_the_pages_too() {
    let s = ready(1);
    s.flag("slow-info", "346");
    let target = Target::with_old();
    let saving = s.saving(&target);
    s.wait_until("the count", || runs_in(s.bin.path(), "sleep 346"));
    let start = Instant::now();
    s.review.downgrade().bound_for(None);
    s.wait_until("the end", || saving.is_finished());
    assert!(start.elapsed() < INFO_TIMEOUT / 2);
    assert_eq!(saving.join().unwrap().unwrap_err(), OTHER_BINDING);
    assert!(gone(s.bin.path()) && target.is_untouched());
}

/// The list is not what the user looks at.
#[test]
fn a_new_binding_during_the_download_says_try_again() {
    let (arrived, downloading) = std::sync::mpsc::channel();
    let (go, held) = std::sync::mpsc::channel();
    let hold = Act::Hold {
        answer: String::new(),
        arrived,
        go: held,
    };
    let s = setup(vec![(look(NOTE), entry()), (FILE.to_owned(), hold)]);
    let target = Target::new();
    let saving = s.saving(&target);
    downloading.recv_timeout(WAIT).unwrap();
    s.review.library().relogin();
    assert_eq!(saving.join().unwrap().unwrap_err(), OTHER_BINDING);
    let _ = go.send(());
}

#[test]
fn two_notes_are_not_saved_to_one_file() {
    // The server is not asked for a save that is refused.
    let s = ready(1);
    let target = Target::new();
    // The first one does not end yet.
    let place = Place::of(&target.path()).unwrap();
    let first = s.review.inner.begin_save(None, place).unwrap();
    // The same file by other ways: in lower case, and through a link to the folder.
    let elsewhere = tempfile::tempdir().unwrap();
    let link = elsewhere.path().join("link");
    std::os::unix::fs::symlink(target.dir.path(), &link).unwrap();
    for same in [
        target.path(),
        target.dir.path().join("PLAN.pdf"),
        link.join("Plan.pdf"),
    ] {
        let second = s.review.save_pdf(s.of(), &which(), &same);
        assert_eq!(second.unwrap_err(), SAME_PLACE);
    }
    assert!(s.pdf_calls().is_empty() && target.names().is_empty());
    // Then it is free again.
    drop(first);
    s.save(&target).unwrap();
}

/// A route whose answer waits. The first part says that the call is there, the second lets it go.
fn held(route: String, answer: String) -> ((String, Act), Receiver<()>, Sender<()>) {
    let (arrived, asked) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    let hold = Act::Hold {
        answer,
        arrived,
        go: wait,
    };
    ((route, hold), asked, go)
}

/// The server can be slow to say what the note is.
#[test]
fn a_save_has_its_place_while_it_waits_for_the_server() {
    let Act::Answer(answer) = entry() else {
        unreachable!()
    };
    let (first, asked, go) = held(look(NOTE), answer);
    let file = (FILE.to_owned(), bytes_of(BYTES));
    let s = setup(vec![first, (look(NOTE), entry()), file]);
    s.info(&[("P0", false)]);
    let target = Target::new();
    let saving = s.saving(&target);
    asked.recv_timeout(WAIT).unwrap();
    assert_eq!(s.save(&target).unwrap_err(), SAME_PLACE);
    assert!(target.names().is_empty());
    go.send(()).unwrap();
    saving.join().unwrap().unwrap();
    assert_eq!(target.names(), ["Plan.pdf"]);
}

/// The server hangs, and another account comes. The call for the account of before can take long to end.
#[test]
fn a_stopped_save_without_a_note_keeps_no_place_and_writes_nothing() {
    let Act::Answer(answer) = entry() else {
        unreachable!()
    };
    let (first, asked, go) = held(look(NOTE), answer);
    let file = (FILE.to_owned(), bytes_of(BYTES));
    let s = setup(vec![first, (look(NOTE), entry()), file]);
    s.info(&[("P0", false)]);
    s.flag("hold", "");
    let target = Target::with_old();
    let old = s.saving(&target);
    asked.recv_timeout(WAIT).unwrap();
    s.review.downgrade().bound_for(None);
    let new = s.saving(&target);
    s.wait_until("the new PDF or its end", || {
        new.is_finished() || s.pdf_calls().len() == 1
    });
    assert!(!new.is_finished(), "{:?}", new.join());
    // The answer comes while the new one runs.
    go.send(()).unwrap();
    assert_eq!(old.join().unwrap().unwrap_err(), OTHER_BINDING);
    assert!(target.is_untouched() && s.pdf_calls().len() == 1);
    s.flag("release", "");
    new.join().unwrap().unwrap();
    assert_eq!(fs::read(target.path()).unwrap(), pdf_of(BYTES));
    assert_eq!((target.names().len(), s.pdf_calls().len()), (1, 1));
}

#[test]
fn the_end_of_a_stopped_save_frees_only_its_own_place() {
    let s = ready(0);
    let target = Target::new();
    let begin = || {
        let place = Place::of(&target.path()).unwrap();
        s.review.inner.begin_save(Some("me".to_owned()), place)
    };
    let old = begin().unwrap();
    assert_eq!(begin().err().as_deref(), Some(SAME_PLACE));
    s.review.downgrade().bound_for(None);
    let new = begin().expect("the old one does not count");
    assert_eq!(old.has_note("old").unwrap_err(), OTHER_BINDING);
    drop(old);
    assert_eq!(begin().err().as_deref(), Some(SAME_PLACE));
    // One that has its note can have files, so it counts until its end.
    new.has_note("new").unwrap();
    s.review.downgrade().bound_for(None);
    assert_eq!(begin().err().as_deref(), Some(SAME_PLACE));
    drop(new);
    assert!(begin().is_ok());
}

/// Or nothing could be saved there until the app ends.
#[test]
fn a_look_that_finds_nothing_frees_the_place() {
    let target = Target::new();
    let is_free = |s: &Setup| {
        let place = Place::of(&target.path()).unwrap();
        s.review.saves() == 0 && s.review.inner.begin_save(None, place).is_ok()
    };
    // The server fails.
    let s = ready(0);
    assert!(s.save(&target).is_err());
    assert!(is_free(&s));
    // The library binds again.
    let (first, asked, go) = held(look(NOTE), String::new());
    let s = setup(vec![first]);
    let saving = s.saving(&target);
    asked.recv_timeout(WAIT).unwrap();
    s.review.library().relogin();
    let _ = go.send(());
    assert!(saving.join().unwrap().is_err());
    assert!(is_free(&s));
    // A fault in the code.
    let (review, of, path) = (s.review.clone(), s.of(), target.path());
    let look = || panic!("the test ends the look");
    let saving = std::thread::spawn(move || review.save_pdf_of(PDF_TIMEOUT, of, look, &path));
    assert!(saving.join().is_err());
    assert!(is_free(&s));
}

/// Quit has nothing to wait for then: the save has no file yet.
#[test]
fn a_save_that_waits_for_the_server_does_not_hold_quit_up() {
    let Act::Answer(answer) = entry() else {
        unreachable!()
    };
    let (first, asked, go) = held(look(NOTE), answer);
    let s = setup(vec![first]);
    let target = Target::with_old();
    let saving = s.saving(&target);
    asked.recv_timeout(WAIT).unwrap();
    let start = Instant::now();
    s.review.quit();
    assert!(start.elapsed() < QUIT_WAIT / 2);
    go.send(()).unwrap();
    assert_eq!(saving.join().unwrap().unwrap_err(), QUITTING);
    assert!(s.calls().is_empty() && target.is_untouched());
}

#[test]
fn two_places_are_the_same_when_they_mean_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| Place::of(&dir.path().join(name)).unwrap();
    fs::create_dir(dir.path().join("a")).unwrap();
    fs::create_dir(dir.path().join("b")).unwrap();
    fs::write(dir.path().join("b/Real.pdf"), OLD).unwrap();
    std::os::unix::fs::symlink("../b/Real.pdf", dir.path().join("a/Link.pdf")).unwrap();
    assert!(at("a/Plan.pdf") == at("b/../a/Plan.pdf"));
    assert!(at("a/Plan.pdf") != at("b/Plan.pdf"));
    assert!(at("a/Plan.pdf") != at("a/Plan 2.pdf"));
    assert!(at("a/Link.pdf") == at("b/Real.pdf"));
    // One name in the two ways to write it.
    assert!(at("a/M\u{fc}ller.pdf") == at("a/Mu\u{308}ller.pdf"));
}

/// On the same volume it is the file of the program itself, so nothing hidden is ever in the folder of the
/// user.
#[test]
fn the_pdf_moves_to_its_place_or_is_copied_to_another_volume() {
    use std::os::unix::fs::MetadataExt;
    type Rename = fn(&Path, &Path) -> io::Result<()>;
    let other_volume: Rename = |_, _| Err(io::Error::from_raw_os_error(libc::EXDEV));
    let same: Rename = |from, to| fs::rename(from, to);
    for (rename, moves) in [(same, true), (other_volume, false)] {
        let target = Target::with_old();
        let cache = tempfile::tempdir().unwrap();
        let made = cache.path().join("made.pdf");
        fs::write(&made, pdf_of(BYTES)).unwrap();
        let id = fs::metadata(&made).unwrap().ino();
        put(&made, &target.path(), &Slot::default(), rename).unwrap();
        assert_eq!(fs::read(target.path()).unwrap(), pdf_of(BYTES));
        assert_eq!(target.names(), ["Plan.pdf"]);
        let now = fs::metadata(target.path()).unwrap();
        assert_eq!((now.ino() == id, made.exists()), (moves, !moves));
    }
    // A stop comes before it, and another fault is no reason to copy.
    let slot = Slot::default();
    let target = Target::with_old();
    let cache = tempfile::tempdir().unwrap();
    let made = cache.path().join("made.pdf");
    fs::write(&made, pdf_of(BYTES)).unwrap();
    for code in [libc::ENOSPC, libc::EACCES, libc::EPERM, libc::EIO] {
        let fails = |_: &Path, _: &Path| Err(io::Error::from_raw_os_error(code));
        let why = put(&made, &target.path(), &slot, fails).unwrap_err();
        assert_eq!(why.raw_os_error(), Some(code));
        assert!(target.is_untouched());
    }
    stop(&mut lock(&slot.state), QUITTING);
    assert!(put(&made, &target.path(), &slot, same).is_err());
    assert!(target.is_untouched());
}

/// As every other new file of the user.
#[test]
fn the_pdf_has_the_rights_of_a_new_file() {
    let s = ready(1);
    let target = Target::new();
    s.save(&target).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode();
    let usual = target.dir.path().join("usual");
    fs::write(&usual, "").unwrap();
    assert_eq!(mode(&target.path()), mode(&usual));
    let made = target.dir.path().join("made");
    fs::write(&made, pdf_of(BYTES)).unwrap();
    let other_volume = |_: &Path, _: &Path| Err(io::Error::from_raw_os_error(libc::EXDEV));
    let copied = target.dir.path().join("copied");
    put(&made, &copied, &Slot::default(), other_volume).unwrap();
    assert_eq!(mode(&copied), mode(&usual));
}

/// The one behind it is what the user means.
#[test]
fn a_link_at_the_place_stays() {
    let s = ready(1);
    let real = Target::with_old();
    let target = Target::new();
    std::os::unix::fs::symlink(real.path(), target.path()).unwrap();
    s.save(&target).unwrap();
    assert!(target.path().is_symlink());
    assert_eq!(fs::read(real.path()).unwrap(), pdf_of(BYTES));
}

#[test]
fn each_run_has_its_own_limit() {
    let s = ready(2);
    s.review.page_png(NOTE, 0).unwrap();
    s.save(&Target::new()).unwrap();
    let limits = lock(&s.review.inner.limits).clone();
    let of = |kind: &str| limits.iter().find(|one| one.0 == kind).map(|one| one.1);
    assert_eq!(of("--info"), Some(INFO_TIMEOUT));
    assert_eq!(of("--page"), Some(RENDER_TIMEOUT));
    assert_eq!(of("--pdf"), Some(PDF_TIMEOUT));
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
