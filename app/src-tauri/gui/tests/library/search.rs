//! The search in the window: its field, the scope, the results in both forms and their pictures.

use egui::Rangef;
use notedown_app_core::library::{LibraryError, LibraryState};
use notedown_app_core::search::{ContentHit, NOT_SEARCHED};
use notedown_app_model::rows::Move;
use notedown_app_model::search::{NamesRead, Scope, WAIT_MS};

use super::*;

const SMALL: Vec2 = metrics::LIBRARY_MIN;
const LINE: &str = "Two raised beds by the fence, and a plan for the sunny side.";

fn hit(title: &str, path: &str, page: usize, line: &str) -> ContentHit {
    ContentHit {
        key: format!("key of {title}"),
        path: path.to_owned(),
        title: title.to_owned(),
        page,
        page_id: format!("P{}", page - 1),
        block_id: "b1".to_owned(),
        context: line.to_owned(),
    }
}

/// The garden with something to find for "plan".
fn planned() -> Model {
    let mut model = garden();
    model.folder(
        "INBOX",
        vec![
            file("INBOX/Plan of the house.pdf"),
            file("INBOX/Planets.epub"),
        ],
    );
    model.hits = vec![
        hit("Garden plan", "NOTE/Note/Home/Garden plan.note", 1, LINE),
        hit(
            "Workshop ideas",
            "NOTE/Note/Work/Workshop ideas.note",
            3,
            "Plan: start with the question, not with the tool. A plan for each of the three groups \
             has to be there on Monday, with a list of what they need.",
        ),
        hit(
            "Reading list",
            "NOTE/Note/Home/Reading list.note",
            12,
            "No plan, only books",
        ),
    ];
    model
}

fn planned_with_note() -> Model {
    let mut model = planned();
    model.click("Garden plan.note");
    model
}

impl App {
    /// Types into the field and waits until the search began and the core answered.
    fn search(&mut self, text: &str) {
        self.type_text(text);
        self.wait();
    }

    fn type_text(&mut self, text: &str) {
        cmd(&mut self.window, Key::F);
        self.window.event(Event::Text(text.to_owned()));
        self.window.run();
    }

    fn wait(&mut self) {
        self.change(|state| state.now_ms += WAIT_MS);
    }

    fn is_searching(&self) -> bool {
        self.model(|model| model.library.search().is_on)
    }

    /// Where the switch of the scope stands.
    fn scope(&self) -> Rect {
        let options = ["This list", "Everywhere"].map(|label| {
            let options = by().role(Role::RadioButton);
            self.window.query(options.label(label))
        });
        let parts = options.into_iter().flatten().map(|part| part.rect());
        parts.reduce(Rect::union).expect("the scope")
    }

    fn choose(&mut self, scope: &str) {
        let option = self.window.get_by_role_and_label(Role::RadioButton, scope);
        option.click();
        self.window.run();
    }

    /// The words with a line below them, in one string for each text.
    fn marked(&self) -> Vec<String> {
        let shapes = &self.window.output().shapes;
        let texts = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(&text.galley.job),
            _ => None,
        });
        let marked = texts.map(|job| {
            let sections = job.sections.iter();
            let sections = sections.filter(|section| section.format.underline.width > 0.0);
            let words = sections
                .map(|section| &job.text[section.byte_range.start.0..section.byte_range.end.0]);
            words.collect::<Vec<_>>().join("|")
        });
        marked.filter(|words| !words.is_empty()).collect()
    }
}

// The field, the scope and the results

