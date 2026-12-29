//! The small window: its pictures, its keys, its height and what it asks for.
//! `UPDATE_SNAPSHOTS=1` writes the pictures, and then somebody looks at them.

mod common;
/// A setup where everything runs, the same as in the tests of the model.
#[path = "../../model/tests/common/mod.rs"]
mod facts;

use std::cell::RefCell;
use std::rc::Rc;

use common::{THEMES, focused, press, window};
use egui::accesskit::{HasPopup, Role};
use egui::{Color32, Event, Key, Modifiers, Pos2, Rect, Theme, Ui, UiBuilder, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, SnapshotResults};
use facts::{MINUTE, NOW, Utc, agent, note};
use notedown_app_core::notes::NoteSummary;
use notedown_app_core::process::ChildKind;
use notedown_app_core::status::{InWork, RESET_NOTE, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::SettingsPage;
use notedown_app_model::panel::{
    Action, Failed, Known, NOTES_NOT_READ, NewNotes, PanelView, QUIT_QUESTION, view,
};
use notedown_gui::metrics;
use notedown_gui::panel::Panel;
use notedown_gui::widgets::name_clashes;

/// What the window is made from, as the app will hold it.
#[derive(Clone)]
struct Facts {
    status: Option<Status>,
    notes: NewNotes,
    update: Option<&'static str>,
    quit_asked: bool,
    running: Vec<Action>,
    failed: Option<Failed>,
}

impl Facts {
    fn new(change: impl FnOnce(&mut Status)) -> Self {
        let mut status = facts::status();
        change(&mut status);
        Self {
            status: Some(status),
            notes: three_notes(),
            update: None,
            quit_asked: false,
            running: Vec::new(),
            failed: None,
        }
    }

    fn view(&self) -> PanelView {
        let known = Known {
            status: self.status.as_ref(),
            update: self.update,
            notes: &self.notes,
            quit_asked: self.quit_asked,
            running: &self.running,
            failed: self.failed.as_ref(),
        };
        view(&known, NOW, &Utc)
    }
}

const TEXTS: [&str; 3] = [
    "Two raised beds by the fence\nTomatoes need the sunny side",
    "Start with the question, not with the tool",
    "The Left Hand of Darkness, then something short",
];

fn read(all: &[NoteSummary]) -> NewNotes {
    let mut texts = TEXTS.iter().cycle();
    NewNotes::read(all, |_| texts.next().map(|text| (*text).to_owned()))
}

fn notes_named(names: &[&str]) -> NewNotes {
    let all: Vec<_> = names
        .iter()
        .map(|name| note(name, &format!("NOTE/Note/Home/{name}.note"), NOW))
        .collect();
    read(&all)
}

fn three_notes() -> NewNotes {
    read(&[
        note(
            "Garden plan",
            "NOTE/Note/Home/Garden plan.note",
            NOW - 4 * MINUTE,
        ),
        note(
            "Workshop ideas",
            "NOTE/Note/Work/Workshop ideas.note",
            NOW - 149 * MINUTE,
        ),
        note(
            "Reading list",
            "NOTE/Note/Home/Reading list.note",
            NOW - facts::DAY,
        ),
    ])
}

fn many_notes(n: usize) -> NewNotes {
    let all: Vec<_> = (0..n)
        .map(|i| note(&format!("Note {i}"), &format!("NOTE/Note/{i}.note"), NOW))
        .collect();
    read(&all)
}

/// The app around the window: it holds the facts, and what the window asked for.
struct App {
    panel: Panel,
    facts: Facts,
    asked: Vec<Action>,
    /// What the last pass gave.
    last: Option<Action>,
    height: f32,
    menu_at: Pos2,
}

struct Small {
    window: Harness<'static>,
    app: Rc<RefCell<App>>,
}

const SCREEN: f32 = 860.0;

impl Small {
    /// The window as it opens, with the height it asks for.
    fn open(facts: Facts) -> Self {
        Self::open_on(facts, SCREEN)
    }

    fn open_on(facts: Facts, screen: f32) -> Self {
        let mut panel = Panel::default();
        panel.opened();
        let app = Rc::new(RefCell::new(App {
            panel,
            facts,
            asked: Vec::new(),
            last: None,
            height: 0.0,
            menu_at: Pos2::ZERO,
        }));
        let shared = app.clone();
        let size = vec2(metrics::PANEL_W, 100.0);
        let window = window(Theme::Light, size, move |ui| {
            let app = &mut *shared.borrow_mut();
            let shown = app.panel.show(ui, &app.facts.view());
            app.last.clone_from(&shown.action);
            app.asked.extend(shown.action);
            app.height = shown.height;
            app.menu_at = shown.pause_menu_at;
        });
        let mut small = Self { window, app };
        small.fit(screen);
        small
    }

    /// Does what the shell does: gives the window the height it asks for.
    fn fit(&mut self, screen: f32) {
        let height = self.app.borrow().height.min(screen);
        self.window.set_size(vec2(metrics::PANEL_W, height));
        self.window.run();
    }

    fn change(&mut self, change: impl FnOnce(&mut Facts)) {
        change(&mut self.app.borrow_mut().facts);
        self.window.run();
        self.fit(SCREEN);
    }

    fn click(&mut self, name: &str) -> Vec<Action> {
        self.window.get_by_label(name).click();
        self.window.run();
        self.asked()
    }

    fn press(&mut self, key: Key) -> Vec<Action> {
        press(&mut self.window, key);
        self.asked()
    }

    fn asked(&self) -> Vec<Action> {
        std::mem::take(&mut self.app.borrow_mut().asked)
    }

    fn focused(&self) -> String {
        focused(&self.window).unwrap_or_default()
    }

    fn rect(&self, name: &str) -> Rect {
        self.window.get_by_label(name).rect()
    }

    fn has(&self, name: &str) -> bool {
        self.window.query_by_label(name).is_some()
    }

    fn view(&self) -> Rect {
        self.window.ctx.content_rect()
    }
}

// Pictures

const DESK: f32 = 16.0;

/// The window on a desk, in light and dark, as `panel-<name>`.
fn picture(name: &str, facts: &Facts, focus: bool) {
    let mut results = SnapshotResults::new();
    let small = Small::open(facts.clone());
    let height = small.app.borrow().height;
    let size = vec2(metrics::PANEL_W + DESK + DESK, height + DESK + DESK);
    for (theme, ending) in THEMES {
        let mut panel = Panel::default();
        if focus {
            panel.opened();
        }
        let facts = facts.clone();
        let mut window = window(theme, size, move |ui: &mut Ui| {
            let desk = match theme {
                Theme::Light => Color32::from_rgb(0xB9, 0xB6, 0xAB),
                Theme::Dark => Color32::from_rgb(0x46, 0x44, 0x3F),
            };
            let all = ui.max_rect();
            ui.painter().rect_filled(all, 0.0, desk);
            let mut ui = ui.new_child(UiBuilder::new().max_rect(all.shrink(DESK)));
            drop(panel.show(&mut ui, &facts.view()));
        });
        window.snapshot(format!("panel-{name}-{ending}"));
        results.extend_harness(&mut window);
    }
}

#[test]
fn picture_all_in_sync() {
    picture("in-sync", &Facts::new(|_| ()), false);
}

#[test]
fn picture_as_it_opens() {
    picture("opened", &Facts::new(facts::pipeline_backoff), true);
}

#[test]
fn picture_a_problem() {
    picture("problem", &Facts::new(facts::unreachable), false);
}

#[test]
fn picture_two_problems() {
    let mut facts = Facts::new(|s| {
        facts::old_sync(s);
        facts::ocr_error(s);
        s.agents = vec![agent("Claude", 3)];
    });
    facts.failed = Some(Failed {
        action: Action::PauseMenu,
        reason: "The settings could not be saved: the disk is full.".to_owned(),
    });
    picture("two-problems", &facts, false);
}

#[test]
fn picture_notes_not_read() {
    let mut facts = Facts::new(|_| ());
    facts.notes = NewNotes::default().read_failed();
    picture("notes-not-read", &facts, false);
}

#[test]
fn picture_not_set_up() {
    let mut facts = Facts::new(|_| ());
    facts.status = Some(facts::not_set_up());
    picture("not-set-up", &facts, false);
}

#[test]
fn picture_paused() {
    let paused = Facts::new(|s| facts::paused(s, "OCR paused until 14:32"));
    picture("paused", &paused, false);
}

#[test]
fn picture_quit_question() {
    let mut facts = Facts::new(|_| ());
    facts.quit_asked = true;
    picture("quit", &facts, true);
}

#[test]
fn picture_nothing_new() {
    let mut facts = Facts::new(|_| ());
    facts.notes = NewNotes::default();
    picture("nothing-new", &facts, false);
}

fn busy_day(s: &mut Status) {
    s.agents = (1..=5).map(|i| agent(&format!("Agent {i}"), i)).collect();
    s.agents[0].name = "Claude".to_owned();
    (s.ocr.queued, s.ocr.line) = (3, "3 pages waiting".to_owned());
    s.ocr.in_work = Some(InWork {
        note: "Meeting".to_owned(),
        page: 2,
        pages: 5,
        ..InWork::default()
    });
}

#[test]
fn picture_reading_and_an_update() {
    let mut facts = Facts::new(busy_day);
    facts.update = Some("0.5.0");
    facts.notes = many_notes(12);
    picture("reading", &facts, false);
}

fn german() -> Facts {
    let error = "Die Festplatte „Sicherung Arbeitszimmer“ ist nicht mehr angeschlossen, deshalb \
                 konnte das Datenverzeichnis /Volumes/Sicherung/Notizen/Datenverzeichnis nicht \
                 geöffnet werden";
    let mut facts = Facts::new(|s| {
        s.setup.note = Some(RESET_NOTE.to_owned());
        facts::pipeline_backoff(s);
        s.pipeline.line = format!("Stopped with an error: {error}. It starts again soon.");
        s.agents = vec![agent("Forschungsassistent für Straßenbahngeschichte", 12)];
    });
    facts.failed = Some(Failed {
        action: Action::TryAgain(ChildKind::Pipeline),
        reason: "Der Import benutzt gerade den Server.".to_owned(),
    });
    facts.update = Some("0.5.0");
    let folder = "NOTE/Note/Vereinsangelegenheiten/Jahreshauptversammlung/Donaudampfschifffahrt";
    let titles = [
        "Geschwindigkeitsbegrenzungen in der Grundstücksverkehrsordnung",
        "Übergangslösung",
    ];
    let all = titles.map(|title| note(title, &format!("{folder}/{title}.note"), NOW));
    facts.notes = NewNotes::read(&all, |_| {
        Some("Größere Änderungen müssen vorher schriftlich angekündigt werden".to_owned())
    });
    facts
}

#[test]
fn picture_long_german_texts() {
    picture("german", &german(), false);
}

#[test]
fn picture_other_scripts() {
    let mut facts = Facts::new(|_| ());
    let names = [
        "会議のメモ",
        "רשימת קניות",
        "Party 🎉 plan",
        "<b>Plan</b> `x`",
    ];
    let all = names.map(|name| note(name, "NOTE/Note/家/x.note", NOW));
    let mut texts = [
        "議題と決定事項",
        "חלב, לחם וביצים",
        "🎂 and 🎈",
        "# not a heading",
    ]
    .iter();
    facts.notes = NewNotes::read(&all, |_| texts.next().map(|t| (*t).to_owned()));
    picture("scripts", &facts, false);
}

// The focus and the keys

#[test]
fn opening_gives_the_focus_to_what_helps() {
    let mut not_set_up = Facts::new(|_| ());
    not_set_up.status = Some(facts::not_set_up());
    let mut waiting = Facts::new(|_| ());
    waiting.status = None;
    let mut quit = Facts::new(facts::pipeline_backoff);
    quit.quit_asked = true;
    for (facts, name) in [
        (Facts::new(|_| ()), "Open Library"),
        (Facts::new(facts::unreachable), "Check Again"),
        // Not the first button of the window, but the one of the problem.
        (
            Facts::new(|s| {
                s.setup.note = Some(RESET_NOTE.to_owned());
                facts::pipeline_backoff(s);
            }),
            "Try Again",
        ),
        (
            Facts::new(|s| s.setup.note = Some(RESET_NOTE.to_owned())),
            "Open Library",
        ),
        (
            Facts::new(|s| facts::paused(s, "OCR paused")),
            "Open Library",
        ),
        (not_set_up, "Set up"),
        (waiting, "Open Library"),
        (quit, "Cancel"),
    ] {
        assert_eq!(Small::open(facts).focused(), name);
    }
}

/// The first status can come after the window opened. The focus is where the person put it by then.
#[test]
fn a_new_view_takes_no_focus() {
    let mut small = Small::open(Facts::new(|_| ()));
    small.press(Key::Tab);
    let before = small.focused();
    assert_ne!(before, "Open Library");
    small.change(|facts| *facts = Facts::new(facts::unreachable));
    assert_eq!(small.focused(), before);
    // Opened again it starts anew.
    small.app.borrow_mut().panel.opened();
    small.window.run();
    assert_eq!(small.focused(), "Check Again");
}

#[test]
fn tab_goes_from_top_to_bottom() {
    let mut facts = Facts::new(|s| {
        facts::unreachable(s);
        s.agents = (0..4).map(|i| agent(&format!("A{i}"), 1)).collect();
    });
    facts.update = Some("0.5.0");
    facts.notes = many_notes(7);
    let mut small = Small::open(facts);
    let mut way = vec![small.focused()];
    for _ in 0..12 {
        small.press(Key::Tab);
        way.push(small.focused());
    }
    let rows = (0..5).map(|i| format!("Note {i}, 14:06"));
    let mut wanted = [
        "Check Again",
        "Show Server",
        "1 more agent is behind",
        "Show",
    ]
    .map(str::to_owned)
    .to_vec();
    wanted.extend(rows);
    wanted.extend(["2 more", "Open Library", "Pause OCR", "Settings"].map(str::to_owned));
    assert_eq!(way, wanted);
}

#[test]
fn escape_ends_one_thing_at_a_time() {
    let mut facts = Facts::new(|_| ());
    facts.quit_asked = true;
    let mut small = Small::open(facts);
    assert_eq!(small.press(Key::Escape), [Action::CancelQuit]);
    small.change(|facts| facts.quit_asked = false);
    assert_eq!(small.press(Key::Escape), [Action::Close]);
    // A held key ends the question. It does not close the window too.
    small.change(|facts| facts.quit_asked = true);
    let hold = |small: &mut Small| {
        let event = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            // egui sets it for every press without a release before.
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        small.window.input_mut().events.push(event);
        small.window.step();
        small.asked()
    };
    assert_eq!(hold(&mut small), [Action::CancelQuit]);
    small.app.borrow_mut().facts.quit_asked = false;
    assert_eq!(hold(&mut small), []);
    assert_eq!(hold(&mut small), []);
}

#[test]
fn arrows_move_through_the_notes() {
    let mut facts = Facts::new(|_| ());
    facts.notes = notes_named(&["One", "Two", "Three"]);
    let mut small = Small::open(facts);
    small.window.get_by_label_contains("One, ").focus();
    small.window.run();
    let mut at = |key| {
        small.press(key);
        small.focused().split(',').next().unwrap().to_owned()
    };
    assert_eq!(at(Key::ArrowDown), "Two");
    assert_eq!(at(Key::ArrowDown), "Three");
    assert_eq!(at(Key::ArrowDown), "Three");
    assert_eq!(at(Key::ArrowUp), "Two");
    assert_eq!(at(Key::Home), "One");
    assert_eq!(at(Key::ArrowUp), "One");
    assert_eq!(at(Key::End), "Three");
    let open = Action::OpenNote("NOTE/Note/Home/Three.note".to_owned());
    assert_eq!(small.press(Key::Enter), [open]);
}

/// A new note comes on top. The focus stays on the note, not on its place.
#[test]
fn the_focus_stays_on_the_note() {
    let mut facts = Facts::new(|_| ());
    facts.notes = notes_named(&["One", "Two"]);
    let mut small = Small::open(facts);
    small.window.get_by_label_contains("One, ").focus();
    small.window.run();
    small.change(|facts| facts.notes = notes_named(&["Zero", "One", "Two"]));
    assert!(small.focused().starts_with("One, "), "{}", small.focused());
}

// What it asks for

#[test]
fn every_button_asks_for_its_action() {
    let settings = |page| Action::OpenSettings(Some(page));
    let mut facts = Facts::new(|s| {
        facts::unreachable(s);
        s.setup.note = Some(RESET_NOTE.to_owned());
        s.agents = (0..4).map(|i| agent(&format!("A{i}"), 1)).collect();
    });
    facts.update = Some("0.5.0");
    facts.notes = many_notes(7);
    let mut small = Small::open(facts);
    for (name, action) in [
        ("OK", Action::DismissReset),
        ("Check Again", Action::CheckAgain),
        ("Show Server", settings(SettingsPage::Server)),
        ("1 more agent is behind", settings(SettingsPage::Agents)),
        ("Show", settings(SettingsPage::About)),
        (
            "Note 2, 14:06",
            Action::OpenNote("NOTE/Note/2.note".to_owned()),
        ),
        ("2 more", Action::OpenNewNotes),
        ("Open Library", Action::OpenLibrary),
        ("Settings", Action::OpenSettings(None)),
        ("Pause OCR", Action::PauseMenu),
    ] {
        assert_eq!(small.click(name), [action], "{name}");
    }

    let mut small = Small::open(Facts::new(|s| facts::paused(s, "OCR paused")));
    assert_eq!(small.click("Resume"), [Action::ResumeOcr]);
    small.change(|facts| *facts = Facts::new(facts::server_backoff));
    let again = Action::TryAgain(ChildKind::Server);
    assert_eq!(small.click("Try Again"), [again]);
    small.change(|facts| facts.notes = NewNotes::default().read_failed());
    assert!(small.has(NOTES_NOT_READ));
}

#[test]
fn notes_that_cannot_be_read_can_be_read_again() {
    let mut facts = Facts::new(|_| ());
    facts.notes = three_notes().read_failed();
    let mut small = Small::open(facts);
    assert!(small.has("New notes") && small.has(NOTES_NOT_READ));
    // The last list stays.
    assert!(small.has("Garden plan, Home, 14:02"));
    assert_eq!(small.click("Try Again"), [Action::ReadNotes]);
    small.change(|facts| facts.running = vec![Action::ReadNotes]);
    assert!(
        small
            .window
            .get_by_label("Reading")
            .accesskit_node()
            .is_busy()
    );
}

#[test]
fn the_pause_menu_opens_below_its_button() {
    let mut small = Small::open(Facts::new(|_| ()));
    let button = small.window.get_by_label("Pause OCR");
    assert_eq!(button.accesskit_node().has_popup(), Some(HasPopup::Menu));
    let wanted = button.rect().left_bottom() + vec2(0.0, 2.0);
    small.click("Pause OCR");
    assert_eq!(small.app.borrow().menu_at, wanted);
}

#[test]
fn a_pause_that_is_not_possible_says_why() {
    let off = |s: &mut Status| s.pipeline.state = ChildState::NotConnected;
    let mut small = Small::open(Facts::new(off));
    let node = small.window.get_by_label("Pause OCR");
    assert!(node.accesskit_node().is_disabled());
    node.hover();
    small.window.run();
    assert!(small.has("The OCR is not connected yet"));
    assert_eq!(small.click("Pause OCR"), []);
    // While paused there is only Resume.
    let small = Small::open(Facts::new(|s| facts::paused(s, "OCR paused")));
    assert!(!small.has("Pause OCR") && small.has("Resume"));
}

#[test]
fn the_quit_question() {
    let mut facts = Facts::new(facts::pipeline_backoff);
    facts.quit_asked = true;
    let mut small = Small::open(facts);
    small
        .window
        .get_by_role_and_label(Role::AlertDialog, QUIT_QUESTION);
    assert!(small.rect("Quit").bottom() < small.rect("The OCR has stopped").top());
    assert_eq!(small.click("Cancel"), [Action::CancelQuit]);
    assert_eq!(small.click("Quit"), [Action::Quit]);
    // The rest can still be used.
    let again = Action::TryAgain(ChildKind::Pipeline);
    assert_eq!(small.click("Try Again"), [again]);
}

#[test]
fn a_busy_button_keeps_the_focus_and_does_nothing() {
    let mut small = Small::open(Facts::new(facts::pipeline_backoff));
    let again = Action::TryAgain(ChildKind::Pipeline);
    assert_eq!(small.press(Key::Enter), std::slice::from_ref(&again));
    small.change(|facts| facts.running = vec![again]);
    assert_eq!(small.focused(), "Starting");
    assert_eq!(small.press(Key::Enter), []);
}

#[test]
fn a_failure_stands_at_its_button() {
    let mut facts = Facts::new(facts::pipeline_backoff);
    facts.failed = Some(Failed {
        action: Action::TryAgain(ChildKind::Pipeline),
        reason: "An import uses the server.".to_owned(),
    });
    let small = Small::open(facts);
    let reason = small.rect("An import uses the server.");
    assert!(reason.top() > small.rect("Try Again").bottom());
    assert!(reason.bottom() < small.rect("New notes").top());
}

#[test]
fn not_set_up_shows_only_that() {
    let mut facts = Facts::new(|_| ());
    facts.status = Some(facts::not_set_up());
    let mut small = Small::open(facts);
    assert!(small.has("Set up Notedown") && small.has("Notedown is not set up yet"));
    for gone in ["New notes", "Open Library", "Pause OCR"] {
        assert!(!small.has(gone), "{gone}");
    }
    let setup = Action::OpenSettings(Some(SettingsPage::Setup));
    assert_eq!(small.click("Set up"), [setup]);
    assert_eq!(small.click("Settings"), [Action::OpenSettings(None)]);
}

// The height

#[test]
fn the_height_fits_the_content() {
    let mut last = 0.0;
    for count in 0..=6 {
        let mut facts = Facts::new(|_| ());
        facts.notes = many_notes(count);
        let small = Small::open(facts);
        let height = small.app.borrow().height;
        assert_eq!(height, height.ceil());
        assert!(height > last, "{count}: {height} after {last}");
        // The footer ends where the window ends, and it is right below the notes.
        let button = small.rect("Open Library");
        assert_eq!(height - button.bottom(), 12.0, "{count}");
        // In the approved picture it is 29.
        if count == 5 {
            let gap = button.top() - small.rect("Note 4, 14:06").bottom();
            assert!((28.0..=30.0).contains(&gap), "{gap}");
        }
        last = height;
    }
    // As in the approved picture, which has 288 for three notes.
    let three = Small::open(Facts::new(|_| ())).app.borrow().height;
    assert!((284.0..=292.0).contains(&three), "{three}");
}

/// The window has its last height for one frame, and egui must not take that for the content.
#[test]
fn the_height_does_not_depend_on_the_window() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(12);
    let mut small = Small::open(facts);
    let height = small.app.borrow().height;
    for other in [60.0, 150.0, 300.0, 1200.0] {
        small.window.set_size(vec2(metrics::PANEL_W, other));
        small.window.run();
        assert_eq!(small.app.borrow().height, height, "{other}");
    }
}

