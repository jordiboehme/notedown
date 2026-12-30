//! What the line of the jobs asks: one question at a time, who may answer it and what has the focus.

use egui::Color32;
use egui::accesskit::Role;
use notedown_app_core::library::{Job, JobState};

use super::files::*;
use super::*;
use crate::facts::office::{change, clash, failed, upload};

/// As long as the buttons of something new take no press.
const REST: u64 = 400;

const FOR_ALL: &str = "Do this for all files of this drop";

/// Three files of a drop that are there already.
fn three() -> App {
    let mut app = App::quick(in_document());
    for id in 1..4 {
        app.hear(clash(upload(id, JobState::Asking), true));
    }
    app
}

impl App {
    /// Two clicks at once, as a double click.
    fn twice(&mut self, at: Pos2) {
        self.double_click_at(at);
    }

    fn tick(&mut self) {
        let tick = self.window.get_by_role_and_label(Role::CheckBox, FOR_ALL);
        let at = tick.rect().center();
        self.click_at(at, PointerButton::Primary);
        self.window.run_steps(20);
    }

    fn count(&self, button: &str) -> usize {
        self.window
            .query_all_by_role_and_label(Role::Button, button)
            .count()
    }

    /// The key goes down, or macOS tells it again because it still is.
    fn down(&mut self, key: Key) {
        self.window.event(Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
        self.window.run();
    }
}

#[test]
fn the_closed_line_shows_a_question_and_answers_nothing() {
    let mut app = three();
    app.after(REST);
    app.tick();
    app.press("Show Less");
    assert!(app.has("file 1.pdf"));
    for button in ["Replace", "Keep both", "Skip", "Cancel"] {
        assert_eq!(app.count(button), 0, "{button}");
    }
    app.press("Show");
    assert!(app.has_node(Role::Heading, "Jobs"));
    // The tick went with the list, so this is for one file.
    app.after(REST);
    app.press("Replace");
    assert_eq!(app.files(), ["replace 1"]);
}

#[test]
fn one_question_shows_at_a_time() {
    let mut app = three();
    assert_eq!(app.count("Keep both"), 1);
    assert!(app.has("Question 1 of 3"));
    app.after(REST);
    app.press_of("Skip", "file 1.pdf");
    assert_eq!(app.count("Keep both"), 1);
    assert!(app.has("Question 1 of 2"));
    app.after(REST);
    app.press_of("Keep both", "file 2.pdf");
    app.after(REST);
    // The last one says no number.
    assert!(!app.has("Question 1 of 1"));
    app.press_of("Replace", "file 3.pdf");
    assert_eq!(app.files(), ["skip 1", "keep both 2", "replace 3"]);
    assert!(!app.has_node(Role::Heading, "Jobs"));
}

#[test]
fn a_double_click_answers_one_question() {
    let mut app = three();
    app.after(REST);
    let at = app.button_of("Skip", "file 1.pdf").center();
    app.twice(at);
    assert_eq!(app.files(), ["skip 1"]);
    // Nothing looks different when the rest is over, so nobody has to draw it.
    assert_eq!(app.rests(), app_rest(&app));
    app.after(REST - 1);
    app.click_at(at, PointerButton::Primary);
    assert!(app.files().is_empty());
    app.after(1);
    app.window.run_steps(20);
    app.click_at(at, PointerButton::Primary);
    assert_eq!(app.files(), ["skip 2"]);
}

#[test]
fn the_ring_of_the_focus_shows_at_once() {
    let app = asked_app(Theme::Light, WIDE);
    assert_eq!((app.focused().as_str(), rings(&app)), ("Cancel", 1));
}

/// The first question of a drop can bring a second one, with a button at the same place.
#[test]
fn a_double_click_answers_one_question_of_a_drop() {
    let mut app = asked_app(Theme::Light, WIDE);
    let at = app.button_of("Upload", "Upload 1,200 files to Document?");
    app.click_at(at.center(), PointerButton::Primary);
    assert!(app.files().is_empty(), "it came just now");
    app.after(REST);
    app.window.run_steps(4);
    app.click_at(at.center(), PointerButton::Primary);
    assert_eq!(app.files().len(), 1);
}

#[test]
fn a_press_that_began_too_early_does_not_count() {
    let mut app = three();
    app.after(REST - 10);
    let at = app.button_of("Skip", "file 1.pdf").center();
    app.pointer(at, Some(true));
    app.after(20);
    app.pointer(at, Some(false));
    assert!(app.files().is_empty());
}

#[test]
fn the_answers_need_no_scrolling_in_a_small_window() {
    let size = metrics::LIBRARY_MIN;
    let window = Rect::from_min_size(Pos2::ZERO, size);
    let mut app = App::new(Theme::Light, size, in_document());
    for id in 1..=20 {
        app.hear(clash(upload(id, JobState::Asking), true));
    }
    let place = |app: &App, name: &str| app.button_of(name, "file 1.pdf");
    let replace = place(&app, "Replace");
    for name in ["Replace", "Keep both", "Skip", "Cancel"] {
        assert!(window.contains_rect(place(&app, name)), "{name}");
    }
    // The other jobs scroll below them.
    let next = app.painted("file 2.pdf")[0];
    assert!(next.top() > replace.bottom());
    app.after(REST);
    app.press_of("Skip", "file 1.pdf");
    assert_eq!(app.files(), ["skip 1"]);
}

#[test]
fn a_button_of_the_line_belongs_to_its_job() {
    let mut app = App::quick(in_document());
    app.hear(running(1, "One.pdf", 40));
    app.hear(running(2, "Two.pdf", 40));
    app.after(REST);
    let at = app.button_of("Cancel", "One.pdf").center();
    for _ in 0..40 {
        if app.focused() == "Cancel" {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focused(), "Cancel");
    app.hear(Job {
        label: "One.pdf".to_owned(),
        ..upload(1, JobState::Done)
    });
    assert!(app.has("Two.pdf"));
    assert_ne!(app.focused(), "Cancel");
    let next = app.button_of("Cancel", "Two.pdf").center();
    app.key(Key::Enter);
    for at in [at, next] {
        app.click_at(at, PointerButton::Primary);
        assert!(app.files().is_empty());
    }
    app.after(REST);
    app.window.run_steps(20);
    let at = app.button_of("Cancel", "Two.pdf").center();
    app.click_at(at, PointerButton::Primary);
    assert_eq!(app.files(), ["cancel 2"]);
}

/// The row of the first job goes, and the one of the second comes to its place.
#[test]
fn a_double_click_in_the_open_list_is_for_one_job() {
    let mut app = App::quick(in_document());
    for id in 1..4 {
        app.hear(failed(change(id, JobState::Failed), "No."));
    }
    app.press("Show All");
    let at = app.button_of("Clear", "file 1.pdf").center();
    app.after(REST);
    app.twice(at);
    assert!(!app.has("file 1.pdf"));
    assert!(app.has("file 2.pdf") && app.has("file 3.pdf"));
}

#[test]
fn return_gives_the_answer_that_is_marked() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.down(Key::Enter);
    app.hear(clash(upload(2, JobState::Asking), true));
    assert_eq!(app.focused(), "Keep both");
    // It is the one with the black ground.
    let ink = |app: &App| {
        let ground = notedown_gui::theme::palette_for(Theme::Light).ink;
        let button = app.button_of("Keep both", "file 2.pdf");
        let shapes = app.window.output().shapes.iter();
        let is_it = |shape: &egui::Shape| matches!(shape, egui::Shape::Rect(rect) if rect.rect == button && rect.fill == ground);
        shapes.filter(|shape| is_it(&shape.shape)).count()
    };
    assert_eq!(ink(&app), 1);
    // A key that is down since before is no answer, however long it is.
    app.after(REST);
    app.down(Key::Enter);
    assert!(app.files().is_empty());
    app.window.key_up(Key::Enter);
    app.window.run();
    app.key(Key::Enter);
    assert_eq!(app.files(), ["keep both 2"]);
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn the_keys_answer_one_question_after_the_other() {
    let mut app = three();
    app.click("City map.pdf");
    app.after(REST);
    app.press("Show Less");
    app.press("Show");
    for id in 1..4 {
        assert_eq!(app.focused(), "Keep both");
        app.after(REST - 1);
        app.key(Key::Enter);
        assert!(app.files().is_empty(), "nobody can have read it yet");
        app.after(1);
        app.down(Key::Enter);
        assert_eq!(app.files(), [format!("keep both {id}")]);
        app.after(REST);
        app.down(Key::Enter);
        assert!(app.files().is_empty());
        app.window.key_up(Key::Enter);
        app.window.run();
        app.state.borrow_mut().now_ms -= REST;
    }
    assert_eq!(app.focused(), "Files and folders");
}

/// Another job runs, so the line stays between the two questions.
#[test]
fn the_second_question_of_a_drop_leaves_who_types_alone() {
    let mut app = App::light(in_document());
    app.hear(running(1, "Star chart.pdf", 40));
    let at = app.rect("City map.pdf").center();
    app.hover(at);
    app.drop(&["/tmp/a"]);
    app.asks(packages());
    assert_eq!(app.focused(), "Cancel");
    app.after(REST);
    app.press("Upload them too");
    app.files();
    app.click("Knots.epub");
    app.key(Key::F2);
    app.writes("Ti");
    app.asks(many_files());
    app.writes("es");
    assert_eq!(app.focused(), "New name");
    assert_eq!(app.typed().as_deref(), Some("Ties.epub"));
    assert!(app.files().is_empty());
    // Tab reaches it later.
    app.key(Key::Escape);
    for _ in 0..40 {
        app.key(Key::Tab);
        if app.focused() == "Upload" {
            return;
        }
    }
    panic!("the question is no stop for Tab");
}

#[test]
fn a_question_takes_no_focus_from_a_search() {
    let mut app = App::light(in_document());
    app.keys(Modifiers::COMMAND, Key::F);
    app.hear(clash(upload(1, JobState::Asking), true));
    app.writes("map");
    assert_eq!(
        app.model(|model| model.library.search().text.to_owned()),
        "map"
    );
}

#[test]
fn a_question_waits_for_a_menu_and_a_drag() {
    let mut app = App::light(in_document());
    app.right_click("City map.pdf");
    app.hear(clash(upload(1, JobState::Asking), true));
    assert!(!app.menu().is_empty());
    assert_ne!(app.focused(), "Keep both");
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Files and folders");
    let mut app = App::light(in_document());
    let from = app.rect("City map.pdf").center();
    let to = app.rect("Recipes").center();
    app.drag(from, to);
    app.hear(clash(upload(1, JobState::Asking), true));
    assert_ne!(app.focused(), "Keep both");
    // Escape is for the drag, also with a question.
    app.key(Key::Escape);
    app.pointer(to, Some(false));
    assert!(app.files().is_empty());
    assert_eq!(app.count("Keep both"), 1);
}

/// Escape gives no answer about a file. The question waits, and the focus is where it was.
#[test]
fn escape_leaves_the_question_of_a_file() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.hear(clash(upload(1, JobState::Asking), true));
    app.after(REST);
    app.key(Key::Escape);
    assert!(app.files().is_empty());
    assert_eq!(app.count("Keep both"), 1);
    assert_eq!(app.focused(), "Files and folders");
}

// The mouse takes the focus from the answer that is marked, and gives it back.

#[test]
fn return_answers_after_a_tick_with_the_mouse() {
    let mut app = three();
    app.after(REST);
    app.tick();
    assert_eq!(app.focused(), "Keep both");
    app.key(Key::Enter);
    let all = ["keep both 1", "keep both 2", "keep both 3"];
    assert_eq!(app.files(), all);
    app.window.run_steps(4);
    assert_eq!(app.focused(), "Files and folders");
    app.key(Key::ArrowDown);
    assert_eq!(app.picked().as_deref(), Some("Manuals"));
}

#[test]
fn return_answers_the_question_that_came_below_a_double_click() {
    let mut app = three();
    app.after(REST);
    let at = app.button_of("Skip", "file 1.pdf").center();
    app.twice(at);
    assert_eq!(app.files(), ["skip 1"]);
    assert_eq!(app.focused(), "Keep both");
    app.after(REST);
    app.key(Key::Enter);
    assert_eq!(app.files(), ["keep both 2"]);
}

#[test]
fn a_click_that_answers_nothing_leaves_the_focus_in_the_question() {
    // A press that comes too early.
    let mut app = three();
    let skip = app.button_of("Skip", "file 1.pdf").center();
    app.click_at(skip, PointerButton::Primary);
    assert_eq!(app.focused(), "Keep both");
    // The words.
    let words = app.painted("file 1.pdf")[0].center();
    app.click_at(words, PointerButton::Primary);
    assert_eq!(app.focused(), "Keep both");
    // While the button is down, its job ends.
    app.after(REST);
    app.pointer(skip, Some(true));
    app.hear(upload(1, JobState::Done));
    app.pointer(skip, Some(false));
    app.window.run_steps(4);
    assert!(app.files().is_empty());
    assert_eq!(app.focused(), "Keep both");
    app.after(REST);
    app.key(Key::Enter);
    assert_eq!(app.files(), ["keep both 2"]);
}

/// The press took the focus, and then there is no question any more.
#[test]
fn the_list_has_the_focus_after_the_last_answer() {
    // The click has all the frames that the window asks for, and no other ones.
    let goes_on = |app: &mut App| {
        assert_eq!(app.focused(), "Files and folders");
        app.key(Key::ArrowDown);
        assert_eq!(app.picked().as_deref(), Some("Manuals"));
    };
    // It came while somebody searched, so it never had the focus.
    let quiet = || {
        let mut app = App::quick(in_document());
        app.keys(Modifiers::COMMAND, Key::F);
        app.hear(clash(upload(1, JobState::Asking), true));
        assert_eq!(app.focused(), "Search");
        app.after(REST);
        app
    };
    let mut app = quiet();
    let skip = app.button_of("Skip", "file 1.pdf").center();
    app.click_at(skip, PointerButton::Primary);
    assert_eq!(app.files(), ["skip 1"]);
    goes_on(&mut app);
    // It ends below the button that is down.
    let mut app = quiet();
    app.pointer(skip, Some(true));
    app.hear(upload(1, JobState::Done));
    app.pointer(skip, Some(false));
    app.window.run();
    assert!(app.files().is_empty());
    goes_on(&mut app);
}

/// The rules are those for a new question.
#[test]
fn the_focus_does_not_come_back_during_something_else() {
    // Files come over the window.
    let mut app = three();
    let words = app.painted("file 1.pdf")[0].center();
    let button = |app: &mut App, pressed| {
        app.window.event(Event::PointerButton {
            pos: words,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        app.window.step();
    };
    app.window.event(Event::PointerMoved(words));
    button(&mut app, true);
    button(&mut app, false);
    let at = app.rect("City map.pdf").center();
    app.hover(at);
    app.window.run_steps(6);
    assert_eq!(app.focused(), "");
    app.window.input_mut().hovered_files.clear();
    app.window.run_steps(4);
    assert_eq!(app.focused(), "Keep both");
    // The button goes down again.
    for pressed in [true, false, true] {
        button(&mut app, pressed);
    }
    app.window.run_steps(6);
    assert_eq!(app.focused(), "");
    button(&mut app, false);
    app.window.run_steps(6);
    assert_eq!(app.focused(), "Keep both");
    // What was clicked after it keeps the focus.
    app.click_at(words, PointerButton::Primary);
    app.click("City map.pdf");
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn a_click_beside_the_name_of_a_restore_goes_back_into_its_field() {
    let mut app = name_asked();
    app.writes("Terrace");
    let words = app.painted("Balcony.note")[0].center();
    app.click_at(words, PointerButton::Primary);
    assert_eq!(app.focused(), "Another name");
    app.after(REST);
    app.key(Key::Enter);
    let asked = app.files();
    assert!(
        asked.iter().any(|line| line.contains("Terrace")),
        "{asked:?}"
    );
}

#[test]
fn a_click_beside_the_answers_does_not_stop_return_before_the_bin_is_emptied() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press("Empty Recycle Bin");
    app.files();
    let cancel = app
        .window
        .get_by_role_and_label(Role::Button, "Cancel")
        .rect();
    let beside = cancel.left_center() - vec2(300.0, 0.0);
    app.click_at(beside, PointerButton::Primary);
    assert_eq!(app.focused(), "Cancel");
    app.key(Key::Enter);
    assert!(app.files().is_empty());
    assert!(app.state.borrow().office.work.bin.question().is_none());
}

/// Each question gets its own focus back.
#[test]
fn a_click_in_one_question_is_not_for_the_other() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.change(|state| state.model.act(|library| library.show(At::Bin)));
    app.bin_has(&trash());
    app.press("Empty Recycle Bin");
    app.files();
    app.after(REST);
    let words = app.painted("Upload 1,200 files to Document?")[0].center();
    // The focus is in the other one at first, and then in this one.
    for _ in 0..2 {
        app.click_at(words, PointerButton::Primary);
    }
    app.key(Key::Escape);
    assert_eq!(app.files(), ["cancel drop 5"]);
    assert!(app.state.borrow().office.work.bin.question().is_some());
}

/// It is not for what lies behind the question.
#[test]
fn an_early_escape_closes_no_note() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    app.press("New, 3");
    app.click("Garden plan");
    app.files();
    is_taken(&mut app);
    assert_eq!(app.focused(), "Another name");
    let note = app.note();
    assert!(note.is_some());
    for _ in 0..2 {
        app.key(Key::Escape);
    }
    assert_eq!(app.note(), note);
    assert!(app.files().is_empty());
}

/// It can be for what was there before, as every other answer.
#[test]
fn escape_rests_as_the_answers_do() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.after(REST - 1);
    app.key(Key::Escape);
    assert!(app.files().is_empty());
    assert!(app.asks_of_drop());
    assert_eq!(app.focused(), "Cancel");
    app.after(1);
    app.key(Key::Escape);
    assert_eq!(app.files(), ["cancel drop 5"]);
    // The question about a file gives the focus away.
    let mut app = three();
    app.after(REST - 1);
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Keep both");
    app.after(1);
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Files and folders");
}

