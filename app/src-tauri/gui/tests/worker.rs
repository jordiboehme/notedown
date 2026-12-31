//! The worker of the library: with a core that the test holds in its hand, and in `real` with the
//! whole core.
//!
//! No test waits for a time. A core that must not answer yet waits for the test, and a test waits for
//! the answer. [`GUARD`] only ends a test that would hang.

#[path = "../../model/tests/common/mod.rs"]
mod facts;

#[path = "worker/pages.rs"]
mod pages;
#[path = "worker/real.rs"]
mod real;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use egui::{Context, ViewportId};
use facts::window::{ACCOUNT, binding, note_view};
use notedown_app_core::actions::ShownListing;
use notedown_app_core::info::{Info, Wanted};
use notedown_app_core::library::{
    Binding, Choice, EntryKind, Found, Job, JobKind, JobState, Key, LibraryError, LibraryEvent,
    LibraryState, Listed, RecyclePage, StateView, UploadAsk, Which,
};
use notedown_app_core::notes::{NotesChanged, ReadLists};
use notedown_app_core::review::NoteView;
use notedown_app_core::search::{ContentHit, Searches};
use notedown_app_core::starts::{Starting, Starts};
use notedown_app_model::command::Command;
use notedown_app_model::library::{Library, Memory};
use notedown_app_model::panel::{Known, NewNotes, view};
use notedown_app_model::place::At;
use notedown_app_model::rows::Heights;
use notedown_app_model::search::{Line, WAIT_MS};
use notedown_app_model::work::Work;
use notedown_gui::files::{FileCore, FileWorker, FindInBin};
use notedown_gui::library::{Around, Saved, Window};
use notedown_gui::worker::{Answer, Core, Events, INFOS, LISTS, SEARCHES, THREADS, Worker};

/// Folders that the tree and the list show without another one above them.
const ROOTS: [&str; 6] = [
    "INBOX",
    "EXPORT",
    "SCREENSHOT",
    "NOTE/Note",
    "NOTE/MyStyle",
    "DOCUMENT/Document",
];
const GUARD: Duration = Duration::from_secs(60);
const SECRET: &str = "the-word-nobody-may-see";

/// One call of the core.
#[derive(Debug)]
struct Call {
    name: String,
    thread: ThreadId,
    /// Lets the call go on. A call whose `go` is dropped panics.
    go: Sender<()>,
}

/// A core whose calls wait until the test lets them go.
struct Held {
    calls: Mutex<Sender<Call>>,
    /// The file of each page.
    png: Mutex<Arc<[u8]>>,
    searches: Arc<Searches>,
}

impl Held {
    fn call(&self, name: String) {
        let (go, wait) = mpsc::channel();
        let call = Call {
            name,
            thread: std::thread::current().id(),
            go,
        };
        let _ = self.calls.lock().unwrap().send(call);
        assert!(wait.recv().is_ok(), "{SECRET}");
    }
}

impl Core for Held {
    fn binding(&self) -> Binding {
        binding(1, ACCOUNT)
    }

    fn state(&self) -> Option<StateView> {
        self.call("state".to_owned());
        Some(StateView::of(LibraryState::Ready))
    }

    fn shown(&self, listings: &[ShownListing], _bin: bool) {
        let paths: Vec<_> = listings.iter().map(|one| one.path.as_str()).collect();
        self.call(format!("shown {}", paths.join(" ")));
    }

    fn list(&self, key: &Key, _cursor: Option<&str>) -> Result<Listed, LibraryError> {
        self.call(format!("list {}", key.path));
        let files = vec![facts::file(&format!("{}/a.note", key.path))];
        Ok(facts::listed(&key.path, files, None, 1))
    }

    fn read_notes(&self) -> Result<ReadLists, String> {
        self.call("notes".to_owned());
        Ok(ReadLists {
            all: vec![facts::note("Plan", "INBOX/Plan.note", facts::NOW)],
            new: Ok(BTreeSet::from(["key of Plan".to_owned()])
                .into_iter()
                .collect()),
            not_read: None,
        })
    }

    fn seen(&self, key: &str) -> Result<(), String> {
        self.call(format!("seen {key}"));
        Ok(())
    }

    fn seen_all(&self) -> Result<(), String> {
        self.call("seen all".to_owned());
        Ok(())
    }

    fn first_lines(&self, path: &str) -> Option<String> {
        self.call(format!("lines {path}"));
        Some("Buy soil".to_owned())
    }

    fn begin_search(&self) -> u64 {
        assert!(!is_worker(), "the number is taken when the user asks");
        self.searches.begin()
    }

    fn end_search(&self, number: u64) {
        if self.searches.is_current(number) {
            self.searches.begin();
        }
    }

    fn find_names(
        &self,
        number: u64,
        text: &str,
        _under: Option<&str>,
    ) -> Result<Found, LibraryError> {
        self.call(format!("names {text}"));
        if !self.searches.is_current(number) {
            return Err(LibraryError::Changed);
        }
        Ok(Found {
            entries: vec![facts::file(&format!("INBOX/{text}.pdf"))],
            more: false,
        })
    }

    fn find_text(
        &self,
        number: u64,
        query: &str,
        _under: Option<&str>,
    ) -> Result<Vec<ContentHit>, String> {
        self.call(format!("text {query}"));
        if !self.searches.is_current(number) {
            return Ok(Vec::new());
        }
        Ok(vec![hit(query)])
    }

    fn open_note(&self, path: &str, stored: Option<&str>) -> Result<NoteView, String> {
        let stored = stored.unwrap_or("nowhere");
        self.call(format!("open {path} stored {stored}"));
        Ok(note_view(path, &["text"; 40]))
    }