#[test]
fn the_results_take_the_place_of_the_list() {
    let mut app = App::light(planned());
    assert!(app.window.query_by_role(Role::RadioGroup).is_none());
    app.search("plan");
    assert_eq!(app.focused(), "Search");
    assert_eq!(
        app.rows(),
        [
            "Plan of the house.pdf, file, Inbox",
            "Planets.epub, file, Inbox",
            "Garden plan.note, note, Note / Home",
            "Garden plan, note, Note / Home, Page 1",
            "Workshop ideas, note, Note / Work, Page 3",
            "Reading list, note, Note / Home, Page 12",
        ]
    );
    for text in ["Names", "In the Text"] {
        app.window.get_by_role_and_label(Role::Heading, text);
    }
    // The heads would sort, and the button is for the list.
    for head in ["Folder", "Changed", "Mark All as Seen"] {
        assert!(!app.has(head), "{head}");
    }
    app.window
        .get_by_role_and_label(Role::ListBox, "Search results");
    app.key(Key::Escape);
    assert_eq!((app.focused().as_str(), app.rows().len()), ("Search", 3));
    assert!(app.has("Changed") && !app.has("In the Text"));
}

#[test]
fn the_scope_is_there_while_a_search_is_on() {
    let mut app = App::light(planned());
    app.change(|state| state.model.show("NOTE/Note/Home"));
    app.search("plan");
    app.window
        .get_by_role_and_label(Role::RadioGroup, "Search in");
    let group = app.scope();
    // The title says where the results are from.
    assert!(app.has("Search Results"));
    let below_the_bar = Rangef::new(metrics::TOP_BAR, metrics::TOP_BAR + metrics::SCOPE_BAR);
    assert!(below_the_bar.contains(group.center().y));
    app.choose("This folder");
    assert_eq!(app.model(|model| model.library.search().scope), Scope::Here);
    assert!(!app.has("Search Results") && app.has("Home"));
    app.wait();
    assert_eq!(app.rows()[0], "Garden plan.note, note, Note / Home");

    // In the bin there is no folder to search in, and the button says so.
    app.change(|state| state.model.act(|library| library.show(At::Bin)));
    app.search("plan");
    let option = app.node(Role::RadioButton, "This folder");
    let why = "Pick a folder or a list of notes to search in it.";
    assert!(option.is_disabled());
    assert_eq!(option.description(), Some(why));
    let at = app
        .window
        .get_by_role_and_label(Role::RadioButton, "This folder");
    let at = at.rect().center();
    app.click_at(at, PointerButton::Primary);
    assert_eq!(
        app.model(|model| model.library.search().scope),
        Scope::Everywhere
    );
    assert!(app.texts_after_a_rest_at(at).contains(&why.to_owned()));
}

#[test]
fn it_says_that_it_searches_until_all_answers_are_there() {
    for model in [planned as fn() -> Model, planned_with_note] {
        let mut app = App::light(model());
        app.state.borrow_mut().model.holding = true;
        app.type_text("plan");
        assert!(app.has("Searching..."));
        app.wait();
        assert!(app.has("Searching...") && !app.has("No names match."));
        app.change(|state| state.model.release());
        assert!(!app.has("Searching..."));
    }
}

/// Right of the buttons of macOS there is no room for the title and for this.
#[test]
fn the_title_stays_whole_while_it_searches() {
    let mut app = App::new(Theme::Light, vec2(1000.0, 620.0), planned_with_note());
    app.state.borrow_mut().model.holding = true;
    app.search("plan");
    let title = app.painted("Search Results")[0];
    let busy = app.painted("Searching...")[0];
    assert!(busy.top() > metrics::TOP_BAR && busy.left() > app.scope().right());
    app.change(|state| state.model.release());
    assert_eq!(app.painted("Search Results")[0], title);
}

#[test]
fn a_click_opens_a_note_beside_the_results() {
    let mut app = App::light(planned());
    app.search("plan");
    let results = app.rows();
    app.click("Workshop ideas");
    assert_eq!(
        app.note().as_deref(),
        Some("NOTE/Note/Work/Workshop ideas.note")
    );
    assert_eq!(app.model(|model| model.library.rows().form()), Form::Cards);
    assert_eq!(app.rows(), results);
    // The results are in the list and the field above the note keeps its text.
    assert_eq!(super::search(&app).as_deref(), Some("plan"));
    assert!(
        app.rect("Workshop ideas").right()
            < app.window.get_by_role(Role::SearchInput).rect().left()
    );
    assert!(
        app.window
            .query_by_role_and_label(Role::Button, "Sort")
            .is_none()
    );
    let names = ["Workshop ideas, note, Note / Work, Page 3"];
    assert_eq!(app.focus().1.as_deref(), names.first().copied());
    // It is spoken with the line that was found.
    let row = app
        .row("Workshop ideas")
        .accesskit_node()
        .data()
        .description()
        .unwrap()
        .to_owned();
    assert!(row.starts_with("Plan: start with"), "{row}");
}

