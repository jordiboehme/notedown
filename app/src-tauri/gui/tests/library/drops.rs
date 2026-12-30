//! Where a dragged row and files from the Finder go, what is marked, and that both come to an end.

use std::time::Duration;

use notedown_app_model::library::Library;

use crate::facts::office::{clash, upload};
use crate::facts::window::ACCOUNT;

use super::files::*;
use super::*;

const NO_FOLDER: &str = "Drop the files on a folder.";

/// Document with a folder and more files than there is room for.
fn long_folder(model: &mut Model) {
    let files = (0..60).map(|i| file(&format!("{DOCUMENTS}/File {i:03}.pdf")));
    let mut files: Vec<_> = files.collect();
    files.push(dir(&format!("{DOCUMENTS}/Archive")));
    model.folder(DOCUMENTS, files);
}

impl App {
    fn notice(&self) -> Option<String> {
        self.model(|model| model.library.notice().map(str::to_owned))
    }

    /// Moves the pointer while files hover, without a frame.
    fn slips_to(&mut self, at: Pos2) {
        self.state.borrow_mut().pointer = Some(at);
    }

    /// The marks of a folder that takes what is dragged, by the place that is filled.
    fn marks(&self) -> Vec<Rect> {
        let fill = notedown_gui::theme::palette_for(Theme::Light).drop_mark();
        let shapes = self.window.output().shapes.iter();
        let marks = shapes.filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(shape) if shape.fill == fill => Some(shape.rect),
            _ => None,
        });
        marks.collect()
    }

    /// The core binds the library again, for this account or for another one.
    fn binds(&mut self, is_other: bool) {
        let state = &mut *self.state.borrow_mut();
        let generation = state.model.generation.max(state.office.generation) + 1;
        (state.model.generation, state.office.generation) = (generation, generation);
        let account = if is_other { "somebody else" } else { ACCOUNT };
        state.model.hears(generation, is_other, account);
        state.office.binds(generation, is_other, account);
    }

    fn right_press(&mut self, at: Pos2) {
        for pressed in [true, false] {
            self.window.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.window.run_steps(1);
        }
        self.window.run_steps(2);
    }
}

#[test]
fn files_go_into_the_folder_that_was_marked_last() {
    let mut app = App::light(in_document());
    let (marked, other) = (app.rect("Recipes").center(), app.rect("Manuals").center());
    app.hover(marked);
    app.slips_to(other);
    app.drop(&["/tmp/a.pdf"]);
    assert_eq!(
        app.files(),
        [format!("upload 1 paths to {DOCUMENTS}/Recipes")]
    );
    // Nothing was marked last.
    app.hover(marked);
    app.hover(Pos2::new(900.0, 20.0));
    app.slips_to(other);
    app.drop(&["/tmp/a.pdf"]);
    assert!(app.files().is_empty());
    assert_eq!(app.notice().as_deref(), Some(NO_FOLDER));
}

/// The first frame that knows of the files is the one of the drop.
#[test]
fn a_drop_without_a_frame_before_it_counts_where_it_is() {
    let mut app = App::light(in_document());
    let (before, now) = (app.rect("Recipes").center(), app.rect("Manuals").center());
    // These went away without a drop.
    app.hover(before);
    app.window.input_mut().hovered_files.clear();
    app.window.run_steps(2);
    app.slips_to(now);
    app.drop(&["/tmp/a.pdf"]);
    assert_eq!(
        app.files(),
        [format!("upload 1 paths to {DOCUMENTS}/Manuals")]
    );
}