/// A restore that asks while the bin is not shown.
fn name_asked() -> App {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    app.press("New, 3");
    app.files();
    is_taken(&mut app);
    assert_eq!(app.focused(), "Another name");
    app
}

#[test]
fn the_name_of_a_restore_rests_as_the_answers_do() {
    let answers: [&dyn Fn(&mut App); 4] = [
        &|app| app.key(Key::Enter),
        &|app| app.key(Key::Escape),
        &|app| app.press("Restore"),
        &|app| app.press("Cancel"),
    ];
    for (at, answer) in answers.into_iter().enumerate() {
        let mut app = name_asked();
        app.writes("Terrace");
        app.after(REST - 1);
        answer(&mut app);
        assert_eq!(app.files(), [""; 0], "{at}");
        assert!(app.window.query_by_label("Another name").is_some(), "{at}");
        app.after(1);
        answer(&mut app);
        assert!(!app.files().is_empty(), "{at}");
    }
}

// What a new question leaves alone.

#[test]
fn a_question_waits_for_files_a_column_and_a_sort_menu() {
    let mut app = App::light(in_document());
    let at = app.rect("City map.pdf").center();
    app.click("City map.pdf");
    app.hover(at);
    app.state
        .borrow_mut()
        .office
        .hear(clash(upload(1, JobState::Asking), true));
    app.window.run_steps(4);
    assert_eq!(app.count("Keep both"), 1);
    assert_eq!(app.focused(), "Files and folders");

    let mut app = App::light(in_document());
    let line = app
        .window
        .get_by_role_and_label(Role::Splitter, "Width of the sidebar")
        .rect()
        .center();
    app.drag(line, line + vec2(30.0, 0.0));
    app.hear(clash(upload(1, JobState::Asking), true));
    assert_ne!(app.focused(), "Keep both");

    let mut app = App::light(with_note());
    app.press("Sort");
    let before = app.focused();
    app.hear(clash(upload(1, JobState::Asking), true));
    assert_eq!(app.count("Keep both"), 1);
    assert_eq!(app.focused(), before);
}

