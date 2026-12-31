//! The shell without macOS: messages go in, and what macOS has to do comes out. The core is a made-up one
//! in a folder of the test.

use std::sync::Condvar;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use egui::{Event, Key, Modifiers, RawInput, Rect, Ui, Vec2, ViewportInfo, pos2};
use notedown_app_core::library::{CHANGED, Job, JobKind, JobState, LibraryEvent};
use notedown_app_core::status::{Attention, InWork, LastError};
use notedown_app_model::actions::{FolderAt, Item};
use notedown_app_model::markdown::Address;
use notedown_app_model::memory::Frame;

use super::*;
use crate::fake::FakeCore;
use crate::library::{Action as Asks, PageDo};
use crate::shell::autostart::AtLogin;
use crate::shell::engine::Saves;
use crate::shell::start::Places;
use notedown_app_core::page_image::{PageAction, SAVE_OPEN};
use notedown_app_core::save_markdown::ERROR_TITLE;

const NOW: u64 = 1_790_000_000_000;
/// Only ends a test that would hang.
const GUARD: Duration = Duration::from_secs(10);

mod settings;
mod setup;

struct Rig {
    state: State,
    core: Arc<FakeCore>,
    inbox: Inbox,
    bell: Arc<(Mutex<bool>, Condvar)>,
    world: World,
    /// The same time as in `world`, for the threads.
    time: Arc<AtomicU64>,
    /// The timer that the state ordered.
    wakes_at: Option<Instant>,
    /// The jobs with files said something.
    has_files: bool,
    /// The windows that were asked for a frame.
    frames: Arc<Mutex<Vec<ViewportId>>>,
    /// Where the core tells what happens in its library.
    events: Events,
    out: Vec<Effect>,
    ctx: Context,
    folder: tempfile::TempDir,
}

fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

impl Rig {
    fn new() -> Self {
        Self::in_folder(tempfile::tempdir().unwrap())
    }

    fn in_folder(folder: tempfile::TempDir) -> Self {
        let places = Places::within(folder.path());
        places.make().unwrap();
        let bell = Arc::new((Mutex::new(false), Condvar::new()));
        let ring = bell.clone();
        let inbox = Inbox::new(move || {
            *ring.0.lock().unwrap() = true;
            ring.1.notify_all();
        });
        let time = Arc::new(AtomicU64::new(NOW));
        let own = time.clone();
        let clock: Clock = Arc::new(move || own.load(Ordering::SeqCst));
        let core = Arc::new(FakeCore::new(places.clone(), clock.clone(), 12));
        let program = folder
            .path()
            .join("Notedown.app/Contents/MacOS/notedown-app");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "").unwrap();
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let frames: Arc<Mutex<Vec<ViewportId>>> = Arc::default();
        let asked = frames.clone();
        ctx.set_request_repaint_callback(move |info| asked.lock().unwrap().push(info.viewport_id));
        let events = Events::default();
        let state = State::new(Parts {
            ctx: ctx.clone(),
            engine: core.clone(),
            events: events.clone(),
            inbox: inbox.clone(),
            clock,
            config: places.config,
            at_login: AtLogin::new(&places.agents, program),
        });
        let screen = Screen {
            frame: area(0.0, 0.0, 1512.0, 982.0),
            visible: area(0.0, 0.0, 1512.0, 945.0),
        };
        let mut rig = Self {
            state: state.unwrap(),
            core,
            inbox,
            bell,
            world: World {
                now: Instant::now(),
                now_ms: NOW,
                screens: vec![screen],
                icon: Some(area(1000.0, 945.0, 30.0, 37.0)),
                mouse: (1010.0, 960.0),
            },
            time,
            wakes_at: None,
            has_files: false,
            frames,
            events,
            out: Vec::new(),
            ctx,
            folder,
        };
        let first = rig.state.start(NOW);
        assert!(matches!(
            first[..],
            [Effect::Icon(false), Effect::IconMenu(_)]
        ));
        // The jobs know their account.
        rig.until(|rig| rig.has_files);
        rig.settle();
        rig.core.calls();
        rig
    }

    /// The next run of the app with the same files.
    fn again(self) -> Self {
        let Self { folder, .. } = self;
        Self::in_folder(folder)
    }

    /// A message comes, and wakes the app.
    fn say(&mut self, message: Message) {
        self.has_files |= matches!(message, Message::Files);
        self.state.handle(message, &self.world, &mut self.out);
        self.ends_turn();
    }

    /// What the app does after the messages of each wake. Only a message and the timer wake it: whatever
    /// needs a turn has to bring one of the two.
    fn ends_turn(&mut self) {
        self.state.tick(&self.world, &mut self.out);
        let wait = self.state.next_wake(&self.world);
        self.wakes_at = wait.map(|wait| self.world.now + wait);
    }

    /// Time goes by. Nothing happens in it but the timers.
    fn after(&mut self, ms: u64) {
        let end = self.world.now + Duration::from_millis(ms);
        while let Some(at) = self.wakes_at.filter(|at| *at <= end) {
            self.is_now(at.max(self.world.now));
            self.ends_turn();
            assert_ne!(self.wakes_at, Some(at), "a timer without an end");
        }
        self.is_now(end);
    }

    fn is_now(&mut self, now: Instant) {
        self.world.now_ms += (now - self.world.now).as_millis() as u64;
        self.world.now = now;
        self.time.store(self.world.now_ms, Ordering::SeqCst);
    }

    /// Takes the messages that are there.
    fn takes_all(&mut self) {
        for message in self.inbox.take() {
            self.say(message);
        }
    }

    /// Takes messages until `done`.
    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + GUARD;
        while !done(self) {
            // One message can bring the next one, so the limit is for all of them.
            assert!(Instant::now() < end, "it does not come to rest");
            self.takes_all();
            if done(self) {
                return;
            }
            let (rang, bell) = (&self.bell.0, &self.bell.1);
            let rang = rang.lock().unwrap();
            let (mut rang, end) = bell.wait_timeout_while(rang, GUARD, |rang| !*rang).unwrap();
            assert!(!end.timed_out(), "nothing came: {:?}", self.out);
            *rang = false;
        }
    }

    /// Until no view and no read of the notes is under way.
    fn settle(&mut self) {
        self.until(|rig| !rig.state.views.is_running && !rig.state.reads.is_running);
    }

    /// Waits for a call of the core. It wakes nobody.
    fn called(&mut self, call: &str) {
        let until = Instant::now() + GUARD;
        while !self.core.calls().iter().any(|one| one == call) {
            assert!(Instant::now() < until, "{call} did not come");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// What macOS was asked for since the last time, in words.
    fn did(&mut self) -> Vec<String> {
        let out = std::mem::take(&mut self.out);
        out.iter().map(|one| format!("{one:?}")).collect()
    }

    fn click(&mut self) {
        self.say(Message::IconDown(self.world.now));
        self.say(Message::IconUp);
    }

    /// A frame of the small window, at the size that macOS gave it.
    fn frame(&mut self, events: Vec<Event>) {
        let size = self.state.small.area;
        let size = Vec2::new(size.width as f32, size.height as f32);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
            events,
            focused: true,
            ..Default::default()
        };
        let state = &mut self.state;
        let mut output = self.ctx.run_ui(input, |ui| state.draw_small(ui));
        self.paint(&output.shapes);
        output.textures_delta.clear();
    }

    /// Says what the callbacks in `shapes` say when they are painted.
    fn paint(&mut self, shapes: &[egui::epaint::ClippedShape]) {
        let has_callback = shapes
            .iter()
            .any(|one| matches!(one.shape, egui::Shape::Callback(_)));
        if has_callback {
            // It needs a graphics card. This is what it sends.
            self.say(Message::PanelPainted(self.state.viewed));
        }
    }

    /// Draws the small window until somebody can see it.
    fn reveal(&mut self) {
        self.settle();
        for _ in 0..5 {
            self.frame(Vec::new());
            self.takes_all();
        }
        assert!(self.state.small.waits.is_none());
    }

    fn open_small(&mut self) {
        self.after(1_000);
        self.click();
        self.reveal();
        self.did();
        self.core.calls();
    }

    fn open_library(&mut self) {
        self.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
        self.say(Message::InFront(Some(Window::Library)));
        self.settle();
        self.did();
        self.core.calls();
    }

    fn library_frame(&mut self, closes: bool) {
        self.window_frame(library_id(), State::draw_library, info(closes));
    }

    fn window_frame(&mut self, id: ViewportId, draw: fn(&mut State, &mut Ui), info: ViewportInfo) {
        let input = RawInput {
            viewport_id: id,
            viewports: [(id, info)].into_iter().collect(),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, metrics::LIBRARY_SIZE)),
            focused: true,
            ..Default::default()
        };
        let state = &mut self.state;
        let mut output = self.ctx.run_ui(input, |ui| draw(state, ui));
        output.textures_delta.clear();
    }

    /// What eframe does while nobody can see a window: it draws nothing, and only the logic of the app runs.
    fn frame_without_drawing(&mut self, id: ViewportId, info: ViewportInfo) {
        let input = RawInput {
            viewports: [(ViewportId::ROOT, ViewportInfo::default()), (id, info)]
                .into_iter()
                .collect(),
            ..Default::default()
        };
        let inbox = self.inbox.clone();
        let _ = self.ctx.run_logic(&input, |ctx| hear_closed(ctx, &inbox));
    }

    /// Opens a note and draws until its text is there.
    fn open_note(&mut self) {
        let path = self.item().path;
        self.say(Message::Notice(Target::Library(LibraryAt::Note { path })));
        let until = Instant::now() + GUARD;
        while self.library().note_to_save().is_none() {
            assert!(Instant::now() < until, "the note did not come");
            self.library_frame(false);
            std::thread::sleep(Duration::from_millis(1));
        }
        self.did();
    }

    fn library(&self) -> &notedown_app_model::library::Library {
        self.state.library.as_ref().unwrap().library()
    }

    fn notice(&self) -> Option<&str> {
        self.library().notice()
    }

    /// The dialog that macOS was asked for, as soon as it is.
    fn dialog(&mut self) -> Dialog {
        let is_ask = |one: &Effect| matches!(one, Effect::Ask(_));
        self.until(|rig| rig.out.iter().any(is_ask));
        let at = self.out.iter().position(is_ask).unwrap();
        match self.out.remove(at) {
            Effect::Ask(dialog) => dialog,
            _ => unreachable!(),
        }
    }

    fn item(&self) -> Item {
        Item {
            id: None,
            path: "INBOX/Garden plan.note".to_owned(),
            kind: notedown_app_model::rows::RowKind::Note,
            writable: true,
            generation: 1,
            look: Default::default(),
        }
    }

    fn page(&self, action: PageAction) -> Message {
        Message::Library(Asks::Page(PageDo {
            action,
            png: Png::new(vec![1, 2, 3].into()),
            name: "Garden plan page 2.png".to_owned(),
            at: pos2(5.0, 6.0),
        }))
    }
}