#[test]
fn a_drop_closes_an_open_menu() {
    let mut app = App::light(in_document());
    app.right_click("City map.pdf");
    app.hover(app.rect("Recipes").center());
    app.drop(&["/tmp/a.pdf"]);
    assert!(app.menu().is_empty());
    assert_eq!(
        app.files(),
        [format!("upload 1 paths to {DOCUMENTS}/Recipes")]
    );
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn the_gap_below_a_folder_of_the_tree_is_part_of_it() {
    let mut app = App::light(garden());
    let (home, work) = (app.folder("Home").rect(), app.folder("Work").rect());
    assert!(home.bottom() < work.top());
    let gap = Pos2::new(home.center().x, (home.bottom() + work.top()) * 0.5);
    app.hover(gap);
    assert_eq!(app.marks(), [home]);
    app.drop(&["/tmp/a.pdf"]);
    assert_eq!(app.files(), [format!("upload 1 paths to {HOME}")]);
}

/// The mark does not look like the ring of the focus alone.
#[test]
fn only_what_takes_it_is_marked() {
    let mut app = App::light(in_document());
    let (map, recipes) = (app.rect("City map.pdf"), app.rect("Recipes"));
    let work = app.folder("Work").rect();
    let export = app.folder("Export").rect();
    let before = rings(&app);
    app.drag(map.center(), recipes.center());
    assert_eq!(app.marks(), [recipes]);
    assert_eq!(rings(&app), before + 1);
    app.pointer(work.center(), None);
    assert_eq!(app.marks(), [work]);
    // It is in this folder already, and that one takes nothing.
    for at in [
        app.folder("Document").rect().center(),
        map.center() + vec2(0.0, 300.0),
    ] {
        app.pointer(at, None);
        assert_eq!((app.marks(), rings(&app)), (vec![], before), "{at}");
    }
    app.key(Key::Escape);
    app.pointer(map.center(), Some(false));
    app.window.run_steps(4);
    app.files();
    let before = rings(&app);
    app.hover(recipes.center());
    assert_eq!(app.marks(), [recipes]);
    // Export is only for what the Supernote writes.
    app.hover(export.center());
    let takes = notedown_app_model::drag::file_target(Some("EXPORT")).is_ok();
    assert_eq!(app.marks().len(), usize::from(takes));
    let bin = app
        .window
        .get_by_role_and_label(Role::Button, "Recycle bin")
        .rect();
    app.hover(bin.center());
    assert_eq!((app.marks(), rings(&app)), (vec![], before));
    // The lists of notes are no folders.
    let all = |library: &mut Library| library.show(At::All);
    app.state.borrow_mut().model.act(all);
    app.hover(Pos2::new(700.0, 200.0));
    assert!(app.marks().is_empty());
}

#[test]
fn a_drag_outside_of_the_window_rests() {
    let mut app = App::light(at_home());
    let (from, home) = (
        app.rect("Seeds.pdf").center(),
        app.folder("Home").rect().center(),
    );
    app.drag(from, home);
    app.window.event(Event::PointerGone);
    app.window.run_steps(2);
    app.state.borrow_mut().now_ms += 1_000;
    app.window.run_steps(4);
    assert_eq!(app.rests(), app_rest(&app));
    assert!(
        app.window
            .query_by_role_and_label(Role::TreeItem, "Old")
            .is_none()
    );
    // It comes back, and the rest on the folder begins anew.
    app.pointer(home, None);
    app.state.borrow_mut().now_ms += 699;
    app.window.run_steps(2);
    assert!(
        app.window
            .query_by_role_and_label(Role::TreeItem, "Old")
            .is_none()
    );
    app.state.borrow_mut().now_ms += 1;
    app.window.run_steps(3);
    let old = app.folder("Old").rect().center();
    app.pointer(old, None);
    app.pointer(old, Some(false));
    assert_eq!(
        app.files(),
        ["move NOTE/Note/Home/Seeds.pdf to NOTE/Note/Home/Old"]
    );
}

#[test]
fn a_right_click_does_not_end_a_drag() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    for at in [
        to,
        app.folder("Work").rect().center(),
        Pos2::new(700.0, 600.0),
    ] {
        app.pointer(at, None);
        app.right_press(at);
        assert!(app.menu().is_empty(), "{at}");
    }
    app.pointer(to, None);
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    let moved = format!("move {DOCUMENTS}/City map.pdf to {DOCUMENTS}/Recipes");
    assert_eq!(app.files(), [moved]);
}

#[test]
fn a_press_with_ctrl_begins_no_drag() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.window.event(Event::ModifiersChanged(Modifiers::CTRL));
    app.window.event(Event::PointerMoved(from));
    app.window.event(Event::PointerButton {
        pos: from,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::CTRL,
    });
    app.window.run_steps(2);
    app.pointer(from + vec2(8.0, 0.0), None);
    app.pointer(to, None);
    assert_eq!(app.painted("City map.pdf").len(), 1);
    app.pointer(to, Some(false));
    assert!(app.files().is_empty());
}

