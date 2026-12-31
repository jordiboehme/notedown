//! The worker of the jobs and the bin, with a core that the test holds in its hand.
//!
//! No test waits for a time. [`GUARD`] only ends a test that would hang.

#[path = "../../model/tests/common/mod.rs"]
mod facts;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use egui::{Context, ViewportId};
use facts::office::{Office, change, clash, deleted, done, failed, into, item, upload};
use facts::window::{ACCOUNT, binding};
use notedown_app_core::library::{
    Binding, Choice, EntryKind, Job, JobState, LibraryError, LibraryEvent, LibraryState,
    RecycleItem, RecyclePage, StateView, UploadAsk, Which,
};
use notedown_app_core::starts::{INSTALLING, Starting, Starts};
use notedown_app_model::actions::Item;
use notedown_app_model::file_command::{CHANGED, FileCommand};
use notedown_app_model::jobs::{JobAction, JobLine, JobRow, Tone};
use notedown_app_model::library::{Library, Memory, News};
use notedown_app_model::place::At;
use notedown_app_model::rows::RowKind;
use notedown_app_model::work::Work;
use notedown_gui::files::{FileCore, FileWorker, FindInBin};
use notedown_gui::worker::Events;

const GUARD: Duration = Duration::from_secs(60);
const SECRET: &str = "the-word-nobody-may-see";
const NOW: u64 = 1_000;

struct Call {
    name: String,
    thread: ThreadId,
    /// Lets the call go on. A call whose `go` is dropped panics.
    go: Sender<()>,
}

impl Call {
    fn go(self) {
        self.go.send(()).unwrap();
    }
}

/// A core whose calls wait until the test lets them go.
struct Held {
    calls: Mutex<Sender<Call>>,
    /// What the bin has, page by page.
    bin: Mutex<Vec<Vec<RecycleItem>>>,
    ended: Mutex<Job>,
    /// Where the bin has what is deleted.
    key: Mutex<Option<String>>,
    starts: Starts,
}

/// Tells the test of a call, and waits until it may go on.
fn wait(calls: &Sender<Call>, name: String) {
    let (go, wait) = mpsc::channel();
    let thread = std::thread::current().id();
    let _ = calls.send(Call { name, thread, go });
    assert!(wait.recv().is_ok(), "{SECRET}");
}

impl Held {
    fn call(&self, name: impl Into<String>) {
        let calls = self.calls.lock().unwrap().clone();
        wait(&calls, name.into());
    }

    fn job(&self, name: String) -> Job {
        self.call(name);
        self.ended.lock().unwrap().clone()
    }
}

/// What a change is for, in short.
fn said(which: &Which) -> String {
    match which {
        Which::Found { id, path, kind } => format!("{id} as {kind:?} {path}"),
        Which::Id(id) => id.to_string(),
        Which::At { path, kind } => format!("{kind:?} {path}"),
    }
}

/// Each name begins with the binding that it is for.
impl FileCore for Held {
    fn may_start(&self) -> Result<Starting, String> {
        self.starts.may()
    }

    fn binding(&self) -> Binding {
        self.call("binding");
        binding(1, ACCOUNT)
    }

    fn new_folder(&self, of: u64, parent: &str, name: &str) -> Job {
        self.job(format!("{of}: new folder {name} in {parent}"))
    }

    fn rename(&self, of: u64, which: &Which, name: &str) -> Job {
        self.job(format!("{of}: rename {} to {name}", said(which)))
    }

    fn move_to(&self, of: u64, which: &Which, folder: &str) -> Job {
        self.job(format!("{of}: move {} to {folder}", said(which)))
    }

    fn delete(&self, of: u64, which: &Which) -> (Job, Option<FindInBin>) {
        let job = self.job(format!("{of}: delete {}", said(which)));
        let calls = self.calls.lock().unwrap().clone();
        let key = self.key.lock().unwrap().clone();
        let find: FindInBin = Box::new(move || {
            wait(&calls, "look".to_owned());
            key
        });
        let is_done = job.state == JobState::Done;
        (job, is_done.then_some(find))
    }

    fn restore(&self, of: u64, key: &str, to: Option<&str>) -> Job {
        self.job(format!("{of}: restore {key} to {to:?}"))
    }