/// The clock of the Mac can be wrong and then set right.
#[test]
fn an_answer_counts_after_the_clock_was_set_back() {
    let mut app = three();
    app.change(|state| state.now_ms -= 60_000);
    let at = app.button_of("Skip", "file 1.pdf").center();
    app.click_at(at, PointerButton::Primary);
    assert_eq!(app.files(), ["skip 1"]);
}

/// VoiceOver can go to an answer while a menu lies above it.
#[test]
fn escape_closes_a_menu_before_it_is_for_a_question() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.after(REST);
    app.right_click("City map.pdf");
    app.window
        .get_by_role_and_label(Role::Button, "Cancel")
        .focus();
    app.window.run_steps(4);
    assert_eq!(app.focused(), "Cancel");
    assert!(!app.menu().is_empty());
    app.key(Key::Escape);
    assert!(app.menu().is_empty());
    assert!(app.files().is_empty());
    assert!(app.asks_of_drop());
}

/// So many that the list scrolls. Then the row below comes to the place of the one that goes.
#[test]
fn a_double_click_in_a_long_list_is_for_one_job() {
    let mut app = App::quick(in_document());
    for id in 1..20 {
        app.hear(failed(change(id, JobState::Failed), "No."));
    }
    app.press("Show All");
    app.after(REST);
    let at = app.button_of("Clear", "file 1.pdf");
    for _ in 0..2 {
        app.click_at(at.center(), PointerButton::Primary);
    }
    assert!(!app.has("file 1.pdf"));
    assert_eq!(app.button_of("Clear", "file 2.pdf"), at);
    app.after(REST);
    app.window.run_steps(20);
    app.click_at(at.center(), PointerButton::Primary);
    assert!(!app.has("file 2.pdf"));
}