#[test]
fn a_folder_of_the_list_is_dragged_too() {
    let mut app = App::light(in_document());
    let (from, to) = (app.rect("Recipes").center(), app.rect("Manuals").center());
    app.drag(from, to);
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    let moved = format!("move {DOCUMENTS}/Recipes to {DOCUMENTS}/Manuals");
    assert_eq!(app.files(), [moved]);
    // Not into itself.
    app.drag(from, from + vec2(20.0, 4.0));
    assert!(app.marks().is_empty());
    app.pointer(from, Some(false));
    assert!(app.files().is_empty());
}

/// What is scrolled away lies behind the heads of the table and the places of the sidebar.
#[test]
fn what_is_out_of_view_takes_nothing() {
    let mut app = App::light(garden());
    app.change(|state| {
        long_folder(&mut state.model);
        state.model.show(DOCUMENTS);
    });
    let row = app.rect("Archive");
    app.scroll(-row.height() * 0.5);
    let scrolled = app.rect("Archive");
    let view = row.top();
    assert!(scrolled.top() < view - 4.0 && scrolled.bottom() > view);
    let hidden = Pos2::new(row.center().x, view - 10.0);
    assert!(hidden.y > scrolled.top());
    app.slips_to(hidden);
    app.drop(&["/tmp/a.pdf"]);
    assert!(app.files().is_empty());

    let mut app = App::light(deep());
    let place = app.folder("Note").rect();
    app.window
        .event(Event::PointerMoved(app.folder("Folder 12").rect().center()));
    app.window.event(Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -place.height() * 0.8),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Modifiers::NONE,
    });
    app.window.run_steps(20);
    let now = app.folder("Note").rect();
    let hidden = Pos2::new(place.center().x, place.top() - 9.0);
    assert!(now.contains(hidden), "{now} {hidden}");
    // Without a hover before, which would scroll it back into view.
    app.slips_to(hidden);
    app.drop(&["/tmp/a.pdf"]);
    assert!(app.files().is_empty());
}

#[test]
fn a_folder_that_opens_below_a_drag_is_drawn_at_once() {
    let mut app = App::light(at_home());
    let from = app.rect("Seeds.pdf").center();
    let home = app.folder("Home").rect().center();
    app.drag(from, home);
    app.window.run_steps(4);
    assert_eq!(app.rests(), Duration::from_millis(700));
    // Not only when the core has read it.
    app.state.borrow_mut().is_slow = true;
    app.state.borrow_mut().now_ms += 700;
    app.window.run_steps(1);
    assert_eq!(app.rests(), Duration::ZERO);
}

#[test]
fn a_drag_at_the_edge_asks_for_the_next_frame() {
    let mut app = App::quick(garden());
    app.change(|state| {
        long_folder(&mut state.model);
        state.model.show(DOCUMENTS);
    });
    let from = app.rect("File 001.pdf").center();
    app.drag(from, Pos2::new(from.x, WIDE.y - 10.0));
    for _ in 0..5 {
        app.window.run_steps(1);
        assert_eq!(app.rests(), Duration::ZERO);
    }
}

#[test]
fn the_next_folder_starts_at_its_top() {
    let mut app = App::light(garden());
    app.change(|state| {
        long_folder(&mut state.model);
        state.model.folder("INBOX", Vec::new());
        state.model.show(DOCUMENTS);
    });
    let top = app.rect("Archive").top();
    app.change(|state| state.model.show("INBOX"));
    app.hover(Pos2::new(700.0, WIDE.y - 12.0));
    app.window.run_steps(4);
    app.window.input_mut().hovered_files.clear();
    app.state.borrow_mut().model.show(DOCUMENTS);
    app.window.run_steps(4);
    assert_eq!(app.rect("Archive").top(), top);
}

/// The place of the tree that is not shown takes no files, so nothing there pulls it.
#[test]
fn a_tree_that_comes_back_is_where_it_was() {
    let mut app = App::light(deep());
    let at = app.painted("Folder 10");
    // The lower end of the tree.
    let edge = app.window.get_by_role(Role::Tree).rect().center_bottom() - Vec2::new(0.0, 12.0);
    app.change(|state| state.model.state(LibraryState::LoggedOut));
    assert!(app.window.query_by_role(Role::Tree).is_none());
    app.hover(edge);
    app.window.run_steps(4);
    app.window.input_mut().hovered_files.clear();
    app.state.borrow_mut().model.state(LibraryState::Ready);
    app.window.run_steps(4);
    assert_eq!((at.len(), app.painted("Folder 10")), (1, at));
}

