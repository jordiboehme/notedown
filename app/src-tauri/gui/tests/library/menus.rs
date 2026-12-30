//! What the menus look like, which entry is marked, and that a menu keeps the keys and what it is about.

use super::files::*;
use super::*;

const SHORT: &str = "Cmd+Backspace";

impl App {
    /// The entry that is marked, by the ground that is filled with ink.
    fn marked_entry(&self) -> Option<String> {
        let entries = self.window.get_all_by_role(Role::MenuItem);
        let entries: Vec<_> = entries.collect();
        let ink = notedown_gui::theme::palette_for(Theme::Light).ink;
        let is_filled = |place: Rect| {
            let mut shapes = self.window.output().shapes.iter();
            shapes.any(|shape| match &shape.shape {
                egui::Shape::Rect(shape) => shape.fill == ink && shape.rect == place,
                _ => false,
            })
        };
        let marked = entries.iter().find(|entry| is_filled(entry.rect()));
        marked.and_then(|entry| entry.accesskit_node().label())
    }

    fn entry_at(&self, entry: &str) -> Rect {
        self.window
            .get_by_role_and_label(Role::MenuItem, entry)
            .rect()
    }

    /// The keys that a menu shows, with the entry in whose line they are.
    fn shown_keys(&self) -> Vec<(String, &'static str)> {
        let entries = self.window.get_all_by_role(Role::MenuItem);
        let entries: Vec<_> = entries.collect();
        let mut all = Vec::new();
        for entry in entries {
            for keys in ["Return", "F2", SHORT] {
                let mut there = self.painted(keys).into_iter();
                if there.any(|place| entry.rect().contains_rect(place)) {
                    let name = entry.accesskit_node().label().unwrap_or_default();
                    all.push((name, keys));
                }
            }
        }
        all
    }
}

fn keys_of(entries: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    let own = |(entry, keys): &(&str, &'static str)| ((*entry).to_owned(), *keys);
    entries.iter().map(own).collect()
}

#[test]
fn a_menu_of_the_pointer_marks_nothing_until_it_moves() {
    let mut app = App::light(at_home());
    app.right_click("Garden plan.note");
    assert_eq!(app.menu().len(), 6);
    assert_eq!(app.marked_entry(), None);
    // The keys are for the menu.
    assert_eq!(app.focused(), "Row");
    // Return is not for the entry that nobody marked.
    app.key(Key::Enter);
    assert_eq!((app.menu().len(), app.note()), (6, None));
    let rename = app.entry_at("Rename").center();
    app.pointer(rename, None);
    assert_eq!(app.marked_entry().as_deref(), Some("Rename"));
    app.key(Key::ArrowDown);
    assert_eq!(app.marked_entry().as_deref(), Some("Download"));
    app.key(Key::Enter);
    assert_eq!(app.files(), ["download NOTE/Note/Home/Garden plan.note"]);
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn the_arrows_begin_at_an_end_of_a_menu_without_a_mark() {
    for (key, first) in [
        (Key::ArrowDown, "Open"),
        (Key::Home, "Open"),
        (Key::ArrowUp, "Delete"),
        (Key::End, "Delete"),
    ] {
        let mut app = App::light(at_home());
        app.right_click("Garden plan.note");
        app.key(key);
        assert_eq!(app.marked_entry().as_deref(), Some(first), "{key:?}");
        assert_eq!(app.picked().as_deref(), Some("Garden plan.note"));
        app.key(Key::Escape);
        assert!(app.menu().is_empty());
        assert_eq!(app.focused(), "Files and folders");
    }
}

#[test]
fn a_menu_of_the_keys_marks_its_first_entry() {
    let mut app = App::light(at_home());
    app.click("Garden plan.note");
    app.key(Key::Escape);
    app.click("Seeds.pdf");
    app.keys(Modifiers::CTRL, Key::Enter);
    assert_eq!(app.marked_entry().as_deref(), Some("Rename"));
    app.key(Key::Escape);
    let home = app.folder("Home").rect().center();
    app.click_at(home, PointerButton::Primary);
    app.keys(Modifiers::SHIFT, Key::F10);
    assert_eq!(app.marked_entry().as_deref(), Some("Open"));
}

#[test]
fn a_menu_shows_the_keys_that_work_where_it_opened() {
    let mut app = App::light(at_home());
    app.right_click("Garden plan.note");
    let all = [("Open", "Return"), ("Rename", "F2"), ("Delete", SHORT)];
    assert_eq!(app.shown_keys(), keys_of(&all));
    // VoiceOver reads them too.
    let delete = app
        .nodes()
        .find(|(_, node)| node.role() == Role::MenuItem && node.label() == Some("Delete"))
        .and_then(|(_, node)| node.keyboard_shortcut().map(str::to_owned));
    assert_eq!(delete.as_deref(), Some(SHORT));
    app.key(Key::Escape);
    // Nothing deletes a folder of the tree with a key.
    let home = app.folder("Home").rect().center();
    app.click_at(home, PointerButton::Secondary);
    let tree = [("Open", "Return"), ("Rename", "F2")];
    assert_eq!(app.shown_keys(), keys_of(&tree));
    app.key(Key::Escape);
    app.click_at(Pos2::new(700.0, 600.0), PointerButton::Secondary);
    assert!(app.shown_keys().is_empty());
    let mut app = in_bin(Theme::Light, WIDE);
    app.right_click("Balcony.note");
    assert!(app.shown_keys().is_empty());
    // What is off has no key either.
    let mut app = App::light(garden());
    app.change(|state| {
        let locked = Entry {
            writable: false,
            ..file("NOTE/Note/Home/Locked.pdf")
        };
        state.model.folder(HOME, vec![locked]);
        state.model.show(HOME);
    });
    app.right_click("Locked.pdf");
    assert!(app.shown_keys().is_empty());
}

#[test]
fn a_line_stands_before_delete() {
    let mut app = App::light(at_home());
    let rule = notedown_gui::theme::palette_for(Theme::Light).rule;
    for row in ["Garden plan.note", "Seeds.pdf", "Old"] {
        app.right_click(row);
        let names: Vec<_> = app.menu();
        let at = names.iter().position(|name| name == "Delete").unwrap();
        let above = app.entry_at(&names[at - 1]);
        let delete = app.entry_at("Delete");
        assert!(delete.top() > above.bottom(), "{row}");
        let mut shapes = app.window.output().shapes.iter();
        assert!(
            shapes.any(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, stroke } =>
                    stroke.color == rule
                        && points[0].y > above.bottom()
                        && points[0].y < delete.top()
                        && points[0].x >= delete.left()
                        && points[1].x <= delete.right(),
                _ => false,
            }),
            "{row}"
        );
        // The other ones stand close.
        let first = app.entry_at(&names[0]);
        let second = app.entry_at(&names[1]);
        if at > 1 {
            assert_eq!(first.bottom(), second.top());
        }
        app.key(Key::Escape);
    }
}