const NOTHING: [&str; 0] = [];

/// What macOS says of a window: nothing, or that somebody clicked its red button.
fn info(closes: bool) -> ViewportInfo {
    let mut info = ViewportInfo::default();
    if closes {
        info.events.push(egui::ViewportEvent::Close);
    }
    info
}

fn job(state: JobState) -> LibraryEvent {
    LibraryEvent::Job {
        job: Job {
            id: 7,
            kind: JobKind::Upload,
            label: "a.pdf".to_owned(),
            done: 0,
            total: None,
            state,
            text: None,
            question: None,
            result: None,
            drop_id: None,
            generation: 1,
        },
    }
}

// The small window

#[test]
fn a_click_opens_it_below_the_icon_and_the_next_one_closes_it() {
    let mut rig = Rig::new();
    rig.click();
    let Some(Effect::ShowPanel(at)) = rig.out.first() else {
        panic!("{:?}", rig.out);
    };
    assert_eq!(at.x + at.width / 2.0, 1015.0);
    assert_eq!(at.top(), 945.0 - 6.0);
    assert_eq!(rig.did(), ["ShowPanel"]);
    assert_eq!(rig.core.calls()[0], "visible panel opened");
    rig.reveal();
    assert_eq!(rig.did(), ["MovePanel", "RevealPanel"]);
    rig.click();
    assert_eq!(rig.did(), ["HidePanel, back"]);
    assert_eq!(rig.core.calls().last().unwrap(), "visible");
}

#[test]
fn nobody_sees_it_before_it_has_its_words_and_its_height() {
    let mut rig = Rig::new();
    rig.click();
    // An old view is no reason to show it.
    rig.say(Message::PanelPainted(0));
    assert_eq!(rig.did(), ["ShowPanel"]);
    let before = rig.state.small.area;
    rig.reveal();
    let after = rig.state.small.area;
    assert!(after.height > before.height);
    assert_eq!(after.top(), before.top());
    // The first frame does not hold it for ever.
    rig.click();
    rig.after(1_000);
    rig.click();
    rig.did();
    rig.after(499);
    assert_eq!(rig.did(), NOTHING);
    assert_eq!(
        rig.state.next_wake(&rig.world),
        Some(Duration::from_millis(1))
    );
    rig.after(1);
    assert_eq!(rig.did(), ["RevealPanel"]);
    rig.after(1_000);
    assert_eq!(rig.did(), NOTHING);
}

#[test]
fn it_opens_again_as_high_as_it_was() {
    let mut rig = Rig::new();
    rig.open_small();
    let height = rig.state.small.area.height;
    rig.click();
    rig.did();
    rig.click();
    let Some(Effect::ShowPanel(at)) = rig.out.first() else {
        panic!();
    };
    assert_eq!(at.height, height);
}

#[test]
fn each_way_out_closes_it_alone() {
    let mut rig = Rig::new();
    let now = rig.world.now + Duration::from_secs(9);
    for (message, did) in [
        (Message::LostFocus(now), "HidePanel"),
        (Message::ClickedElsewhere(now), "HidePanel"),
        (Message::IconMenu, "HidePanel"),
        (Message::Menu(CLOSE_ID.to_owned()), "HidePanel, back"),
        (Message::Panel(Action::Close, Pos2::ZERO), "HidePanel, back"),
    ] {
        rig.world.now += Duration::from_secs(20);
        rig.open_small();
        rig.say(message);
        assert_eq!(rig.did(), [did]);
        // Another one after it does nothing.
        rig.say(Message::LostFocus(now));
        rig.say(Message::ClickedElsewhere(now));
        assert_eq!(rig.did(), NOTHING);
    }
}

#[test]
fn escape_closes_it() {
    let mut rig = Rig::new();
    rig.open_small();
    rig.frame(vec![Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }]);
    rig.until(|rig| !rig.state.small.is_open);
    assert_eq!(rig.did(), ["HidePanel, back"]);
}