/// Tab can go to a question during a drag.
#[test]
fn escape_during_a_drag_is_not_for_the_question() {
    let mut app = App::light(in_document());
    app.hear(clash(upload(1, JobState::Asking), true));
    app.after(400);
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    for _ in 0..40 {
        if app.focused() == "Keep both" {
            break;
        }
        app.key(Key::Tab);
    }
    assert_eq!(app.focused(), "Keep both");
    assert_eq!(app.painted("City map.pdf").len(), 2);
    let marks = app.marks().len();
    assert_eq!(marks, 1);
    app.key(Key::Escape);
    assert!(app.marks().is_empty());
    assert_eq!(app.focused(), "Keep both");
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    assert!(app.files().is_empty());
}

/// Escape is for the drag and not for the field that has the focus.
#[test]
fn escape_during_a_drag_leaves_the_name_of_a_restore() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    app.change(|state| state.model.show(DOCUMENTS));
    is_taken(&mut app);
    assert_eq!(app.focused(), "Another name");
    let from = app.rect("City map.pdf").center();
    app.drag(from, app.rect("Recipes").center());
    assert_eq!(app.painted("City map.pdf").len(), 2);
    app.key(Key::Escape);
    assert_eq!(app.painted("City map.pdf").len(), 1);
    assert!(app.window.query_by_label("Another name").is_some());
}

#[test]
fn a_drag_ends_with_its_account() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    assert_eq!(app.painted("City map.pdf").len(), 2);
    app.leave_account();
    app.window.run_steps(2);
    assert!(app.painted("City map.pdf").len() < 2, "its name goes");
    app.pointer(to, Some(false));
    app.window.run_steps(4);
    assert!(app.files().is_empty());
    assert_eq!(app.rests(), app_rest(&app));
}

#[test]
fn the_menu_of_new_waits_for_a_drag() {
    let mut app = App::light(in_document());
    let at = app
        .window
        .get_by_role_and_label(Role::Button, "New, 3")
        .rect()
        .center();
    let from = app.rect("City map.pdf").center();
    app.drag(from, app.rect("Recipes").center());
    app.right_press(at);
    assert!(app.menu().is_empty());
    app.key(Key::Escape);
    app.pointer(at, Some(false));
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(app.menu(), ["Mark All as Seen"]);
}

/// Nobody has seen the folder of the other account that is below the pointer now.
#[test]
fn files_that_come_with_another_account_go_nowhere() {
    let mut app = App::light(garden());
    let at = app.folder("Inbox").rect().center();
    app.hover(at);
    assert_eq!(app.marks().len(), 1);
    app.leave_account();
    app.state.borrow_mut().office.relist(true);
    app.drop(&["/tmp/a"]);
    let asked = app.files();
    assert!(
        !asked.iter().any(|line| line.starts_with("upload")),
        "{asked:?}"
    );
}

/// The same without a frame before it in which the files were over the window. Nothing was marked.
#[test]
fn a_drop_without_a_frame_before_it_needs_the_library_that_was_drawn() {
    for is_other in [true, false] {
        let mut app = App::light(garden());
        let at = app.folder("Inbox").rect().center();
        app.binds(is_other);
        app.files();
        app.slips_to(at);
        app.drop(&["/tmp/a"]);
        let asked = app.files();
        assert!(
            !asked.iter().any(|line| line.starts_with("upload")),
            "{asked:?}"
        );
        assert_eq!(app.notice().as_deref(), Some(NO_FOLDER));
        // The library was drawn now.
        app.drop(&["/tmp/a"]);
        assert_eq!(app.files(), ["upload 1 paths to INBOX"]);
    }
}

/// The folder was marked, and the same one can be another one now.
#[test]
fn a_drop_on_a_mark_of_the_library_before_says_so() {
    let mut app = App::light(garden());
    let at = app.folder("Inbox").rect().center();
    app.hover(at);
    app.binds(false);
    app.files();
    app.drop(&["/tmp/a"]);
    assert!(app.files().iter().all(|line| !line.starts_with("upload")));
    assert_eq!(
        app.notice().as_deref(),
        Some("The library changed. Try again.")
    );
}