#[test]
fn the_notes_scroll_before_the_problems_do() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(7);
    let height = Small::open(facts.clone()).app.borrow().height;
    let mut small = Small::open_on(facts, height - 100.0);
    let view = small.view();
    let before = small.rect("Check Again");
    let first = small.rect("Note 0, 14:06");
    assert!(view.contains_rect(before));
    assert!(view.contains_rect(small.rect("Open Library")));
    let more = small.rect("2 more");
    assert!(more.bottom() > small.rect("Open Library").top());

    small.window.get_by_label("2 more").focus();
    small.window.run();
    assert_eq!(small.rect("Check Again"), before);
    assert!(small.rect("Note 0, 14:06").top() < first.top());
    assert!(small.rect("2 more").bottom() < small.rect("Open Library").top());
}

/// Many problems on a small screen: everything above the footer scrolls.
#[test]
fn a_very_low_window_still_reaches_everything() {
    let mut facts = german();
    facts.quit_asked = true;
    let mut small = Small::open_on(facts, 300.0);
    let view = small.view();
    assert_eq!(small.focused(), "Cancel");
    for _ in 0..12 {
        let node = small
            .window
            .query_all(by())
            .find(|node| node.is_focused() && node.accesskit_node().role() != Role::Window);
        let rect = node.expect("something has the focus").rect();
        assert!(view.contains_rect(rect), "{}: {rect:?}", small.focused());
        assert!(view.contains_rect(small.rect("Open Library")));
        small.press(Key::Tab);
    }
}