#[test]
fn the_click_that_took_the_focus_does_not_open_it_again() {
    for (ms, opens) in [(0, false), (299, false), (300, true)] {
        let mut rig = Rig::new();
        rig.open_small();
        rig.say(Message::LostFocus(rig.world.now));
        rig.did();
        rig.after(ms);
        rig.click();
        assert_eq!(rig.state.small.is_open, opens, "{ms}");
    }
}

#[test]
fn a_slow_click_on_the_icon_closes_it_too() {
    let mut rig = Rig::new();
    rig.open_small();
    rig.say(Message::IconDown(rig.world.now));
    rig.say(Message::LostFocus(rig.world.now));
    rig.after(2_000);
    rig.say(Message::IconUp);
    assert_eq!(rig.did(), ["HidePanel"]);
    // The next click is a new one.
    rig.click();
    assert!(rig.state.small.is_open);
}

#[test]
fn starting_the_app_again_shows_it_once() {
    let mut rig = Rig::new();
    // macOS hides the icon.
    rig.world.icon = None;
    rig.say(Message::SecondStart);
    assert_eq!(rig.did(), ["ShowPanel"]);
    rig.say(Message::SecondStart);
    assert_eq!(rig.did(), NOTHING);
}

/// eframe shows its window after the first frame, so that frame hides it. A start that came before it has
/// to keep it open.
#[test]
fn the_first_frame_hides_only_a_window_that_nobody_opened() {
    for is_open in [false, true] {
        let mut rig = Rig::new();
        if is_open {
            rig.say(Message::SecondStart);
        }
        let mut hides = || {
            let state = &mut rig.state;
            let mut output = rig
                .ctx
                .run_ui(RawInput::default(), |ui| state.draw_small(ui));
            output.textures_delta.clear();
            let commands = &output.viewport_output[&ViewportId::ROOT].commands;
            commands.contains(&egui::ViewportCommand::Visible(false))
        };
        assert_eq!(hides(), !is_open);
        assert!(!hides());
    }
}

#[test]
fn a_click_in_the_dock_brings_a_window_or_the_small_one() {
    let mut rig = Rig::new();
    rig.say(Message::Reopen);
    assert_eq!(rig.did(), ["ShowPanel"]);
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    rig.did();
    rig.say(Message::Reopen);
    assert_eq!(rig.did(), ["Front settings"]);
    rig.open_library();
    rig.say(Message::Reopen);
    assert_eq!(rig.did(), ["Front library"]);
    rig.say(Message::InFront(Some(Window::Settings)));
    // Another app is in front now.
    rig.say(Message::InFront(None));
    rig.say(Message::Reopen);
    assert_eq!(rig.did(), ["Front settings"]);
}

#[test]
fn without_a_screen_nothing_opens() {
    let mut rig = Rig::new();
    rig.world.screens.clear();
    rig.click();
    assert_eq!(rig.did(), NOTHING);
    assert!(!rig.state.small.is_open);
}

#[test]
fn a_button_that_fails_says_so_until_the_window_closes() {
    let mut rig = Rig::new();
    rig.core.fails("resume", "the disk is full");
    rig.open_small();
    let resume = || Message::Panel(Action::ResumeOcr, Pos2::ZERO);
    rig.say(resume());
    // A second click while it runs.
    rig.say(resume());
    assert_eq!(rig.state.running, [Action::ResumeOcr]);
    rig.until(|rig| rig.state.running.is_empty());
    let resumed = rig.core.calls().into_iter().filter(|one| one == "resume");
    assert_eq!(resumed.count(), 1);
    assert_eq!(
        rig.state.failed.as_ref().unwrap().reason,
        "the disk is full"
    );
    rig.click();
    assert!(rig.state.failed.is_none());
    // The answer comes when nobody looks any more.
    rig.open_small();
    rig.say(resume());
    rig.click();
    rig.until(|rig| rig.state.running.is_empty());
    assert!(rig.state.failed.is_none());
}

#[test]
fn a_pause_that_fails_says_so_only_in_the_small_window() {
    let mut rig = Rig::new();
    rig.core.fails("pause", "no");
    rig.say(Message::Menu("pause-1h".to_owned()));
    rig.called("pause");
    assert!(rig.state.running.is_empty() && rig.state.failed.is_none());
    rig.open_small();
    rig.say(Message::Panel(Action::PauseMenu, pos2(1.0, 2.0)));
    assert_eq!(rig.did(), ["PauseMenu"]);
    rig.say(Message::Menu("pause-1h".to_owned()));
    rig.until(|rig| rig.state.failed.is_some());
    assert_eq!(rig.state.failed.as_ref().unwrap().action, Action::PauseMenu);
}

#[test]
fn the_words_change_with_the_time_only_while_somebody_can_see_them() {
    let mut rig = Rig::new();
    let status = rig.core.status();
    rig.say(Message::Status(Box::new(status)));
    // Only the search for a new version of the next day.
    let is_far = |rig: &Rig| rig.state.next_wake(&rig.world) > Some(Duration::from_secs(80_000));
    assert!(is_far(&rig));
    rig.open_small();
    let wait = rig.state.next_wake(&rig.world).expect("minutes go by");
    assert!(
        wait > Duration::ZERO && wait <= Duration::from_secs(60),
        "{wait:?}"
    );
    let before = rig.state.views.asked;
    rig.after(wait.as_millis() as u64 - 1);
    assert_eq!(rig.state.views.asked, before);
    rig.after(1);
    assert_eq!(rig.state.views.asked, before + 1);
    // Until the new words are there nothing else has to wake.
    assert!(is_far(&rig));
    rig.settle();
    rig.click();
    assert!(is_far(&rig));
    let before = rig.state.views.asked;
    let status = rig.core.status();
    rig.say(Message::Status(Box::new(status)));
    rig.after(600_000);
    assert_eq!(rig.state.views.asked, before);
}

#[test]
fn many_changes_make_few_reads() {
    let mut rig = Rig::new();
    for _ in 0..10_000 {
        rig.say(Message::NotesChanged);
    }
    rig.settle();
    let reads = rig.core.calls();
    let reads = reads.iter().filter(|one| *one == "read new").count();
    assert!((1..=2).contains(&reads), "{reads}");
}

#[test]
fn notes_of_another_account_go_at_once() {
    let mut rig = Rig::new();
    assert_eq!(rig.state.notes.first.len(), 3);
    rig.say(Message::NotesChanged);
    let late = rig.state.reads.asked;
    rig.core.log_in(Some("else"));
    rig.say(Message::Bound);
    assert!(rig.state.notes.first.is_empty());
    // The read that began for the other one.
    let old = notedown_app_model::panel::NewNotes {
        more: 7,
        ..Default::default()
    };
    rig.say(Message::Notes(late, Ok(old)));
    assert_eq!(rig.state.notes.more, 0);
}