    fn empty_bin(&self, of: u64) -> Job {
        self.job(format!("{of}: empty"))
    }

    fn recycle(&self, of: u64, cursor: Option<&str>) -> Result<RecyclePage, LibraryError> {
        self.call(format!("{of}: bin {}", cursor.unwrap_or("first")));
        let mut pages = self.bin.lock().unwrap();
        if pages.is_empty() {
            return Err(LibraryError::Changed);
        }
        Ok(RecyclePage {
            items: pages.remove(0),
            next: None,
        })
    }

    fn look_up(&self, of: u64, path: &str, kind: EntryKind) -> Result<Option<u64>, String> {
        self.call(format!("{of}: look up {kind:?} {path}"));
        Ok(Some(5))
    }

    fn download(&self, of: u64, which: &Which) -> Result<u64, String> {
        self.call(format!("{of}: download {}", said(which)));
        Ok(8)
    }

    fn add_files(&self, of: u64, paths: Vec<PathBuf>) -> Result<u64, String> {
        self.call(format!("{of}: add {}", paths.len()));
        if paths.len() > 5 {
            return Err(CHANGED.to_owned());
        }
        Ok(9)
    }

    fn upload(
        &self,
        of: u64,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        self.call(format!(
            "{of}: upload {drop} to {folder} {many} {packages:?}"
        ));
        if folder == "EXPORT" {
            return Err("The folder cannot be read.".to_owned());
        }
        Ok(None)
    }

    fn save_pdf(&self, of: u64, which: &Which, target: &Path) -> Result<(), String> {
        self.call(format!(
            "{of}: save {} at {}",
            said(which),
            target.display()
        ));
        Err("There is not enough free space.".to_owned())
    }

    fn reveal(&self, _path: &str) -> Result<(), String> {
        self.call("reveal");
        Ok(())
    }

    fn answer(&self, job: u64, _choice: Choice) -> Result<(), String> {
        self.call(format!("answer {job}"));
        Ok(())
    }

    fn retry(&self, job: u64) -> Result<(), String> {
        self.call(format!("retry {job}"));
        Err("This job is over.".to_owned())
    }

    fn cancel(&self, job: u64) {
        self.call(format!("cancel {job}"));
    }

    fn cancel_drop(&self, drop: u64) {
        self.call(format!("cancel drop {drop}"));
    }
}

struct Rig {
    work: Work,
    worker: FileWorker,
    events: Events,
    core: Arc<Held>,
    calls: Receiver<Call>,
    /// One for each time that a worker asked for a frame. egui asks once until it was drawn.
    frames: Receiver<()>,
    ctx: Context,
}

impl Rig {
    /// Before the binding and its account came.
    fn new() -> Self {
        let (send, calls) = mpsc::channel();
        let core = Arc::new(Held {
            calls: Mutex::new(send),
            bin: Mutex::default(),
            ended: Mutex::new(done(1, Some("INBOX/z"))),
            key: Mutex::default(),
            starts: Starts::default(),
        });
        let ctx = Context::default();
        let (send, frames) = mpsc::channel();
        ctx.set_request_repaint_callback(move |info| {
            let thread = std::thread::current();
            // egui itself asks too, on the thread that draws.
            if thread
                .name()
                .is_some_and(|name| name.starts_with("library"))
            {
                assert_eq!(info.viewport_id, ViewportId::ROOT);
                let _ = send.send(());
            }
        });
        let events = Events::default();
        let own = ctx.clone();
        let wake = move || own.request_repaint_of(ViewportId::ROOT);
        let worker = FileWorker::start(core.clone(), &events, ctx.clone(), wake).unwrap();
        Self {
            work: Work::new(None),
            worker,
            events,
            core,
            calls,
            frames,
            ctx,
        }
    }

    fn ready() -> Self {
        let mut rig = Self::new();
        rig.expect("binding").go();
        rig.step();
        rig
    }

    fn call(&self) -> Call {
        self.calls.recv_timeout(GUARD).expect("a call")
    }

    fn expect(&self, name: &str) -> Call {
        let call = self.call();
        assert_eq!(call.name, name);
        call
    }