/// Without the question the jobs begin where it was.
#[test]
fn a_double_click_on_the_last_answer_is_not_for_a_job_below() {
    let mut app = App::with_frames_of(0.05, Theme::Light, metrics::LIBRARY_MIN, in_document());
    for id in 11..40 {
        app.hear(failed(change(id, JobState::Failed), "No."));
    }
    // Who opened the list has it open after the answer.
    app.press("Show All");
    app.hear(clash(upload(50, JobState::Asking), true));
    app.after(REST);
    let cancel = app.button_of("Cancel", "file 50.pdf");
    let mut other = App::with_frames_of(0.05, Theme::Light, metrics::LIBRARY_MIN, in_document());
    for id in 11..40 {
        other.hear(failed(change(id, JobState::Failed), "No."));
    }
    other.press("Show All");
    let is_over = |id: &i32| {
        let place = other.button_of("Clear", &format!("file {id}.pdf"));
        place.x_range().intersects(cancel.x_range()) && place.y_range().intersects(cancel.y_range())
    };
    let below = (11..14).find(is_over).expect("a button at its place");
    let place = other.button_of("Clear", &format!("file {below}.pdf"));
    for _ in 0..2 {
        app.click_at(place.intersect(cancel).center(), PointerButton::Primary);
    }
    assert_eq!(app.files(), ["cancel 50"]);
    assert!(app.has(&format!("file {below}.pdf")));
}