/// Not for a moment: the small window is seen after 500 ms, also when the new words are not ready.
#[test]
fn no_name_of_another_account_stays_in_the_words() {
    let mut rig = Rig::new();
    let mut status = rig.core.status();
    status.ocr.in_work = Some(InWork {
        note: "Garden plan".to_owned(),
        path: "INBOX/Garden plan.note".to_owned(),
        page: 1,
        pages: 2,
        started_ms: NOW,
    });
    status.ocr.last_error = Some(LastError {
        text: "Garden plan".to_owned(),
        at_ms: NOW,
        code: None,
    });
    rig.say(Message::Status(Box::new(status)));
    rig.open_small();
    let names = |rig: &Rig| {
        let texts = rig.state.view.texts();
        let texts: Vec<_> = texts.into_iter().map(|one| one.to_string()).collect();
        texts.iter().filter(|one| one.contains("Garden")).count()
    };
    assert!(names(&rig) >= 2);
    // One with the old names is on its way.
    rig.state.look();
    let late = (rig.state.views.asked, rig.state.view.clone());
    rig.core.log_in(Some("else"));
    rig.say(Message::Bound);
    assert_eq!(names(&rig), 0);
    rig.say(Message::View(late.0, Some(Box::new((*late.1).clone()))));
    assert_eq!(names(&rig), 0);
    let status = rig.state.status.as_ref().unwrap();
    assert!(status.ocr.in_work.is_none() && status.ocr.last_error.is_none());
    // It gets its new words, and the same account again changes nothing.
    rig.settle();
    assert!(rig.state.view.notes.is_some());
    rig.say(Message::Bound);
    assert!(rig.state.view.notes.is_some());
}

#[test]
fn a_failed_read_keeps_the_notes_and_says_why() {
    let mut rig = Rig::new();
    rig.core.fails("read new", "no");
    rig.open_small();
    rig.say(Message::Panel(Action::ReadNotes, Pos2::ZERO));
    assert_eq!(rig.state.running, [Action::ReadNotes]);
    rig.settle();
    assert_eq!(rig.state.notes.first.len(), 3);
    assert!(rig.state.notes.not_read.is_some());
    assert!(rig.state.running.is_empty());
}

// The icon

#[test]
fn the_icon_changes_only_when_it_has_to() {
    let mut rig = Rig::new();
    let mut status = rig.core.status();
    rig.say(Message::Status(Box::new(status.clone())));
    assert_eq!(rig.did(), NOTHING);
    status.attention.push(Attention::OldSync);
    rig.say(Message::Status(Box::new(status.clone())));
    status.attention.push(Attention::OcrError);
    rig.say(Message::Status(Box::new(status.clone())));
    assert_eq!(rig.did(), ["Icon with a dot"]);
    status.attention.clear();
    rig.say(Message::Status(Box::new(status)));
    assert_eq!(rig.did(), ["Icon"]);
}

#[test]
fn the_menu_of_the_icon_follows_the_pause() {
    let mut rig = Rig::new();
    let has_resume = |rig: &mut Rig| {
        rig.say(Message::PauseChanged);
        match rig.out.pop() {
            Some(Effect::IconMenu(entries)) => entries
                .iter()
                .any(|one| matches!(one, TrayEntry::Item { id, .. } if id == RESUME_OCR_ID)),
            other => panic!("{other:?}"),
        }
    };
    assert!(!has_resume(&mut rig));
    rig.say(Message::Menu("pause-1h".to_owned()));
    rig.called("pause");
    rig.until(|rig| rig.core.pause().is_some());
    assert!(has_resume(&mut rig));
    rig.say(Message::Menu(RESUME_OCR_ID.to_owned()));
    rig.called("resume");
    rig.until(|rig| rig.core.pause().is_none());
    assert!(!has_resume(&mut rig));
}

// The windows

#[test]
fn the_dock_icon_is_there_as_long_as_a_window() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    assert_eq!(rig.did(), ["Dock on", "Windows"]);
    rig.say(Message::Painted(Window::Library));
    assert_eq!(rig.did(), ["Front library"]);
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    assert_eq!(rig.did(), ["Dock on", "Windows"]);
    rig.say(Message::Closed(Window::Library));
    assert_eq!(rig.did(), ["Windows", "GiveBackMemory"]);
    rig.say(Message::Closed(Window::Settings));
    assert_eq!(rig.did(), ["Windows", "Dock off", "GiveBackMemory"]);
    rig.say(Message::Closed(Window::Settings));
    assert_eq!(rig.did(), NOTHING);
}

#[test]
fn opening_closes_the_small_window_and_gives_no_focus_back() {
    let mut rig = Rig::new();
    rig.open_small();
    rig.say(Message::Panel(Action::OpenLibrary, Pos2::ZERO));
    assert_eq!(rig.did(), ["HidePanel", "Dock on", "Windows"]);
    rig.open_small();
    rig.say(Message::Panel(Action::OpenSettings(None), Pos2::ZERO));
    assert_eq!(rig.did(), ["HidePanel", "Dock on", "Windows"]);
}

#[test]
fn an_open_window_comes_to_the_front_and_looks_for_changes() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    assert_eq!(rig.did(), ["Front library"]);
    assert!(rig.core.calls().contains(&"library again".to_owned()));
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    rig.did();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    assert_eq!(rig.did(), ["Front settings"]);
}

#[test]
fn the_core_knows_what_can_be_seen() {
    let mut rig = Rig::new();
    let told = |rig: &mut Rig| {
        let calls = rig.core.calls().into_iter();
        calls
            .filter(|one| one.starts_with("visible"))
            .collect::<Vec<_>>()
    };
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    assert_eq!(told(&mut rig), ["visible library"]);
    // Covered, or in the Dock: it is still open.
    rig.say(Message::Seen(Window::Library, false));
    rig.say(Message::Seen(Window::Library, false));
    assert_eq!(told(&mut rig), ["visible"]);
    assert_eq!(rig.did(), ["Dock on", "Windows"]);
    rig.say(Message::Seen(Window::Library, true));
    assert_eq!(told(&mut rig), ["visible library"]);
    rig.say(Message::Closed(Window::Library));
    assert_eq!(told(&mut rig), ["visible"]);
    // A late word about a window that is gone.
    rig.say(Message::Seen(Window::Library, true));
    assert_eq!(told(&mut rig), NOTHING);
}

#[test]
fn a_notice_opens_its_place() {
    let mut rig = Rig::new();
    let path = "INBOX/Ideas for the shed.note".to_owned();
    let note = LibraryAt::Note { path: path.clone() };
    rig.say(Message::Notice(Target::Library(note)));
    assert_eq!(rig.did(), ["Dock on", "Windows"]);
    let open = rig.library().place().note().map(|note| note.path.clone());
    assert_eq!(open, Some(path));
    rig.say(Message::Notice(Target::Library(LibraryAt::Bin)));
    assert_eq!(
        *rig.library().place().at(),
        notedown_app_model::place::At::Bin
    );
    rig.say(Message::Notice(Target::Settings("account".to_owned())));
    assert_eq!(rig.state.memory.settings_page, SettingsPage::Account);
    // One of a later version.
    rig.say(Message::Notice(Target::Settings("moon".to_owned())));
    assert_eq!(rig.state.memory.settings_page, SettingsPage::Account);
}

#[test]
fn the_windows_come_back_as_they_were() {
    let mut rig = Rig::new();
    rig.open_library();
    let path = "INBOX/Garden plan.note".to_owned();
    let at = LibraryAt::Note { path: path.clone() };
    rig.say(Message::Notice(Target::Library(at)));
    let frame = Frame {
        x: 30.0,
        y: 60.0,
        width: 1000.0,
        height: 700.0,
    };
    let open = rig.state.library.as_mut().unwrap();
    open.stands_at(frame);
    rig.say(Message::Menu(ABOUT_ID.to_owned()));
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.until(|rig| rig.state.has_ended);

    let mut rig = rig.again();
    assert_eq!(rig.state.memory.settings_page, SettingsPage::About);
    assert_eq!(rig.state.memory.library_frame, Some(frame));
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    let open = rig.library().place().note().map(|note| note.path.clone());
    assert_eq!(open, Some(path));
    let [Some(window), None] = rig.state.viewports() else {
        panic!();
    };
    assert_eq!(window.position, Some(pos2(30.0, 60.0)));
    assert_eq!(window.inner_size, Some(Vec2::new(1000.0, 700.0)));
}