#[test]
fn a_double_click_on_a_file_shows_it_in_its_folder() {
    let mut app = App::quick(planned());
    app.search("plan");
    app.click("Planets.epub");
    assert!(app.is_searching() && app.note().is_none());
    assert_eq!(app.at(), At::New);
    let at = app.rect("Planets.epub").center();
    app.double_click_at(at);
    assert!(!app.is_searching());
    assert_eq!(app.at(), At::Folder("INBOX".to_owned()));
    assert_eq!(app.picked().as_deref(), Some("Planets.epub"));
}

#[test]
fn the_list_comes_back_where_it_was() {
    let mut app = App::light(many(400));
    app.click("Note 5");
    app.press("Close");
    app.scroll(-3_000.0);
    let before = app.rows();
    assert!(!starts(before.first().cloned(), "Note 0"));
    app.search("Note 1");
    app.choose("This list");
    assert!(
        starts(app.rows().first().cloned(), "Note 1.note"),
        "{:?}",
        app.rows()
    );
    app.key(Key::Escape);
    assert!(
        app.rows()
            .iter()
            .any(|row| starts(Some(row.clone()), "Note 5"))
    );
    let after: Vec<_> = app
        .rows()
        .into_iter()
        .filter(|row| before.contains(row))
        .collect();
    assert_eq!(after.len(), before.len());
}

/// First the text of the field, then the note, then the search.
#[test]
fn escape_ends_the_note_and_then_the_search() {
    let mut app = App::light(planned());
    app.search("plan");
    app.click("Workshop ideas");
    app.key(Key::Enter);
    assert_eq!(app.focused(), "Pages");
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Search results");
    app.key(Key::Escape);
    assert_eq!((app.note(), app.is_searching()), (None, true));
    app.key(Key::Escape);
    assert!(!app.is_searching());
    assert_eq!(super::search(&app).as_deref(), Some(""));
    assert_eq!(app.focused(), "New notes");
}

#[test]
fn tab_goes_from_the_field_over_the_scope_and_the_results_to_the_note() {
    for note in [false, true] {
        let mut app = App::light(if note { planned_with_note() } else { planned() });
        app.search("plan");
        let mut seen = vec![app.focused()];
        for _ in 0..if note { 9 } else { 2 } {
            app.key(Key::Tab);
            seen.push(app.focused());
        }
        let order = [
            "Search",
            "Everywhere",
            "Search results",
            "Note",
            "Home",
            "Zoom In",
            "More",
            "Info",
            "Close",
            "Pages",
        ];
        assert_eq!(seen, order[..seen.len()]);
        assert!(name_clashes(&app.window.ctx).is_empty());
    }
}

#[test]
fn the_keys_go_through_the_results() {
    let mut app = App::light(planned());
    app.search("plan");
    app.key(Key::Tab);
    app.key(Key::Tab);
    for _ in 0..4 {
        app.key(Key::ArrowDown);
    }
    let (list, row) = app.focus();
    assert_eq!(list, "Search results");
    assert!(starts(row, "Garden plan"));
    app.key(Key::Enter);
    assert_eq!(
        app.note().as_deref(),
        Some("NOTE/Note/Home/Garden plan.note")
    );
    let block = app.model(|model| model.library.place().note().unwrap().block.clone());
    assert_eq!(block.unwrap().block, "b1");
}