// The box for all files.

/// The others of the drop failed, so there is nothing to tick any more.
#[test]
fn a_tick_goes_with_its_box() {
    let mut app = three();
    app.after(REST);
    app.tick();
    for id in [2, 3] {
        app.hear(failed(upload(id, JobState::Failed), "No."));
    }
    assert!(app.window.query_by_role(Role::CheckBox).is_none());
    // It comes back without the tick.
    app.hear(upload(2, JobState::Queued));
    assert!(app.window.query_by_role(Role::CheckBox).is_some());
    app.press("Replace");
    assert_eq!(app.files(), ["replace 1"]);
    app.hear(clash(upload(2, JobState::Asking), true));
    assert!(app.files().is_empty(), "nobody ticked it for this one");
    assert_eq!(app.count("Keep both"), 1);
}

#[test]
fn no_tick_counts_without_its_box() {
    let mut app = three();
    app.after(REST);
    app.tick();
    for id in [2, 3] {
        app.hear(failed(upload(id, JobState::Failed), "No."));
    }
    app.press("Replace");
    assert_eq!(app.files(), ["replace 1"]);
    app.press("Show All");
    app.press_of("Retry", "file 2.pdf");
    app.hear(clash(upload(2, JobState::Asking), true));
    assert_eq!(app.files(), ["retry 2"]);
    assert_eq!(app.count("Keep both"), 1);
}