// All states

fn all_states() -> Vec<(&'static str, Facts)> {
    let mut states = vec![
        ("in sync", Facts::new(|_| ())),
        ("refused", Facts::new(facts::token_refused)),
        ("server", Facts::new(facts::server_backoff)),
        ("silent", Facts::new(facts::unreachable)),
        ("ocr", Facts::new(facts::pipeline_backoff)),
        ("failed", Facts::new(facts::ocr_error)),
        ("old", Facts::new(facts::old_sync)),
        ("paused", Facts::new(|s| facts::paused(s, "OCR paused"))),
        ("busy", Facts::new(busy_day)),
        ("german", german()),
    ];
    let mut every = Facts::new(|s| {
        s.setup.note = Some(RESET_NOTE.to_owned());
        busy_day(s);
        facts::old_sync(s);
        facts::ocr_error(s);
        facts::pipeline_backoff(s);
        facts::unreachable(s);
        facts::server_backoff(s);
        facts::token_refused(s);
    });
    every.quit_asked = true;
    every.notes = many_notes(9).read_failed();
    every.update = Some("0.5.0");
    states.push(("every problem", every));
    let long = "Wwwwww".repeat(200);
    let mut wide = Facts::new(|s| {
        s.agents = vec![agent(&long, 4)];
        facts::ocr_error(s);
        s.ocr.line = long.clone();
    });
    wide.notes = NewNotes::read(
        &[note(&long, &format!("NOTE/Note/{long}/a.note"), NOW)],
        |_| Some(long.clone()),
    );
    states.push(("wide", wide));
    let mut waiting = Facts::new(|_| ());
    waiting.status = None;
    states.push(("waiting", waiting));
    states
}