/// A window too narrow for the list shows it while a search is on.
#[test]
fn the_results_are_there_beside_a_note_in_the_smallest_window() {
    let mut app = App::new(Theme::Light, SMALL, planned_with_note());
    assert_eq!(parts(&app), (false, false, true));
    app.search("plan");
    assert_eq!(parts(&app), (false, true, true));
    assert_eq!(app.focused(), "Search");
    let group = app.scope();
    let list = app.list().unwrap().rect();
    assert!(
        group.left() >= list.left() && group.right() <= list.right(),
        "{group} {list}"
    );
    app.key(Key::Escape);
    assert_eq!(parts(&app), (false, false, true));
    assert_eq!(app.focused(), "Search");
}

#[test]
fn the_found_words_have_a_line_below_them() {
    let mut app = App::light(planned());
    app.search("plan");
    // The found part of the names, too.
    let found = ["Plan", "Plan", "plan", "plan", "Plan|plan", "plan"];
    assert_eq!(app.marked(), found);
    app.click("Workshop ideas");
    assert_eq!(app.marked(), found);
}

/// A long line begins before its first found word, and VoiceOver gets all of it.
#[test]
fn a_word_at_the_end_of_a_long_line_is_in_view() {
    let long = format!(
        "{}and then a plan",
        "All that we want in the garden. ".repeat(6)
    );
    for beside_a_note in [false, true] {
        let mut model = planned();
        model.hits.truncate(1);
        model.hits[0].context.clone_from(&long);
        if beside_a_note {
            model.click("Garden plan.note");
        }
        let mut app = App::light(model);
        app.search("plan");
        assert!(app.has("\u{2026}and then a plan"));
        let row = app.row("Garden plan, note").accesskit_node();
        assert_eq!(row.data().description(), Some(long.as_str()));
    }
}

#[test]
fn an_error_stands_in_its_part_and_has_a_way_out() {
    for beside_a_note in [false, true] {
        error_in(if beside_a_note {
            planned_with_note()
        } else {
            planned()
        });
    }
}

/// With so many names the error is far below. The keys bring it into view, and then Tab goes to it.
#[test]
fn the_keyboard_comes_to_an_error_below_many_names() {
    for beside_a_note in [false, true] {
        let mut model = if beside_a_note {
            planned_with_note()
        } else {
            planned()
        };
        let names = (0..60).map(|n| file(&format!("INBOX/Plan {n}.pdf")));
        model.folder("INBOX", names.collect());
        let mut app = App::light(model);
        fails(&mut app);
        assert!(!app.has("Try Again"));
        while app.focused() != "Search results" {
            app.key(Key::Tab);
        }
        app.key(Key::End);
        app.key(Key::Tab);
        assert_eq!(app.focused(), "Try Again");
    }
}

fn error_in(model: Model) {
    let mut app = App::light(model);
    fails(&mut app);
    assert!(app.has("Planets.epub") && !app.has("No text matches."));
    let top = |text: &str| app.painted(text)[0].top();
    let button = app.window.get_by_role_and_label(Role::Button, "Try Again");
    let button = button.rect();
    let error = app.painted(NOT_SEARCHED)[0];
    assert!(top("In the Text") > top("Garden plan.note"));
    assert!(error.top() > top("In the Text") && error.right() < button.left());
    assert!(
        button.y_range().contains(error.center().y),
        "{button} {error}"
    );
    let list = app.list().unwrap().rect();
    assert!(list.contains_rect(error) && list.contains_rect(button));
    // VoiceOver reads it out by itself.
    let is_read =
        |node: &egui::accesskit::Node| node.live().is_some() && node.value() == Some(NOT_SEARCHED);
    assert!(app.nodes().any(|(_, node)| is_read(node)));
    app.state.borrow_mut().model.holding = false;
    app.press("Try Again");
    app.wait();
    assert!(!app.has(NOT_SEARCHED) && app.has("No plan, only books"));
}

fn fails(app: &mut App) {
    app.state.borrow_mut().model.holding = true;
    app.search("plan");
    app.change(|state| {
        let model = &mut state.model;
        for command in std::mem::take(&mut model.held) {
            match command {
                Command::FindText(ask) => {
                    model.act(|library| library.found_text(ask, Err("x".to_owned())));
                }
                other => {
                    let next = model.answer(other);
                    model.run(next);
                }
            }
        }
    });
}