#[test]
fn escape_elsewhere_is_not_for_the_question_of_a_drop() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.after(REST);
    app.click("City map.pdf");
    assert_eq!(app.focused(), "Files and folders");
    app.key(Key::Escape);
    assert!(app.files().is_empty());
    assert!(app.asks_of_drop());
    // With the focus in it, it says no.
    let mut app = asked_app(Theme::Light, WIDE);
    app.after(REST);
    app.key(Key::Escape);
    assert_eq!(app.files(), ["cancel drop 5"]);
}

/// The bin asks too. Escape is for the question that has the focus.
#[test]
fn escape_answers_the_question_where_the_focus_is() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.after(REST);
    app.change(|state| state.model.act(|library| library.show(At::Bin)));
    app.bin_has(&trash());
    app.press("Empty Recycle Bin");
    app.files();
    app.key(Key::Escape);
    assert!(app.files().is_empty());
    assert!(app.state.borrow().office.work.bin.question().is_none());
    assert!(app.asks_of_drop());
    // The other way round.
    app.press("Empty Recycle Bin");
    app.files();
    let is_in_the_drop = |app: &App| {
        let focus = app.window.ctx.memory(|memory| memory.focused());
        let focus = focus.map(|id| id.accesskit_id());
        let mut nodes = app.nodes();
        let node = nodes.find(|(id, _)| Some(*id) == focus);
        let about = node.and_then(|(_, node)| node.description());
        about.is_some_and(|about| about.starts_with("Upload"))
    };
    for _ in 0..60 {
        if is_in_the_drop(&app) {
            break;
        }
        app.key(Key::Tab);
    }
    assert!(is_in_the_drop(&app));
    app.key(Key::Escape);
    assert_eq!(app.files(), ["cancel drop 5"]);
    assert!(app.state.borrow().office.work.bin.question().is_some());
}

/// Who hears the answers has to know of the box before them.
#[test]
fn the_box_for_all_files_comes_before_the_answers() {
    let mut app = three();
    let nodes = app.nodes();
    let names = nodes.filter_map(|(_, node)| node.label().map(str::to_owned));
    let names: Vec<_> = names.collect();
    let at = |name: &str| names.iter().position(|other| other == name).unwrap();
    assert!(at(FOR_ALL) < at("Replace"));
    let mut seen = Vec::new();
    for _ in 0..60 {
        app.key(Key::Tab);
        seen.push(app.focused());
    }
    let first = seen.iter().position(|name| name == FOR_ALL).unwrap();
    let order = [FOR_ALL, "Replace", "Keep both", "Skip", "Cancel"];
    assert_eq!(&seen[first..first + 5], order);
}

#[test]
fn a_tick_is_for_one_answer() {
    let mut app = three();
    app.after(REST);
    app.tick();
    app.press_of("Skip", "file 1.pdf");
    assert_eq!(app.files(), ["skip 1", "skip 2", "skip 3"]);
    // Another drop, and the same file once more.
    for id in [11, 12] {
        let job = clash(upload(id, JobState::Asking), true);
        app.hear(Job {
            drop_id: Some(6),
            ..job
        });
    }
    app.after(REST);
    app.press_of("Replace", "file 11.pdf");
    assert_eq!(app.files(), ["replace 11"]);
}

/// The question went without an answer, and the next one of the drop is there at once.
#[test]
fn a_tick_goes_with_its_question() {
    let mut app = three();
    app.after(REST);
    app.tick();
    app.hear(upload(1, JobState::Done));
    app.after(REST);
    app.press_of("Skip", "file 2.pdf");
    assert_eq!(app.files(), ["skip 2"]);
}

