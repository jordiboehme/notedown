//! The border between the state and macOS. A made-up macOS writes down what it is told, and says what the
//! real one says then, in its order: a window that goes loses the focus while it goes, a dialog that is
//! ended answers at once. It can also be odd: say all of it twice, late, or in the middle of a turn.

use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use notedown_app_core::menu_model::{OPEN_LIBRARY_ID, QUIT_ID, SETTINGS_ID};
use notedown_app_core::page_image::PageAction;
use notedown_app_core::supervisor::{Clock, system_clock};
use notedown_app_model::page_images::Png;
use notedown_app_model::panel::Action;

use super::super::autostart::AtLogin;
use super::super::inbox::{Message, Window};
use super::super::panel_place::{Area, Screen};
use super::super::start::Places;
use super::super::state::Parts;
use super::*;
use crate::fake::FakeCore;
use crate::library::{Action as Asks, PageDo};
use crate::worker::Events;

/// Only ends a test that would hang.
const GUARD: Duration = Duration::from_secs(10);

/// How macOS says things.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    /// While it does what it was told.
    AtOnce,
    /// The same, and each thing twice.
    Twice,
    /// After the turn, with the next one.
    Late,
    /// And asks for a turn itself, as a click on the icon does.
    Inside,
}

const ALL: [Says; 4] = [Says::AtOnce, Says::Twice, Says::Late, Says::Inside];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Front {
    Small,
    Window(Window),
    /// A dialog, a message or another app.
    Else,
}

struct MadeUp {
    says: Says,
    inbox: Inbox,
    turns: OnceCell<Weak<Turns>>,
    state: Arc<Mutex<State>>,
    did: RefCell<Vec<String>>,
    /// Comes while the first thing is done.
    meanwhile: RefCell<Option<Message>>,
    front: Cell<Front>,
    /// Those with a window, the last one in front.
    windows: RefCell<Vec<Window>>,
    dialog: Cell<Option<u64>>,
    late: RefCell<Vec<Message>>,
    timers: RefCell<Vec<Instant>>,
    asked_soon: Cell<u32>,
    /// How far the clock is ahead.
    ahead: Cell<Duration>,
}

impl MadeUp {
    fn says(&self, make: impl Fn() -> Message) {
        match self.says {
            Says::AtOnce => self.inbox.send(make()),
            Says::Twice => {
                self.inbox.send(make());
                self.inbox.send(make());
            }
            Says::Late => self.late.borrow_mut().push(make()),
            Says::Inside => {
                self.inbox.put(make());
                self.turns.get().unwrap().upgrade().unwrap().turn(self);
            }
        }
    }

    fn now(&self) -> Instant {
        Instant::now() + self.ahead.get()
    }

    /// The old one says that it is not in front any more, then the new one that it is.
    fn front(&self, front: Front) {
        let old = self.front.replace(front);
        if old == front {
            return;
        }
        match old {
            Front::Small => {
                let now = self.now();
                self.says(|| Message::LostFocus(now));
            }
            Front::Window(_) => self.says(|| Message::InFront(None)),
            Front::Else => {}
        }
        match front {
            Front::Small => self.says(|| Message::InFront(None)),
            Front::Window(window) => self.says(|| Message::InFront(Some(window))),
            Front::Else => {}
        }
    }

    /// What is in front when the window that was goes.
    fn next(&self) -> Front {
        let last = self.windows.borrow().last().copied();
        last.map_or(Front::Else, Front::Window)
    }

    fn close(&self, window: Window) {
        self.windows.borrow_mut().retain(|one| *one != window);
        self.says(|| Message::Seen(window, false));
        if self.front.get() == Front::Window(window) {
            self.front(self.next());
        }
    }
}

impl Macos for MadeUp {
    fn world(&self) -> World {
        let screen = Area {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 945.0,
        };
        World {
            now: self.now(),
            now_ms: system_clock()() + self.ahead.get().as_millis() as u64,
            screens: vec![Screen {
                frame: Area {
                    height: 982.0,
                    ..screen
                },
                visible: screen,
            }],
            icon: None,
            mouse: (700.0, 960.0),
        }
    }