#[test]
fn another_account_takes_the_search_with_it_in_the_next_frame() {
    let mut app = App::light(planned());
    app.search("plan");
    app.state.borrow_mut().model.holding = true;
    app.search("plans");
    let held = std::mem::take(&mut app.state.borrow_mut().model.held);
    app.leave_account();
    app.window.step();
    let is_empty = |app: &App| {
        assert_eq!(super::search(app).as_deref(), Some(""));
        assert!(app.rows().is_empty() && !app.is_searching());
        assert!(!app.has("Searching...") && !app.has("Names"));
    };
    is_empty(&app);
    // The late answers.
    app.change(|state| {
        for command in held {
            match command {
                Command::FindNames(ask) => {
                    let answer: Result<NamesRead, _> = Err(LibraryError::Changed);
                    state.model.act(|library| library.found_names(ask, answer));
                }
                Command::FindText(ask) => {
                    state
                        .model
                        .act(|library| library.found_text(ask, Err("old".to_owned())));
                }
                _ => {}
            }
        }
    });
    is_empty(&app);
}

#[test]
fn it_waits_with_one_frame_and_rests_after_it() {
    let mut app = App::light(planned());
    app.change(|state| state.model.show("INBOX"));
    let delay =
        |app: &App| app.window.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
    app.window.run();
    app.type_text("plan");
    // The cursor of the field blinks, so the list takes the focus.
    app.list().unwrap().focus();
    app.window.run();
    assert_eq!(delay(&app).as_millis(), u128::from(WAIT_MS));
    app.wait();
    app.window.run();
    assert_eq!(delay(&app), std::time::Duration::MAX);
    // Hidden before the wait is over.
    app.type_text("plans");
    app.list().unwrap().focus();
    app.change(|state| state.model.act(|library| library.visible(false, NOW)));
    app.window.run();
    assert_eq!(delay(&app), std::time::Duration::MAX);
}

// The pictures

fn nothing_found() -> Model {
    let mut model = garden();
    model.hits.clear();
    model
}

/// More names than the server gives.
fn too_many() -> Model {
    let mut model = planned();
    let names = (1..=200).map(|n| file(&format!("INBOX/Plan {n}.pdf")));
    model.folder("INBOX", names.collect());
    model.more_names = true;
    model
}

/// As much as the core gives, for the measurement.
pub(super) fn large(beside_a_note: bool) -> Model {
    let mut model = too_many();
    if beside_a_note {
        model.act(|library| library.open_note("NOTE/Note/Home/Garden plan.note", None));
    }
    let hits = (0..1_000).map(|n| {
        let path = format!("NOTE/Note/Home/Note {n}.note");
        hit(
            &format!("Note {n}"),
            &path,
            n,
            &format!("{n} {LINE} {LINE}"),
        )
    });
    model.hits = hits.collect();
    model.act(|library| library.search_for("plan"));
    model.act(|library| library.tick(NOW));
    model.act(|library| library.tick(NOW + WAIT_MS));
    assert_eq!(model.library.rows().len(), 1_201);
    model
}

/// The names of all scripts as results.
fn scripts_found() -> Model {
    let mut model = scripts();
    let line = |title: &str| match title {
        "רשימת קניות לשבת" => "חלב, לחם, plan לשבת (2026)".to_owned(),
        "قائمة التسوق" => "خبز وحليب plan ٢٠٢٦".to_owned(),
        title => format!("A plan for {title}"),
    };
    let notes = model.notes.iter();
    let hits = notes.map(|note| hit(&note.title, &note.path, 2, &line(&note.title)));
    model.hits = hits.collect();
    let named = ["תוכנית plan לשבת.pdf", "خطة plan ٢٠٢٦.pdf", "plan 会議.pdf"];
    let named = named.map(|name| file(&format!("INBOX/{name}")));
    model.folder("INBOX", named.to_vec());
    model
}