/// A window that is seen before `voice_over` has it cannot be read, and can end the app.
#[test]
fn a_new_window_waits_for_voice_over() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    for window in rig.state.viewports() {
        assert_eq!(window.expect("it is open").visible, Some(false));
    }
}

#[test]
fn sizes_that_no_window_can_have_are_not_taken() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("config")).unwrap();
    std::fs::write(
        folder.path().join("config/windows.json"),
        r#"{"library":{"columns":{"sidebar":5000,"list":1}}}"#,
    )
    .unwrap();
    let mut rig = Rig::in_folder(folder);
    rig.open_library();
    rig.say(Message::Closed(Window::Library));
    let columns = rig.state.memory.columns;
    assert_eq!(columns.sidebar, Some(metrics::SIDEBAR_MAX));
    assert_eq!(columns.list, Some(metrics::LIST_MIN));
}

#[test]
fn cmd_w_closes_the_small_window_first() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::Menu(CLOSE_ID.to_owned()));
    assert_eq!(rig.did(), ["CloseFront"]);
    rig.open_small();
    rig.say(Message::Menu(CLOSE_ID.to_owned()));
    assert_eq!(rig.did(), ["HidePanel, back"]);
}

#[test]
fn the_edit_menu_goes_to_the_window() {
    let mut rig = Rig::new();
    for (id, edit) in EDITS {
        rig.say(Message::Menu(id.to_owned()));
        assert!(rig.out.pop() == Some(Effect::Edit(edit)), "{id}");
    }
}

#[test]
fn the_words_are_made_again_after_a_sleep_and_in_another_time_zone() {
    let mut rig = Rig::new();
    let looks = |message: Message, rig: &mut Rig| {
        let before = rig.state.views.asked;
        rig.say(message);
        rig.settle();
        rig.state.views.asked - before
    };
    // Nobody sees them.
    assert_eq!(looks(Message::Woke, &mut rig), 0);
    assert_eq!(looks(Message::TimeChanged, &mut rig), 0);
    rig.open_small();
    assert_eq!(looks(Message::Woke, &mut rig), 1);
    assert_eq!(looks(Message::TimeChanged, &mut rig), 1);
}

/// Draws the library until its rows have words that run out.
fn with_rows(rig: &mut Rig) {
    rig.open_library();
    let until = Instant::now() + GUARD;
    while rig.library().next_change_ms().is_none() {
        assert!(Instant::now() < until, "no rows");
        rig.library_frame(false);
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_rows_of_the_library_are_made_again_in_another_time_zone() {
    let mut rig = Rig::new();
    with_rows(&mut rig);
    rig.say(Message::TimeChanged);
    assert_eq!(rig.library().next_change_ms(), None);
    rig.library_frame(false);
    assert!(rig.library().next_change_ms().is_some());
}

#[test]
fn a_hidden_library_waits_for_nothing() {
    let mut rig = Rig::new();
    with_rows(&mut rig);
    rig.say(Message::Seen(Window::Library, false));
    assert_eq!(rig.library().next_change_ms(), None);
    rig.say(Message::Seen(Window::Library, true));
    assert!(rig.library().next_change_ms().is_some());
}

#[test]
fn the_first_start_opens_the_setup_once() {
    let mut rig = Rig::new();
    assert!(rig.state.settings.is_none());
    rig.core.is_new.store(true, Ordering::SeqCst);
    rig.state.start(NOW);
    rig.until(|rig| rig.state.settings.is_some());
    assert_eq!(rig.state.memory.settings_page, SettingsPage::Setup);
    assert_eq!(rig.did(), ["Dock on", "Windows"]);
}

#[test]
fn an_update_is_forgotten_when_it_is_installed() {
    // Also when somebody installed a newer one by hand.
    for (found, stays) in [
        (env!("CARGO_PKG_VERSION"), false),
        ("0.0.1", false),
        ("99.0.0", true),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let config = folder.path().join("config");
        std::fs::create_dir(&config).unwrap();
        let memory = WindowMemory {
            update: Some(found.to_owned()),
            ..WindowMemory::default()
        };
        memory.write(&config).unwrap();
        let rig = Rig::in_folder(folder);
        assert_eq!(rig.state.memory.update.is_some(), stays, "{found}");
    }
}

#[test]
fn after_a_sleep_the_core_looks_at_the_clock() {
    let mut rig = Rig::new();
    rig.say(Message::Woke);
    rig.say(Message::TimeChanged);
    assert_eq!(rig.core.calls(), ["clock moved", "clock moved"]);
}

// Quit

#[test]
fn quit_hides_first_then_stops_once_and_asks_nothing() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    // The end can take 15 seconds, and a click in the Dock would do nothing.
    assert_eq!(rig.did(), ["HideAll", "Dock off"]);
    // Whatever comes now.
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.say(Message::SecondStart);
    rig.say(Message::Menu(OPEN_LIBRARY_ID.to_owned()));
    let mut status = rig.core.status();
    status.attention.push(Attention::ServerBackoff);
    rig.say(Message::Status(Box::new(status)));
    rig.click();
    assert_eq!(rig.did(), NOTHING);
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(rig.did(), ["End"]);
    // macOS says it when the app ends.
    rig.state.end_now();
    let stops = rig.core.calls().into_iter().filter(|one| one == "stop");
    assert_eq!(stops.count(), 1);
}

#[test]
fn while_something_runs_quit_asks_first() {
    let mut rig = Rig::new();
    rig.core.works.store(true, Ordering::SeqCst);
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    assert_eq!(rig.did(), ["ShowPanel"]);
    rig.settle();
    assert!(rig.state.view.quit_asked);
    // Escape ends the question, and the window stays.
    rig.say(Message::Panel(Action::Close, Pos2::ZERO));
    rig.settle();
    assert!(!rig.state.view.quit_asked && rig.state.small.is_open);
    rig.did();
    // Now with the window open.
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.settle();
    assert!(rig.state.view.quit_asked);
    assert_eq!(rig.did(), NOTHING);
    // A click elsewhere is no yes.
    rig.say(Message::LostFocus(rig.world.now));
    assert!(!rig.state.quit_asked && !rig.state.is_quitting);
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.say(Message::Panel(Action::Quit, Pos2::ZERO));
    rig.until(|rig| rig.state.has_ended);
    let calls = rig.core.calls().into_iter().filter(|one| one == "stop");
    assert_eq!(calls.count(), 1);
}

/// The question needs the small window, and that needs a screen.
#[test]
fn without_a_screen_quit_does_not_ask() {
    let mut rig = Rig::new();
    rig.core.works.store(true, Ordering::SeqCst);
    rig.world.screens.clear();
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    rig.until(|rig| rig.state.has_ended);
    assert_eq!(rig.did(), ["HideAll", "Dock off", "End"]);
}

#[test]
fn a_job_with_files_makes_quit_ask() {
    let mut rig = Rig::new();
    rig.events.library(job(JobState::Running));
    rig.until(|rig| rig.state.work.is_busy());
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    // And once more, as somebody who is impatient does.
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    assert_eq!(rig.did(), ["ShowPanel"]);
    assert!(rig.state.quit_asked && !rig.state.is_quitting);
    rig.click();
    rig.did();
    rig.events.library(job(JobState::Done));
    rig.until(|rig| !rig.state.work.is_busy());
    rig.say(Message::Menu(QUIT_ID.to_owned()));
    assert_eq!(rig.did(), ["HideAll", "Dock off"]);
}

#[test]
fn a_save_makes_quit_ask() {
    let mut rig = Rig::new();
    assert!(!rig.state.is_busy());
    rig.open_library();
    rig.say(rig.page(PageAction::Save));
    let dialog = rig.dialog();
    // A dialog is no work.
    assert!(!rig.state.is_busy());
    let target = rig.folder.path().join("page.png");
    rig.say(Message::Picked(dialog.number, vec![target]));
    assert!(rig.state.is_busy());
    rig.until(|rig| !rig.state.is_busy());
}

#[test]
fn the_end_of_the_mac_asks_nobody_and_waits_for_the_end() {
    let mut rig = Rig::new();
    rig.open_library();
    let frame = Frame {
        x: 31.0,
        y: 61.0,
        width: 1001.0,
        height: 701.0,
    };
    rig.state.library.as_mut().unwrap().stands_at(frame);
    rig.core.works.store(true, Ordering::SeqCst);
    rig.state.end_now();
    assert_eq!(rig.core.calls(), ["stop"]);
    let written = WindowMemory::read(&rig.folder.path().join("config"));
    assert_eq!(written.library_frame, Some(frame));
    rig.state.end_now();
    assert_eq!(rig.core.calls(), NOTHING);
    assert_eq!(rig.did(), NOTHING);
}

// Saving

#[test]
fn the_text_of_a_note_is_saved_where_the_user_says() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    let dialog = rig.dialog();
    let downloads = rig.folder.path().join("downloads");
    let is_right = |what: &DialogKind, folder: &std::path::Path| {
        *what
            == DialogKind::Save {
                name: "Garden plan.md".to_owned(),
                folder: folder.to_owned(),
                kind: "md",
                on: Window::Library,
            }
    };
    assert!(is_right(&dialog.what, &downloads));
    // One at a time.
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    assert_eq!(rig.notice(), Some(SAVE_OPEN));
    rig.say(rig.page(PageAction::Save));
    let folder = FolderAt {
        path: "INBOX".to_owned(),
        generation: 1,
    };
    rig.say(Message::Library(Asks::AddFiles(folder)));
    assert_eq!(rig.did(), NOTHING);

    let target = rig.folder.path().join("My name.md");
    rig.say(Message::Picked(dialog.number, vec![target.clone()]));
    rig.until(|rig| rig.state.writing == 0);
    // The key is the one of the note that the dialog was for.
    let text = std::fs::read_to_string(&target).unwrap();
    assert_eq!(text, "The text of key 0\n");
    // An answer that comes twice.
    rig.say(Message::Picked(dialog.number, vec![target]));
    assert_eq!(rig.state.writing, 0);
    // The next one opens there.
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    let next = rig.dialog();
    assert_ne!(next.number, dialog.number);
    assert!(is_right(&next.what, rig.folder.path()));
    rig.say(Message::Picked(next.number, Vec::new()));
    assert!(rig.state.ask.is_none());
    assert_eq!(rig.state.writing, 0);
}

