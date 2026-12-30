//! The fields for a name: where they stay, which keys open them and what they forget.

use crate::facts::office::{clash, upload};

use super::files::*;
use super::*;

impl App {
    fn resize(&mut self, width: f32) {
        self.window.set_size(vec2(width, WIDE.y));
        self.window.run();
    }

    fn cmd(&mut self, key: Key) {
        cmd(&mut self.window, key);
    }

    fn has_field(&self) -> bool {
        self.window.query_by_label("New name").is_some()
    }
}

#[test]
fn a_column_stays_while_a_name_is_typed_in_it() {
    // In the tree, beside a note.
    let mut app = App::light(with_note());
    let work = app.folder("Work").rect().center();
    app.click_at(work, PointerButton::Secondary);
    app.choose_entry("Rename");
    app.writes("Off");
    app.resize(1_000.0);
    assert!(app.has_field());
    assert_eq!(app.focused(), "New name");
    app.writes("ice");
    app.key(Key::Enter);
    app.window.run_steps(2);
    let asked = app.files();
    let last = asked.last().map(String::as_str);
    assert_eq!(last, Some("rename NOTE/Note/Work to Office"));
    assert!(app.window.query_by_role(Role::Navigation).is_none());

    // In the cards beside the note.
    let mut app = App::light(with_note());
    app.key(Key::F2);
    app.writes("Beds");
    app.resize(metrics::LIBRARY_MIN.x);
    assert_eq!(app.focused(), "New name");
    assert!(app.window.query_by_role(Role::Navigation).is_none());
    app.key(Key::Escape);
    app.window.run_steps(2);
    assert!(app.window.query_by_role(Role::ListBox).is_none());
}

#[test]
fn f2_in_the_tree_renames_its_folder() {
    let mut app = App::light(garden());
    let work = app.folder("Work").rect();
    app.click_at(work.center(), PointerButton::Primary);
    app.window.run_steps(4);
    // A picked row of the list is not meant.
    assert_eq!(app.focused(), "Folders");
    app.key(Key::F2);
    let field = app.window.get_by_label("New name").rect();
    assert!(work.expand(1.0).contains_rect(field), "{work} {field}");
    app.writes("Office");
    app.key(Key::Enter);
    app.window.run_steps(2);
    let asked = app.files();
    let last = asked.last().map(String::as_str);
    assert_eq!(last, Some("rename NOTE/Note/Work to Office"));
    assert_eq!(app.focused(), "Folders");
}

/// The keys can be on another folder than the one that the list shows.
#[test]
fn f2_in_the_tree_is_for_the_folder_of_the_keys() {
    let mut app = App::light(garden());
    let home = app.folder("Home").rect();
    app.click_at(home.center(), PointerButton::Primary);
    app.window.run_steps(4);
    app.key(Key::ArrowDown);
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home".to_owned()));
    app.key(Key::F2);
    app.writes("Office");
    app.key(Key::Enter);
    app.window.run_steps(2);
    let asked = app.files();
    let last = asked.last().map(String::as_str);
    assert_eq!(last, Some("rename NOTE/Note/Work to Office"));
}

/// The folders of the device keep their names.
#[test]
fn f2_does_nothing_on_a_root() {
    let mut app = App::light(garden());
    for root in [
        "Note",
        "Document",
        "Inbox",
        "Export",
        "Screenshot",
        "MyStyle",
    ] {
        let at = app.folder(root).rect().center();
        app.click_at(at, PointerButton::Primary);
        app.window.run_steps(4);
        app.key(Key::F2);
        assert!(!app.has_field(), "{root}");
        assert_eq!(app.focused(), "Folders");
    }
}

#[test]
fn the_keys_for_a_row_work_only_in_the_list() {
    // In the tree.
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    let at = app.folder("Document").rect().center();
    app.click_at(at, PointerButton::Primary);
    app.window.run_steps(4);
    app.click("City map.pdf");
    for _ in 0..40 {
        if app.focused() == "Folders" {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focused(), "Folders");
    assert_eq!(app.picked().as_deref(), Some("City map.pdf"));
    app.cmd(Key::Backspace);
    app.key(Key::F2);
    assert!(app.files().is_empty() && !app.has_field());
    // In the open note.
    let mut app = App::light(with_note());
    app.click_at(Pos2::new(900.0, 400.0), PointerButton::Primary);
    assert_eq!(app.focused(), "Open note");
    app.files();
    app.cmd(Key::Backspace);
    app.key(Key::F2);
    assert!(app.files().is_empty() && !app.has_field());
}

/// Undo goes back in this field and not into the one of another file.
#[test]
fn undo_stays_in_its_field() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.key(Key::F2);
    app.writes("Town");
    app.window.run_steps(20);
    app.key(Key::Escape);
    app.click("Knots.epub");
    app.key(Key::F2);
    for _ in 0..3 {
        app.cmd(Key::Z);
    }
    assert_eq!(app.typed().as_deref(), Some("Knots.epub"));
}

#[test]
fn the_focus_goes_back_after_the_name_of_a_restore() {
    // In the row of the bin the field is gone, so the list is next.
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    app.press("Cancel");
    assert_eq!(app.focused(), "Recycle bin");
    // In the question of the job it is where it was.
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    let work = app.folder("Work").rect().center();
    app.click_at(work, PointerButton::Primary);
    app.window.run_steps(4);
    assert_eq!(app.focused(), "Folders");
    is_taken(&mut app);
    assert_eq!(app.focused(), "Another name");
    app.after(400);
    app.press("Cancel");
    assert!(app.window.query_by_label("Another name").is_none());
    assert_eq!(app.focused(), "Folders");
}

/// Also when the answer was a click, which takes the focus from the button that is marked.
#[test]
fn the_focus_goes_back_after_a_click_on_an_answer() {
    let mut app = App::light(garden());
    let work = app.folder("Work").rect().center();
    app.click_at(work, PointerButton::Primary);
    app.window.run_steps(4);
    app.hear(clash(upload(1, JobState::Asking), true));
    assert_eq!(app.focused(), "Keep both");
    app.after(400);
    app.press("Skip");
    app.hear(upload(1, JobState::Running));
    assert_eq!(app.focused(), "Folders");
}

#[test]
fn a_typed_name_and_a_question_end_with_their_account() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    app.writes("Secret");
    app.leave_account();
    app.change(|state| {
        state.office.relist(true);
    });
    app.window.run_steps(4);
    assert!(app.window.query_by_label("Another name").is_none());
    // Escape is not for what is gone.
    app.change(|state| state.model.show(DOCUMENTS));
    app.click("City map.pdf");
    app.key(Key::F2);
    app.key(Key::Escape);
    assert!(!app.has_field());
    assert!(app.files().iter().all(|line| !line.starts_with("cancel")));
    let secret = |node: &NodeData| node.value().is_some_and(|text| text.contains("Secret"));
    assert!(!app.nodes().any(|(_, node)| secret(node)));
}
