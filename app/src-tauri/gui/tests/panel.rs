//! The small window: its pictures, its keys, its height and what it asks for.
//! `UPDATE_SNAPSHOTS=1` writes the pictures, and then somebody looks at them.

mod common;
/// A setup where everything runs, the same as in the tests of the model.
#[path = "../../model/tests/common/mod.rs"]
mod facts;

use std::cell::RefCell;
use std::rc::Rc;

use common::{THEMES, focused, press, window, window_with_frames_of};
use egui::accesskit::{HasPopup, Live, Role};
use egui::{Color32, Event, Key, Modifiers, Pos2, Rect, Theme, Ui, UiBuilder, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, SnapshotResults};
use facts::{MINUTE, NOW, Utc, agent, all_read, note};
use notedown_app_core::device_address::Addresses;
use notedown_app_core::notes::{NoteSummary, SOME_NOT_READ};
use notedown_app_core::process::ChildKind;
use notedown_app_core::status::{InWork, RESET_NOTE, Status};
use notedown_app_core::supervisor::ChildState;
use notedown_app_model::SettingsPage;
use notedown_app_model::panel::{Action, Failed, Known, NewNotes, PanelView, QUIT_QUESTION, view};
use notedown_gui::metrics;
use notedown_gui::panel::{Height, Panel};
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
    address: Option<Addresses>,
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
            address: None,
        }
    }

    fn view(&self) -> PanelView {
        let known = Known {
            status: self.status.as_ref(),
            address: self.address.as_ref(),
            update: self.update,
            notes: &self.notes,
            quit_asked: self.quit_asked,
            running: &self.running,
            failed: self.failed.as_ref(),
        };
        view(&known, NOW, &Utc)
    }
}

const NOT_READ: &str = "The notes could not be read.";

const TEXTS: [&str; 3] = [
    "Two raised beds by the fence\nTomatoes need the sunny side",
    "Start with the question, not with the tool",
    "The Left Hand of Darkness, then something short",
];