    fn close_note(&self, path: &str) {
        self.call(format!("close {path}"));
    }

    fn note_renamed(&self, from: &str, to: &str) {
        self.call(format!("renamed {from} to {to}"));
    }

    fn page_png(&self, path: &str, index: usize) -> Result<Arc<[u8]>, String> {
        self.call(format!("page {index} of {path}"));
        Ok(self.png.lock().unwrap().clone())
    }

    fn drop_page(&self, path: &str, index: usize) {
        self.call(format!("drop {index} of {path}"));
    }

    fn info(&self, wanted: Wanted<'_>) -> Info {
        self.call(format!("info {}", wanted.path));
        Info {
            size: Some(4_200),
            ..Info::default()
        }
    }
}

fn is_worker() -> bool {
    let thread = std::thread::current();
    thread
        .name()
        .is_some_and(|name| name.starts_with("library"))
}

fn hit(query: &str) -> ContentHit {
    ContentHit {
        key: "key of Plan".to_owned(),
        path: "INBOX/Plan.note".to_owned(),
        title: "Plan".to_owned(),
        page: 1,
        page_id: "P1".to_owned(),
        block_id: "b1".to_owned(),
        context: format!("a line with {query}"),
    }
}

/// The library with a worker, as the window has them.
struct Rig {
    library: Library,
    worker: Worker,
    events: Events,
    calls: Receiver<Call>,
    core: Arc<Held>,
    /// Calls that go on running.
    keep: Vec<Call>,
    searches: Arc<Searches>,
    frames: Frames,
    now_ms: u64,
}

impl Rig {
    /// The state and the first read of the notes wait.
    fn new() -> Self {
        Self::with(Memory::default())
    }

    fn with(memory: Memory) -> Self {
        let (send, calls) = mpsc::channel();
        let searches = Arc::new(Searches::default());
        let core = Arc::new(Held {
            calls: Mutex::new(send),
            png: Mutex::new(pages::png([6, 8])),
            searches: searches.clone(),
        });
        let events = Events::default();
        let (ctx, frames) = context();
        let worker = Worker::start(core.clone(), &events, ctx, ViewportId::ROOT).unwrap();
        let (mut library, first) = Library::new(memory, Some(ACCOUNT), true);
        library.set_heights(Heights {
            row: 36.0,
            card: 100.0,
            line: 32.0,
            double: 44.0,
            hit: 56.0,
            problem: 76.0,
        });
        worker.run(first);
        Self {
            library,
            worker,
            events,
            calls,
            core,
            keep: Vec::new(),
            searches,
            frames,
            now_ms: facts::NOW,
        }
    }

    /// With the state and the notes there.
    fn ready() -> Self {
        let mut rig = Self::new();
        for _ in 0..3 {
            // The state, the notes, and what is shown.
            rig.call().go();
        }
        rig.until(|library| library.sidebar().tree.is_some() && library.rows().len() == 1);
        rig
    }

    fn call(&self) -> Call {
        self.calls.recv_timeout(GUARD).expect("the core is called")
    }

    fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        let commands = act(&mut self.library);
        self.worker.run(commands);
    }

    /// Takes the answers, each after the frame it asks for, until `done`.
    fn until(&mut self, done: impl Fn(&Library) -> bool) {
        while !done(&self.library) {
            self.step();
        }
    }

    /// The next frame with answers.
    fn step(&mut self) {
        for answer in self.frames.answers(&self.worker) {
            self.act(|library| answer.tell(library));
        }
    }

    /// The core bound the library for this account.
    fn binds(&self, account: &str) {
        self.events.library(LibraryEvent::Relist {
            leave: true,
            binding: binding(2, account),
        });
    }

    fn show(&mut self, path: &str) {
        self.act(|library| library.show(At::Folder(path.to_owned())));
    }

    /// Types a text into the search field and waits as long as the search does.
    fn search(&mut self, text: &str) {
        self.act(|library| library.search_for(text));
        for _ in 0..2 {
            let now_ms = self.now_ms;
            self.act(|library| library.tick(now_ms));
            self.now_ms += WAIT_MS;
        }
    }

    /// The two calls of a search: the names and the text.
    fn searching(&mut self, text: &str) -> [Call; 2] {
        self.search(text);
        let mut calls = [self.call(), self.call()];
        calls.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(calls[0].name, format!("names {text}"));
        assert_eq!(calls[1].name, format!("text {text}"));
        calls
    }

    /// Shows a folder. Gives the call that lists it.
    fn listing(&mut self, path: &str) -> Call {
        self.show(path);
        let shown = self.call();
        assert_eq!(shown.name, format!("shown {path}"));
        shown.go();
        let list = self.call();
        assert_eq!(list.name, format!("list {path}"));
        list
    }
}

impl Call {
    fn go(self) {
        self.go.send(()).unwrap();
    }

    fn panic(self) {
        drop(self.go);
    }
}

/// The frames that egui is asked for. It asks once until the frame was drawn.
struct Frames(Context, Receiver<()>, Arc<AtomicUsize>);

impl Frames {
    /// Waits for the next one and draws it. Take the answers after it.
    fn next(&self) {
        self.1.recv_timeout(GUARD).expect("a frame");
        self.draw();
    }

    /// The answers of the next frame that has some.
    fn answers(&self, worker: &Worker) -> Vec<Answer> {
        loop {
            self.next();
            let answers: Vec<_> = worker.answers().collect();
            if !answers.is_empty() {
                return answers;
            }
        }
    }