#[test]
fn a_new_folder_goes_into_the_folder_of_its_menu() {
    let mut app = App::light(at_home());
    app.right_click("Old");
    app.choose_entry("New Folder");
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home/Old".to_owned()));
    app.writes("Older");
    app.key(Key::Enter);
    app.window.run_steps(2);
    assert_eq!(app.files(), ["new folder Older in NOTE/Note/Home/Old"]);
}

#[test]
fn restore_is_for_the_item_of_the_menu() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.right_click("Balcony.note");
    app.change(|state| state.model.click("Timetable.pdf"));
    assert_eq!(app.picked().as_deref(), Some("Timetable.pdf"));
    app.choose_entry("Restore");
    let first = app.files();
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    assert_eq!(first, app.files());
    assert_eq!(first.len(), 1);
}

#[test]
fn the_keys_of_the_list_rest_while_a_menu_is_open() {
    let mut app = App::light(at_home());
    app.click("Seeds.pdf");
    app.right_click("Seeds.pdf");
    app.keys(Modifiers::COMMAND, Key::Backspace);
    app.key(Key::F2);
    app.key(Key::ArrowDown);
    assert!(app.files().is_empty());
    assert_eq!(app.typed(), None);
    assert_eq!(app.picked().as_deref(), Some("Seeds.pdf"));
    assert_eq!(app.menu().len(), 4);
}

/// A click on an entry that is off takes the focus from the menu.
#[test]
fn the_keys_stay_with_a_menu_after_a_click_on_what_is_off() {
    let mut app = App::light(garden());
    app.change(|state| {
        let locked = ["One.pdf", "Two.pdf"].map(|name| Entry {
            writable: false,
            ..file(&format!("{HOME}/{name}"))
        });
        state.model.folder(HOME, locked.into());
        state.model.show(HOME);
    });
    app.right_click("One.pdf");
    let off = app.entry_at("Rename").center();
    app.click_at(off, PointerButton::Primary);
    app.window.run_steps(4);
    app.key(Key::ArrowDown);
    assert_eq!(app.picked().as_deref(), Some("One.pdf"));
    assert_eq!(app.marked_entry().as_deref(), Some("Download"));
}

#[test]
fn a_menu_ends_with_its_account() {
    let mut app = App::light(at_home());
    app.right_click("Seeds.pdf");
    app.leave_account();
    app.window.run_steps(2);
    assert!(app.menu().is_empty());
    app.change(|state| state.model.show(DOCUMENTS));
    app.click("City map.pdf");
    app.key(Key::ArrowDown);
    assert_ne!(app.picked().as_deref(), Some("City map.pdf"));
    assert!(app.files().is_empty());
}