fn read(all: &[NoteSummary]) -> NewNotes {
    let mut texts = TEXTS.iter().cycle();
    NewNotes::read(&all_read(all), |_| {
        texts.next().map(|text| (*text).to_owned())
    })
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
    height: Height,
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
        Self::open_with(facts, screen, 0.25)
    }

    fn open_with(facts: Facts, screen: f32, seconds: f32) -> Self {
        let mut panel = Panel::default();
        panel.opened();
        let app = Rc::new(RefCell::new(App {
            panel,
            facts,
            asked: Vec::new(),
            last: None,
            height: Height::default(),
            menu_at: Pos2::ZERO,
        }));
        let shared = app.clone();
        let size = vec2(metrics::PANEL_W, 100.0);
        let window = window_with_frames_of(seconds, Theme::Light, size, move |ui| {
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
        let height = self.app.borrow().height.within(screen);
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
    picture_on(name, facts, focus, 4000.0);
}

/// The same on a screen that is `most` high.
fn picture_on(name: &str, facts: &Facts, focus: bool, most: f32) {
    let mut results = SnapshotResults::new();
    let small = Small::open(facts.clone());
    let height = small.app.borrow().height.within(most);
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
fn picture_a_lost_address() {
    let mut facts = Facts::new(facts::before_the_change);
    facts.address = Some(facts::address::lost("192.168.1.20", true));
    picture("lost-address", &facts, false);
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
    facts.notes = NewNotes::default().read_failed(NOT_READ);
    picture("notes-not-read", &facts, false);
}

#[test]
fn picture_some_notes_not_read() {
    let mut facts = Facts::new(|_| ());
    let mut two = all_read(&[
        note("Garden plan", "NOTE/Note/Home/Garden plan.note", NOW),
        note("Reading list", "NOTE/Note/Home/Reading list.note", NOW),
    ]);
    two.not_read = Some(SOME_NOT_READ.to_owned());
    let mut texts = TEXTS.iter();
    facts.notes = NewNotes::read(&two, |_| texts.next().map(|text| (*text).to_owned()));
    picture("some-notes-not-read", &facts, false);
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
    facts.notes = NewNotes::read(&all_read(&all), |_| {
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
        "اجتماع ٢٠٢٦ (مهم)",
        "Party 🎉 plan",
        "<b>Plan</b> `x`",
    ];
    let all = names.map(|name| note(name, "NOTE/Note/家/x.note", NOW));
    let mut texts = [
        "議題と決定事項",
        "חלב (3), לחם וביצים לשבת, גבינה, ירקות ופירות מהשוק הגדול",
        "قائمة المشتريات، 12 تفاحة",
        "🎂 and 🎈",
        "# not a heading",
    ]
    .iter();
    facts.notes = NewNotes::read(&all_read(&all), |_| texts.next().map(|t| (*t).to_owned()));
    picture("scripts", &facts, false);
}

#[test]
fn picture_six_problems_on_a_low_screen() {
    let mut facts = every_problem();
    facts.quit_asked = false;
    picture_on("six-problems", &facts, true, 600.0);
}

#[test]
fn picture_many_notes_that_scroll() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(12);
    picture_on("scrolls", &facts, true, 400.0);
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

fn quit_question(on: bool) -> Facts {
    let mut facts = Facts::new(facts::pipeline_backoff);
    facts.quit_asked = on;
    facts
}

/// Return must never quit because the question was open before.
#[test]
fn the_question_starts_anew_when_the_window_opens_again() {
    for tabs in 0..4 {
        let mut small = Small::open(quit_question(true));
        for _ in 0..tabs {
            small.press(Key::Tab);
        }
        if tabs == 1 {
            assert_eq!(small.focused(), "Quit");
        }
        // A click elsewhere closes the window: nothing is drawn any more. Then Cmd+Q again.
        small.app.borrow_mut().panel.opened();
        small.window.run();
        assert_eq!(small.focused(), "Cancel", "after {tabs} times Tab");
        assert_eq!(small.press(Key::Enter), [Action::CancelQuit]);
    }
}

/// With nothing in focus the keyboard would start at the top again.
#[test]
fn the_focus_goes_to_the_main_button_when_its_control_is_gone() {
    // The question was answered.
    let mut small = Small::open(quit_question(true));
    assert_eq!(small.press(Key::Escape), [Action::CancelQuit]);
    small.change(|facts| facts.quit_asked = false);
    assert_eq!(small.focused(), "Try Again");
    // The problem is over, with its button.
    small.change(|facts| *facts = Facts::new(|_| ()));
    assert_eq!(small.focused(), "Open Library");
    // Its control is still there: it stays.
    small.press(Key::Tab);
    assert_eq!(small.focused(), "Pause OCR");
    small.change(|facts| *facts = quit_question(false));
    assert_eq!(small.focused(), "Pause OCR");
    // What had the focus before the question gets it back.
    small.change(|facts| facts.quit_asked = true);
    assert_eq!(small.focused(), "Cancel");
    small.change(|facts| facts.quit_asked = false);
    assert_eq!(small.focused(), "Pause OCR");
    // The icon goes away, or off.
    small.change(|facts| *facts = Facts::new(|s| facts::paused(s, "OCR paused")));
    assert_eq!(small.focused(), "Open Library");
    small.change(|facts| *facts = Facts::new(|_| ()));
    small.press(Key::Tab);
    assert_eq!(small.focused(), "Pause OCR");
    small.change(|facts| {
        *facts = Facts::new(|s| s.pipeline.state = ChildState::NotConnected);
    });
    assert_eq!(small.focused(), "Open Library");
    // Without anything else that would draw the window again.
    small.change(|facts| *facts = quit_question(false));
    small.window.get_by_label("Try Again").focus();
    small.window.run();
    small.app.borrow_mut().facts = Facts::new(|_| ());
    small.window.run();
    assert_eq!(small.focused(), "Open Library");
    // The question is still there: its safe answer gets it.
    small.change(|facts| *facts = quit_question(true));
    small.window.get_by_label("Try Again").focus();
    small.window.run();
    small.change(|facts| {
        *facts = Facts::new(|_| ());
        facts.quit_asked = true;
    });
    assert_eq!(small.focused(), "Cancel");
    // Setup is the only thing left.
    small.change(|facts| {
        facts.quit_asked = false;
        facts.status = Some(facts::not_set_up());
    });
    assert_eq!(small.focused(), "Set up");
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
        "1\u{a0}more agent is behind",
        "Show",
    ]
    .map(str::to_owned)
    .to_vec();
    wanted.extend(rows);
    wanted.extend(["2\u{a0}more", "Open Library", "Pause OCR", "Settings"].map(str::to_owned));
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
        (
            "1\u{a0}more agent is behind",
            settings(SettingsPage::Agents),
        ),
        ("Show", settings(SettingsPage::About)),
        (
            "Note 2, 14:06",
            Action::OpenNote("NOTE/Note/2.note".to_owned()),
        ),
        ("2\u{a0}more", Action::OpenNewNotes),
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
    small.change(|facts| facts.notes = NewNotes::default().read_failed(NOT_READ));
    assert!(small.has("The notes could not be read"));
}

#[test]
fn notes_that_cannot_be_read_can_be_read_again() {
    let mut facts = Facts::new(|_| ());
    facts.notes = three_notes().read_failed(NOT_READ);
    let mut small = Small::open(facts);
    assert!(small.has("New notes") && small.has("The notes could not be read"));
    assert!(!small.has("All in sync"));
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
    // Who does not see a tooltip hears it.
    let node = small.window.get_by_label("Pause OCR");
    let why = node.accesskit_node().description();
    assert_eq!(why.as_deref(), Some("The OCR is not connected yet"));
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
    assert!(small.has("Set up Notedown"));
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
        let height = small.app.borrow().height.whole();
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
    let three = Small::open(Facts::new(|_| ()));
    let three = three.app.borrow().height.whole();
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
    let height = Small::open(facts.clone()).app.borrow().height.whole();
    let mut small = Small::open_on(facts, height - 100.0);
    let view = small.view();
    let before = small.rect("Check Again");
    let first = small.rect("Note 0, 14:06");
    assert!(view.contains_rect(before));
    assert!(view.contains_rect(small.rect("Open Library")));
    let more = small.rect("2\u{a0}more");
    assert!(more.bottom() > small.rect("Open Library").top());

    small.window.get_by_label("2\u{a0}more").focus();
    small.window.run();
    assert_eq!(small.rect("Check Again"), before);
    assert!(small.rect("Note 0, 14:06").top() < first.top());
    assert!(small.rect("2\u{a0}more").bottom() < small.rect("Open Library").top());
}

/// When there are more notes than room, the last one in view is cut at its middle. So everybody sees
/// that more follows.
#[test]
fn a_note_that_is_cut_says_that_more_follows() {
    let problems = [
        Facts::new(|_| ()),
        Facts::new(facts::unreachable),
        Facts::new(|s| {
            facts::pipeline_backoff(s);
            facts::old_sync(s);
        }),
    ];
    let mut cuts = 0;
    for (problem, facts) in problems.iter().enumerate() {
        for count in [1, 2, 3, 5, 9] {
            let mut facts = facts.clone();
            facts.notes = many_notes(count);
            let shown = count.min(5);
            let name = |i: usize| format!("Note {i}, 14:06");
            let whole = Small::open_on(facts.clone(), 4000.0);
            let height = whole.app.borrow().height;
            let rows: Vec<_> = (0..shown).map(|i| whole.rect(&name(i))).collect();
            let last = if count > shown {
                whole.rect(&format!("{}\u{a0}more", count - shown))
            } else {
                rows[shown - 1]
            };
            let below = height.whole() - whole.rect("Open Library").top() + metrics::SPACE_12 + 1.0;
            let screens = (120..=height.whole() as u32 + 30).step_by(9);
            for screen in screens.map(|screen| screen as f32) {
                let case = format!("problem {problem}, {count} notes, screen {screen}");
                let now = height.within(screen);
                assert!(now <= screen && now == now.floor(), "{case}: {now}");
                let foot = now - below;
                if screen >= height.whole() {
                    assert_eq!(now, height.whole(), "{case}");
                    continue;
                }
                if last.bottom() <= screen - below || rows[0].center().y > screen - below {
                    // Nothing of the notes is hidden, or there is no room for half of one.
                    assert_eq!(now, screen, "{case}");
                    continue;
                }
                cuts += 1;
                let cut = rows.iter().rfind(|row| row.top() < foot).expect("a row");
                assert!((cut.center().y - foot).abs() <= 1.5, "{case}: {cut} {foot}");
                let next = rows.iter().find(|row| row.top() >= foot);
                let is_most = next.is_none_or(|row| row.center().y > screen - below);
                assert!(is_most, "{case}: one more note has room");

                // The window looks like that, and the keys bring each note into view as a whole.
                if !(screen as u32).is_multiple_of(4) {
                    continue;
                }
                let mut small = Small::open_on(facts.clone(), screen);
                assert_eq!(small.app.borrow().height, height, "{case}");
                assert_eq!(small.view().height(), now, "{case}");
                assert_eq!(small.rect(&name(0)), rows[0], "{case}");
                small.window.get_by_label(&name(0)).focus();
                small.window.run();
                for i in 0..shown {
                    assert_eq!(small.focused(), name(i), "{case}");
                    let row = small.rect(&name(i));
                    assert!(row.top() >= 0.0 && row.bottom() <= foot, "{case}: {row}");
                    small.press(Key::ArrowDown);
                }
            }
        }
    }
    assert!(cuts > 100, "{cuts}");
}

/// The height never makes more of the window scroll: what needs you stays when the notes scroll.
#[test]
fn a_cut_note_leaves_the_problem_where_it_is() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(9);
    let title = "The server does not answer";
    let mut stays = 0;
    for screen in (200..=400).step_by(5) {
        let mut small = Small::open_on(facts.clone(), screen as f32);
        let first = small.rect("Note 0, 14:06");
        let before = small.rect(title);
        if first.bottom() + metrics::DOUBLE_ROW > small.rect("Open Library").top() {
            continue;
        }
        stays += 1;
        small.window.get_by_label("Note 4, 14:06").focus();
        small.window.run();
        assert_eq!(small.rect(title), before, "{screen}");
    }
    assert!(stays > 20, "{stays}");
}

/// The window has some other height until the shell gave it the one it wants. What is wrong is in
/// view then, whatever the first height was, and also when it was scrolled before.
#[test]
fn it_opens_at_the_top() {
    let mut notes = Facts::new(facts::unreachable);
    notes.notes = many_notes(12);
    let mut six = every_problem();
    six.quit_asked = false;
    for (facts, height, first_title, below) in [
        (notes, 400.0, "The server does not answer", "New notes"),
        (six, 600.0, "The settings file could not be read", "OK"),
    ] {
        // As it is when nothing has to scroll.
        let whole = Small::open_on(facts.clone(), 4000.0);
        let wanted = |name: &str| whole.rect(name);
        for first in [60.0, 100.0, 287.0, height] {
            let mut small = Small::open_on(facts.clone(), first);
            small.fit(height);
            for name in [first_title, below] {
                assert_eq!(small.rect(name), wanted(name), "{name}, first {first}");
            }
            // Scrolled down, closed and opened again.
            for _ in 0..12 {
                small.press(Key::Tab);
            }
            small.window.get_by_label_contains("Note 4, ").focus();
            small.window.run();
            small.app.borrow_mut().panel.opened();
            small.window.run();
            for name in [first_title, below] {
                assert_eq!(small.rect(name), wanted(name), "{name}, again");
            }
        }
    }
}

/// The button alone would not say what it is for.
#[test]
fn the_words_of_the_button_in_focus_are_in_view() {
    let facts = Facts::new(|s| {
        s.setup.note = Some(RESET_NOTE.to_owned());
        facts::pipeline_backoff(s);
        facts::old_sync(s);
    });
    let mut small = Small::open_on(facts, 220.0);
    small.fit(200.0);
    let view = small.view();
    assert_eq!(small.focused(), "Try Again");
    assert!(view.contains_rect(small.rect("The OCR has stopped")));
    assert!(view.contains_rect(small.rect("Try Again")));
    small.press(Key::Tab);
    assert_eq!(small.focused(), "Show Supernote");
    assert!(view.contains_rect(small.rect("No sync for 9\u{a0}days")));
    assert!(view.contains_rect(small.rect("Show Supernote")));
    // Also from below, where the button comes first.
    for _ in 0..3 {
        small.press(Key::Tab);
    }
    assert!(!view.contains_rect(small.rect("No sync for 9\u{a0}days")));
    small.window.get_by_label("Show Supernote").focus();
    small.window.run();
    assert!(view.contains_rect(small.rect("No sync for 9\u{a0}days")));
}

/// Nobody sees a window that jumps when it opens, not for one frame.
#[test]
fn the_first_frame_stands_right() {
    let facts = Facts::new(|s| {
        s.setup.note = Some(RESET_NOTE.to_owned());
        facts::pipeline_backoff(s);
        facts::old_sync(s);
    });
    // In the second one the entry is too high. Its title says what is wrong, so that comes first.
    for (height, button_too) in [(180.0, true), (120.0, false)] {
        let mut small = Small::open_with(facts.clone(), height, 1.0 / 60.0);
        small.fit(height);
        let places = |small: &Small| (small.rect("The OCR has stopped"), small.rect("Try Again"));
        let foot = small.rect("Open Library").top();
        let (title, button) = places(&small);
        assert!(title.top() >= 0.0 && title.bottom() < foot, "{height}");
        assert_eq!(button.bottom() < foot, button_too, "{height}");
        // It closes while it still scrolls to what Tab reached.
        small.window.get_by_label_contains("Workshop ideas").focus();
        for _ in 0..4 {
            small.window.step();
        }
        assert_ne!(places(&small), (title, button), "it scrolls");
        small.app.borrow_mut().panel.opened();
        for frame in 0..30 {
            small.window.step();
            assert_eq!(places(&small), (title, button), "{height}, frame {frame}");
        }
        // A key right after it opened that moves nothing: no old or new scrolling goes on.
        small.window.get_by_label_contains("Workshop ideas").focus();
        for _ in 0..4 {
            small.window.step();
        }
        small.app.borrow_mut().panel.opened();
        small.window.step();
        small.window.key_press(Key::A);
        for frame in 0..30 {
            small.window.step();
            assert_eq!(
                places(&small),
                (title, button),
                "{height}, key, frame {frame}"
            );
        }
    }
}

/// When less fits, more of the window scrolls. What has the focus stays in view.
#[test]
fn the_focus_stays_in_view_when_the_whole_window_scrolls() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(12);
    let mut small = Small::open_on(facts, 280.0);
    for _ in 0..6 {
        small.press(Key::Tab);
    }
    small.fit(200.0);
    let foot = small.rect("Open Library").top();
    assert_eq!(small.focused(), "Note 4, 14:06");
    let row = small.rect("Note 4, 14:06");
    assert!(row.top() >= 0.0 && row.bottom() <= foot, "{row:?}");
}

/// The row of the focus stands at the edge of what scrolls. Nothing fades over it there.
#[test]
fn nothing_lies_over_the_row_in_focus() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(12);
    let mut small = Small::open_on(facts, 280.0);
    for _ in 0..12 {
        small.press(Key::Tab);
        let name = small.focused();
        let row = small.rect(&name);
        for shape in &small.window.output().shapes {
            if let egui::Shape::Mesh(mesh) = &shape.shape {
                let place = mesh.calc_bounds();
                // The icons are meshes too.
                let is_wide = place.width() > metrics::PANEL_W * 0.5;
                assert!(!(is_wide && place.intersects(row)), "a fade over {name}");
            }
        }
    }
}