    /// Also what egui draws once more after each frame that was asked for.
    fn draw(&self) {
        loop {
            let mut output = self.0.run_ui(egui::RawInput::default(), |_| {});
            output.textures_delta.clear();
            if !output.viewport_output[&ViewportId::ROOT]
                .repaint_delay
                .is_zero()
            {
                break;
            }
        }
    }
}

fn context() -> (Context, Frames) {
    let ctx = Context::default();
    notedown_gui::theme::install(&ctx);
    let (send, frames) = mpsc::channel();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    ctx.set_request_repaint_callback(move |_| {
        // egui itself asks once more on the thread that draws.
        if std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with("library"))
        {
            count.fetch_add(1, Ordering::SeqCst);
        }
        let _ = send.send(());
    });
    let frames = Frames(ctx.clone(), frames, asked);
    frames.draw();
    frames.2.store(0, Ordering::SeqCst);
    (ctx, frames)
}

#[test]
fn a_command_waits_for_the_shown_before_it() {
    let mut rig = Rig::ready();
    rig.show("INBOX");
    let shown = rig.call();
    assert_eq!(shown.name, "shown INBOX");
    // Every other call would be here before the answer of `shown`, if it did not wait.
    rig.worker.run([Command::Seen {
        key: "later".to_owned(),
    }]);
    assert!(rig.calls.try_recv().is_err());
    shown.go();
    let mut next = [rig.call(), rig.call()];
    next.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(next[0].name, "list INBOX");
    assert_eq!(next[1].name, "seen later");
    next.into_iter().for_each(Call::go);
    rig.until(|library| library.rows().len() == 1 && library.list().instead.is_none());
}

#[test]
fn what_is_shown_is_told_in_order_by_one_thread() {
    let mut rig = Rig::ready();
    let mut threads = BTreeSet::new();
    for path in ["INBOX", "EXPORT", "SCREENSHOT", "INBOX"] {
        rig.show(path);
    }
    let mut order = Vec::new();
    while order.len() < 4 {
        let call = rig.call();
        if let Some(path) = call.name.strip_prefix("shown ") {
            order.push(path.to_owned());
            threads.insert(format!("{:?}", call.thread));
        }
        call.go();
    }
    assert_eq!(order, ["INBOX", "EXPORT", "SCREENSHOT", "INBOX"]);
    assert_eq!(threads.len(), 1);
}

#[test]
fn a_server_that_is_silent_does_not_hold_the_notes() {
    let mut rig = Rig::ready();
    let mut waiting: Vec<_> = (0..LISTS).map(|n| rig.listing(ROOTS[n % 6])).collect();
    rig.events.notes(NotesChanged::default());
    rig.step();
    let notes = rig.call();
    assert_eq!(notes.name, "notes");
    waiting.push(notes);
    let threads: BTreeSet<_> = waiting
        .iter()
        .map(|call| format!("{:?}", call.thread))
        .collect();
    assert_eq!(threads.len(), LISTS + 1);
    const { assert!(THREADS <= 34) };
}

/// Nobody waits any more for a folder that was left, so its call does not keep the next one back.
#[test]
fn a_folder_does_not_wait_for_the_ones_that_were_left() {
    let mut rig = Rig::ready();
    let _silent = ROOTS.map(|path| rig.listing(path));
    // The first one again: its call of before is for an ask that is gone.
    rig.listing("INBOX").go();
    rig.until(|library| library.rows().path(0) == Some("INBOX/a.note"));
}

#[test]
fn a_new_account_does_not_wait_for_the_calls_of_before() {
    let mut rig = Rig::ready();
    let silent: Vec<_> = ROOTS[..4]
        .iter()
        .map(|path| {
            rig.act(|library| library.toggle(path));
            rig.call().go();
            rig.call()
        })
        .collect();
    assert!(silent.iter().all(|call| call.name.starts_with("list")));
    rig.binds("another account");
    rig.until(|library| library.rows().is_empty());
    // The folders of the device are still open in the tree.
    let mut listed = BTreeSet::new();
    while listed.len() < 4 {
        let call = rig.call();
        if let Some(path) = call.name.strip_prefix("list ") {
            listed.insert(path.to_owned());
        }
        call.go();
    }
    assert_eq!(
        listed,
        ROOTS[..4].iter().map(|path| path.to_string()).collect()
    );
}

/// Four folders of the tree are listed at once, and the one that was asked for last goes first.
#[test]
fn the_newest_folder_is_listed_first() {
    let mut rig = Rig::ready();
    let mut silent = Vec::new();
    for path in ROOTS {
        rig.act(|library| library.toggle(path));
        let shown = rig.call();
        assert!(shown.name.starts_with("shown"), "{shown:?}");
        shown.go();
        if silent.len() < 4 {
            silent.push(rig.call());
        }
    }
    // So the threads have both before one of them is free.
    rig.worker.run([Command::Seen {
        key: "after".to_owned(),
    }]);
    let seen = rig.call();
    assert_eq!(seen.name, "seen after");
    seen.go();
    for name in [ROOTS[5], ROOTS[4]] {
        silent.remove(0).go();
        let next = rig.call();
        assert_eq!(next.name, format!("list {name}"));
        silent.push(next);
    }
}