/// The core has the new account at once and says so a moment later. Until then the library shows the
/// notes of the old one, so what is saved then is not for the new one.
#[test]
fn a_dialog_of_the_moment_before_the_other_account_saves_nothing() {
    let asks: [fn(&Rig) -> Message; 2] = [
        |rig| rig.page(PageAction::Save),
        |rig| Message::Library(Asks::SaveMarkdown(rig.item())),
    ];
    for (n, ask) in asks.into_iter().enumerate() {
        let mut rig = Rig::new();
        rig.open_library();
        rig.open_note();
        rig.core.log_in(Some("else"));
        rig.say(ask(&rig));
        let dialog = rig.dialog();
        rig.say(Message::Bound);
        let target = rig.folder.path().join("a file");
        rig.say(Message::Picked(dialog.number, vec![target.clone()]));
        rig.until(|rig| rig.state.writing == 0);
        assert!(!target.exists(), "{n}");
        assert_eq!(rig.notice(), Some(CHANGED), "{n}");
    }
}

#[test]
fn another_account_during_a_dialog_saves_nothing_and_says_why() {
    let asks: [fn(&Rig) -> Message; 4] = [
        |rig| Message::Library(Asks::SaveMarkdown(rig.item())),
        |rig| rig.page(PageAction::Save),
        |_| {
            Message::Library(Asks::AddFiles(FolderAt {
                path: "INBOX".to_owned(),
                generation: 1,
            }))
        },
        // From the File menu.
        |_| Message::Menu(SAVE_MARKDOWN_ID.to_owned()),
    ];
    for (n, ask) in asks.into_iter().enumerate() {
        let mut rig = Rig::new();
        rig.open_library();
        rig.open_note();
        rig.until(|rig| rig.state.save_item);
        rig.did();
        rig.core.calls();
        rig.say(ask(&rig));
        let dialog = rig.dialog();
        rig.did();
        // The state has not heard of it yet.
        rig.core.log_in(Some("else"));
        let target = rig.folder.path().join("a file");
        rig.say(Message::Picked(dialog.number, vec![target.clone()]));
        assert!(!rig.state.is_busy(), "{n}");
        assert!(rig.state.ask.is_none());
        if n == 3 {
            let Some(Effect::Alert { title, text }) = rig.out.last() else {
                panic!("{:?}", rig.out);
            };
            assert_eq!((*title, text.as_str()), (ERROR_TITLE, CHANGED));
        } else {
            assert_eq!(rig.notice(), Some(CHANGED), "{n}");
        }
        assert_eq!(rig.library().why_not_saved(), None);
        assert!(!target.exists());
        let calls = rig.core.calls();
        let writes = |one: &&String| one.starts_with("markdown") || one.starts_with("add");
        assert_eq!(calls.iter().filter(writes).count(), 0, "{calls:?}");
        // After Cancel there is nothing to say.
        rig.say(rig.page(PageAction::Save));
        let dialog = rig.dialog();
        rig.core.log_in(Some("somebody"));
        rig.did();
        rig.say(Message::Picked(dialog.number, Vec::new()));
        assert_eq!(rig.did(), ["SaveItem on"]);
    }
}

#[test]
fn a_save_that_fails_says_why_where_it_was_asked_for() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.core.fails("markdown", "no text");
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    let dialog = rig.dialog();
    let target = rig.folder.path().join("a.md");
    rig.say(Message::Picked(dialog.number, vec![target.clone()]));
    rig.until(|rig| rig.state.writing == 0);
    assert_eq!(rig.notice(), Some("no text"));
    assert!(!target.exists());
    // From the File menu macOS says it.
    let item = rig.item();
    rig.state.save_text(&item, true, &mut rig.out);
    let dialog = rig.dialog();
    rig.say(Message::Picked(dialog.number, vec![target]));
    rig.until(|rig| rig.state.writing == 0);
    let Some(Effect::Alert { title, text }) = rig.out.pop() else {
        panic!();
    };
    assert_eq!((title, text.as_str()), (ERROR_TITLE, "no text"));
    // No dialog for a note without a text.
    rig.core.fails("note", "gone");
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    rig.until(|rig| rig.state.ask.is_none());
    assert_eq!(rig.notice(), Some("gone"));
    assert_eq!(rig.did(), NOTHING);
}