    fn act(&mut self, act: impl FnOnce(&mut Work) -> Vec<FileCommand>) {
        let commands = act(&mut self.work);
        self.worker.run(commands);
    }

    /// Also what egui draws once more after each frame that was asked for.
    fn draw(&self) {
        loop {
            let mut output = self.ctx.run_ui(egui::RawInput::default(), |_| {});
            output.textures_delta.clear();
            let root = &output.viewport_output[&ViewportId::ROOT];
            if !root.repaint_delay.is_zero() {
                break;
            }
        }
    }

    /// Takes the next answers that come.
    fn step(&mut self) {
        loop {
            self.draw();
            let answers: Vec<_> = self.worker.answers().collect();
            if answers.is_empty() {
                self.frames.recv_timeout(GUARD).expect("a frame");
                continue;
            }
            for answer in answers {
                let commands = answer.tell(&mut self.work, NOW);
                self.worker.run(commands);
            }
            return;
        }
    }

    fn until(&mut self, done: impl Fn(&mut Work) -> bool) {
        while !done(&mut self.work) {
            self.step();
        }
    }

    fn hear(&self, job: Job) {
        self.events.library(LibraryEvent::Job { job });
    }

    fn window(&self) -> Library {
        let (mut library, _) = Library::new(Memory::default(), Some(ACCOUNT), true);
        let ready = StateView::of(LibraryState::Ready);
        let _ = library.news(News::State(ready));
        library
    }
}

#[test]
fn the_binding_comes_first() {
    let mut rig = Rig::new();
    let call = rig.expect("binding");
    assert_ne!(call.thread, std::thread::current().id());
    call.go();
    rig.step();
    // Now the jobs belong to the account of the window.
    let mut library = rig.window();
    let _ = library.show(At::Bin);
    let told = rig.work.tell(Some(&mut library));
    assert_eq!(told.files.len(), 1);
}

/// A menu of a list without ids. Its action waits for nothing, and takes the answer that is there.
#[test]
fn a_look_for_an_id_answers_its_item() {
    let mut rig = Rig::ready();
    let mut item = Item {
        id: None,
        ..item("INBOX/b.note")
    };
    rig.act(|w| w.look_up(&mut item));
    let look = rig.expect("1: look up File INBOX/b.note");
    assert_ne!(look.thread, std::thread::current().id());
    rig.act(|w| w.download(&item));
    rig.expect("1: download File INBOX/b.note").go();
    rig.step();
    look.go();
    rig.step();
    rig.act(|w| w.rename(&item, "n.note"));
    rig.expect("1: rename 5 as File INBOX/b.note to n.note")
        .go();
    // One that ends without an answer says nothing.
    let mut rig = Rig::ready();
    item.look = Default::default();
    rig.act(|w| w.look_up(&mut item));
    drop(rig.expect("1: look up File INBOX/b.note"));
    rig.step();
    assert_eq!(rig.work.notice(), None);
    rig.act(|w| w.delete(&item));
    rig.expect("1: delete File INBOX/b.note").go();
}

/// A PDF takes long, so nothing waits for it. It always ends, or the note could never be saved again.
#[test]
fn a_note_is_saved_as_a_pdf() {
    let mut rig = Rig::ready();
    let plain = Item {
        id: None,
        kind: RowKind::Note,
        ..item("INBOX/b.note")
    };
    let mut files = Vec::new();
    let place = rig.work.ask_pdf(plain.clone(), &mut files).unwrap();
    rig.worker.run(files);
    let look = rig.expect("1: look up File INBOX/b.note");
    rig.act(|w| w.save_pdf(place, "/x/b.pdf".into()));
    let save = rig.expect("1: save File INBOX/b.note at /x/b.pdf");
    look.go();
    rig.step();
    rig.act(|w| w.new_folder(&into("INBOX"), "z"));
    rig.expect("1: new folder z in INBOX").go();
    save.go();
    let why = "\"b\" was not saved as a PDF. There is not enough free space.";
    rig.until(|w| w.notice() == Some(why));
    // Another one ends without an answer.
    let mut library = rig.window();
    let _ = rig.work.tell(Some(&mut library));
    let place = rig.work.ask_pdf(plain, &mut Vec::new()).unwrap();
    rig.act(|w| w.save_pdf(place, "/x/b.pdf".into()));
    drop(rig.expect("1: save File INBOX/b.note at /x/b.pdf"));
    rig.until(|w| w.notice().is_some());
    let said = rig.work.notice().unwrap();
    assert!(said.starts_with("\"b\" was not saved as a PDF. "), "{said}");
    assert!(!said.contains(SECRET));
}