/// The folder that a person clicked does not wait for the ones that are open in the tree.
#[test]
fn a_silent_tree_does_not_hold_the_folder_of_the_list() {
    let mut rig = Rig::ready();
    let mut silent = Vec::new();
    for path in &ROOTS[..5] {
        rig.act(|library| library.toggle(path));
        rig.call().go();
        if silent.len() < 4 {
            silent.push(rig.call());
        }
    }
    rig.show(ROOTS[5]);
    let shown = rig.call();
    assert!(shown.name.starts_with("shown"), "{shown:?}");
    shown.go();
    let list = rig.call();
    assert_eq!(list.name, format!("list {}", ROOTS[5]));
    list.go();
    rig.until(|library| library.rows().path(0) == Some("DOCUMENT/Document/a.note"));
    // The fifth folder of the tree still waits for one of the four.
    silent.remove(0).go();
    assert_eq!(rig.call().name, format!("list {}", ROOTS[4]));
}

/// A window that opens asks for all of them in one go.
#[test]
fn the_folder_of_the_list_comes_before_the_tree() {
    let mut rig = Rig::with(Memory {
        account: Some(ACCOUNT.to_owned()),
        at: At::Folder(ROOTS[5].to_owned()),
        open: ROOTS[..5].iter().map(|path| path.to_string()).collect(),
        ..Memory::default()
    });
    for _ in 0..3 {
        rig.call().go();
    }
    rig.until(|library| library.sidebar().tree.is_some());
    let first: Vec<_> = (0..4).map(|_| rig.call()).collect();
    let list = format!("list {}", ROOTS[5]);
    assert!(first.iter().any(|call| call.name == list), "{first:?}");
}

/// So many calls wait that no thread is left. What was left before its turn is never asked.
#[test]
fn a_folder_that_was_left_before_its_turn_is_not_listed() {
    let mut rig = Rig::ready();
    let mut silent: Vec<_> = (0..LISTS).map(|n| rig.listing(ROOTS[n % 6])).collect();
    for path in ["INBOX", "EXPORT", "INBOX", "SCREENSHOT"] {
        rig.show(path);
        let shown = rig.call();
        assert_eq!(shown.name, format!("shown {path}"));
        shown.go();
    }
    // Each ask that was dropped has its answer, and the model takes none of them.
    let mut answers = 0;
    while answers < 3 {
        for answer in rig.frames.answers(&rig.worker) {
            assert_eq!(format!("{answer:?}"), "Answer(Listed)");
            answers += 1;
            rig.act(|library| answer.tell(library));
        }
    }
    assert_eq!(rig.library.list().error, None);
    silent.remove(0).go();
    let list = rig.call();
    assert_eq!(list.name, "list SCREENSHOT");
    list.go();
    rig.until(|library| library.rows().path(0) == Some("SCREENSHOT/a.note"));
    // The folder that lost its ask is asked for again when it is shown again.
    rig.listing("INBOX").go();
    rig.until(|library| library.rows().path(0) == Some("INBOX/a.note"));
}

#[test]
fn a_search_has_one_number_and_brings_both_answers() {
    let mut rig = Rig::ready();
    rig.searching("plan").into_iter().for_each(Call::go);
    rig.until(|library| !library.search().is_busy);
    let rows = rig.library.rows();
    assert_eq!((rows.len(), rows.path(0)), (2, Some("INBOX/plan.pdf")));
    assert_eq!(rows.path(1), Some("INBOX/Plan.note"));
}

/// Neither an older walk nor an older read of the text holds the next search, and a silent server
/// holds nothing else.
#[test]
fn a_silent_search_holds_nothing() {
    let mut rig = Rig::ready();
    let mut silent: Vec<_> = rig.searching("a1").into();
    silent.extend(rig.searching("a2"));
    silent.extend(rig.searching("a3"));
    // The notes, a folder and the newest search.
    rig.events.notes(NotesChanged::default());
    rig.step();
    let notes = rig.call();
    assert_eq!(notes.name, "notes");
    notes.go();
    rig.searching("plan").into_iter().for_each(Call::go);
    rig.until(|library| !library.search().is_busy);
    assert_eq!(rig.library.rows().path(0), Some("INBOX/plan.pdf"));
    // The old ones end now, and nothing changes.
    silent.into_iter().for_each(Call::go);
    let mut late = 0;
    while late < 6 {
        for answer in rig.frames.answers(&rig.worker) {
            late +=
                usize::from(["Answer(Names)", "Answer(Text)"].contains(&&*format!("{answer:?}")));
            rig.act(|library| answer.tell(library));
        }
    }
    assert_eq!(rig.library.rows().path(0), Some("INBOX/plan.pdf"));
    assert_eq!(rig.library.list().error, None);
    rig.act(Library::end_search);
    rig.listing("INBOX").go();
    rig.until(|library| library.rows().path(0) == Some("INBOX/a.note"));
}

/// So many calls wait that no thread is left. Only the newest search waits for one, and the others
/// have their answers.
#[test]
fn of_the_searches_that_wait_only_the_newest_runs() {
    let mut rig = Rig::ready();
    let mut silent: Vec<_> = (0..SEARCHES)
        .flat_map(|n| rig.searching(&format!("a{n}")))
        .collect();
    for text in ["b1", "b2", "b3"] {
        rig.search(text);
    }
    let mut dropped = 0;
    while dropped < 4 {
        for answer in rig.frames.answers(&rig.worker) {
            dropped += 1;
            rig.act(|library| answer.tell(library));
        }
    }
    assert!(rig.calls.try_recv().is_err());
    assert!(rig.library.search().is_busy && rig.library.list().error.is_none());
    silent.drain(..2).for_each(Call::go);
    let mut next = [rig.call(), rig.call()];
    next.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!((&*next[0].name, &*next[1].name), ("names b3", "text b3"));
    next.into_iter().for_each(Call::go);
    rig.until(|library| !library.search().is_busy);
}