#[test]
fn save_markdown_is_on_only_for_the_library_in_front() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::CanSave(true));
    assert_eq!(rig.did(), ["SaveItem on"]);
    rig.say(Message::InFront(None));
    assert_eq!(rig.did(), ["SaveItem off"]);
    rig.say(Message::InFront(Some(Window::Settings)));
    assert_eq!(rig.did(), NOTHING);
    rig.say(Message::InFront(Some(Window::Library)));
    assert_eq!(rig.did(), ["SaveItem on"]);
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    assert_eq!(rig.did(), ["SaveItem off"]);
    let dialog = rig.dialog();
    rig.say(Message::Picked(dialog.number, Vec::new()));
    assert_eq!(rig.did(), ["SaveItem on"]);
    rig.say(Message::Closed(Window::Library));
    assert_eq!(rig.did().last().unwrap(), "SaveItem off");
}

#[test]
fn a_page_is_copied_saved_and_shared() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(rig.page(PageAction::Copy));
    assert_eq!(rig.did(), ["CopyImage"]);
    rig.say(rig.page(PageAction::Save));
    let dialog = rig.dialog();
    let name = "Garden plan page 2.png";
    assert!(matches!(&dialog.what, DialogKind::Save { name: one, kind: "png", .. } if one == name));
    let target = rig.folder.path().join("x.png");
    rig.say(Message::Picked(dialog.number, vec![target.clone()]));
    rig.until(|rig| rig.state.writing == 0);
    assert_eq!(std::fs::read(target).unwrap(), [1, 2, 3]);
    rig.say(rig.page(PageAction::Share));
    rig.until(|rig| !rig.out.is_empty());
    let Some(Effect::Share(file, at)) = rig.out.pop() else {
        panic!();
    };
    assert_eq!(at, pos2(5.0, 6.0));
    assert!(file.ends_with(name) && file.starts_with(rig.folder.path().join("cache/share")));
}

#[test]
fn files_go_to_the_folder_that_asked() {
    let mut rig = Rig::new();
    rig.open_library();
    let folder = FolderAt {
        path: "INBOX".to_owned(),
        generation: 1,
    };
    rig.say(Message::Library(Asks::AddFiles(folder)));
    let dialog = rig.dialog();
    assert!(dialog.what == DialogKind::Open);
    let paths = vec!["/a".into(), "/b".into()];
    rig.say(Message::Picked(dialog.number, paths));
    rig.called("add files 2");
}

/// Nothing else happens: the answer has to wake the app by itself.
#[test]
fn a_file_job_goes_on_by_itself() {
    for is_open in [true, false] {
        let mut rig = Rig::new();
        rig.open_library();
        let folder = FolderAt {
            path: "INBOX".to_owned(),
            generation: 1,
        };
        rig.say(Message::Library(Asks::AddFiles(folder)));
        let dialog = rig.dialog();
        rig.say(Message::Picked(dialog.number, vec!["/a".into()]));
        assert!(rig.state.work.is_busy());
        if !is_open {
            rig.say(Message::Closed(Window::Library));
        }
        rig.until(|rig| !rig.state.work.is_busy());
    }
}

/// An upload that somebody else started, for example a drop on the window before.
#[test]
fn the_app_hears_of_a_job_of_the_core_at_once() {
    let mut rig = Rig::new();
    rig.events.library(job(JobState::Running));
    rig.until(|rig| rig.state.work.is_busy());
    rig.events.library(job(JobState::Done));
    rig.until(|rig| !rig.state.work.is_busy());
}

/// The answer of a job goes only to the jobs, so the window has to be asked for a frame.
#[test]
fn the_library_draws_what_came_of_a_job() {
    let mut rig = Rig::new();
    rig.open_library();
    let item = rig.item();
    let place = rig.state.work.ask_pdf(item, &mut Vec::new()).unwrap();
    rig.say(Message::Library(Asks::SavePdf(place)));
    let dialog = rig.dialog();
    let target = rig.folder.path().join("a.pdf");
    rig.say(Message::Picked(dialog.number, vec![target]));
    let asked = Arc::new(AtomicBool::new(true));
    let to = asked.clone();
    rig.ctx.set_request_repaint_callback(move |info| {
        if info.viewport_id == library_id() && info.delay.is_zero() {
            to.store(true, Ordering::SeqCst);
        }
    });
    // Until it is at rest. The answer may be there, but nobody has read it.
    let until = Instant::now() + GUARD;
    while asked.swap(false, Ordering::SeqCst) {
        assert!(Instant::now() < until, "it draws and draws");
        std::thread::sleep(Duration::from_millis(5));
        rig.library_frame(false);
    }
    rig.until(|rig| !rig.state.work.is_busy());
    assert!(asked.load(Ordering::SeqCst));
}

/// The second change waits for the first, and nobody draws a frame meanwhile.
#[test]
fn a_change_that_waited_is_made_without_a_window() {
    let mut rig = Rig::new();
    let item = rig.item();
    for name in ["One", "Two"] {
        let commands = rig.state.work.rename(&item, name);
        rig.state.files.run(commands);
    }
    assert!(rig.state.work.is_busy());
    rig.until(|rig| !rig.state.work.is_busy());
}

#[test]
fn without_a_window_the_rows_of_the_jobs_go_too() {
    let mut rig = Rig::new();
    rig.events.library(job(JobState::Running));
    rig.until(|rig| rig.state.work.is_busy());
    rig.events.library(job(JobState::Done));
    rig.until(|rig| !rig.state.work.is_busy());
    assert_eq!(rig.state.work.jobs.lines().len(), 1);
    rig.after(notedown_app_model::jobs::CLEAR_AFTER_MS);
    // Whatever wakes it next. Until then nobody sees them.
    rig.say(Message::PauseChanged);
    assert!(rig.state.work.jobs.lines().is_empty());
}

#[test]
fn a_pdf_goes_where_the_user_says() {
    let mut rig = Rig::new();
    rig.open_library();
    for (n, is_open) in [true, false].into_iter().enumerate() {
        let item = rig.item();
        let place = rig.state.work.ask_pdf(item, &mut Vec::new()).unwrap();
        rig.say(Message::Library(Asks::SavePdf(place)));
        let dialog = rig.dialog();
        let is_right = |what: &DialogKind| matches!(what, DialogKind::Save { name, kind: "pdf", .. } if name == "Garden plan.pdf");
        assert!(is_right(&dialog.what));
        if !is_open {
            rig.say(Message::Closed(Window::Library));
        }
        let target = rig.folder.path().join(format!("{n}.pdf"));
        rig.say(Message::Picked(dialog.number, vec![target]));
        assert!(rig.state.is_busy());
        rig.called(&format!("save pdf {n}.pdf"));
        rig.until(|rig| !rig.state.is_busy());
    }
}

#[test]
fn a_save_that_fails_does_not_move_the_next_dialog() {
    let mut rig = Rig::new();
    rig.open_library();
    let first = rig.core.save_folder(Saves::Image);
    rig.say(rig.page(PageAction::Save));
    let dialog = rig.dialog();
    let target = rig.folder.path().join("no such folder/a.png");
    rig.say(Message::Picked(dialog.number, vec![target]));
    rig.until(|rig| rig.state.writing == 0);
    assert!(rig.notice().is_some());
    assert_eq!(rig.core.save_folder(Saves::Image), first);
}