#[test]
fn a_change_does_not_wait_for_another_one() {
    let mut rig = Rig::ready();
    rig.act(|w| w.new_folder(&into("INBOX"), "z"));
    rig.act(|w| w.rename(&item("INBOX/b.note"), "n.note"));
    let other = Item {
        id: Some(8),
        ..item("INBOX/c.pdf")
    };
    rig.act(|w| w.move_to(&other, "EXPORT"));
    let calls = [rig.call(), rig.call(), rig.call()];
    let threads: HashSet<_> = calls.iter().map(|call| call.thread).collect();
    assert_eq!(threads.len(), 3);
    assert!(!threads.contains(&std::thread::current().id()));
    let mut names: Vec<_> = calls.iter().map(|call| call.name.clone()).collect();
    names.sort();
    let id = item("INBOX/b.note").id.unwrap();
    let wanted = [
        "1: move 8 to EXPORT".to_owned(),
        "1: new folder z in INBOX".to_owned(),
        format!("1: rename {id} to n.note"),
    ];
    assert_eq!(names, wanted);
    // A press goes on meanwhile.
    rig.hear(change(5, JobState::Waiting));
    rig.step();
    rig.act(|w| w.press(5, JobAction::Cancel, false));
    rig.expect("cancel 5").go();
}

#[test]
fn presses_go_in_their_order() {
    let mut rig = Rig::ready();
    for id in [3, 4, 5] {
        rig.hear(upload(id, JobState::Running));
        rig.step();
    }
    for id in [3, 4, 5] {
        rig.act(|w| w.press(id, JobAction::Cancel, false));
    }
    let first = rig.expect("cancel 3");
    assert!(rig.calls.try_recv().is_err(), "one after the other");
    first.go();
    rig.expect("cancel 4").go();
    rig.expect("cancel 5").go();
}

/// A note of the lists and a result of a search have no id. The core looks them up, and says so when
/// something else is there.
#[test]
fn an_item_without_an_id_goes_with_its_path_and_kind() {
    let mut rig = Rig::ready();
    let plain = Item {
        id: None,
        kind: RowKind::Note,
        ..item("INBOX/b.note")
    };
    rig.act(|w| w.download(&plain));
    rig.expect("1: download File INBOX/b.note").go();
    rig.act(|w| w.rename(&plain, "n.note"));
    rig.expect("1: rename File INBOX/b.note to n.note").go();
}

fn has_undo(work: &mut Work) -> bool {
    let lines = work.jobs.lines();
    lines.iter().any(|line| match line {
        JobLine::Job(row) => row.actions.contains(&JobAction::Undo),
        _ => false,
    })
}

/// Deletes, up to the look into the bin that has this key.
fn delete(key: Option<&str>) -> (Rig, Call) {
    let mut rig = Rig::ready();
    *rig.core.key.lock().unwrap() = key.map(str::to_owned);
    *rig.core.ended.lock().unwrap() = done(1, Some("INBOX/b.note"));
    let b = item("INBOX/b.note");
    rig.act(|w| w.delete(&b));
    rig.expect(&format!("1: delete {}", b.id.unwrap())).go();
    let look = rig.expect("look");
    (rig, look)
}

#[test]
fn a_delete_is_told_before_its_item_is_found() {
    let key = deleted("INBOX/b.note", 5).key;
    let (mut rig, look) = delete(Some(&key));
    // The bin does not answer yet, and the row and what the window follows are there.
    rig.until(|w| !w.jobs.lines().is_empty());
    assert!(!has_undo(&mut rig.work));
    look.go();
    rig.until(has_undo);
    rig.act(|w| w.press(1, JobAction::Undo, false));
    rig.expect(&format!("1: restore {key} to None")).go();
}