    fn does(&self, effect: Effect) {
        self.did.borrow_mut().push(format!("{effect:?}"));
        // eframe takes it in each frame, and macOS can make one now.
        drop(lock(&self.state).expect("the state is free while macOS works"));
        if let Some(message) = self.meanwhile.take() {
            self.inbox.put(message);
            self.turns.get().unwrap().upgrade().unwrap().turn(self);
        }
        match effect {
            Effect::ShowPanel(_) => self.front(Front::Small),
            Effect::HidePanel { .. } if self.front.get() == Front::Small => {
                self.front(self.next());
            }
            Effect::Front(window) => {
                let mut windows = self.windows.borrow_mut();
                let is_new = !windows.contains(&window);
                windows.retain(|one| *one != window);
                windows.push(window);
                drop(windows);
                if is_new {
                    self.says(|| Message::Seen(window, true));
                }
                self.front(Front::Window(window));
            }
            Effect::Windows => {
                let is_open = lock(&self.state)
                    .unwrap()
                    .viewports()
                    .map(|one| one.is_some());
                for (window, is_open) in
                    [Window::Library, Window::Settings].into_iter().zip(is_open)
                {
                    let is_there = self.windows.borrow().contains(&window);
                    if is_open && !is_there {
                        // Its first frame, which eframe draws after this turn.
                        self.late.borrow_mut().push(Message::Painted(window));
                    } else if !is_open && is_there {
                        self.close(window);
                    }
                }
            }
            Effect::Ask(dialog) => {
                self.dialog.set(Some(dialog.number));
                self.front(Front::Else);
            }
            Effect::Alert { .. } => self.front(Front::Else),
            Effect::HideAll => {
                if let Some(number) = self.dialog.take() {
                    self.says(|| Message::Picked(number, Vec::new()));
                }
                let windows = self.windows.take();
                windows.into_iter().for_each(|one| self.close(one));
                self.front(Front::Else);
            }
            // On the way out eframe calls the end of the app.
            Effect::End => lock(&self.state).unwrap().end_now(),
            _ => {}
        }
    }

    fn turn_soon(&self) {
        self.asked_soon.set(self.asked_soon.get() + 1);
    }

    fn ring_at(&self, at: Instant) {
        self.timers.borrow_mut().push(at);
    }
}

struct Rig {
    macos: MadeUp,
    turns: Rc<Turns>,
    state: Arc<Mutex<State>>,
    core: Arc<FakeCore>,
    is_awake: Arc<AtomicBool>,
    folder: tempfile::TempDir,
}