#[test]
fn nothing_of_a_question_goes_to_the_next_account() {
    let mut app = three();
    app.after(REST);
    app.tick();
    app.leave_account();
    app.change(|state| {
        state.office.relist(true);
    });
    assert_eq!(app.count("Keep both"), 0);
    for id in [21, 22] {
        app.hear(clash(upload(id, JobState::Asking), true));
    }
    app.after(REST);
    app.press_of("Replace", "file 21.pdf");
    assert_eq!(app.files(), ["replace 21"]);
}

/// The row in the bin has the field and the reason.
#[test]
fn a_restore_in_the_bin_is_not_asked_twice() {
    const REASON: &str = "There is already a \u{201c}Balcony.note\u{201d} in Home.";
    let mut app = in_bin(Theme::Light, WIDE);
    let list = |app: &App| {
        let list = app
            .window
            .get_by_role_and_label(Role::ListBox, "Recycle bin");
        list.rect()
    };
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    assert_eq!(app.painted(REASON).len(), 1);
    assert_eq!(app.count("Cancel"), 1);
    // Nothing at the foot, also no empty room.
    assert!(list(&app).bottom() > WIDE.y - 10.0, "{}", list(&app));
    assert!(!app.has_node(Role::Heading, "Jobs"));
    // VoiceOver still says why it asks.
    let said = app.nodes().any(|(_, node)| {
        node.live().is_some()
            && node
                .value()
                .or(node.label())
                .unwrap_or_default()
                .contains(REASON)
    });
    assert!(said);
    app.press("New, 3");
    assert_eq!(app.painted(REASON).len(), 1);
    assert!(app.has_node(Role::Heading, "Jobs"));
    // In no frame there are two of them.
    let bin = app
        .window
        .get_by_role_and_label(Role::Button, "Recycle bin")
        .rect()
        .center();
    app.window.event(Event::PointerMoved(bin));
    for pressed in [true, false] {
        app.window.event(Event::PointerButton {
            pos: bin,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    for _ in 0..6 {
        app.window.step();
        assert_eq!(app.painted(REASON).len(), 1);
    }
    assert!(!app.has_node(Role::Heading, "Jobs"));
}

#[test]
fn a_restore_that_asks_takes_no_focus_from_a_search() {
    for name in ["Recycle bin", "New, 3"] {
        let mut app = in_bin(Theme::Light, WIDE);
        app.press_of("Restore", "Balcony.note");
        app.press(name);
        app.keys(Modifiers::COMMAND, Key::F);
        assert_eq!(app.focused(), "Search");
        is_taken(&mut app);
        assert_eq!(app.focused(), "Search", "{name}");
    }
}

#[test]
fn the_buttons_stand_beside_the_words_when_there_is_room() {
    let middles = |size| {
        let app = asked_app(Theme::Light, size);
        let text = app.painted("Upload 1,200 files to Document?")[0].center().y;
        let button = app.button_of("Cancel", "Upload 1,200 files to Document?");
        (text, button.center().y)
    };
    let (text, button) = middles(WIDE);
    assert!((text - button).abs() < 1.0);
    let place = |size, name: &str| {
        let mut app = App::new(Theme::Light, size, in_document());
        app.hear(Job {
            label: name.to_owned(),
            ..clash(upload(1, JobState::Asking), true)
        });
        (
            app.painted(name)[0].center().y,
            app.button_of("Skip", name).top(),
        )
    };
    let (label, button) = place(WIDE, "Moon map.pdf");
    assert!(button < label + 14.0, "beside");
    let (label, button) = place(metrics::LIBRARY_MIN, LONG);
    assert!(button > label + 20.0, "below");
}

fn packages() -> notedown_app_core::library::UploadAsk {
    notedown_app_core::library::UploadAsk {
        ask: notedown_app_core::library::Ask::Packages,
        text: "Photos.app is a package. Upload what is in it too?".to_owned(),
    }
}

/// The ground of what is under the pointer is another one than that of the row.
#[test]
fn cancel_can_be_read_on_a_picked_row_of_the_bin() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.click("Balcony.note");
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    let place = app
        .window
        .get_by_role_and_label(Role::Button, "Cancel")
        .rect();
    app.window.event(Event::PointerMoved(place.center()));
    app.window.run_steps(4);
    let ground = |app: &App, rect: Rect| -> Vec<Color32> {
        let shapes = app.window.output().shapes.iter();
        let fills = shapes.filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape) if shape.rect.contains_rect(rect) => Some(shape.fill),
            _ => None,
        });
        fills.filter(|fill| *fill != Color32::TRANSPARENT).collect()
    };
    let grounds = ground(&app, place);
    let (button, row) = (grounds[grounds.len() - 1], grounds[grounds.len() - 2]);
    assert_ne!(button, row, "{grounds:?}");
}

