//! The worker of the jobs and the bin, with a core that the test holds in its hand.
//!
//! No test waits for a time. [`GUARD`] only ends a test that would hang.

#[path = "../../model/tests/common/mod.rs"]
mod facts;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use egui::{Context, ViewportId};
use facts::office::{Office, change, deleted, done, failed, item, upload};
use facts::window::ACCOUNT;
use notedown_app_core::library::{
    Choice, Entry, Job, JobState, LibraryError, LibraryEvent, LibraryState, RecycleItem,
    RecyclePage, StateView, UploadAsk,
};
use notedown_app_model::actions::Item;
use notedown_app_model::file_command::FileCommand;
use notedown_app_model::jobs::{JobAction, JobLine};
use notedown_app_model::library::{Library, Memory, News};
use notedown_app_model::place::At;
use notedown_app_model::rows::RowKind;
use notedown_app_model::work::Work;
use notedown_gui::files::{FileCore, FileWorker};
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
}

impl Held {
    fn call(&self, name: impl Into<String>) {
        let (go, wait) = mpsc::channel();
        let thread = std::thread::current().id();
        let call = Call {
            name: name.into(),
            thread,
            go,
        };
        let _ = self.calls.lock().unwrap().send(call);
        assert!(wait.recv().is_ok(), "{SECRET}");
    }

    fn job(&self, name: String) -> Job {
        self.call(name);
        self.ended.lock().unwrap().clone()
    }
}

impl FileCore for Held {
    fn account(&self) -> Option<String> {
        self.call("account");
        Some(ACCOUNT.to_owned())
    }

    fn entry_at(&self, path: &str) -> Result<Entry, String> {
        self.call(format!("entry {path}"));
        let mut entry = facts::file(path);
        entry.id = 77;
        Ok(entry)
    }

    fn new_folder(&self, parent: &str, name: &str) -> Job {
        self.job(format!("new folder {name} in {parent}"))
    }

    fn rename(&self, id: u64, name: &str) -> Job {
        self.job(format!("rename {id} to {name}"))
    }

    fn move_to(&self, id: u64, folder: &str) -> Job {
        self.job(format!("move {id} to {folder}"))
    }

    fn delete(&self, id: u64) -> Job {
        self.job(format!("delete {id}"))
    }

    fn restore(&self, key: &str, to: Option<&str>) -> Job {
        self.job(format!("restore {key} to {to:?}"))
    }

    fn empty_bin(&self) -> Job {
        self.job("empty".to_owned())
    }

    fn recycle(&self, cursor: Option<&str>) -> Result<RecyclePage, LibraryError> {
        self.call(format!("bin {}", cursor.unwrap_or("first")));
        let mut pages = self.bin.lock().unwrap();
        if pages.is_empty() {
            return Err(LibraryError::Changed);
        }
        Ok(RecyclePage {
            items: pages.remove(0),
            next: None,
        })
    }

    fn download(&self, id: u64) -> Result<(), String> {
        self.call(format!("download {id}"));
        Ok(())
    }

    fn add_files(&self, paths: Vec<PathBuf>) -> Option<u64> {
        self.call(format!("add {}", paths.len()));
        Some(9)
    }

