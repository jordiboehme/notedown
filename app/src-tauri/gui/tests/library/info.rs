//! "Info": the panel at a row and below its button, its keys, its focus and what can be copied.

use facts::window::note_view;
use notedown_app_core::info::Info as Found;

use super::files::at_home;
use super::*;

const PLAN: &str = "NOTE/Note/Home/Garden plan.note";
/// The id of a note that was made on 5 October 2026 at 22:53.
const ID: &str = "F20261005225333089589QOPqpMYT9WQV";
const MADE: &str = "Created: 5 October 2026, 22:53";
const LIST: &str = "Files and folders";

fn found() -> Found {
    Found {
        size: Some(81_000),
        changed_ms: Some(NOW),
        pages: Some(12),
        file_id: Some(ID.to_owned()),
    }
}

/// The folder Home, and its first note has a real id.
fn home() -> Model {
    let mut model = at_home();
    model.notes[0].key = ID.to_owned();
    let folders = ["Home", "Work"].map(|name| dir(&format!("NOTE/Note/{name}")));
    let folders = folders.map(|folder| changed(folder, 0, NOW - DAY));
    model.folder("NOTE/Note", folders.into());
    model.bind(false);
    model.act(|library| library.notes_changed(&Default::default()));
    model
}

fn open() -> Model {
    let mut model = home();
    let view = note_view(PLAN, &["Two raised beds by the fence.", "Order seeds."]);
    model.views.insert(PLAN.to_owned(), Ok(view));
    model.click("Garden plan.note");
    model
}

/// The note in a list that has no size, and the core is slow.
fn slow() -> Model {
    let mut model = garden();
    model.notes[0].key = "path:0123456789abcdef0123456789abcdef".to_owned();
    model.act(|library| library.notes_changed(&Default::default()));
    model.act(|library| library.show(At::All));
    model.infos.insert(PLAN.to_owned(), found());
    model.holding = true;
    model
}

impl App {
    /// What VoiceOver reads in the panel. Empty without one.
    fn facts(&self) -> Vec<String> {
        let words = ["Created", "Changed", "Size", "Pages", "Contents", "Folder"];
        let nodes = self.nodes().filter_map(|(_, node)| node.value());
        let is_fact = |value: &&str| words.iter().any(|w| value.starts_with(&format!("{w}: ")));
        let facts = nodes.filter(is_fact);
        facts.map(|value| value.replace('\u{a0}', " ")).collect()
    }

    fn panel(&self) -> Option<Rect> {
        let is_it = |node: &egui_kittest::kittest::AccessKitNode<'_>| {
            let name = node.label().unwrap_or_default();
            node.role() == Role::Dialog && name.starts_with("Info: ")
        };
        self.window.query_by(is_it).map(|node| node.rect())
    }

    fn info_of(&mut self, row: &str) {
        self.right_click(row);
        self.choose_entry("Info");
    }

    fn info_button(&self) -> Rect {
        let button = self.window.get_by_role_and_label(Role::Button, "Info");
        button.rect()
    }
}

#[test]
fn the_menu_shows_the_facts_at_the_row() {
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    let all = [
        MADE,
        "Changed: 13 December 2026, 14:06",
        "Size: 81 KB",
        "Pages: 3",
        "Folder: Note / Home",
    ];
    assert_eq!(app.facts(), all);
    assert_eq!(app.focused(), "Info: Garden plan");
    let panel = app.panel().unwrap();
    let row = app.row("Garden plan.note").rect().center();
    assert!((panel.min - row).length() < 24.0, "{panel} {row}");
    // The word of a line and its value stand beside each other.
    let (word, value) = (app.painted("Pages"), app.painted("3"));
    let word = word.last().unwrap();
    assert!(
        value.iter().any(|value| value.top() == word.top()),
        "{word}"
    );
    // Its keys are not for the list.
    app.key(Key::ArrowDown);
    app.key(Key::Enter);
    assert_eq!(app.picked().as_deref(), Some("Garden plan.note"));
    assert!(app.panel().is_some() && app.note().is_none());
    app.key(Key::Escape);
    assert!(app.panel().is_none() && app.facts().is_empty());
    assert!(app.model(|model| model.library.info().is_none()));
    assert_eq!(app.focused(), LIST);
    assert!(name_clashes(&app.window.ctx).is_empty());
}