#[test]
fn picture_of_the_results() {
    let mut results = SnapshotResults::new();
    for (size, ending) in SIZES {
        let name = format!("library-search{ending}");
        picture(&mut results, &name, size, planned, |app| {
            app.search("plan");
            app.key(Key::Tab);
            app.key(Key::Tab);
            for _ in 0..4 {
                app.key(Key::ArrowDown);
            }
        });
        let name = format!("library-search-note{ending}");
        picture(&mut results, &name, size, planned, |app| {
            app.search("plan");
            app.click("Garden plan");
        });
    }
    let size = vec2(1000.0, 620.0);
    picture(
        &mut results,
        "library-search-note-list",
        size,
        planned,
        |app| {
            app.search("plan");
            app.click("Plan of the house.pdf");
            app.click("Workshop ideas");
            app.type_text("plans");
        },
    );
}

#[test]
fn picture_of_a_search_with_little_to_show() {
    let mut results = SnapshotResults::new();
    picture(&mut results, "library-search-busy", WIDE, planned, |app| {
        app.state.borrow_mut().model.holding = true;
        app.search("plan");
    });
    picture(
        &mut results,
        "library-search-nothing",
        WIDE,
        nothing_found,
        |app| {
            app.search("xyz");
        },
    );
    picture(
        &mut results,
        "library-search-short",
        SMALL,
        planned,
        |app| {
            app.change(|state| state.model.show("NOTE/Note/Home"));
            app.search("p");
            app.choose("This folder");
            app.wait();
        },
    );
    picture(&mut results, "library-search-error", WIDE, planned, fails);
    let name = "library-search-error-note";
    picture(&mut results, name, WIDE, planned_with_note, |app| {
        app.state.borrow_mut().model.holding = true;
        app.search("plan");
        app.change(|state| {
            let model = &mut state.model;
            for command in std::mem::take(&mut model.held) {
                match command {
                    Command::FindNames(ask) => {
                        let why = LibraryError::NotReady(LibraryState::Unreachable);
                        model.act(|library| library.found_names(ask, Err(why)));
                    }
                    Command::FindText(ask) => {
                        model.act(|library| library.found_text(ask, Err("x".to_owned())));
                    }
                    _ => {}
                }
            }
        });
    });
}

/// Lines whose found word is far from their start, in both directions.
fn far() -> Model {
    let mut model = planned();
    let garden = "All that we want in the garden this year, and more. ".repeat(3);
    model.hits[0].context = format!("{garden}Then we need a good plan for the water.");
    model.hits[1].context = format!(
        "{}plan לשבוע הבא",
        "קניות לשבת וגם חלב ולחם וביצים ועוד דברים. ".repeat(4)
    );
    model
}

#[test]
fn picture_of_words_at_the_end_of_a_line() {
    let mut results = SnapshotResults::new();
    let search = |app: &mut App| {
        notedown_gui::fonts::ensure(&app.window.ctx, "ש");
        app.search("plan");
    };
    picture(&mut results, "library-search-far", SMALL, far, search);
    picture(&mut results, "library-search-far-note", WIDE, far, |app| {
        search(app);
        app.click("Reading list");
    });
}

#[test]
fn picture_of_more_names_than_there_is_room_for() {
    let mut results = SnapshotResults::new();
    picture(&mut results, "library-search-many", WIDE, too_many, |app| {
        app.search("plan");
        app.change(|state| {
            state.model.act(|library| library.key(Move::End, NOW));
            for _ in 0..2 {
                state.model.act(|library| library.key(Move::Up, NOW));
            }
        });
    });
}

#[test]
fn picture_of_results_in_all_scripts() {
    let mut results = SnapshotResults::new();
    let fonts = |app: &mut App| {
        for script in ["読", "ש", "ق", "🌱"] {
            notedown_gui::fonts::ensure(&app.window.ctx, script);
        }
    };
    picture(
        &mut results,
        "library-search-names",
        SMALL,
        scripts_found,
        |app| {
            fonts(app);
            app.search("plan");
        },
    );
    picture(
        &mut results,
        "library-search-names-note",
        WIDE,
        scripts_found,
        |app| {
            fonts(app);
            app.search("plan");
            app.click("Müller und Söhne");
        },
    );
}