    fn upload(
        &self,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        self.call(format!("upload {drop} to {folder} {many} {packages:?}"));
        if folder == "EXPORT" {
            return Err("The folder cannot be read.".to_owned());
        }
        Ok(None)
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
    /// Before the account came.
    fn new() -> Self {
        let (send, calls) = mpsc::channel();
        let core = Arc::new(Held {
            calls: Mutex::new(send),
            bin: Mutex::default(),
            ended: Mutex::new(done(1, Some("INBOX/z"))),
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
        let worker =
            FileWorker::start(core.clone(), &events, ctx.clone(), ViewportId::ROOT).unwrap();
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
        rig.expect("account").go();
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
fn the_account_comes_first() {
    let mut rig = Rig::new();
    let call = rig.expect("account");
    assert_ne!(call.thread, std::thread::current().id());
    call.go();
    rig.step();
    // Now the jobs belong to the account of the window.
    let mut library = rig.window();
    let _ = library.show(At::Bin);
    let told = rig.work.tell(Some(&mut library));
    assert_eq!(told.files.len(), 1);
}

#[test]
fn a_change_does_not_wait_for_another_one() {
    let mut rig = Rig::ready();
    rig.act(|w| w.new_folder("INBOX", "z"));
    rig.act(|w| w.rename(&item("INBOX/b.note"), "n.note"));
    rig.act(|w| w.move_to(&item("INBOX/b.note"), "EXPORT"));
    let calls = [rig.call(), rig.call(), rig.call()];
    let threads: HashSet<_> = calls.iter().map(|call| call.thread).collect();
    assert_eq!(threads.len(), 3);
    assert!(!threads.contains(&std::thread::current().id()));
    let mut names: Vec<_> = calls.iter().map(|call| call.name.clone()).collect();
    names.sort();
    let id = item("INBOX/b.note").id.unwrap();
    let wanted = [
        format!("move {id} to EXPORT"),
        "new folder z in INBOX".to_owned(),
        format!("rename {id} to n.note"),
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

/// A note of the lists and a result of a search have no id.
#[test]
fn an_item_without_an_id_is_looked_up() {
    let mut rig = Rig::ready();
    let plain = || Item {
        id: None,
        path: "INBOX/b.note".to_owned(),
        kind: RowKind::Note,
        writable: true,
    };
    rig.act(|w| w.rename(&plain(), "n.note"));
    rig.expect("entry INBOX/b.note").go();
    rig.expect("rename 77 to n.note").go();
    rig.act(|w| w.download(&plain()));
    rig.expect("entry INBOX/b.note").go();
    rig.expect("download 77").go();
}

fn has_undo(work: &mut Work) -> bool {
    let lines = work.jobs.lines();
    lines.iter().any(|line| match line {
        JobLine::Job(row) => row.actions.contains(&JobAction::Undo),
        _ => false,
    })
}

/// Deletes with these pages of the bin before and after.
fn delete(pages: Vec<Vec<RecycleItem>>, reads: usize) -> Rig {
    let mut rig = Rig::ready();
    *rig.core.bin.lock().unwrap() = pages;
    *rig.core.ended.lock().unwrap() = done(1, None);
    let b = item("INBOX/b.note");
    rig.act(|w| w.delete(&b));
    rig.expect("bin first").go();
    let call = rig.expect(&format!("delete {}", b.id.unwrap()));
    rig.hear(change(1, JobState::Running));
    rig.step();
    call.go();
    for _ in 1..reads {
        rig.expect("bin first").go();
    }
    rig.hear(done(1, None));
    rig.step();
    rig
}

#[test]
fn a_delete_finds_its_item_in_the_bin() {
    let old = deleted("INBOX/old.pdf", 3);
    let new = deleted("INBOX/b.note", 5);
    let mut rig = delete(vec![vec![old.clone()], vec![new.clone(), old]], 2);
    while !has_undo(&mut rig.work) {
        rig.step();
    }
    rig.act(|w| w.press(1, JobAction::Undo, false));
    rig.expect(&format!("restore {} to None", new.key)).go();
}

/// It is deleted all the same.
#[test]
fn a_bin_that_cannot_be_read_gives_no_undo() {
    let mut rig = delete(Vec::new(), 1);
    // The answer is there when the next one is.
    rig.act(|w| w.new_folder("INBOX", "z"));
    let next = rig.call();
    assert_eq!(
        next.name, "new folder z in INBOX",
        "the bin is not read again"
    );
    next.go();
    rig.step();
    assert!(!has_undo(&mut rig.work));
}

/// Then nothing went into the bin.
#[test]
fn a_delete_that_fails_does_not_look_for_its_item() {
    let mut rig = Rig::ready();
    *rig.core.bin.lock().unwrap() = vec![Vec::new()];
    *rig.core.ended.lock().unwrap() = failed(change(1, JobState::Failed), "no");
    rig.act(|w| w.delete(&item("INBOX/b.note")));
    rig.expect("bin first").go();
    rig.call().go();
    rig.step();
    assert!(rig.calls.try_recv().is_err());
}

#[test]
fn an_upload_that_fails_is_forgotten_by_the_core() {
    let mut rig = Rig::ready();
    let files = || vec![PathBuf::from("/tmp/a.pdf"), PathBuf::from("/tmp/b.pdf")];
    rig.act(|w| w.add_files(files(), Some("INBOX")));
    rig.expect("add 2").go();
    rig.expect("upload 9 to INBOX false None").go();
    rig.step();
    assert_eq!(rig.work.notice(), None);
    rig.act(|w| w.add_files(files(), Some("EXPORT")));
    rig.expect("add 2").go();
    rig.expect("upload 9 to EXPORT false None").go();
    rig.expect("cancel drop 9").go();
    rig.step();
    assert_eq!(rig.work.notice(), Some("The folder cannot be read."));
    // A panic too.
    rig.act(|w| w.add_files(files(), Some("INBOX")));
    rig.expect("add 2").go();
    drop(rig.expect("upload 9 to INBOX false None"));
    rig.expect("cancel drop 9").go();
}

#[test]
fn every_command_has_an_answer_after_a_panic() {
    let b = item("INBOX/b.note");
    type Act = Box<dyn FnOnce(&mut Work) -> Vec<FileCommand>>;
    let files = || vec![PathBuf::from("/tmp/a.pdf")];
    let (one, two) = (b.clone(), b.clone());
    let acts: [(&str, Act); 5] = [
        (
            "new folder z in INBOX",
            Box::new(|w| w.new_folder("INBOX", "z")),
        ),
        ("rename", Box::new(move |w| w.rename(&one, "n.note"))),
        ("download", Box::new(move |w| w.download(&two))),
        (
            "add 1",
            Box::new(move |w| w.add_files(files(), Some("INBOX"))),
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
        rig.until(|w| w.notice().is_some());
        let notice = rig.work.notice().unwrap();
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
    drop(rig.expect("bin first"));
    rig.step();
    assert!(rig.work.bin.error().is_some());
    // And one that comes.
    *rig.core.bin.lock().unwrap() = vec![vec![deleted("INBOX/b.note", 5)]];
    rig.events.library(LibraryEvent::Recycle);
    rig.step();
    let told = rig.work.tell(Some(&mut library));
    rig.worker.run(told.files);
    rig.expect("bin first").go();
    rig.step();
    assert_eq!(rig.work.bin.read().unwrap().items().len(), 1);
    assert!(rig.work.bin.error().is_none());
}

/// The jobs go with the account also when nobody can say which one is next.
#[test]
fn the_old_account_goes_also_after_a_panic() {
    let mut rig = Rig::ready();
    rig.hear(upload(3, JobState::Running));
    rig.step();
    assert!(!rig.work.jobs.lines().is_empty());
    rig.events.library(LibraryEvent::Relist { leave: true });
    drop(rig.expect("account"));
    rig.step();
    assert!(rig.work.jobs.lines().is_empty());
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
    rig.act(|w| w.new_folder("INBOX", SECRET));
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