#[test]
fn a_file_and_a_folder_have_an_info_too() {
    let mut app = App::light(home());
    app.info_of("Seeds.pdf");
    let words = |app: &App| {
        let facts = app.facts().into_iter();
        let words = facts.map(|fact| fact.split(':').next().unwrap().to_owned());
        words.collect::<Vec<_>>()
    };
    assert_eq!(words(&app), ["Changed", "Size", "Folder"]);
    app.key(Key::Tab);
    assert_eq!((app.focused().as_str(), app.panel()), (LIST, None));
    let home = app.folder("Home").rect().center();
    app.click_at(home, PointerButton::Secondary);
    app.choose_entry("Info");
    assert_eq!(app.focused(), "Info: Home");
    assert!(app.facts().contains(&"Contents: 4 items".to_owned()));
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Folders");
}

#[test]
fn the_button_opens_it_and_a_second_click_closes_it() {
    let mut app = App::light(open());
    app.press("Info");
    let panel = app.panel().expect("the panel");
    let button = app.info_button();
    assert!(panel.top() >= button.bottom() && panel.top() < button.bottom() + 24.0);
    assert!(
        (panel.right() - button.right()).abs() < 16.0,
        "{panel} {button}"
    );
    assert!(app.node(Role::Button, "Info").is_expanded() == Some(true));
    assert_eq!(app.facts()[0], MADE);
    assert!(app.facts().contains(&"Pages: 2".to_owned()));
    app.click_at(button.center(), PointerButton::Primary);
    assert!(app.panel().is_none());
    assert!(app.node(Role::Button, "Info").is_expanded() == Some(false));
    assert_eq!(app.focused(), "Pages");
    // VoiceOver presses it without a click beside the panel.
    app.press("Info");
    let button = app.window.get_by_role_and_label(Role::Button, "Info");
    button.click_accesskit();
    app.window.run();
    assert!(app.panel().is_none());
    // It opens again, and not by the click that closed it.
    app.window.run_steps(4);
    assert!(app.panel().is_none());
    app.press("Info");
    assert!(app.panel().is_some());
}