#[test]
fn nothing_is_cut_off_and_no_name_is_there_twice() {
    for (name, facts) in all_states() {
        let small = Small::open_on(facts, 4000.0);
        assert_eq!(name_clashes(&small.window.ctx), [""; 0], "{name}");
        let view = small.view();
        for node in small.window.query_all(by()) {
            let role = node.accesskit_node().role();
            let label = node.accesskit_node().label().unwrap_or_default();
            if matches!(
                role,
                Role::Button | Role::Label | Role::Link | Role::Heading
            ) {
                let rect = node.rect();
                assert!(view.contains_rect(rect), "{name}: {label} at {rect:?}");
            }
        }
    }
}

/// While nothing changes, no frame is drawn.
#[test]
fn it_asks_for_no_frame_while_nothing_happens() {
    for (name, facts) in all_states() {
        let mut small = Small::open(facts);
        small.window.step();
        let output = small.window.output();
        let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        assert_eq!(delay, std::time::Duration::MAX, "{name}");
    }
}

#[test]
fn voiceover_reads_the_state_in_words() {
    let small = Small::open(Facts::new(|_| ()));
    assert!(small.has("All in sync") && small.has("4 min ago"));
    small
        .window
        .get_by_role_and_label(Role::Heading, "New notes");
    let row = small.window.get_by_label("Garden plan, Home, 14:02");
    let text = row.accesskit_node().description();
    let words = "Two raised beds by the fence \u{b7} Tomatoes need the sunny side";
    assert_eq!(text.as_deref(), Some(words));
}