/// It is deleted all the same, and the row goes after its time.
#[test]
fn a_bin_that_does_not_say_it_gives_no_undo() {
    for panics in [false, true] {
        let (mut rig, look) = delete(None);
        rig.until(|w| !w.jobs.lines().is_empty());
        assert_eq!(rig.work.next_change_ms(), None);
        if panics {
            drop(look);
        } else {
            look.go();
        }
        rig.until(|w| w.next_change_ms().is_some());
        assert!(!has_undo(&mut rig.work));
        assert_eq!(rig.work.notice(), None);
    }
}

/// Then nothing went into the bin.
#[test]
fn a_delete_that_fails_does_not_look_for_its_item() {
    let mut rig = Rig::ready();
    *rig.core.ended.lock().unwrap() = failed(change(1, JobState::Failed), "no");
    rig.act(|w| w.delete(&item("INBOX/b.note")));
    rig.call().go();
    rig.step();
    assert!(rig.calls.try_recv().is_err());
    assert!(!rig.work.jobs.lines().is_empty());
}

#[test]
fn an_upload_that_fails_is_forgotten_by_the_core() {
    let mut rig = Rig::ready();
    let files = || vec![PathBuf::from("/tmp/a.pdf"), PathBuf::from("/tmp/b.pdf")];
    rig.act(|w| w.add_files(files(), Some(&into("INBOX"))));
    rig.expect("1: add 2").go();
    rig.expect("1: upload 9 to INBOX false None").go();
    rig.step();
    assert_eq!(rig.work.notice(), None);
    rig.act(|w| w.add_files(files(), Some(&into("EXPORT"))));
    rig.expect("1: add 2").go();
    rig.expect("1: upload 9 to EXPORT false None").go();
    rig.expect("cancel drop 9").go();
    rig.step();
    assert_eq!(rig.work.notice(), Some("The folder cannot be read."));
    // A panic too.
    rig.act(|w| w.add_files(files(), Some(&into("INBOX"))));
    rig.expect("1: add 2").go();
    drop(rig.expect("1: upload 9 to INBOX false None"));
    rig.expect("cancel drop 9").go();
}

/// The library bound again since they were dropped.
#[test]
fn files_that_the_core_does_not_take_are_told() {
    let mut rig = Rig::ready();
    let files = vec![PathBuf::from("/tmp/a.pdf"); 6];
    rig.act(|w| w.add_files(files, Some(&into("INBOX"))));
    rig.expect("1: add 6").go();
    rig.step();
    assert_eq!(rig.work.notice(), Some(CHANGED));
    assert!(rig.calls.try_recv().is_err(), "nothing is uploaded");
}

/// egui asks for the fonts of a text when it draws it, and that takes long.
#[test]
fn the_fonts_are_there_before_the_text() {
    let loaded = |rig: &Rig| notedown_gui::fonts::loaded(&rig.ctx).len();
    let mut rig = Rig::ready();
    notedown_gui::theme::install(&rig.ctx);
    assert_eq!(loaded(&rig), 0);
    rig.hear(Job {
        label: "\u{4f1a}.pdf".to_owned(),
        ..upload(3, JobState::Running)
    });
    rig.step();
    let of_label = loaded(&rig);
    assert!(of_label > 0);
    *rig.core.bin.lock().unwrap() = vec![vec![deleted("INBOX/\u{c548}.note", 5)]];
    let mut library = rig.window();
    let _ = library.show(At::Bin);
    let told = rig.work.tell(Some(&mut library));
    rig.worker.run(told.files);
    rig.expect("1: bin first").go();
    rig.step();
    assert!(loaded(&rig) > of_label);
}