/// After the first key or click the window stays where the person has it.
#[test]
fn a_new_height_does_not_scroll_back() {
    let mut facts = Facts::new(facts::unreachable);
    facts.notes = many_notes(12);
    let mut small = Small::open_on(facts, 280.0);
    let top = small.rect("Note 0, 14:06").top();
    for _ in 0..6 {
        small.press(Key::Tab);
    }
    assert_eq!(small.focused(), "Note 4, 14:06");
    let before = small.rect("Note 4, 14:06");
    small.fit(290.0);
    assert!(small.rect("Note 0, 14:06").top() < top - 20.0);
    assert!((small.rect("Note 4, 14:06").top() - before.top()).abs() <= 10.0);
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

fn every_problem() -> Facts {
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
    every.notes = many_notes(9).read_failed(NOT_READ);
    every.update = Some("0.5.0");
    every
}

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
    states.push(("every problem", every_problem()));
    let long = "Wwwwww".repeat(200);
    let mut wide = Facts::new(|s| {
        s.agents = vec![agent(&long, 4)];
        facts::ocr_error(s);
        s.ocr.last_error.as_mut().unwrap().text = long.clone();
    });
    wide.notes = NewNotes::read(
        &all_read(&[note(&long, &format!("NOTE/Note/{long}/a.note"), NOW)]),
        |_| Some(long.clone()),
    );
    wide.update = Some("0.5.0-beta.20261230+build.1234567890.0123456789");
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
    assert!(small.has("All in sync") && small.has("4\u{a0}min ago"));
    small
        .window
        .get_by_role_and_label(Role::Heading, "New notes");
    let row = small.window.get_by_label("Garden plan, Home, 14:02");
    let text = row.accesskit_node().description();
    let words = "Two raised beds by the fence \u{b7} Tomatoes need the sunny side";
    assert_eq!(text.as_deref(), Some(words));
}

