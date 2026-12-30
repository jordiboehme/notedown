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
    focus_on(&mut app, "Info");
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

/// The note changes in the frame of the click, and the panel is about the note before.
#[test]
fn a_click_on_another_note_leaves_the_keys_in_the_list() {
    let mut app = App::light(open());
    app.press("Info");
    app.click("Reading list");
    assert!(app.panel().is_none());
    assert_eq!(app.picked().as_deref(), Some("Reading list.note"));
    assert_eq!(app.focused(), LIST);
    app.key(Key::ArrowDown);
    assert_eq!(app.picked().as_deref(), Some("Seeds.pdf"));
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

const READING: &str = "NOTE/Note/Home/Reading list.note";

/// Tab until this has the focus.
fn focus_on(app: &mut App, name: &str) {
    for _ in 0..40 {
        if app.focused() == name {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focused(), name);
}

fn follow(app: &mut App, from: &str, to: Option<&str>) {
    let change = notedown_app_model::place::Change {
        from: from.to_owned(),
        to: to.map(str::to_owned),
    };
    app.change(|state| state.model.act(|library| library.follow(&change)));
    app.window.run_steps(4);
}

/// The small window or a notification opens it. The keys are for the new note.
#[test]
fn it_ends_when_another_note_opens() {
    for by_key in [false, true] {
        let mut model = open();
        let view = note_view(READING, &["The Overstory"]);
        model.views.insert(READING.to_owned(), Ok(view));
        let mut app = App::light(model);
        app.press("Info");
        if by_key {
            app.key(Key::Escape);
            focus_on(&mut app, "Info");
            app.key(Key::Enter);
        }
        assert_eq!(app.focused(), "Info: Garden plan");
        app.change(|state| {
            let model = &mut state.model;
            model.act(|library| library.open_note(READING, None));
        });
        app.window.run_steps(4);
        assert_eq!(app.note().as_deref(), Some(READING));
        assert!(app.panel().is_none() && app.facts().is_empty());
        assert!(app.model(|model| model.library.info().is_none()));
        assert_eq!(app.focused(), "Pages");
        let button = app.node(Role::Button, "Info");
        assert_eq!(button.is_expanded(), Some(false));
        // It is for the new note now.
        app.press("Info");
        assert_eq!(app.focused(), "Info: Reading list");
    }
}

#[test]
fn it_stays_with_a_note_that_is_renamed() {
    let next = "NOTE/Note/Work/Beds.note";
    let from_button: fn(&mut App) = |app| app.press("Info");
    let from_menu: fn(&mut App) = |app| app.info_of("Garden plan.note");
    for (model, show) in [(open(), from_button), (home(), from_menu)] {
        let mut app = App::light(model);
        show(&mut app);
        let panel = app.panel().unwrap();
        follow(&mut app, PLAN, Some(next));
        assert_eq!(app.focused(), "Info: Beds");
        assert_eq!(app.panel(), Some(panel));
        assert_eq!(app.facts()[0], MADE);
        assert_eq!(app.facts().last().unwrap(), "Folder: Note / Work");
        app.key(Key::Escape);
        assert!(app.panel().is_none());
    }
}

#[test]
fn a_panel_from_the_menu_whose_row_goes_away() {
    // It is deleted here, so there is nothing to say about it.
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    follow(&mut app, PLAN, None);
    assert!(app.panel().is_none() && app.facts().is_empty());
    assert_eq!(app.focused(), LIST);
    // The server lists it no more. What it said stays until it is closed.
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    let facts = app.facts();
    app.change(|state| {
        let model = &mut state.model;
        model.folder("NOTE/Note/Home", vec![file("NOTE/Note/Home/Seeds.pdf")]);
        model.relist(false);
    });
    assert_eq!(app.names(), ["Seeds.pdf"]);
    assert_eq!(app.facts(), facts);
    app.key(Key::Escape);
    assert_eq!((app.focused().as_str(), app.panel()), (LIST, None));
}

/// There it stands above the pointer. Two of its lines go when nothing is found.
#[test]
fn it_keeps_its_place_at_the_lower_edge() {
    let mut app = App::new(Theme::Light, vec2(WIDE.x, 300.0), slow());
    let last = app.names().pop().unwrap().replace(".note", "");
    app.info_of(&last);
    app.window.run_steps(4);
    let (panel, row) = (app.panel().unwrap(), app.row(&last).rect());
    assert!(panel.bottom() <= row.center().y + 1.0, "{panel} {row}");
    let folder = |app: &App| *app.painted("Folder").last().unwrap();
    let title = |app: &App| {
        let is_it = |node: &egui_kittest::kittest::AccessKitNode<'_>| {
            node.role() == Role::Heading && node.value().as_deref() == Some(last.as_str())
        };
        app.window.get_by(is_it).rect()
    };
    let (above, below) = (title(&app), folder(&app));
    app.change(|state| state.model.release());
    app.window.run_steps(4);
    assert!(!app.facts().iter().any(|fact| fact.starts_with("Size")));
    assert_eq!(title(&app), above);
    assert_eq!(app.panel().unwrap().min, panel.min);
    assert!(folder(&app).top() < below.top());
}

/// A longer name makes it higher. It goes up only as far as it has to.
#[test]
fn a_higher_panel_does_not_jump_above_the_row() {
    let mut app = App::light(home());
    app.info_of("Garden plan.note");
    let room = app.panel().unwrap().bottom() + 12.0;
    let mut app = App::new(Theme::Light, vec2(WIDE.x, room), home());
    app.info_of("Garden plan.note");
    let panel = app.panel().unwrap();
    follow(&mut app, PLAN, Some(&format!("NOTE/Note/Home/{LONG}.note")));
    let higher = app.panel().unwrap();
    assert!(higher.height() > panel.height() + 12.0, "{higher} {panel}");
    assert!(higher.bottom() > panel.bottom() && higher.bottom() <= room);
}

#[test]
fn it_goes_along_with_its_button() {
    let is_below = |app: &App, button: Rect| {
        let panel = app.panel().expect("the panel");
        let beside = (panel.right() - button.right()).abs();
        assert!(beside < 16.0, "{panel} {button}");
        assert!(panel.top() >= button.bottom() && panel.top() < button.bottom() + 24.0);
    };
    let mut app = App::light(open());
    app.press("Info");
    for wide in [1_600.0, 900.0, WIDE.x] {
        app.window.set_size(vec2(wide, WIDE.y));
        app.window.run_steps(6);
        is_below(&app, app.info_button());
    }
    // The same from the menu "More", as long as Info is in it. Then it has a button.
    let mut app = App::new(Theme::Light, metrics::LIBRARY_MIN, open());
    app.press("Show Sidebar");
    app.press("More");
    app.choose_entry("Info");
    app.window.set_size(metrics::LIBRARY_MIN + vec2(20.0, 0.0));
    app.window.run_steps(6);
    let more = app.window.get_by_role_and_label(Role::Button, "More");
    let more = more.rect();
    is_below(&app, more);
    app.window.set_size(WIDE);
    app.window.run_steps(6);
    is_below(&app, app.info_button());
    // By keys the focus goes back to the button that is there now.
    app.key(Key::Escape);
    app.window.set_size(metrics::LIBRARY_MIN);
    app.window.run_steps(6);
    app.press("Show Sidebar");
    focus_on(&mut app, "More");
    app.key(Key::Enter);
    app.key(Key::End);
    app.key(Key::Enter);
    assert_eq!(app.focused(), "Info: Garden plan");
    app.window.set_size(WIDE);
    app.window.run_steps(6);
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Info");
}

/// The tooltip is the only place where all of it can be read.
#[test]
fn a_very_long_name_has_four_lines_and_a_tooltip() {
    let name = "Beds and seeds for the garden ".repeat(9);
    let name = name[..250].trim_end();
    let folder = "A folder with a very long name ".repeat(8);
    let folder = format!("NOTE/Note/{}", folder.trim_end());
    let path = format!("{folder}/{name}.note");
    let mut model = garden();
    model.folder(&folder, vec![file(&path)]);
    model.act(|library| library.show(At::Folder(folder.clone())));
    let mut app = App::light(model);
    let row = app.window.get_by_role(Role::ListBoxOption).rect();
    app.click_at(row.center(), PointerButton::Secondary);
    app.choose_entry("Info");
    let panel = app.panel().unwrap();
    // The window cuts a name that is longer than this.
    let name = app.model(|model| model.library.info().unwrap().title().to_owned());
    assert!(name.starts_with("Beds and seeds") && name.len() > 190);
    let texts = |app: &App, start: &str| {
        let shapes = &app.window.output().shapes;
        let texts = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if panel.contains(text.pos) => Some(text.galley.clone()),
            _ => None,
        });
        let mut texts = texts.filter(|text| text.job.text.starts_with(start));
        texts.next().expect("the text")
    };
    let label = notedown_app_model::paths::folder_label(&path);
    for (text, start) in [
        (name.as_str(), "Beds and seeds"),
        (label.as_str(), "Note / A folder"),
    ] {
        let lines = texts(&app, start);
        assert!(lines.elided && lines.rows.len() == 4, "{start}");
        let ends = |node: &egui_kittest::kittest::AccessKitNode<'_>| {
            node.value().is_some_and(|value| value.ends_with(text))
        };
        let mut places = app.window.query_all_by(ends).map(|node| node.rect());
        let place = places.find(|place| panel.contains_rect(*place)).unwrap();
        drop(places);
        let whole = |app: &App| {
            let shapes = app.window.output().shapes.iter();
            let is_it = |shape: &&egui::epaint::ClippedShape| match &shape.shape {
                egui::Shape::Text(one) => one.galley.job.text == text && !one.galley.elided,
                _ => false,
            };
            shapes.filter(is_it).count()
        };
        let before = whole(&app);
        app.texts_after_a_rest_at(place.center());
        assert_eq!(whole(&app), before + 1, "{start}");
        app.window.event(Event::PointerMoved(Pos2::new(4.0, 4.0)));
        app.window.run_steps(6);
    }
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
