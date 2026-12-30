//! Dragging rows and files, by points and times.

mod common;

use common::NOW;
use notedown_app_model::actions::Item;
use notedown_app_model::drag::{
    Button, Drag, EDGE, FASTEST, Hover, NO_FOLDER, NOT_WRITABLE, OPEN_AFTER_MS, Over, Point,
    Released, edge_scroll, file_target, move_target,
};
use notedown_app_model::rows::RowKind;

fn item(path: &str, kind: RowKind) -> Item {
    Item {
        id: Some(5),
        path: path.to_owned(),
        kind,
        writable: true,
        generation: 1,
        look: Default::default(),
    }
}

fn note() -> Item {
    item("NOTE/Note/Work/Plan.note", RowKind::Note)
}

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn on(folder: &str) -> Over<'_> {
    Over {
        folder: Some(folder),
        is_closed: false,
    }
}

/// A pressed note at 100, 100.
fn pressed() -> Drag {
    let mut drag = Drag::default();
    drag.press(Some(note()), at(100.0, 100.0), true);
    drag
}

/// The note over the inbox.
fn dragged() -> Drag {
    let mut drag = pressed();
    drag.frame(at(200.0, 100.0), on("INBOX"), Button::Down, NOW);
    assert!(drag.is_on());
    drag
}

/// The button goes up where the pointer is.
fn let_go(drag: &mut Drag) -> Released {
    let_go_at(drag, at(200.0, 100.0))
}

fn let_go_at(drag: &mut Drag, point: Point) -> Released {
    let target = drag.target().map(str::to_owned);
    let over = target.as_deref().map(on).unwrap_or_default();
    let released = drag.frame(point, over, Button::Released, NOW);
    released.expect("it was let go")
}

#[test]
fn l63_a_press_becomes_a_drag_after_four_points() {
    let mut drag = pressed();
    assert!(!drag.is_on());
    drag.frame(at(103.9, 100.0), on("INBOX"), Button::Down, NOW);
    assert_eq!((drag.is_on(), drag.target()), (false, None));
    // The way counts and not one side of it.
    drag.frame(at(97.0, 103.0), on("INBOX"), Button::Down, NOW);
    assert_eq!((drag.is_on(), drag.target()), (true, Some("INBOX")));
    // It stays one when the pointer comes back.
    drag.frame(at(100.0, 100.0), on("INBOX"), Button::Down, NOW);
    assert!(drag.is_on());
    let mut drag = pressed();
    drag.frame(at(104.0, 100.0), Over::default(), Button::Down, NOW);
    assert_eq!((drag.is_on(), drag.target()), (true, None));
}

#[test]
fn l63_a_card_opens_when_nothing_was_dragged() {
    assert_eq!(let_go_at(&mut pressed(), at(100.0, 100.0)), Released::Click);
    let mut drag = pressed();
    drag.frame(at(102.0, 101.0), on("INBOX"), Button::Down, NOW);
    assert_eq!(let_go_at(&mut drag, at(102.0, 101.0)), Released::Click);
    // What cannot be dragged can be clicked.
    let mut drag = Drag::default();
    drag.press(None, at(100.0, 100.0), true);
    drag.frame(at(200.0, 100.0), on("INBOX"), Button::Down, NOW);
    assert!(!drag.is_on());
    assert_eq!(let_go(&mut drag), Released::Click);
}

#[test]
fn it_moves_only_onto_a_folder() {
    let mut drag = dragged();
    let to = "INBOX".to_owned();
    assert_eq!(let_go(&mut drag), Released::Move { item: note(), to });
    // The click after it is the next press.
    assert!(!drag.is_on());
    drag.press(Some(note()), at(1.0, 1.0), true);
    assert_eq!(let_go_at(&mut drag, at(1.0, 1.0)), Released::Click);
    // Away from the folder again.
    let mut drag = dragged();
    drag.frame(at(300.0, 100.0), Over::default(), Button::Down, NOW);
    assert_eq!(drag.target(), None);
    assert_eq!(let_go(&mut drag), Released::Nothing);
}