/// "Info" for the first note of the list. Its size is not known there.
fn show_info(rig: &mut Rig) {
    let id = rig.library.rows().id(0).unwrap();
    rig.act(|library| library.right_click(&id));
    let item = rig.library.row_menu().unwrap().item.unwrap();
    rig.act(|library| library.show_info(&item, facts::NOW));
}

fn size_of_info(library: &Library) -> Option<String> {
    let lines = library.info()?.lines(&facts::Utc).into_iter();
    let mut sizes = lines.filter(|line| line.word == "Size");
    sizes.next()?.value
}

/// Panels that were closed can hold all threads. Then only the newest one waits.
#[test]
fn of_the_panels_that_wait_only_the_newest_is_looked_up() {
    let mut rig = Rig::ready();
    let mut silent = Vec::new();
    for _ in 0..INFOS {
        show_info(&mut rig);
        let call = rig.call();
        assert_eq!(call.name, "info INBOX/Plan.note");
        silent.push(call);
    }
    for _ in 0..3 {
        show_info(&mut rig);
    }
    let mut dropped = 0;
    while dropped < 2 {
        for answer in rig.frames.answers(&rig.worker) {
            assert_eq!(format!("{answer:?}"), "Answer(Info)");
            dropped += 1;
            rig.act(|library| answer.tell(library));
        }
    }
    assert!(rig.calls.try_recv().is_err());
    assert_eq!(size_of_info(&rig.library), None);
    assert!(rig.library.info().is_some());
    // The other work goes on.
    rig.listing("INBOX").go();
    silent.remove(0).go();
    rig.call().go();
    rig.until(|library| size_of_info(library).is_some());
    assert!(rig.calls.try_recv().is_err());
}

#[test]
fn a_panel_has_its_answer_after_a_panic() {
    let mut rig = Rig::ready();
    show_info(&mut rig);
    let has_size = |library: &Library| {
        let lines = library.info().unwrap().lines(&facts::Utc);
        lines.iter().any(|line| line.word == "Size")
    };
    assert!(has_size(&rig.library));
    rig.call().panic();
    rig.until(|library| !has_size(library));
}

#[test]
fn an_ended_search_has_no_number_any_more() {
    let mut rig = Rig::ready();
    let _silent = rig.searching("plan");
    let number = 1;
    assert!(rig.searches.is_current(number));
    rig.act(Library::end_search);
    assert!(!rig.searches.is_current(number));
    // The window closes while it searches.
    let _silent = rig.searching("plans");
    let number = 3;
    assert!(rig.searches.is_current(number));
    let Rig { worker, .. } = rig;
    drop(worker);
    assert!(!rig.searches.is_current(number));
}

#[test]
fn a_closed_window_leaves_the_search_of_a_newer_one() {
    let mut rig = Rig::ready();
    rig.searching("plan").into_iter().for_each(Call::go);
    let newer = rig.searches.begin();
    let Rig { worker, .. } = rig;
    drop(worker);
    assert!(rig.searches.is_current(newer));
}

#[test]
fn a_search_has_its_answers_after_a_panic() {
    let mut rig = Rig::ready();
    for _ in 0..=SEARCHES {
        rig.searching("plan").into_iter().for_each(Call::panic);
        rig.until(|library| !library.search().is_busy);
        // The names and the text each say so.
        let words = search_errors(&rig.library);
        assert_eq!(words.len(), 2);
        let words = words.concat();
        assert!(
            !words.contains(SECRET) && !words.contains("plan"),
            "{words}"
        );
        rig.act(Library::end_search);
    }
    rig.searching("plan").into_iter().for_each(Call::go);
    rig.until(|library| !library.search().is_busy);
    assert!(search_errors(&rig.library).is_empty());
}

fn search_errors(library: &Library) -> Vec<String> {
    let lines = library.rows().lines().iter();
    let errors = lines.filter_map(|(_, line)| match line {
        Line::Error(text) => Some(text.clone()),
        _ => None,
    });
    errors.collect()
}

#[test]
fn a_late_answer_of_another_account_changes_nothing() {
    let mut rig = Rig::ready();
    let late = rig.searching("plan");
    rig.binds("another account");
    rig.until(|library| !library.search().is_on);
    late.into_iter().for_each(Call::go);
    let mut answers = 0;
    while answers < 2 {
        for answer in rig.frames.answers(&rig.worker) {
            answers +=
                usize::from(["Answer(Names)", "Answer(Text)"].contains(&&*format!("{answer:?}")));
            rig.act(|library| answer.tell(library));
        }
        // What else is asked of the new account.
        rig.calls.try_iter().for_each(Call::go);
    }
    let search = rig.library.search();
    assert!(!search.is_on && search.text.is_empty() && rig.library.list().error.is_none());
}

#[test]
fn a_window_that_closes_lists_nothing_more() {
    let mut rig = Rig::ready();
    let mut silent = Vec::new();
    for path in &ROOTS[..5] {
        rig.act(|library| library.toggle(path));
        rig.call().go();
        if silent.len() < 4 {
            silent.push(rig.call());
        }
    }
    let Rig {
        worker,
        calls,
        core,
        ..
    } = rig;
    drop((worker, core));
    silent.into_iter().for_each(Call::go);
    let after = calls.recv_timeout(GUARD);
    assert!(
        matches!(after, Err(mpsc::RecvTimeoutError::Disconnected)),
        "{after:?}"
    );
}