#[test]
fn the_keys_open_it_and_the_focus_goes_back_to_the_button() {
    let mut app = App::light(open());
    app.window.run();
    for _ in 0..40 {
        if app.focused() == "Info" {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focused(), "Info");
    app.key(Key::Enter);
    assert_eq!(app.focused(), "Info: Garden plan");
    app.key(Key::Escape);
    assert_eq!((app.focused().as_str(), app.panel()), ("Info", None));
    // Escape closed one thing.
    assert_eq!(app.note().as_deref(), Some(PLAN));
}

/// In the narrowest head the button has no room.
#[test]
fn it_opens_from_the_menu_of_the_head_too() {
    let mut app = App::new(Theme::Light, metrics::LIBRARY_MIN, open());
    app.press("Show Sidebar");
    app.press("More");
    app.choose_entry("Info");
    assert_eq!(
        (app.focused().as_str(), app.facts()[0].as_str()),
        ("Info: Garden plan", MADE)
    );
    app.key(Key::Escape);
    assert_eq!((app.focused().as_str(), app.panel()), ("Pages", None));
}

#[test]
fn a_click_beside_it_closes_it_and_counts() {
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    // The row above it.
    app.click("Old");
    assert!(app.panel().is_none());
    assert_eq!(app.picked().as_deref(), Some("Old"));
    assert_eq!(app.focused(), LIST);
    app.info_of("Garden plan.note");
    app.click_at(app.panel().unwrap().center(), PointerButton::Primary);
    assert!(app.panel().is_some(), "a click into it");
    app.key(Key::Escape);
    assert!(app.panel().is_none(), "it still has the keys");
    app.info_of("Garden plan.note");
    let field = app
        .window
        .get_by_role_and_label(Role::SearchInput, "Search");
    app.click_at(field.rect().center(), PointerButton::Primary);
    assert_eq!((app.focused().as_str(), app.panel()), ("Search", None));
    app.info_of("Garden plan.note");
    let value = app.painted("81\u{a0}KB").pop().unwrap().center();
    app.click_at(value, PointerButton::Primary);
    assert_eq!(app.focused(), "Info: Garden plan");
    app.keys(Modifiers::COMMAND, Key::F);
    assert_eq!((app.focused().as_str(), app.panel()), ("Search", None));
}

/// At the right edge it goes to the left as far as it has to, and what is below the pointer is still in
/// it.
#[test]
fn it_keeps_away_from_the_edge_of_the_window() {
    let mut app = App::light(home());
    let row = app.row("Garden plan.note").rect();
    let at = row.right_center() - vec2(20.0, 0.0);
    app.click_at(at, PointerButton::Secondary);
    app.choose_entry("Info");
    let panel = app.panel().unwrap();
    assert!(
        panel.right() < WIDE.x - 8.0 && panel.right() > at.x,
        "{panel}"
    );
}

#[test]
fn a_value_can_be_marked_and_copied() {
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    let words = app.painted("5 October 2026, 22:53")[0];
    app.window.drag_at(words.left_center());
    app.window.run();
    app.window.hover_at(words.right_center() + vec2(8.0, 0.0));
    app.window.run();
    app.window.drop_at(words.right_center() + vec2(8.0, 0.0));
    app.window.step();
    app.window.event(Event::Copy);
    app.window.step();
    let commands = &app.window.output().platform_output.commands;
    let is_it = |command: &egui::OutputCommand| matches!(command, egui::OutputCommand::CopyText(text) if text == "5 October 2026, 22:53");
    assert!(commands.iter().any(is_it), "{commands:?}");
    assert!(app.panel().is_some());
}

#[test]
fn a_late_answer_moves_no_line() {
    let mut app = App::light(slow());
    app.info_of("Garden plan");
    let facts = app.facts();
    let waits = [
        "Created: Loading...",
        "Changed: Loading...",
        "Size: Loading...",
    ];
    assert_eq!(facts[..3], waits);
    let words = ["Created", "Changed", "Size", "Pages", "Folder"];
    let places = |app: &App| words.map(|word| *app.painted(word).last().unwrap());
    let (before, panel) = (places(&app), app.panel());
    app.change(|state| {
        state.model.release();
    });
    app.window.run_steps(4);
    assert_eq!(app.facts()[0], MADE);
    assert!(app.has("81\u{a0}KB"));
    assert_eq!((places(&app), app.panel()), (before, panel));
}

#[test]
fn another_account_closes_it() {
    let mut app = App::light(slow());
    app.info_of("Garden plan");
    assert!(app.panel().is_some());
    app.leave_account();
    app.window.run();
    assert!(app.panel().is_none() && app.facts().is_empty());
    app.change(|state| state.model.release());
    assert!(app.panel().is_none());
}

#[test]
fn it_goes_with_the_note_of_its_button() {
    let mut app = App::light(open());
    app.press("Info");
    app.change(|state| state.model.act(|library| library.close_note()));
    app.window.run();
    assert!(app.note().is_none() && app.panel().is_none());
    assert_eq!(app.focused(), LIST);
}

/// Names that need some lines, and names from right to left, which are read as they are.
#[test]
fn names_of_all_kinds_have_their_room() {
    for name in [LONG, "רשימת קניות לשבת", "Müller und Söhne"] {
        let mut app = App::light(scripts());
        notedown_gui::fonts::ensure(&app.window.ctx, name);
        app.window.run();
        app.info_of(name);
        assert_eq!(app.focused(), format!("Info: {name}"));
        let panel = app.panel().unwrap();
        let inside = metrics::INFO_W + 40.0;
        assert!(panel.width() < inside && panel.height() < 260.0, "{panel}");
        let mut nodes = app.nodes().filter(|(_, node)| node.role() == Role::Heading);
        assert!(nodes.any(|(_, node)| node.value() == Some(name)), "{name}");
        let folder = app.facts().pop().unwrap();
        assert!(folder.ends_with("too long for the sidebar"), "{folder}");
    }
}

// The pictures

#[test]
fn picture_of_info() {
    let mut results = SnapshotResults::new();
    picture(&mut results, "info-menu", WIDE, home, |app| {
        app.info_of("Garden plan.note")
    });
    picture(&mut results, "info-button", WIDE, open, |app| {
        app.press("Info")
    });
    picture(
        &mut results,
        "info-waits",
        metrics::LIBRARY_MIN,
        slow,
        |app| {
            app.info_of("Garden plan");
        },
    );
    picture(&mut results, "info-names", WIDE, scripts, |app| {
        notedown_gui::fonts::ensure(&app.window.ctx, "ש");
        app.window.run();
        app.info_of(LONG);
    });
    picture(&mut results, "info-folder", WIDE, home, |app| {
        let home = app.folder("Home").rect().center();
        app.click_at(home, PointerButton::Secondary);
        app.choose_entry("Info");
    });
}