/// The pointer can be over another folder in the frame in which the button goes up, and all of the
/// drag can be in that one frame.
#[test]
fn the_folder_below_the_pointer_when_it_is_let_go_counts() {
    let there = at(200.0, 100.0);
    for mut drag in [pressed(), dragged()] {
        let released = drag.frame(there, on("EXPORT"), Button::Released, NOW);
        let to = "EXPORT".to_owned();
        assert_eq!(released, Some(Released::Move { item: note(), to }));
        // The frames after it.
        assert_eq!(drag.frame(there, on("EXPORT"), Button::Up, NOW), None);
        assert!(!drag.is_on());
    }
    let released = dragged().frame(there, Over::default(), Button::Released, NOW);
    assert_eq!(released, Some(Released::Nothing));
}

#[test]
fn what_cannot_be_changed_and_a_press_with_a_key_are_no_drag() {
    let mut fixed = note();
    fixed.writable = false;
    for (item, plain) in [(fixed, true), (note(), false)] {
        let mut drag = Drag::default();
        drag.press(Some(item), at(100.0, 100.0), plain);
        drag.frame(at(200.0, 100.0), on("INBOX"), Button::Down, NOW);
        assert!(!drag.is_on());
        assert_eq!(let_go(&mut drag), Released::Click);
    }
}

#[test]
fn a_stopped_drag_swallows_the_click() {
    let mut drag = dragged();
    drag.stop();
    assert_eq!((drag.is_on(), drag.target()), (false, None));
    assert!(drag.label().is_none() && drag.next_change_ms().is_none());
    // The button is still down.
    drag.frame(at(250.0, 100.0), on("INBOX"), Button::Down, NOW);
    assert!(!drag.is_on());
    assert_eq!(let_go(&mut drag), Released::Nothing);
    // The next press is a new one.
    drag.press(Some(note()), at(1.0, 1.0), true);
    assert_eq!(let_go_at(&mut drag, at(1.0, 1.0)), Released::Click);
    // Nothing was pressed, so there is nothing to swallow.
    let mut drag = Drag::default();
    drag.stop();
    assert_eq!(let_go(&mut drag), Released::Click);
}

#[test]
fn a_button_that_was_let_go_outside_moves_nothing() {
    let mut drag = dragged();
    drag.frame(at(200.0, 100.0), on("INBOX"), Button::Up, NOW);
    assert!(!drag.is_on());
    assert_eq!(let_go(&mut drag), Released::Nothing);
}

#[test]
fn l63_where_something_can_go() {
    let folder = item("NOTE/Note/Work", RowKind::Folder);
    for (item, over, can) in [
        (note(), "INBOX", true),
        (note(), "NOTE/Note", true),
        (note(), "NOTE/Note/Work/2026", true),
        // It is there already.
        (note(), "NOTE/Note/Work", false),
        (folder.clone(), "NOTE/Note", false),
        // Into itself.
        (folder.clone(), "NOTE/Note/Work", false),
        (folder.clone(), "NOTE/Note/Work/2026", false),
        (folder.clone(), "NOTE/Note/Workshop", true),
        // Folders that take nothing.
        (note(), "NOTE", false),
        (note(), "INBOX/.hidden", false),
    ] {
        let target = move_target(&item, Some(over));
        assert_eq!(target, can.then_some(over), "{over}");
    }
    assert_eq!(move_target(&note(), None), None);
}

#[test]
fn l58_where_files_can_go() {
    assert_eq!(file_target(Some("INBOX/a")), Ok("INBOX/a"));
    assert_eq!(file_target(Some("NOTE")), Err(NOT_WRITABLE));
    assert_eq!(file_target(Some("INBOX/.a")), Err(NOT_WRITABLE));
    assert_eq!(file_target(None), Err(NO_FOLDER));
}

#[test]
fn l63_the_name_floats_beside_the_pointer() {
    let drag = dragged();
    assert_eq!(
        drag.label(),
        Some(("Plan.note".to_owned(), at(212.0, 108.0)))
    );
    assert!(pressed().label().is_none());
}