/// The right ends of the buttons at the right side, and the one of the search field.
#[test]
fn the_buttons_end_where_the_search_field_ends() {
    let end = |app: &App| {
        let nodes = app.window.query_all_by_role(Role::SearchInput);
        nodes.map(|node| node.rect().right()).next().unwrap()
    };
    for size in [WIDE, metrics::LIBRARY_MIN] {
        let mut app = App::new(Theme::Light, size, in_document());
        app.hear(running(1, "Star chart.pdf", 40));
        let edge = end(&app);
        assert_eq!(app.button_of("Cancel", "Star chart.pdf").right(), edge);
        app.hear(clash(upload(2, JobState::Asking), true));
        assert_eq!(app.button_of("Cancel", "file 2.pdf").right(), edge);
        assert_eq!(app.button_of("Cancel", "Star chart.pdf").right(), edge);
        app.press("Show Less");
        let show = app.window.get_by_role_and_label(Role::Button, "Show");
        assert_eq!(show.rect().right(), edge);
        let mut app = in_bin(Theme::Light, size);
        app.press_of("Restore", "Balcony.note");
        is_taken(&mut app);
        assert_eq!(app.button_of("Restore", "Old map.pdf").right(), edge);
        let cancel = app.window.get_by_role_and_label(Role::Button, "Cancel");
        assert_eq!(cancel.rect().right(), edge);
        let mut app = in_bin(Theme::Light, size);
        app.press("Empty Recycle Bin");
        let cancel = app.window.get_by_role_and_label(Role::Button, "Cancel");
        assert_eq!(cancel.rect().right(), edge);
    }
}

#[test]
fn the_buttons_in_the_bin_have_one_height() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    let restores = app
        .window
        .query_all_by_role_and_label(Role::Button, "Restore");
    let heights: Vec<_> = restores.map(|node| node.rect().height()).collect();
    assert_eq!(heights, vec![metrics::CONTROL; heights.len()]);
    assert_eq!(heights.len(), 5);
}

/// It stands alone in its column. In a sentence it is a small word.
#[test]
fn the_bin_says_just_now_with_a_capital() {
    let app = in_bin(Theme::Light, WIDE);
    assert!(app.has("Just now"));
    assert!(app.rows()[0].contains("Just now"));
}

// The pictures

/// With an upload that runs and two files that are there already.
fn two_there(theme: Theme, size: Vec2) -> App {
    let mut app = App::new(theme, size, in_document());
    app.hear(running(1, "Star chart.pdf", 40));
    for (id, name) in [(2, "City map.pdf"), (3, "Knots.epub")] {
        app.hear(Job {
            label: name.to_owned(),
            text: Some(format!("There is already a \u{201c}{name}\u{201d} here.")),
            ..clash(upload(id, JobState::Asking), true)
        });
    }
    app
}

#[test]
fn picture_of_the_questions() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-question", |theme| {
        two_there(theme, WIDE)
    });
    picture_of(&mut results, "library-question-small", |theme| {
        two_there(theme, metrics::LIBRARY_MIN)
    });
    picture_of(&mut results, "library-question-line", |theme| {
        let mut app = two_there(theme, metrics::LIBRARY_MIN);
        app.press("Show Less");
        app
    });
    picture_of(&mut results, "library-question-drop", |theme| {
        asked_app(theme, metrics::LIBRARY_MIN)
    });
}

/// The focus was in the question again, or never left it. Later it is lost somewhere else, and that has
/// nothing to do with the click.
#[test]
fn a_click_in_a_question_counts_only_until_the_focus_is_back() {
    for on_answer in [false, true] {
        let mut app = App::quick(in_document());
        for id in [2, 3] {
            app.hear(failed(change(id, JobState::Failed), "No."));
        }
        app.press("Show All");
        app.hear(clash(upload(1, JobState::Asking), true));
        let at = if on_answer {
            // Too early, so it does not count.
            app.button_of("Keep both", "file 1.pdf").center()
        } else {
            app.painted("file 1.pdf")[0].center()
        };
        app.click_at(at, PointerButton::Primary);
        app.window.run();
        assert_eq!(app.focused(), "Keep both");
        assert!(app.files().is_empty());
        app.after(REST);
        for _ in 0..60 {
            if app.focused() == "Clear" {
                break;
            }
            app.key(Key::Tab);
        }
        assert_eq!(app.focused(), "Clear");
        app.key(Key::Enter);
        app.window.run_steps(6);
        assert_ne!(app.focused(), "Keep both", "{on_answer}");
        assert_ne!(app.focused(), "Clear");
        app.key(Key::Enter);
        assert!(app.files().is_empty());
    }
}