#[test]
fn the_library_opens_the_small_window() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(Message::Library(Asks::OpenSmallWindow));
    assert_eq!(rig.did(), ["ShowPanel"]);
    // The click that asked for it is no reason to close it.
    rig.say(Message::Library(Asks::OpenSmallWindow));
    assert_eq!(rig.did(), NOTHING);
}

#[test]
fn the_red_button_closes_the_settings() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    rig.window_frame(settings_id(), State::draw_settings, info(false));
    assert!(rig.state.settings.is_some());
    rig.window_frame(settings_id(), State::draw_settings, info(true));
    rig.until(|rig| rig.state.settings.is_none());
}

/// eframe draws no frame of a window in the Dock, only the small window hears of it.
#[test]
fn a_window_in_the_dock_closes_without_a_frame_of_its_own() {
    for (menu, id) in [
        (OPEN_LIBRARY_ID, library_id()),
        (SETTINGS_ID, settings_id()),
    ] {
        let mut rig = Rig::new();
        rig.say(Message::Menu(menu.to_owned()));
        rig.settle();
        rig.did();
        rig.frame_without_drawing(id, info(false));
        rig.takes_all();
        assert!(rig.state.last_window().is_some());
        rig.frame_without_drawing(id, info(true));
        rig.takes_all();
        assert!(rig.state.last_window().is_none());
        assert_eq!(rig.did(), ["Windows", "Dock off", "GiveBackMemory"]);
        // It is said until macOS took the window away, and changes nothing more.
        rig.frame_without_drawing(id, info(true));
        rig.takes_all();
        assert_eq!(rig.did(), NOTHING);
    }
}

/// The next start opens the window as it was before.
#[test]
fn a_window_over_the_whole_screen_or_in_the_dock_keeps_its_place() {
    let rect = |x, width| Some(Rect::from_min_size(pos2(x, 50.0), Vec2::new(width, 700.0)));
    let plain = ViewportInfo {
        outer_rect: rect(40.0, 1000.0),
        inner_rect: rect(40.0, 1000.0),
        ..info(false)
    };
    let mut rig = Rig::new();
    rig.open_library();
    rig.window_frame(library_id(), State::draw_library, plain.clone());
    let large = ViewportInfo {
        outer_rect: rect(0.0, 1512.0),
        inner_rect: rect(0.0, 1512.0),
        ..plain
    };
    for (fullscreen, minimized) in [(Some(true), None), (None, Some(true))] {
        let info = ViewportInfo {
            fullscreen,
            minimized,
            ..large.clone()
        };
        rig.window_frame(library_id(), State::draw_library, info);
    }
    rig.say(Message::Closed(Window::Library));
    let frame = rig.state.memory.library_frame.unwrap();
    assert_eq!((frame.x, frame.width), (40.0, 1000.0));
}

#[test]
fn a_link_that_does_not_open_says_so() {
    let mut rig = Rig::new();
    rig.open_library();
    let link = || Asks::OpenLink(Address::new("https://example.org/a").unwrap());
    rig.say(Message::Library(link()));
    rig.called("open link https://example.org/a");
    assert_eq!(rig.notice(), None);
    rig.core.fails("open link", "The browser did not open.");
    rig.say(Message::Library(link()));
    rig.until(|rig| rig.notice().is_some());
    assert_eq!(rig.notice(), Some("The browser did not open."));
}

#[test]
fn a_whole_frame_of_the_library_draws_and_closes() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.library_frame(false);
    rig.library_frame(false);
    assert!(rig.state.library.is_some());
    rig.library_frame(true);
    rig.until(|rig| rig.state.library.is_none());
    assert_eq!(rig.did(), ["Windows", "Dock off", "GiveBackMemory"]);
}

#[test]
fn the_newest_places_of_the_windows_stay_whoever_writes_last() {
    let folder = tempfile::tempdir().unwrap();
    let file = MemoryFile {
        folder: folder.path().to_owned(),
        written: Mutex::default(),
        next: Default::default(),
    };
    let on = |settings_page| WindowMemory {
        settings_page,
        ..WindowMemory::default()
    };
    let (old, new) = (file.number(), file.number());
    file.write(new, &on(SettingsPage::About));
    file.write(old, &on(SettingsPage::Account));
    let read = WindowMemory::read(folder.path());
    assert_eq!(read.settings_page, SettingsPage::About);
}

#[test]
fn the_core_knows_whether_the_settings_can_be_seen() {
    let mut rig = Rig::new();
    rig.say(Message::Menu(SETTINGS_ID.to_owned()));
    assert_eq!(rig.core.calls(), ["visible settings"]);
    rig.say(Message::Seen(Window::Settings, false));
    assert_eq!(rig.core.calls(), ["visible"]);
    rig.say(Message::Seen(Window::Settings, true));
    assert_eq!(rig.core.calls(), ["visible settings"]);
}

#[test]
fn a_late_answer_is_not_for_the_next_dialog() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.say(rig.page(PageAction::Save));
    let first = rig.dialog();
    rig.say(Message::Picked(first.number, Vec::new()));
    rig.say(rig.page(PageAction::Save));
    let second = rig.dialog();
    let target = rig.folder.path().join("late.png");
    rig.say(Message::Picked(first.number, vec![target]));
    assert_eq!(rig.state.writing, 0);
    assert!(rig.state.ask.is_some());
    rig.say(Message::Picked(second.number, Vec::new()));
    assert!(rig.state.ask.is_none());
}

#[test]
fn save_markdown_is_off_only_while_it_saves() {
    let mut rig = Rig::new();
    rig.open_library();
    rig.open_note();
    let is_off = |rig: &Rig| rig.library().why_not_saved() == Some(SAVE_OPEN);
    assert!(!is_off(&rig));
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    assert!(is_off(&rig));
    let dialog = rig.dialog();
    rig.say(Message::Picked(dialog.number, Vec::new()));
    assert!(!is_off(&rig));
    rig.say(Message::Library(Asks::SaveMarkdown(rig.item())));
    let dialog = rig.dialog();
    let target = rig.folder.path().join("a.md");
    rig.say(Message::Picked(dialog.number, vec![target]));
    assert!(is_off(&rig));
    rig.until(|rig| rig.state.writing == 0);
    assert!(!is_off(&rig));
}

#[test]
fn a_call_that_panics_still_gives_an_answer() {
    let mut rig = Rig::new();
    rig.open_small();
    rig.state.runs(Action::CheckAgain, |_| panic!("on purpose"));
    rig.until(|rig| rig.state.running.is_empty());
    assert_eq!(rig.state.failed.as_ref().unwrap().reason, DID_NOT_WORK);
}

#[test]
fn the_file_menu_saves_the_open_note() {
    let mut rig = Rig::new();
    rig.open_library();
    let save = || Message::Menu(SAVE_MARKDOWN_ID.to_owned());
    rig.say(save());
    assert!(rig.state.ask.is_none());
    rig.open_note();
    // The frame said that it can be saved.
    rig.until(|rig| rig.state.save_item);
    rig.say(save());
    let dialog = rig.dialog();
    assert!(matches!(&dialog.what, DialogKind::Save { name, .. } if name == "Garden plan.md"));
}