#[test]
fn a_tooltip_has_the_whole_path_of_a_note() {
    let mut small = Small::open(Facts::new(|_| ()));
    let place = "Note / Home / Garden plan";
    assert!(!small.has(place));
    small.window.get_by_label_contains("Garden plan, ").hover();
    small.window.run();
    assert!(small.has(place));
}

/// The key comes in the same frame in which another part of the window starts to scroll. egui then
/// draws twice, and only the first pass sees the key.
#[test]
fn an_action_comes_once_and_in_the_last_pass() {
    let mut facts = Facts::new(facts::pipeline_backoff);
    facts.notes = many_notes(5);
    let mut small = Small::open_on(facts, 340.0);
    assert_eq!(small.focused(), "Try Again");
    let passes = small.window.ctx.cumulative_pass_nr();
    small.app.borrow_mut().last = None;
    small
        .app
        .borrow_mut()
        .facts
        .status
        .as_mut()
        .map(facts::old_sync);
    small.window.input_mut().events.push(Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    small.window.step();
    let again = Action::TryAgain(ChildKind::Pipeline);
    let drawn = small.window.ctx.cumulative_pass_nr() - passes;
    assert_eq!(drawn, 2, "the test needs a frame that is drawn twice");
    assert_eq!(small.asked(), std::slice::from_ref(&again));
    assert_eq!(small.app.borrow().last, Some(again));
}

/// The size of a new note is the one of the picture.
#[test]
fn a_row_is_as_high_as_in_the_picture() {
    let small = Small::open(Facts::new(|_| ()));
    let row = small.rect("Garden plan, Home, 14:02");
    assert_eq!(row.size(), vec2(324.0, 42.0));
    assert_eq!(row.left(), 8.0);
    let next = small.rect("Workshop ideas, Work, 11:37");
    assert_eq!(next.top() - row.top(), 44.0);
}