#[test]
fn l63_a_closed_folder_opens_after_a_rest() {
    let closed = |folder| Over {
        folder: Some(folder),
        is_closed: true,
    };
    let mut drag = pressed();
    let go = |drag: &mut Drag, over, ms| {
        drag.frame(at(200.0, 100.0), over, Button::Down, NOW + ms);
        drag.take_open(NOW + ms)
    };
    assert_eq!(go(&mut drag, closed("INBOX"), 0), None);
    assert_eq!(drag.next_change_ms(), Some(NOW + OPEN_AFTER_MS));
    // Another one: it begins anew.
    assert_eq!(go(&mut drag, closed("EXPORT"), 500), None);
    assert_eq!(drag.next_change_ms(), Some(NOW + 500 + OPEN_AFTER_MS));
    assert_eq!(go(&mut drag, closed("EXPORT"), 1_199), None);
    let open = go(&mut drag, closed("EXPORT"), 1_200);
    assert_eq!(open.as_deref(), Some("EXPORT"));
    // Once, also when it is still closed, and no frame is asked for.
    assert_eq!(go(&mut drag, closed("EXPORT"), 9_000), None);
    assert_eq!(drag.next_change_ms(), None);
    // An open one and nothing do not wait.
    assert_eq!(go(&mut drag, on("INBOX"), 9_100), None);
    assert_eq!(drag.next_change_ms(), None);
    // And back.
    go(&mut drag, closed("EXPORT"), 9_200);
    assert_eq!(drag.next_change_ms(), Some(NOW + 9_200 + OPEN_AFTER_MS));
    // A press that is no drag opens nothing.
    let mut drag = pressed();
    drag.frame(at(100.0, 100.0), closed("INBOX"), Button::Down, NOW);
    assert_eq!(drag.next_change_ms(), None);
}

/// Outside of the window there is nothing below the pointer, and nothing to wait for.
#[test]
fn a_drag_outside_of_the_window_waits_for_nothing() {
    let closed = Over {
        folder: Some("INBOX"),
        is_closed: true,
    };
    let mut drag = pressed();
    drag.frame(at(200.0, 100.0), closed, Button::Down, NOW);
    assert!(drag.target().is_some() && drag.next_change_ms().is_some());
    drag.outside();
    assert_eq!((drag.target(), drag.next_change_ms()), (None, None));
    assert_eq!(drag.take_open(NOW + 9_000), None);
    assert!(drag.is_on());
    // It comes back, and the rest begins anew.
    drag.frame(at(200.0, 100.0), closed, Button::Down, NOW + 9_000);
    let due = NOW + 9_000 + OPEN_AFTER_MS;
    assert_eq!(drag.next_change_ms(), Some(due));
}

#[test]
fn a_dragged_folder_does_not_open_itself() {
    let mut drag = Drag::default();
    drag.press(Some(item("INBOX/a", RowKind::Folder)), at(0.0, 0.0), true);
    let over = Over {
        folder: Some("INBOX/a"),
        is_closed: true,
    };
    drag.frame(at(50.0, 0.0), over, Button::Down, NOW);
    assert_eq!(drag.next_change_ms(), None);
}

/// Files from the Finder open folders the same way.
#[test]
fn a_clock_that_was_set_back_does_not_hold_a_folder_shut() {
    let mut hover = Hover::default();
    hover.over(Some("INBOX"), NOW);
    hover.over(Some("INBOX"), NOW - 1_000_000);
    assert_eq!(hover.due_ms(), Some(NOW - 1_000_000 + OPEN_AFTER_MS));
    let open = hover.take_open(NOW - 1_000_000 + OPEN_AFTER_MS);
    assert_eq!(open.as_deref(), Some("INBOX"));
}

#[test]
fn l63_a_list_scrolls_near_its_edges() {
    let speed = |y| edge_scroll(y, 100.0, 500.0);
    assert_eq!((speed(100.0), speed(500.0)), (-FASTEST, FASTEST));
    assert_eq!(
        (speed(112.0), speed(488.0)),
        (-FASTEST / 2.0, FASTEST / 2.0)
    );
    for y in [100.0 + EDGE, 300.0, 500.0 - EDGE] {
        assert_eq!(speed(y), 0.0, "{y}");
    }
    // A little outside is still the edge, far away is another part of the window.
    assert_eq!((speed(90.0), speed(510.0)), (-FASTEST, FASTEST));
    assert_eq!((speed(70.0), speed(530.0)), (0.0, 0.0));
    // The nearer edge of a small one, and what is no place.
    assert_eq!(edge_scroll(104.0, 100.0, 120.0), -500.0);
    assert_eq!(edge_scroll(f32::NAN, 100.0, 500.0), 0.0);
}

#[test]
fn no_log_has_a_path() {
    let said = format!(
        "{:?} {:?} {:?}",
        dragged(),
        let_go(&mut dragged()),
        on("INBOX")
    );
    assert!(!said.contains("Plan") && !said.contains("INBOX"), "{said}");
}