#[test]
fn every_command_has_an_answer_after_a_panic() {
    let mut rig = Rig::new();
    // The state, what is shown, and the notes.
    for _ in 0..3 {
        let call = rig.call();
        match call.name.as_str() {
            "notes" => call.panic(),
            _ => call.go(),
        }
    }
    rig.until(|library| library.list().error.is_some() && library.sidebar().tree.is_some());
    let words = rig.library.list().error.unwrap();
    assert!(!words.contains(SECRET), "{words}");

    // A folder.
    rig.show("INBOX");
    rig.call().go();
    rig.call().panic();
    rig.until(|library| library.list().error.is_some());
    let words = rig.library.list().error.unwrap();
    assert!(
        !words.contains(SECRET) && words.contains("error"),
        "{words}"
    );
    // The threads live on: the same folder again.
    rig.act(Library::try_again);
    let again = rig.call();
    assert_eq!(again.name, "list INBOX");
    again.go();
    rig.until(|library| library.list().error.is_none() && library.rows().len() == 1);

    // Both lists of notes and the button for all of them.
    rig.act(|library| library.show(At::New));
    rig.call().go();
    rig.act(Library::try_again);
    rig.call().go();
    rig.until(|library| library.list().mark_all == Some(true));
    rig.act(Library::mark_all_seen);
    let all = rig.call();
    assert_eq!(all.name, "seen all");
    all.panic();
    rig.until(|library| library.notice().is_some());
    assert!(!rig.library.notice().unwrap().contains(SECRET));

    // One with no answer, and what is shown.
    rig.worker.run([Command::Seen {
        key: "x".to_owned(),
    }]);
    loop {
        let call = rig.call();
        if call.name == "seen x" {
            call.panic();
            break;
        }
        call.go();
    }
    rig.show("EXPORT");
    loop {
        let call = rig.call();
        if call.name.starts_with("shown") {
            call.panic();
            break;
        }
        call.go();
    }
    let mut call = rig.call();
    while call.name != "list EXPORT" {
        call.go();
        call = rig.call();
    }
}

#[test]
fn the_first_lines_come_and_a_panic_gives_their_place_back() {
    let mut rig = Rig::ready();
    rig.act(|library| library.scrolled(0.0, 700.0));
    let id = rig.library.rows().id(0).unwrap();
    rig.act(|library| library.click(&id));
    // The note opens on another thread, so its call can come first.
    let mut call = rig.call();
    while call.name != "lines INBOX/Plan.note" {
        assert_eq!(call.name, "open INBOX/Plan.note stored INBOX/Plan.note");
        call.go();
        call = rig.call();
    }
    // A panic is an answer without a text, so the card is asked again only when the note changed.
    call.panic();
    loop {
        let answers = rig.frames.answers(&rig.worker);
        if format!("{answers:?}").contains("Answer(Lines)") {
            break;
        }
    }
}

#[test]
fn the_events_come_in_their_order_from_one_thread() {
    let mut rig = Rig::ready();
    rig.show("INBOX");
    rig.call().go();
    let list = rig.call();
    for revision in 1..=50 {
        let files = (0..revision).map(|n| facts::file(&format!("INBOX/{n}.pdf")));
        let listed = facts::listed("INBOX", files.collect(), None, revision);
        rig.events.library(LibraryEvent::Folder {
            folder: listed.folder,
            folders_only: false,
            next: None,
            revision,
        });
    }
    // The revision only grows, so an older event after a newer one would be dropped. Here each one
    // counts.
    let mut seen = Vec::new();
    while seen.last() != Some(&50) {
        for answer in rig.frames.answers(&rig.worker) {
            rig.act(|library| answer.tell(library));
            seen.push(rig.library.rows().len());
        }
    }
    assert_eq!(seen, (1..=50).collect::<Vec<_>>());
    list.go();
}

/// The event says whose library it is now, so nothing is asked and nothing can go wrong with that.
#[test]
fn the_rows_go_with_their_account_without_a_call() {
    let mut rig = Rig::ready();
    rig.binds("another account");
    rig.until(|library| library.rows().is_empty());
    let account = rig.library.memory().account;
    assert_eq!(account.as_deref(), Some("another account"));
}

#[test]
fn the_state_is_asked_for_again_after_a_panic() {
    let mut rig = Rig::new();
    let mut asked = 0;
    while asked < 2 {
        let call = rig.call();
        let is_state = call.name == "state";
        asked += usize::from(is_state);
        if is_state && asked == 1 {
            call.panic();
        } else {
            call.go();
        }
    }
    rig.until(|library| library.sidebar().tree.is_some());
}

#[test]
fn a_state_that_nobody_can_say_is_said() {
    let mut rig = Rig::new();
    let mut asked = 0;
    while asked < 2 {
        let call = rig.call();
        if call.name == "state" {
            asked += 1;
            call.panic();
        } else {
            call.go();
        }
    }
    let looking = rig.library.sidebar().state.unwrap();
    rig.until(|library| library.sidebar().state.as_ref() != Some(&looking));
    let state = rig.library.sidebar().state.unwrap();
    assert!(state.text.contains("Close this window"), "{state:?}");
    assert_eq!(state.settings, None);
    // The core says it as soon as it knows.
    let ready = StateView::of(LibraryState::Ready);
    rig.events.library(LibraryEvent::State(ready));
    rig.until(|library| library.sidebar().tree.is_some());
}