/// While an update takes the place of the app. What only looks, and what ends something, goes on.
#[test]
fn nothing_new_starts_while_the_door_is_closed() {
    let b = item("INBOX/b.note");
    type Act = Box<dyn FnOnce(&mut Work) -> Vec<FileCommand>>;
    let files = || vec![PathBuf::from("/tmp/a.pdf")];
    let (one, two, three) = (b.clone(), b.clone(), b.clone());
    let acts: [(&str, Act); 6] = [
        ("folder", Box::new(|w| w.new_folder(&into("INBOX"), "z"))),
        ("rename", Box::new(move |w| w.rename(&one, "n.note"))),
        ("download", Box::new(move |w| w.download(&two))),
        (
            "upload",
            Box::new(move |w| w.add_files(files(), Some(&into("INBOX")))),
        ),
        ("retry", Box::new(|w| w.press(3, JobAction::Retry, false))),
        (
            "pdf",
            Box::new(move |w| {
                let place = w.ask_pdf(three, &mut Vec::new()).unwrap();
                w.save_pdf(place, "/tmp/b.pdf".into())
            }),
        ),
    ];
    for (name, act) in acts {
        let mut rig = Rig::ready();
        rig.hear(failed(upload(3, JobState::Failed), "no"));
        rig.step();
        rig.core.starts.refuse(true);
        rig.act(act);
        if name == "upload" {
            // The core gives them a number, and forgets them again.
            rig.expect("1: add 1").go();
            let forgets = rig.call();
            assert!(forgets.name.starts_with("cancel drop"));
            forgets.go();
        }
        let told = |work: &mut Work| -> bool {
            if work.notice().is_some_and(|text| text.contains(INSTALLING)) {
                return true;
            }
            // A moment later the same button works.
            let can_retry = |row: &JobRow| row.actions.contains(&JobAction::Retry);
            let says = |line: &JobLine| matches!(line, JobLine::Job(row) if row.text == INSTALLING && can_retry(row));
            work.jobs.lines().iter().any(says)
        };
        rig.until(told);
        assert!(rig.calls.try_recv().is_err(), "{name}");
        rig.core.starts.refuse(false);
        assert!(!rig.core.starts.is_starting(), "{name}");
    }
    // An answer is for a job that runs already.
    let mut rig = Rig::ready();
    rig.core.starts.refuse(true);
    rig.hear(clash(upload(4, JobState::Asking), true));
    rig.step();
    rig.act(|w| w.press(4, JobAction::Replace, false));
    rig.expect("answer 4").go();
    rig.hear(upload(5, JobState::Running));
    // The end of the answer can come before it.
    let is_there = |line: &JobLine| matches!(line, JobLine::Job(row) if row.id == 5);
    rig.until(|w| w.jobs.lines().iter().any(is_there));
    rig.act(|w| w.press(5, JobAction::Cancel, false));
    rig.expect("cancel 5").go();
}

#[test]
fn every_command_has_an_answer_after_a_panic() {
    let b = item("INBOX/b.note");
    type Act = Box<dyn FnOnce(&mut Work) -> Vec<FileCommand>>;
    let files = || vec![PathBuf::from("/tmp/a.pdf")];
    let (one, two) = (b.clone(), b.clone());
    let acts: [(&str, Act); 5] = [
        (
            "1: new folder z in INBOX",
            Box::new(|w| w.new_folder(&into("INBOX"), "z")),
        ),
        ("1: rename", Box::new(move |w| w.rename(&one, "n.note"))),
        ("1: download", Box::new(move |w| w.download(&two))),
        (
            "1: add 1",
            Box::new(move |w| w.add_files(files(), Some(&into("INBOX")))),
        ),
        ("retry 3", Box::new(|w| w.press(3, JobAction::Retry, false))),
    ];
    for (name, act) in acts {
        let mut rig = Rig::ready();
        rig.hear(failed(upload(3, JobState::Failed), "no"));
        rig.step();
        rig.act(act);
        let call = rig.call();
        assert!(call.name.starts_with(name), "{} for {name}", call.name);
        drop(call);
        // What has a row says it there.
        let told = |work: &mut Work| -> Option<String> {
            let notice = work.notice().map(str::to_owned);
            let rows = work.jobs.lines().iter();
            let mut texts = rows.filter_map(|line| match line {
                JobLine::Job(row) if row.tone == Tone::Failed => Some(row.text.clone()),
                _ => None,
            });
            notice.or_else(|| texts.find(|text| text != "no"))
        };
        rig.until(|w| told(w).is_some());
        let notice = told(&mut rig.work).unwrap();
        assert!(
            !notice.contains(SECRET) && !notice.contains("INBOX"),
            "{name}"
        );
    }
}