impl Rig {
    fn new(says: Says) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::within(folder.path());
        places.make().unwrap();
        let is_awake = Arc::new(AtomicBool::new(false));
        let wake = is_awake.clone();
        let inbox = Inbox::new(move || wake.store(true, Ordering::SeqCst));
        let clock: Clock = system_clock();
        let core = Arc::new(FakeCore::new(places.clone(), clock.clone(), 12));
        let state = State::new(Parts {
            ctx: egui::Context::default(),
            engine: core.clone(),
            events: Events::default(),
            inbox: inbox.clone(),
            clock,
            config: places.config,
            at_login: AtLogin::new(&places.agents, folder.path().join("Notedown")),
        });
        let state = Arc::new(Mutex::new(state.unwrap()));
        let turns = Rc::new(Turns::new(state.clone(), inbox.clone()));
        let macos = MadeUp {
            says,
            inbox,
            turns: OnceCell::from(Rc::downgrade(&turns)),
            state: state.clone(),
            did: RefCell::default(),
            meanwhile: RefCell::default(),
            front: Cell::new(Front::Else),
            windows: RefCell::default(),
            dialog: Cell::default(),
            late: RefCell::default(),
            timers: RefCell::default(),
            asked_soon: Cell::default(),
            ahead: Cell::default(),
        };
        Self {
            macos,
            turns,
            state,
            core,
            is_awake,
            folder,
        }
    }

    /// Runs the main thread until nobody woke it and nothing is late.
    fn runs(&self) {
        loop {
            for message in self.macos.late.take() {
                self.macos.inbox.send(message);
            }
            if !self.is_awake.swap(false, Ordering::SeqCst) {
                return;
            }
            self.turns.turn(&self.macos);
        }
    }

    fn send(&self, message: Message) {
        self.macos.inbox.send(message);
        self.runs();
    }

    fn menu(&self, id: &str) {
        self.send(Message::Menu(id.to_owned()));
    }

    fn until(&self, done: impl Fn(&Self) -> bool) {
        let until = Instant::now() + GUARD;
        loop {
            self.runs();
            if done(self) {
                return;
            }
            assert!(Instant::now() < until, "{:?}", self.macos.did.borrow());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn did(&self) -> Vec<String> {
        self.macos.did.take()
    }

    fn count(&self, what: &str) -> usize {
        let did = self.macos.did.borrow();
        did.iter().filter(|one| *one == what).count()
    }

    /// The time goes on, and the timers for it ring in their order.
    fn after(&self, wait: Duration) {
        self.macos.ahead.set(self.macos.ahead.get() + wait);
        let now = self.macos.now();
        let mut timers = self.macos.timers.take();
        timers.sort();
        for at in timers {
            if at <= now {
                self.turns.rings(at, &self.macos);
            } else {
                self.macos.timers.borrow_mut().push(at);
            }
        }
        self.runs();
    }

    fn click(&self) {
        // tray-icon says both in the middle of an event of macOS.
        let now = self.macos.now();
        for message in [Message::IconDown(now), Message::IconUp] {
            self.macos.inbox.put(message);
            self.turns.turn(&self.macos);
        }
        self.runs();
    }

    fn save_page(&self) {
        self.send(Message::Library(Asks::Page(PageDo {
            action: PageAction::Save,
            png: Png::new(vec![1].into()),
            name: "a.png".to_owned(),
            at: egui::Pos2::ZERO,
        })));
        self.until(|rig| rig.macos.dialog.get().is_some());
    }
}

#[test]
fn clicks_on_the_icon_open_and_close_in_every_order() {
    for says in ALL {
        let rig = Rig::new(says);
        for _ in 0..3 {
            rig.click();
            assert_eq!(rig.macos.front.get(), Front::Small, "{says:?}");
            rig.click();
            assert_eq!(rig.macos.front.get(), Front::Else, "{says:?}");
            rig.after(Duration::from_secs(1));
        }
        assert_eq!(rig.count("ShowPanel"), 3, "{says:?}");
        assert_eq!(rig.count("HidePanel, back"), 3, "{says:?}");
        assert_eq!(rig.count("HidePanel"), 0, "{says:?}");
    }
}

#[test]
fn a_window_opens_from_the_small_one_and_stays_in_front() {
    for says in ALL {
        let rig = Rig::new(says);
        rig.click();
        rig.did();
        rig.send(Message::Panel(Action::OpenLibrary, egui::Pos2::ZERO));
        let library = Front::Window(Window::Library);
        rig.until(|rig| rig.macos.front.get() == library);
        assert_eq!(
            rig.did(),
            ["HidePanel", "Dock on", "Windows", "Front library"],
            "{says:?}"
        );
        rig.menu(SETTINGS_ID);
        rig.until(|rig| rig.macos.front.get() == Front::Window(Window::Settings));
        rig.did();
        rig.send(Message::Closed(Window::Settings));
        // A second click on the red button of a window that is on its way out.
        rig.send(Message::Closed(Window::Settings));
        assert_eq!(rig.macos.front.get(), library);
        assert_eq!(rig.did(), ["Windows", "GiveBackMemory"], "{says:?}");
        rig.send(Message::Closed(Window::Library));
        assert_eq!(rig.did(), ["Windows", "Dock off", "GiveBackMemory"]);
        assert_eq!(rig.macos.front.get(), Front::Else);
    }
}

#[test]
fn quit_with_an_open_dialog_ends_once_and_writes_nothing() {
    for says in ALL {
        let rig = Rig::new(says);
        rig.menu(OPEN_LIBRARY_ID);
        rig.until(|rig| rig.count("Front library") == 1);
        rig.save_page();
        let number = rig.macos.dialog.get().unwrap();
        rig.did();
        // Somebody presses it twice.
        rig.macos.inbox.put(Message::Menu(QUIT_ID.to_owned()));
        rig.menu(QUIT_ID);
        // The dialog was closed with a file at the same moment.
        let late = rig.folder.path().join("late.png");
        rig.send(Message::Picked(number, vec![late.clone()]));
        rig.click();
        rig.send(Message::SecondStart);
        rig.send(Message::Reopen);
        rig.until(|rig| rig.count("End") == 1);
        rig.click();
        rig.after(Duration::from_secs(60));
        let did = rig.did();
        assert_eq!(did.first().unwrap(), "HideAll", "{says:?}");
        assert_eq!(did.last().unwrap(), "End", "{says:?}");
        let shows = |one: &&String| one.starts_with("Show") || one.starts_with("Front");
        assert_eq!(did.iter().filter(shows).count(), 0, "{says:?} {did:?}");
        assert!(!late.exists());
        let calls = rig.core.calls();
        assert_eq!(calls.iter().filter(|one| *one == "stop").count(), 1);
    }
}

#[test]
fn quit_ends_also_with_a_message_of_macos_open() {
    for says in ALL {
        let rig = Rig::new(says);
        rig.send(Message::Failed("The browser did not open.".to_owned()));
        assert_eq!(rig.did(), ["Alert"]);
        rig.menu(QUIT_ID);
        rig.until(|rig| rig.count("End") == 1);
        assert_eq!(rig.did()[0], "HideAll", "{says:?}");
    }
}

#[test]
fn a_dialog_whose_window_goes_saves_what_was_picked_once() {
    for says in ALL {
        let rig = Rig::new(says);
        rig.menu(OPEN_LIBRARY_ID);
        rig.until(|rig| rig.count("Front library") == 1);
        rig.save_page();
        let number = rig.macos.dialog.take().unwrap();
        let target = rig.folder.path().join("a.png");
        rig.send(Message::Closed(Window::Library));
        rig.send(Message::Picked(number, vec![target.clone()]));
        rig.until(|_| target.is_file());
        std::fs::remove_file(&target).unwrap();
        // The answer comes once more.
        rig.send(Message::Picked(number, vec![target.clone()]));
        rig.menu(SETTINGS_ID);
        rig.until(|rig| rig.count("Front settings") == 1);
        assert!(!target.exists());
    }
}

#[test]
fn the_timer_shows_a_window_that_never_gets_its_words() {
    let rig = Rig::new(Says::AtOnce);
    rig.click();
    rig.after(Duration::from_millis(400));
    assert_eq!(rig.count("RevealPanel"), 0);
    let timers = rig.macos.timers.borrow().clone();
    // The first one is for the search for a new version tomorrow.
    assert_eq!(timers.len(), 2);
    rig.after(Duration::from_millis(100));
    assert_eq!(rig.count("RevealPanel"), 1);
    // One that does not count any more orders no other one.
    rig.after(Duration::from_secs(1));
    rig.click();
    rig.after(Duration::from_secs(1));
    rig.click();
    let ordered = rig.macos.timers.borrow().len();
    assert!(ordered > 0);
    rig.turns.rings(*timers.last().unwrap(), &rig.macos);
    assert_eq!(rig.macos.timers.borrow().len(), ordered);
}

#[test]
fn a_timer_that_rings_twice_shows_nothing_twice() {
    let rig = Rig::new(Says::AtOnce);
    rig.click();
    let timers = rig.macos.timers.borrow().clone();
    rig.after(Duration::from_millis(500));
    rig.turns.rings(*timers.last().unwrap(), &rig.macos);
    rig.after(Duration::from_secs(1));
    assert_eq!(rig.count("RevealPanel"), 1);
}

/// What macOS does for one message is done before the next one counts.
#[test]
fn a_turn_inside_a_turn_waits_for_its_end() {
    let rig = Rig::new(Says::AtOnce);
    rig.click();
    rig.did();
    rig.macos.meanwhile.replace(Some(Message::PauseChanged));
    rig.menu(OPEN_LIBRARY_ID);
    let did = rig.did();
    assert_eq!(did[..4], ["HidePanel", "Dock on", "Windows", "IconMenu"]);
}

/// macOS can ask for a turn while a frame is drawn, which has the state.
#[test]
fn a_turn_during_a_frame_comes_after_it_in_the_same_order() {
    let rig = Rig::new(Says::AtOnce);
    rig.runs();
    let frame = rig.state.lock().unwrap();
    rig.macos.inbox.put(Message::Menu(SETTINGS_ID.to_owned()));
    rig.turns.turn(&rig.macos);
    assert_eq!(rig.macos.asked_soon.get(), 1);
    assert_eq!(rig.did(), Vec::<String>::new());
    drop(frame);
    rig.macos.inbox.put(Message::Closed(Window::Settings));
    rig.turns.turn(&rig.macos);
    assert_eq!(rig.macos.asked_soon.get(), 1);
    let did = rig.did();
    assert_eq!(did[..2], ["Dock on", "Windows"]);
    assert_eq!(did.last().unwrap(), "GiveBackMemory");
}

#[test]
fn messages_that_were_put_back_come_first() {
    let inbox = Inbox::new(|| {});
    let is_menu = |message: Option<Message>, id: &str| matches!(message, Some(Message::Menu(one)) if one == id);
    inbox.put(Message::Menu("1".to_owned()));
    let old = inbox.take();
    inbox.put(Message::Menu("2".to_owned()));
    inbox.put_back(old);
    let mut all = inbox.take();
    assert!(is_menu(all.pop_front(), "1"));
    assert!(is_menu(all.pop_front(), "2"));
}

/// The library needs a turn in a minute, and then the small window one in a second.
#[test]
fn an_earlier_time_gets_a_timer_of_its_own() {
    let rig = Rig::new(Says::AtOnce);
    let now = rig.macos.now();
    let [early, middle, late] = [1, 30, 60].map(|seconds| now + Duration::from_secs(seconds));
    rig.turns.order(middle, &rig.macos);
    // One that rings before is enough for it.
    rig.turns.order(late, &rig.macos);
    rig.turns.order(middle, &rig.macos);
    assert_eq!(*rig.macos.timers.borrow(), [middle]);
    rig.turns.order(early, &rig.macos);
    assert_eq!(*rig.macos.timers.borrow(), [middle, early]);
}