/// A thread that looks at a clock or a wake without an answer would ask for more.
#[test]
fn only_an_answer_asks_for_a_frame() {
    let mut rig = Rig::ready();
    rig.show("INBOX");
    rig.call().go();
    let list = rig.call();
    // The state and the notes are answered, and the folder is not yet.
    assert_eq!(rig.worker.answers().count(), 0);
    rig.worker.run([Command::Seen {
        key: "x".to_owned(),
    }]);
    rig.call().go();
    list.go();
    assert_eq!(rig.frames.answers(&rig.worker).len(), 1);
    let asked = rig.frames.2.load(Ordering::SeqCst);
    assert!(asked <= 3, "{asked} frames for 3 answers");
}

#[test]
fn a_closed_window_ends_its_threads_and_leaves_the_core() {
    let (send, calls) = mpsc::channel();
    let core: Arc<dyn Core> = Arc::new(Held {
        calls: Mutex::new(send),
        png: Mutex::new(pages::png([6, 8])),
        searches: Arc::default(),
    });
    let gone = Arc::downgrade(&core);
    let events = Events::default();
    let (ctx, _frames) = context();
    let worker = Worker::start(core, &events, ctx.clone(), ViewportId::ROOT).unwrap();
    calls.recv_timeout(GUARD).unwrap().go();
    // The last mark of the window is still done.
    worker.run([Command::Seen {
        key: "last".to_owned(),
    }]);
    drop(worker);
    let last = calls.recv_timeout(GUARD).unwrap();
    assert_eq!(last.name, "seen last");
    last.go();
    // Nobody listens, and the sink does not mind.
    events.notes(NotesChanged::default());
    // The channel ends when the last thread let go of the core.
    assert!(matches!(
        calls.recv_timeout(GUARD),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert!(gone.upgrade().is_none());
}

/// A core that answers at once and knows who asked.
#[derive(Default)]
struct Open {
    calls: Mutex<Vec<(&'static str, ThreadId)>>,
}

impl Open {
    fn call(&self, name: &'static str) {
        let call = (name, std::thread::current().id());
        self.calls.lock().unwrap().push(call);
    }
}

impl Core for Open {
    fn binding(&self) -> Binding {
        binding(1, ACCOUNT)
    }

    fn state(&self) -> Option<StateView> {
        self.call("state");
        Some(StateView::of(LibraryState::Ready))
    }

    fn shown(&self, _listings: &[ShownListing], _bin: bool) {
        self.call("shown");
    }

    fn list(&self, key: &Key, _cursor: Option<&str>) -> Result<Listed, LibraryError> {
        self.call("list");
        let files = vec![facts::file(&format!("{}/a.note", key.path))];
        Ok(facts::listed(&key.path, files, None, 1))
    }

    fn read_notes(&self) -> Result<ReadLists, String> {
        self.call("notes");
        Ok(ReadLists {
            all: vec![facts::note("Plan", "INBOX/Plan.note", facts::NOW)],
            new: Ok(["key of Plan".to_owned()].into_iter().collect()),
            not_read: None,
        })
    }

    fn seen(&self, _key: &str) -> Result<(), String> {
        self.call("seen");
        Ok(())
    }

    fn seen_all(&self) -> Result<(), String> {
        self.call("seen all");
        Ok(())
    }

    fn first_lines(&self, _path: &str) -> Option<String> {
        self.call("lines");
        Some("Buy soil".to_owned())
    }

    fn begin_search(&self) -> u64 {
        1
    }

    fn end_search(&self, _number: u64) {}

    fn find_names(
        &self,
        _number: u64,
        _text: &str,
        _under: Option<&str>,
    ) -> Result<Found, LibraryError> {
        self.call("names");
        Ok(Found::default())
    }

    fn find_text(
        &self,
        _number: u64,
        query: &str,
        _under: Option<&str>,
    ) -> Result<Vec<ContentHit>, String> {
        self.call("text");
        Ok(vec![hit(query)])
    }

    fn open_note(&self, path: &str, _stored: Option<&str>) -> Result<NoteView, String> {
        self.call("open");
        Ok(note_view(path, &["text"; 40]))
    }

    fn close_note(&self, _path: &str) {
        self.call("close");
    }

    fn note_renamed(&self, _from: &str, _to: &str) {
        self.call("renamed");
    }

    fn page_png(&self, _path: &str, _index: usize) -> Result<Arc<[u8]>, String> {
        self.call("page");
        Ok(pages::png([1404, 1872]))
    }

    fn drop_page(&self, _path: &str, _index: usize) {
        self.call("drop");
    }

    fn info(&self, _wanted: Wanted<'_>) -> Info {
        self.call("info");
        Info::default()
    }
}

/// The jobs of a core that only makes folders, and tells their names.
struct NoFiles(Sender<String>);

impl FileCore for NoFiles {
    fn may_start(&self) -> Result<Starting, String> {
        Starts::default().may()
    }

    fn binding(&self) -> Binding {
        binding(1, ACCOUNT)
    }

    fn new_folder(&self, _: u64, parent: &str, name: &str) -> Job {
        self.0.send(format!("{parent}/{name}")).unwrap();
        Job {
            id: 1,
            kind: JobKind::Change,
            label: String::new(),
            done: 0,
            total: None,
            state: JobState::Done,
            text: None,
            question: None,
            result: Some(format!("{parent}/{name}")),
            drop_id: None,
            generation: 1,
        }
    }

    fn rename(&self, _: u64, _: &Which, _: &str) -> Job {
        unreachable!()
    }

    fn move_to(&self, _: u64, _: &Which, _: &str) -> Job {
        unreachable!()
    }

    fn delete(&self, _: u64, _: &Which) -> (Job, Option<FindInBin>) {
        unreachable!()
    }

    fn restore(&self, _: u64, _: &str, _: Option<&str>) -> Job {
        unreachable!()
    }

    fn empty_bin(&self, _: u64) -> Job {
        unreachable!()
    }

    fn recycle(&self, _: u64, _: Option<&str>) -> Result<RecyclePage, LibraryError> {
        Err(LibraryError::Changed)
    }

    fn look_up(&self, _: u64, _: &str, _: EntryKind) -> Result<Option<u64>, String> {
        Ok(None)
    }

    fn download(&self, _: u64, _: &Which) -> Result<u64, String> {
        unreachable!()
    }

    fn add_files(&self, _: u64, _: Vec<PathBuf>) -> Result<u64, String> {
        unreachable!()
    }

    fn upload(
        &self,
        _: u64,
        _: u64,
        _: &str,
        _: bool,
        _: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        unreachable!()
    }

    fn save_pdf(&self, _: u64, _: &Which, _: &Path) -> Result<(), String> {
        unreachable!()
    }

    fn reveal(&self, _: &str) -> Result<(), String> {
        unreachable!()
    }

    fn answer(&self, _: u64, _: Choice) -> Result<(), String> {
        unreachable!()
    }

    fn retry(&self, _: u64) -> Result<(), String> {
        unreachable!()
    }

    fn cancel(&self, _: u64) {}

    fn cancel_drop(&self, _: u64) {}
}

/// The whole window as the app has it: nothing asks the core on the thread that draws.
#[test]
fn the_window_never_asks_the_core_on_the_thread_that_draws() {
    let core = Arc::new(Open::default());
    let (ctx, frames) = context();
    let mut window = Window::open(
        core.clone(),
        &Events::default(),
        ctx.clone(),
        ViewportId::ROOT,
        Saved::default(),
        Some(ACCOUNT),
    )
    .unwrap();
    let (made, folders) = mpsc::channel();
    let files = FileWorker::start(
        Arc::new(NoFiles(made)),
        &Events::default(),
        ctx.clone(),
        || {},
    )
    .unwrap();
    let work = RefCell::new(Work::new(Some(ACCOUNT)));
    let status = facts::status();
    let known = Known {
        address: None,
        status: Some(&status),
        update: None,
        notes: &NewNotes::read(&facts::all_read(&[]), |_| None),
        quit_asked: false,
        running: &[],
        failed: None,
    };
    let around = Around {
        now_ms: facts::NOW,
        local: &facts::Utc,
        status: &view(&known, facts::NOW, &facts::Utc),
        pointer: &|_| None,
    };
    let draw = |window: &mut Window, mut events: Vec<egui::Event>| {
        loop {
            let size = egui::vec2(1200.0, 760.0);
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events: std::mem::take(&mut events),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let work = &mut work.borrow_mut();
                assert!(window.show(ui, work, &files, &around).is_empty());
            });
            output.textures_delta.clear();
            let next = &output.viewport_output[&ViewportId::ROOT];
            if !next.repaint_delay.is_zero() {
                break;
            }
        }
    };
    let frame = |window: &mut Window| draw(window, Vec::new());
    let wait_for = |window: &mut Window, name: &str| {
        let mut count = 0;
        while !core.calls.lock().unwrap().iter().any(|call| call.0 == name) {
            frame(window);
            count += 1;
            assert!(count < 200, "{name} {:?}", core.calls.lock().unwrap());
            // An answer or a frame that is still due.
            frames.1.recv_timeout(GUARD).expect("a frame");
        }
        frame(window);
    };
    wait_for(&mut window, "notes");
    frames.1.recv_timeout(GUARD).expect("the answer");
    frame(&mut window);
    // The keys of the window itself: the first row, and Return opens the note.
    for key in [egui::Key::Home, egui::Key::Enter] {
        let key = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut window, vec![key]);
    }
    wait_for(&mut window, "lines");
    wait_for(&mut window, "open");
    wait_for(&mut window, "page");
    window.act(|library| library.show(At::Folder("INBOX".to_owned())));
    wait_for(&mut window, "list");
    window.act(Library::mark_all_seen);
    wait_for(&mut window, "seen all");
    // The name that is typed is not lost with the window.
    window.act(Library::begin_new_folder);
    frame(&mut window);
    draw(&mut window, vec![egui::Event::Text("Seeds".to_owned())]);
    window.close(&mut work.borrow_mut(), &files);
    let has = |name| core.calls.lock().unwrap().iter().any(|call| call.0 == name);
    let until = std::time::Instant::now() + GUARD;
    while !has("close") {
        assert!(std::time::Instant::now() < until, "the note is still open");
        std::thread::yield_now();
    }
    assert_eq!(folders.recv_timeout(GUARD).unwrap(), "INBOX/Seeds");
    let me = std::thread::current().id();
    let calls = core.calls.lock().unwrap();
    for name in ["state", "shown"] {
        assert!(calls.iter().any(|call| call.0 == name), "{name}");
    }
    for (name, thread) in &*calls {
        assert_ne!(*thread, me, "{name}");
    }
}

/// Run by the next test in a process of its own, to read what it writes.
#[test]
#[ignore = "only a part of the next test"]
fn child_with_a_panic() {
    let rig = Rig::new();
    // The state twice, what is shown, and the notes.
    for _ in 0..4 {
        rig.call().panic();
    }
    rig.frames.next();
    // Another thread of the app keeps the words of its panic.
    let _ = std::thread::spawn(|| panic!("not from a worker")).join();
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
    assert!(words.contains("not from a worker"), "{words}");
    assert!(!words.contains(SECRET), "{words}");
}