#[test]
fn a_page_of_the_bin_that_panics_is_an_error() {
    let mut rig = Rig::ready();
    let mut library = rig.window();
    let _ = library.show(At::Bin);
    let told = rig.work.tell(Some(&mut library));
    rig.worker.run(told.files);
    drop(rig.expect("1: bin first"));
    rig.step();
    assert!(rig.work.bin.error().is_some());
    // And one that comes.
    *rig.core.bin.lock().unwrap() = vec![vec![deleted("INBOX/b.note", 5)]];
    rig.events.library(LibraryEvent::Recycle);
    rig.step();
    let told = rig.work.tell(Some(&mut library));
    rig.worker.run(told.files);
    rig.expect("1: bin first").go();
    rig.step();
    assert_eq!(rig.work.bin.read().unwrap().items().len(), 1);
    assert!(rig.work.bin.error().is_none());
}

/// The event has the account, so the jobs of the old one go without a call.
#[test]
fn the_jobs_go_with_their_account() {
    let mut rig = Rig::ready();
    rig.hear(upload(3, JobState::Running));
    rig.step();
    assert!(!rig.work.jobs.lines().is_empty());
    rig.events.library(LibraryEvent::Relist {
        leave: true,
        binding: binding(2, ACCOUNT),
    });
    rig.step();
    assert!(rig.work.jobs.lines().is_empty());
}

/// When the core cannot say at the start whose library it is, nothing is for the wrong one.
#[test]
fn a_binding_that_cannot_be_read_is_of_nobody() {
    let mut rig = Rig::new();
    drop(rig.expect("binding"));
    rig.step();
    let mut library = rig.window();
    let _ = library.show(At::Bin);
    assert!(rig.work.tell(Some(&mut library)).files.is_empty());
    // The next event says it.
    rig.events.library(LibraryEvent::Relist {
        leave: false,
        binding: binding(2, ACCOUNT),
    });
    rig.step();
    assert_eq!(rig.work.tell(Some(&mut library)).files.len(), 1);
}

/// No window is open in any of these tests.
#[test]
fn the_events_come_in_their_order() {
    let states = [JobState::Queued, JobState::Running, JobState::Done];
    let texts = |work: &mut Work| -> Vec<(u64, String)> {
        let lines = work.jobs.lines().iter();
        let rows = lines.filter_map(|line| match line {
            JobLine::Job(row) => Some((row.id, row.text.clone())),
            _ => None,
        });
        rows.collect()
    };
    let mut wanted = Office::new();
    let mut rig = Rig::ready();
    for state in states {
        wanted.hear(upload(3, state));
        rig.hear(upload(3, state));
    }
    // A last one, to know that the others are through.
    wanted.hear(upload(4, JobState::Running));
    rig.hear(upload(4, JobState::Running));
    while texts(&mut rig.work).len() < 2 {
        rig.step();
    }
    assert_eq!(texts(&mut rig.work), texts(&mut wanted.work));
}

#[test]
fn an_event_that_is_not_about_files_wakes_nobody() {
    let mut rig = Rig::ready();
    while rig.frames.try_recv().is_ok() {}
    let ready = StateView::of(LibraryState::Ready);
    rig.events.library(LibraryEvent::State(ready));
    rig.hear(upload(3, JobState::Running));
    rig.step();
    let woken = rig.frames.try_iter().count();
    assert!(woken <= 1, "{woken} frames for one event");
}

/// Run by the next test in a process of its own, to read what it writes.
#[test]
#[ignore = "only a part of the next test"]
fn child_with_a_panic() {
    let mut rig = Rig::ready();
    rig.act(|w| w.new_folder(&into("INBOX"), SECRET));
    drop(rig.call());
    rig.step();
    println!("{:?}", rig.worker.answers().collect::<Vec<_>>());
}

#[test]
fn the_text_of_a_panic_is_written_nowhere() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_with_a_panic", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let words = [output.stdout, output.stderr].concat();
    let words = String::from_utf8_lossy(&words);
    assert!(output.status.success(), "{words}");
    assert!(words.contains("an error in the library at"), "{words}");
    assert!(!words.contains(SECRET), "{words}");
}