/// A change while the window is open is read out, once, and not each minute.
#[test]
fn voiceover_hears_what_changes() {
    let live = |small: &Small| {
        let nodes = small.window.query_all(by());
        let live: Vec<_> = nodes
            .filter(|node| node.accesskit_node().live() == Live::Polite)
            .map(|node| {
                let node = node.accesskit_node();
                (node.id(), node.label().or(node.value()).unwrap())
            })
            .collect();
        assert_eq!(live.len(), 1, "{live:?}");
        live.into_iter().next().unwrap()
    };
    let mut small = Small::open(Facts::new(|_| ()));
    let (id, text) = live(&small);
    assert_eq!(text, "Notedown: All in sync");
    let view = small.view();
    small.change(|facts| {
        let status = facts.status.as_mut().unwrap();
        status.device.last_sync_ms = Some(NOW - 9 * MINUTE);
    });
    assert_eq!(live(&small), (id, text));
    // Nobody sees it, so it takes no room.
    assert_eq!(small.view(), view);
    small.change(|facts| {
        *facts = Facts::new(facts::pipeline_backoff);
        facts.failed = Some(Failed {
            action: Action::TryAgain(ChildKind::Pipeline),
            reason: "An import uses the server.".to_owned(),
        });
    });
    let words = "Notedown: The OCR has stopped. An import uses the server.";
    // The same node: VoiceOver reads out a change, not something new.
    assert_eq!(live(&small), (id, words.to_owned()));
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
