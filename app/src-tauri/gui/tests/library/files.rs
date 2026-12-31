//! Files in the window: the menus, the fields for names, dragging, the line of the jobs and the
//! recycle bin.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notedown_app_core::library::{Ask, Clash, Job, JobState, RecycleItem, RecyclePage, UploadAsk};
use notedown_app_model::bin::BinPage;
use notedown_app_model::file_command::{FileCommand, Sent};
use notedown_app_model::jobs::Asks;
use notedown_app_model::pdfs::SAVES;
use notedown_app_model::rows::RowKind;

use super::facts::office::{change, clash, deleted, failed, upload};
use super::facts::places;
use super::*;

pub(super) const HOME: &str = "NOTE/Note/Home";
pub(super) const DOCUMENTS: &str = "DOCUMENT/Document";

impl App {
    /// What the core was asked for with files since the last look.
    pub(super) fn files(&self) -> Vec<String> {
        std::mem::take(&mut self.state.borrow_mut().files)
    }

    pub(super) fn hear(&mut self, job: Job) {
        self.change(|state| {
            state.office.hear(job);
        });
    }

    /// Time goes by.
    pub(super) fn after(&mut self, ms: u64) {
        self.change(|state| {
            state.now_ms += ms;
            state.office.now += ms;
        });
    }

    pub(super) fn right_click(&mut self, row: &str) {
        let at = self.row(row).rect().center();
        self.click_at(at, PointerButton::Secondary);
    }

    /// The entries of the open menu, those that are off in brackets.
    pub(super) fn menu(&self) -> Vec<String> {
        let items = self
            .nodes()
            .filter(|(_, node)| node.role() == Role::MenuItem);
        items
            .map(|(_, node)| {
                let text = node.label().unwrap_or_default();
                if node.is_disabled() {
                    format!("({text})")
                } else {
                    text.to_owned()
                }
            })
            .collect()
    }

    pub(super) fn choose_entry(&mut self, entry: &str) {
        self.window
            .get_by_role_and_label(Role::MenuItem, entry)
            .click();
        self.window.run();
        self.window.run_steps(4);
    }

    pub(super) fn keys(&mut self, modifiers: Modifiers, key: Key) {
        self.window.key_press_modifiers(modifiers, key);
        self.window.run();
    }

    pub(super) fn writes(&mut self, text: &str) {
        self.window.event(Event::Text(text.to_owned()));
        self.window.run();
    }

    /// What is typed in the field of a name.
    pub(super) fn typed(&self) -> Option<String> {
        self.state.borrow_mut().model.typed()
    }

    pub(super) fn pointer(&mut self, at: Pos2, button: Option<bool>) {
        self.window.event(Event::PointerMoved(at));
        if let Some(pressed) = button {
            self.window.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.window.run_steps(2);
    }

    /// Presses on `from` and goes to `to`, with the button still down.
    pub(super) fn drag(&mut self, from: Pos2, to: Pos2) {
        self.pointer(from, Some(true));
        self.pointer(from + vec2(6.0, 0.0), None);
        self.pointer(to, None);
    }

    /// Files from the Finder over this place.
    pub(super) fn hover(&mut self, at: Pos2) {
        self.state.borrow_mut().pointer = Some(at);
        self.window.input_mut().hovered_files = vec![egui::HoveredFile::default()];
        self.window.run_steps(2);
    }

    pub(super) fn drop(&mut self, names: &[&str]) {
        let input = self.window.input_mut();
        input.hovered_files.clear();
        input.dropped_files = names
            .iter()
            .map(|name| Arc::new(Dropped(PathBuf::from(name))) as _)
            .collect();
        self.window.run_steps(1);
        self.window.run();
    }

    /// How long the window waits for the next frame.
    pub(super) fn rests(&self) -> Duration {
        self.window.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    pub(super) fn has_node(&self, role: Role, name: &str) -> bool {
        self.nodes()
            .any(|(_, node)| node.role() == role && node.label() == Some(name))
    }

    /// Buttons with this word whose description is of `what`.
    pub(super) fn button_of(&self, name: &str, what: &str) -> Rect {
        let is_it = |node: &Node<'_>| {
            let node = node.accesskit_node();
            node.role() == Role::Button
                && node.label().as_deref() == Some(name)
                && node.data().description() == Some(what)
        };
        let mut all = self.window.query_all(by().role(Role::Button));
        all.find(is_it)
            .unwrap_or_else(|| panic!("{name} of {what}"))
            .rect()
    }

    /// The buttons of something new take no press at first, so it waits a little.
    pub(super) fn press_of(&mut self, name: &str, what: &str) {
        self.after(400);
        let at = self.button_of(name, what).center();
        self.click_at(at, PointerButton::Primary);
        self.window.run_steps(4);
    }

    /// The core gives these items for the first page of the bin.
    pub(super) fn bin_has(&mut self, items: &[RecycleItem]) {
        self.change(|state| {
            let held = &mut state.office.held;
            let is_bin = |command: &FileCommand| matches!(command, FileCommand::ListBin(_));
            let at = held.iter().position(is_bin).expect("a page is asked for");
            let FileCommand::ListBin(ask) = held.remove(at) else {
                unreachable!()
            };
            let page = RecyclePage {
                items: items.to_vec(),
                next: None,
            };
            let page = BinPage::new(&ask, page, &places);
            state.office.act(|work| work.bin_listed(ask, Ok(page)));
        });
    }

    /// Whether the question that shows is the one before an upload.
    pub(super) fn asks_of_drop(&self) -> bool {
        let jobs = &mut self.state.borrow_mut().office.work.jobs;
        let asking = jobs.asking().map(|asking| &asking.asks);
        matches!(asking, Some(Asks::Drop(_)))
    }

    /// The core asks before an upload.
    pub(super) fn asks(&mut self, ask: UploadAsk) {
        self.change(|state| {
            let held = &mut state.office.held;
            let is_upload = |command: &FileCommand| matches!(command, FileCommand::Upload(_));
            let at = held.iter().position(is_upload).expect("an upload");
            let FileCommand::Upload(send) = held.remove(at) else {
                unreachable!()
            };
            let sent = Sent {
                drop: 5,
                ask: Some(ask),
            };
            state.office.act(|work| work.uploaded(send, Ok(sent)));
        });
    }
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        unreachable!("the window reads no file")
    }
}

pub(super) fn at_home() -> Model {
    let mut model = garden();
    model.show(HOME);
    model
}

pub(super) fn trash() -> Vec<RecycleItem> {
    let day = |days: u64| (NOW - days * DAY) as i64;
    let item = |path: &str, days, size| RecycleItem {
        size,
        ..deleted(path, day(days))
    };
    vec![
        item("DOCUMENT/Document/Old map.pdf", 0, 2_400_000),
        item("NOTE/Note/Home/Balcony.note", 2, 64_000),
        item("NOTE/Note/Work/Offsite.note", 9, 120_000),
        item("DOCUMENT/Document/Timetable.pdf", 30, 310_000),
    ]
}

pub(super) fn in_bin(theme: Theme, size: Vec2) -> App {
    let mut app = App::new(theme, size, garden());
    app.change(|state| state.model.act(|library| library.show(At::Bin)));
    app.bin_has(&trash());
    app.files();
    app
}

// The menus

#[test]
fn each_row_has_its_menu() {
    let mut app = App::light(at_home());
    app.right_click("Garden plan.note");
    let note = [
        "Open",
        "Save Markdown...",
        "Save as PDF...",
        "Rename",
        "Download",
        "Info",
        "Delete",
    ];
    assert_eq!(app.menu(), note);
    app.key(Key::Escape);
    assert!(app.menu().is_empty());
    assert_eq!(app.focused(), "Files and folders");
    app.right_click("Seeds.pdf");
    assert_eq!(app.menu(), ["Rename", "Download", "Info", "Delete"]);
    app.key(Key::Escape);
    app.right_click("Old");
    let folder = [
        "Open",
        "New Folder",
        "Add Files...",
        "Rename",
        "Info",
        "Delete",
    ];
    assert_eq!(app.menu(), folder);
    app.key(Key::Escape);
    app.click_at(Pos2::new(700.0, 600.0), PointerButton::Secondary);
    assert_eq!(app.menu(), ["New Folder", "Add Files..."]);
}

#[test]
fn a_menu_does_what_it_says_with_what_it_was_opened_for() {
    let mut app = App::light(at_home());
    app.right_click("Seeds.pdf");
    app.choose_entry("Download");
    assert_eq!(app.files(), ["download NOTE/Note/Home/Seeds.pdf"]);
    app.right_click("Garden plan.note");
    // Another row is picked before the entry is chosen.
    app.change(|state| state.model.click("Seeds.pdf"));
    app.choose_entry("Delete");
    assert_eq!(app.files(), ["delete NOTE/Note/Home/Garden plan.note"]);
    app.right_click("Reading list.note");
    app.change(|state| state.model.click("Seeds.pdf"));
    app.choose_entry("Open");
    let note = "NOTE/Note/Home/Reading list.note";
    assert_eq!(app.note().as_deref(), Some(note));
    app.right_click("Old");
    app.choose_entry("Open");
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home/Old".to_owned()));
}

#[test]
fn the_menu_of_a_note_opens_it_and_saves_its_text() {
    let mut app = App::light(at_home());
    app.right_click("Garden plan.note");
    app.choose_entry("Save Markdown...");
    let asked = std::mem::take(&mut app.state.borrow_mut().asked);
    assert!(matches!(&asked[..], [Action::SaveMarkdown(item)]
            if item.path == "NOTE/Note/Home/Garden plan.note" && item.kind == RowKind::Note));
    let said = format!("{asked:?}");
    assert!(!said.contains("Garden"), "{said}");
    app.right_click("Garden plan.note");
    app.choose_entry("Save as PDF...");
    let asked = std::mem::take(&mut app.state.borrow_mut().asked);
    assert!(matches!(&asked[..], [Action::SavePdf(place)]
            if place.file_name() == "Garden plan.pdf"));
    let said = format!("{asked:?}");
    assert!(!said.contains("Garden"), "{said}");
    app.right_click("Garden plan.note");
    app.choose_entry("Open");
    assert_eq!(
        app.note().as_deref(),
        Some("NOTE/Note/Home/Garden plan.note")
    );
}

/// The entries of a row and those of the open note say the same.
#[test]
fn an_entry_of_a_row_that_is_off_says_why() {
    let mut app = App::light(at_home());
    app.right_click("Garden plan.note");
    app.key(Key::Escape);
    app.change(|state| {
        let item = state.model.library.row_menu().unwrap().item.unwrap();
        let work = &mut state.office.work;
        let place = work.ask_pdf(item, &mut Vec::new()).unwrap();
        assert_eq!(work.save_pdf(place, "/x/a.pdf".into()).len(), 1);
    });
    app.right_click("Garden plan.note");
    let node = app.node(Role::MenuItem, "Save as PDF...");
    assert!(node.is_disabled() && node.description() == Some(SAVES));
    let node = app.node(Role::MenuItem, "Save Markdown...");
    assert!(!node.is_disabled() && node.description().is_none());
}

#[test]
fn a_menu_opens_with_the_keys_and_goes_back_to_the_list() {
    let mut app = App::light(at_home());
    // The picked row, and the list without one.
    app.keys(Modifiers::CTRL, Key::Enter);
    assert_eq!(app.menu(), ["New Folder", "Add Files..."]);
    app.key(Key::Escape);
    app.click("Seeds.pdf");
    app.keys(Modifiers::SHIFT, Key::F10);
    assert_eq!(app.focused(), "Rename");
    app.key(Key::ArrowDown);
    assert_eq!(app.focused(), "Download");
    app.key(Key::Enter);
    assert_eq!(app.files(), ["download NOTE/Note/Home/Seeds.pdf"]);
    assert_eq!(app.focused(), "Files and folders");
    assert_eq!(app.picked().as_deref(), Some("Seeds.pdf"));
}

#[test]
fn a_click_with_ctrl_opens_the_menu_and_not_the_note() {
    let mut app = App::light(at_home());
    let at = app.row("Garden plan.note").rect().center();
    app.window.event(Event::ModifiersChanged(Modifiers::CTRL));
    app.window.event(Event::PointerMoved(at));
    for pressed in [true, false] {
        app.window.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::CTRL,
        });
    }
    app.window.run();
    assert_eq!(app.menu().first().map(String::as_str), Some("Open"));
    assert_eq!(app.note(), None);
}

#[test]
fn what_cannot_be_done_is_off_and_the_keys_leave_it_out() {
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
    assert_eq!(app.menu(), ["(Rename)", "Download", "Info", "(Delete)"]);
    for entry in ["Download", "Info", "Info"] {
        app.key(Key::ArrowDown);
        assert_eq!(app.focused(), entry);
    }
    // A click on one that is off does nothing.
    let off = app
        .window
        .get_by_role_and_label(Role::MenuItem, "(Delete)".trim_matches(['(', ')']));
    let at = off.rect().center();
    app.click_at(at, PointerButton::Primary);
    assert!(app.files().is_empty());
    assert_eq!(app.menu().len(), 4);
}

#[test]
fn a_menu_without_anything_to_choose_still_closes() {
    let mut app = App::light(in_document());
    app.change(|state| state.model.state(LibraryState::LoggedOut));
    app.click_at(Pos2::new(700.0, 600.0), PointerButton::Secondary);
    assert_eq!(app.menu(), ["(New Folder)", "(Add Files...)"]);
    app.key(Key::Enter);
    assert!(app.state.borrow().asked.is_empty());
    assert_eq!(app.menu().len(), 2);
    app.key(Key::Escape);
    assert!(app.menu().is_empty());
}

#[test]
fn a_menu_and_a_dragged_name_stay_inside_a_small_window() {
    let size = metrics::LIBRARY_MIN;
    let corner = Pos2::new(size.x - 6.0, size.y - 6.0);
    let window = Rect::from_min_size(Pos2::ZERO, size);
    let long = format!("{LONG}.pdf");
    let mut app = App::new(Theme::Light, size, garden());
    app.change(|state| {
        let files = vec![file(&format!("{DOCUMENTS}/{long}"))];
        state.model.folder(DOCUMENTS, files);
        state.model.show(DOCUMENTS);
    });
    app.click_at(corner, PointerButton::Secondary);
    let entries = app.window.get_all_by_role(Role::MenuItem);
    let places: Vec<_> = entries.map(|entry| entry.rect()).collect();
    assert_eq!(places.len(), 2);
    for place in places {
        assert!(window.contains_rect(place), "{place}");
    }
    app.key(Key::Escape);
    let from = app.rect(&long).center();
    app.drag(from, corner);
    let names = app.painted(&long);
    assert_eq!(names.len(), 2);
    for name in names {
        assert!(window.contains_rect(name), "{name}");
    }
}

#[test]
fn a_folder_of_the_tree_has_its_menu() {
    let mut app = App::light(garden());
    let at = app.folder("Home").rect().center();
    app.click_at(at, PointerButton::Secondary);
    let folder = [
        "Open",
        "New Folder",
        "Add Files...",
        "Rename",
        "Info",
        "Delete",
    ];
    assert_eq!(app.menu(), folder);
    app.key(Key::Escape);
    assert_eq!(app.focused(), "Folders");
    // The same with the keys, for the folder that they are at.
    app.keys(Modifiers::CTRL, Key::Enter);
    assert_eq!(app.menu(), folder);
    app.choose_entry("Add Files...");
    let asked = std::mem::take(&mut app.state.borrow_mut().asked);
    assert!(matches!(&asked[..], [Action::AddFiles(folder)] if folder.path == HOME));
    app.key(Key::Home);
    app.keys(Modifiers::CTRL, Key::Enter);
    assert_eq!(app.menu(), ["New Folder", "Add Files..."]);
}

#[test]
fn a_hit_of_a_search_shows_where_it_is() {
    let mut app = App::light(garden());
    app.change(|state| state.model.act(|library| library.search_for("Seeds")));
    app.change(|state| state.now_ms += 1_000);
    app.right_click("Seeds.pdf");
    let menu = ["Rename", "Download", "Info", "Show in Folder", "Delete"];
    assert_eq!(app.menu(), menu);
    app.choose_entry("Show in Folder");
    assert_eq!(app.at(), At::Folder(HOME.to_owned()));
    assert_eq!(app.picked().as_deref(), Some("Seeds.pdf"));
}

#[test]
fn a_note_without_an_id_is_looked_for_once_when_its_menu_opens() {
    let mut app = App::light(garden());
    app.right_click("Garden plan");
    assert_eq!(app.files(), ["look up NOTE/Note/Home/Garden plan.note"]);
    app.window.run_steps(5);
    assert!(app.files().is_empty());
}

// The bar

#[test]
fn a_folder_has_buttons_for_what_goes_into_it() {
    let mut app = App::light(garden());
    assert!(!app.has_node(Role::Button, "New Folder"));
    app.change(|state| state.model.show(DOCUMENTS));
    app.press("Add Files...");
    let asked = std::mem::take(&mut app.state.borrow_mut().asked);
    assert!(matches!(&asked[..], [Action::AddFiles(folder)] if folder.path == DOCUMENTS));
    app.press("New Folder");
    assert_eq!(app.focused(), "Name of the new folder");
}

// The names

#[test]
fn a_new_folder_gets_its_name_above_the_first_row() {
    let mut app = App::light(in_document());
    let first = app.rect("Manuals");
    app.press("New Folder");
    let field = app.window.get_by_label("Name of the new folder").rect();
    assert!(field.bottom() < app.rect("Manuals").top());
    assert!(first.y_range().contains(field.center().y));
    app.writes("Bills");
    app.key(Key::Enter);
    app.window.run_steps(2);
    assert_eq!(app.files(), [format!("new folder Bills in {DOCUMENTS}")]);
    assert_eq!(app.focused(), "Files and folders");
    assert_eq!(app.rect("Manuals"), first);
}

#[test]
fn the_first_folder_of_an_empty_one_has_a_field_too() {
    let mut app = App::light(garden());
    app.change(|state| state.model.show("INBOX"));
    app.press("New Folder");
    app.writes("Bills");
    app.key(Key::Enter);
    app.window.run_steps(2);
    assert_eq!(app.files(), ["new folder Bills in INBOX"]);
}

#[test]
fn f2_types_a_name_over_the_part_before_the_ending() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.key(Key::F2);
    assert_eq!(app.focused(), "New name");
    app.writes("Town");
    assert_eq!(app.typed().as_deref(), Some("Town.pdf"));
    let row = app.rect("City map.pdf");
    let field = app.window.get_by_label("New name").rect();
    assert!(row.contains_rect(field), "{row} {field}");
    // The keys are for the field and not for the list.
    app.key(Key::Home);
    app.key(Key::Delete);
    assert_eq!(app.typed().as_deref(), Some("own.pdf"));
    assert_eq!(app.picked().as_deref(), Some("City map.pdf"));
    app.key(Key::Enter);
    app.window.run_steps(2);
    let renamed = format!("rename {DOCUMENTS}/City map.pdf to own.pdf");
    assert_eq!(app.files(), [renamed]);
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn escape_drops_a_name_and_a_click_elsewhere_keeps_it() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.key(Key::F2);
    app.writes("Town");
    app.key(Key::Escape);
    assert_eq!((app.typed(), app.files()), (None, vec![]));
    assert_eq!(app.focused(), "Files and folders");
    app.key(Key::F2);
    app.writes("Town");
    app.click("Knots.epub");
    app.window.run_steps(2);
    let renamed = format!("rename {DOCUMENTS}/City map.pdf to Town.pdf");
    assert_eq!(app.files(), [renamed]);
    // Tab leaves it too.
    app.key(Key::F2);
    app.writes("Ties");
    app.key(Key::Tab);
    app.window.run_steps(2);
    let renamed = format!("rename {DOCUMENTS}/Knots.epub to Ties.epub");
    assert_eq!(app.files(), [renamed]);
}

#[test]
fn a_card_and_a_folder_of_the_tree_have_the_field_at_their_name() {
    let mut app = App::light(with_note());
    app.key(Key::F2);
    let field = app.window.get_by_label("New name").rect();
    let card = app.rect("Garden plan");
    assert!(card.contains_rect(field), "{card} {field}");
    assert!(field.center().y < card.center().y);
    app.key(Key::Escape);
    app.files();
    let folder = app.folder("Work").rect();
    app.click_at(folder.center(), PointerButton::Secondary);
    app.choose_entry("Rename");
    let field = app.window.get_by_label("New name").rect();
    assert!(folder.expand(1.0).contains_rect(field), "{folder} {field}");
    app.writes("Office");
    app.key(Key::Enter);
    app.window.run_steps(2);
    let asked = app.files();
    let last = asked.last().map(String::as_str);
    assert_eq!(last, Some("rename NOTE/Note/Work to Office"));
    assert_eq!(app.focused(), "Folders");
}

#[test]
fn a_name_stays_typed_while_its_row_is_out_of_view() {
    let mut app = App::light(garden());
    app.change(|state| {
        let files = (0..200).map(|i| file(&format!("{DOCUMENTS}/File {i:03}.pdf")));
        state.model.folder(DOCUMENTS, files.collect());
        state.model.show(DOCUMENTS);
    });
    app.click("File 003.pdf");
    app.key(Key::F2);
    app.writes("Third");
    app.scroll(-2_000.0);
    assert_eq!(app.typed().as_deref(), Some("Third.pdf"));
    assert_eq!(app.focused(), "New name");
}

#[test]
fn a_name_goes_with_its_account() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    app.key(Key::F2);
    app.writes("Secret");
    app.leave_account();
    app.window.run();
    assert_eq!(app.typed(), None);
    assert!(
        !app.nodes()
            .any(|(_, node)| node.value().is_some_and(|text| text.contains("Secret")))
    );
}

// Deleting

#[test]
fn cmd_backspace_deletes_the_picked_row_only_from_the_list() {
    let mut app = App::light(in_document());
    app.click("City map.pdf");
    cmd(&mut app.window, Key::F);
    cmd(&mut app.window, Key::Backspace);
    assert!(app.files().is_empty());
    app.click("City map.pdf");
    app.key(Key::Backspace);
    assert!(app.files().is_empty());
    let press = |repeat| Event::Key {
        key: Key::Backspace,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::COMMAND,
    };
    app.window.event(press(false));
    app.window.run();
    // A held key does not go on with the next rows.
    for _ in 0..3 {
        app.window.event(press(true));
        app.window.run();
    }
    app.click("Knots.epub");
    app.window.event(press(true));
    app.window.run();
    assert_eq!(app.files(), [format!("delete {DOCUMENTS}/City map.pdf")]);
}

// Dragging

#[test]
fn a_row_is_dragged_onto_a_folder() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    let label = app.painted("City map.pdf");
    // The row and the name beside the pointer.
    assert_eq!(label.len(), 2, "{label:?}");
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    let moved = format!("move {DOCUMENTS}/City map.pdf to {DOCUMENTS}/Recipes");
    assert_eq!(app.files(), [moved]);
    assert_eq!(app.painted("City map.pdf").len(), 1);
}

#[test]
fn a_dragged_note_does_not_open_and_a_click_does() {
    let mut app = App::light(at_home());
    let from = app.rect("Garden plan.note").center();
    app.drag(from, from + vec2(40.0, 2.0));
    app.pointer(from, None);
    app.pointer(from, Some(false));
    app.window.run_steps(4);
    assert_eq!((app.note(), app.files()), (None, vec![]));
    // Also a drag that is so short that egui takes it for a click.
    for pressed in [true, false] {
        let pos = if pressed { from } else { from + vec2(5.0, 0.0) };
        app.window.event(Event::PointerMoved(pos));
        app.window.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        app.window.run_steps(1);
    }
    app.window.run_steps(4);
    assert_eq!((app.note(), app.files()), (None, vec![]));
    app.click("Garden plan.note");
    assert!(app.note().is_some());
    // Beside the note the cards go too, onto a folder of the tree.
    let (from, to) = (
        app.rect("Reading list").center(),
        app.folder("Work").rect().center(),
    );
    let note = app.note();
    app.drag(from, to);
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    let moved = "move NOTE/Note/Home/Reading list.note to NOTE/Note/Work";
    assert_eq!(app.files(), [moved]);
    assert_eq!(app.note(), note);
}

#[test]
fn escape_ends_a_drag_and_nothing_moves() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    app.key(Key::Escape);
    assert_eq!(app.painted("City map.pdf").len(), 1);
    app.pointer(to, Some(false));
    app.window.run_steps(4);
    assert!(app.files().is_empty());
    assert_ne!(app.picked().as_deref(), Some("Recipes"));
}

#[test]
fn a_drag_ends_when_another_app_comes_to_the_front() {
    let mut app = App::light(in_document());
    let (from, to) = (
        app.rect("City map.pdf").center(),
        app.rect("Recipes").center(),
    );
    app.drag(from, to);
    app.window.input_mut().focused = false;
    app.window.run_steps(2);
    app.window.input_mut().focused = true;
    app.pointer(to, Some(false));
    app.window.run_steps(4);
    assert!(app.files().is_empty());
}

#[test]
fn a_closed_folder_of_the_tree_opens_below_a_drag() {
    let mut app = App::light(at_home());
    let (from, to) = (
        app.rect("Seeds.pdf").center(),
        app.folder("Home").rect().center(),
    );
    assert!(
        app.window
            .query_by_role_and_label(Role::TreeItem, "Old")
            .is_none()
    );
    app.drag(from, to);
    assert!(app.rests() <= Duration::from_millis(700));
    app.state.borrow_mut().now_ms += 699;
    app.window.run_steps(2);
    assert!(
        app.window
            .query_by_role_and_label(Role::TreeItem, "Old")
            .is_none()
    );
    app.state.borrow_mut().now_ms += 1;
    app.window.run_steps(4);
    let to = app.folder("Old").rect().center();
    app.pointer(to, None);
    app.pointer(to, Some(false));
    app.window.run_steps(2);
    let moved = "move NOTE/Note/Home/Seeds.pdf to NOTE/Note/Home/Old";
    assert_eq!(app.files(), [moved]);
}

#[test]
fn a_drag_at_the_edge_scrolls_until_the_end() {
    let mut app = App::quick(garden());
    app.change(|state| {
        let mut files: Vec<_> = (0..60)
            .map(|i| file(&format!("{DOCUMENTS}/File {i:03}.pdf")))
            .collect();
        files.push(dir(&format!("{DOCUMENTS}/Zoo")));
        state.model.folder(DOCUMENTS, files);
        state.model.show(DOCUMENTS);
    });
    let from = app.rect("File 001.pdf").center();
    let edge = Pos2::new(from.x, WIDE.y - 10.0);
    app.drag(from, edge);
    app.window.run_steps(30);
    let first = |app: &App| app.model(|model| model.library.rows().visible().rows.start);
    assert!(first(&app) > 0);
    app.window.run_steps(200);
    let end = first(&app);
    // At the end nothing asks for frames any more.
    app.window.run_steps(5);
    assert_eq!(first(&app), end);
    assert_eq!(app.rests(), Duration::MAX);
}

#[test]
fn files_go_into_the_folder_below_the_pointer() {
    let mut app = App::light(in_document());
    let places = [
        (app.rect("Recipes").center(), format!("{DOCUMENTS}/Recipes")),
        (app.rect("City map.pdf").center(), DOCUMENTS.to_owned()),
        (Pos2::new(700.0, 600.0), DOCUMENTS.to_owned()),
        (
            app.folder("Work").rect().center(),
            "NOTE/Note/Work".to_owned(),
        ),
    ];
    for (at, folder) in places {
        app.hover(at);
        app.drop(&["/tmp/a.pdf", "/tmp/b.pdf"]);
        assert_eq!(app.files(), [format!("upload 2 paths to {folder}")], "{at}");
    }
}

#[test]
fn files_beside_a_note_go_into_the_folder_of_its_list() {
    let mut app = App::light(at_home());
    app.click("Garden plan.note");
    let at = app.rect("Reading list").center();
    app.hover(at);
    app.drop(&["/tmp/a.pdf"]);
    assert_eq!(app.files(), [format!("upload 1 paths to {HOME}")]);
}

#[test]
fn a_drop_elsewhere_says_where_files_go() {
    const NO_FOLDER: &str = "Drop the files on a folder.";
    let mut app = App::light(at_home());
    app.click("Garden plan.note");
    let bin = app
        .window
        .get_by_role_and_label(Role::Button, "Recycle bin");
    let places = [
        Pos2::new(900.0, 400.0),
        Pos2::new(900.0, 20.0),
        bin.rect().center(),
        Pos2::new(60.0, WIDE.y - 20.0),
    ];
    for at in places {
        app.hover(at);
        app.drop(&["/tmp/a.pdf"]);
        assert!(app.files().is_empty(), "{at}");
        assert_eq!(
            app.model(|model| model.library.notice().map(str::to_owned))
                .as_deref(),
            Some(NO_FOLDER),
            "{at}"
        );
        app.press("OK");
    }
    // The lists of notes and the results are no folders.
    app.change(|state| state.model.act(|library| library.show(At::All)));
    app.key(Key::Escape);
    app.hover(Pos2::new(700.0, 200.0));
    app.drop(&["/tmp/a.pdf"]);
    assert!(app.files().is_empty());
    assert!(app.has(NO_FOLDER));
}

/// The restore of the item in the bin runs into a name that is taken.
pub(super) fn is_taken(app: &mut App) {
    app.change(|state| {
        let question = Clash {
            name: "Balcony.note".to_owned(),
            existing: "Balcony.note".to_owned(),
            can_replace: false,
        };
        let job = Job {
            text: Some("There is already a \u{201c}Balcony.note\u{201d} in Home.".to_owned()),
            question: Some(question),
            label: "Balcony.note".to_owned(),
            ..change(9, JobState::Asking)
        };
        state.office.ends(job, None);
    });
}

/// How many rings of the focus are painted.
pub(super) fn rings(app: &App) -> usize {
    let shapes = app.window.output().shapes.iter();
    let is_ring = |shape: &egui::Shape| {
        matches!(shape, egui::Shape::Rect(rect)
            if rect.stroke.width == metrics::FOCUS_LINE && rect.fill == egui::Color32::TRANSPARENT)
    };
    shapes.filter(|shape| is_ring(&shape.shape)).count()
}

#[test]
fn hovering_marks_the_folder_and_asks_for_frames_only_while_it_lasts() {
    let mut app = App::light(in_document());
    assert_eq!(app.rests(), app_rest(&app));
    let before = rings(&app);
    let at = app.rect("Recipes").center();
    app.hover(at);
    assert_eq!(rings(&app), before + 1);
    // egui asks for them, also after all that moved has come to its end.
    app.window.run_steps(30);
    assert!(
        app.rests() <= Duration::from_millis(50),
        "{:?}",
        app.rests()
    );
    // macOS tells no move, so the window looks itself.
    app.state.borrow_mut().pointer = Some(Pos2::new(900.0, 20.0));
    app.window.run_steps(1);
    assert_eq!(rings(&app), before);
    app.window.input_mut().hovered_files.clear();
    app.window.run_steps(2);
    assert_eq!(app.rests(), app_rest(&app));
}

/// What the lists and the jobs wait for, and nothing else.
pub(super) fn app_rest(app: &App) -> Duration {
    let mut state = app.state.borrow_mut();
    let state = &mut *state;
    let due = [
        state.model.library.next_change_ms(),
        state.office.work.next_change_ms(),
    ];
    let due = due.into_iter().flatten().min();
    due.map_or(Duration::MAX, |due| {
        Duration::from_millis(due.saturating_sub(state.now_ms))
    })
}

#[test]
fn a_folder_of_the_tree_opens_below_files_too() {
    let mut app = App::light(garden());
    let at = app.folder("Home").rect().center();
    app.hover(at);
    app.state.borrow_mut().now_ms += 700;
    app.window.run_steps(3);
    let at = app.folder("Old").rect().center();
    app.hover(at);
    app.drop(&["/tmp/a.pdf"]);
    assert_eq!(app.files(), ["upload 1 paths to NOTE/Note/Home/Old"]);
}

// The jobs

pub(super) fn running(id: u64, label: &str, share: u64) -> Job {
    Job {
        label: label.to_owned(),
        done: share * 10,
        ..upload(id, JobState::Running)
    }
}

#[test]
fn one_line_says_what_runs_and_cancels_it() {
    let mut app = App::light(in_document());
    let list = app.rect("Train times.pdf");
    app.hear(running(1, "Star chart.pdf", 40));
    assert!(app.has("Star chart.pdf"));
    assert!(app.has_node(Role::ProgressIndicator, "Star chart.pdf"));
    assert_eq!(app.rect("Train times.pdf"), list);
    assert!(!app.has_node(Role::Button, "Show All"));
    app.press_of("Cancel", "Star chart.pdf");
    assert_eq!(app.files(), ["cancel 1"]);
}

#[test]
fn a_failed_upload_stays_with_retry() {
    let mut app = App::light(in_document());
    app.hear(failed(
        running(1, "Star chart.pdf", 40),
        "The server does not answer.",
    ));
    app.after(60_000);
    assert!(app.has("The server does not answer."));
    assert_eq!(app.rests(), app_rest(&app));
    app.press_of("Retry", "Star chart.pdf");
    assert_eq!(app.files(), ["retry 1"]);
}

#[test]
fn a_change_that_waits_can_be_cancelled_and_is_gone() {
    let mut app = App::light(in_document());
    app.hear(change(3, JobState::Waiting));
    assert!(app.has("file 3.pdf"));
    // A waiting job does not tick.
    assert_eq!(app.rests(), app_rest(&app));
    assert!(app.rests() > Duration::from_secs(5));
    app.press_of("Cancel", "file 3.pdf");
    assert_eq!(app.files(), ["cancel 3"]);
    app.hear(change(3, JobState::Cancelled));
    assert!(!app.has_node(Role::Button, "Cancel"));
    app.after(6_000);
    assert!(!app.has("file 3.pdf"));
}

#[test]
fn a_finished_row_goes_after_its_time_and_then_nothing_ticks() {
    let mut app = App::light(in_document());
    app.hear(running(1, "Star chart.pdf", 40));
    app.hear(Job {
        label: "Star chart.pdf".to_owned(),
        ..upload(1, JobState::Done)
    });
    assert!(app.has("Star chart.pdf"));
    assert!(app.rests() <= Duration::from_secs(6));
    app.after(6_000);
    assert!(!app.has("Star chart.pdf"));
    assert_eq!(app.rests(), app_rest(&app));
    assert!(app.rests() > Duration::from_secs(5));
}

#[test]
fn a_question_opens_the_list() {
    let mut app = App::light(in_document());
    app.hear(running(1, "Star chart.pdf", 40));
    app.hear(clash(upload(2, JobState::Asking), true));
    assert!(app.has_node(Role::Heading, "Jobs"));
    assert_eq!(app.rests(), app_rest(&app));
    app.press_of("Keep both", "file 2.pdf");
    assert_eq!(app.files(), ["keep both 2"]);
}

#[test]
fn an_answer_counts_for_all_files_of_the_drop_with_the_tick() {
    let mut app = App::light(in_document());
    for id in 1..4 {
        app.hear(clash(upload(id, JobState::Asking), true));
    }
    let tick = app
        .window
        .get_all_by_role_and_label(Role::CheckBox, "Do this for all files of this drop");
    let at = tick.map(|tick| tick.rect()).next().unwrap().center();
    app.after(400);
    app.click_at(at, PointerButton::Primary);
    app.window.run_steps(4);
    app.press_of("Skip", "file 1.pdf");
    assert_eq!(app.files(), ["skip 1", "skip 2", "skip 3"]);
}

#[test]
fn all_jobs_open_and_close() {
    let mut app = App::light(in_document());
    app.hear(running(1, "Star chart.pdf", 40));
    app.hear(failed(running(2, "Moon.pdf", 10), "It is too large."));
    app.hear(failed(running(3, "Sun.pdf", 10), "It is too large."));
    app.press("Show All");
    assert!(app.has_node(Role::Heading, "Jobs"));
    assert!(app.has("Moon.pdf") && app.has("Star chart.pdf"));
    app.press("Retry all");
    assert_eq!(app.files(), ["retry 2", "retry 3"]);
    app.press("Show Less");
    assert!(!app.has_node(Role::Heading, "Jobs"));
}

#[test]
fn thousands_of_jobs_draw_only_what_can_be_seen() {
    let mut app = App::light(in_document());
    app.change(|state| {
        for id in 0..3_000 {
            state
                .office
                .hear(failed(upload(id, JobState::Failed), "No."));
        }
    });
    if !app.has_node(Role::Heading, "Jobs") {
        app.press("Show All");
    }
    let retries = app
        .window
        .query_all_by_role_and_label(Role::Button, "Retry")
        .count();
    assert!((1..12).contains(&retries), "{retries}");
}

pub(super) fn many_files() -> UploadAsk {
    UploadAsk {
        ask: Ask::Many,
        text: "Upload 1,200 files to Document?".to_owned(),
    }
}

/// With files dropped on the shown folder and the question of the core.
pub(super) fn asked_app(theme: Theme, size: Vec2) -> App {
    let mut app = App::new(theme, size, in_document());
    let at = app.rect("City map.pdf").center();
    app.hover(at);
    app.drop(&["/tmp/a"]);
    app.files();
    app.asks(many_files());
    app
}

#[test]
fn a_question_before_an_upload_has_the_safe_answer_for_return() {
    let mut app = asked_app(Theme::Light, WIDE);
    assert!(app.asks_of_drop());
    assert_eq!(app.focused(), "Cancel");
    assert_eq!(app.rests(), app_rest(&app));
    app.after(400);
    app.key(Key::Enter);
    assert!(!app.files().iter().any(|line| line.starts_with("upload")));
    assert!(!app.asks_of_drop());
}

#[test]
fn a_question_before_an_upload_does_not_take_the_keys_of_who_types() {
    let mut app = App::light(in_document());
    let at = app.rect("City map.pdf").center();
    app.hover(at);
    app.drop(&["/tmp/a"]);
    app.click("Knots.epub");
    app.key(Key::F2);
    app.asks(many_files());
    app.writes("Ties");
    assert_eq!(app.typed().as_deref(), Some("Ties.epub"));
    assert_eq!(app.focused(), "New name");
    // Escape is for the field, and the question stays.
    app.key(Key::Escape);
    assert_eq!(app.typed(), None);
    assert!(app.asks_of_drop());
}

#[test]
fn a_question_outlives_its_window() {
    let mut app = asked_app(Theme::Light, WIDE);
    app.change(|state| {
        state.ui = LibraryUi::new(Columns::default());
        state.model = in_document();
    });
    assert!(
        app.nodes()
            .any(|(_, node)| node.role() == Role::AlertDialog)
    );
}

// The recycle bin

#[test]
fn the_bin_is_a_place_with_restore_and_empty() {
    let mut app = App::light(with_note());
    app.press("Recycle bin");
    assert_eq!((app.at(), app.note()), (At::Bin, None));
    app.bin_has(&trash());
    let files = app.files();
    assert_eq!(files, ["bin first"]);
    let rows = app.rows();
    assert!(rows[0].starts_with("Old map.pdf"), "{rows:?}");
    app.press_of("Restore", "Balcony.note");
    let restore = app.files();
    assert_eq!(restore.len(), 1);
    assert!(
        restore[0].ends_with("/NOTE/Note/Home/Balcony.note"),
        "{restore:?}"
    );
    let busy = app
        .window
        .get_by_role_and_label(Role::Button, "Restoring...");
    assert!(busy.accesskit_node().is_disabled());
    // It has the same in its menu, and for the keys.
    app.right_click("Offsite.note");
    assert_eq!(app.menu(), ["Restore"]);
    app.key(Key::ArrowDown);
    app.key(Key::Enter);
    assert!(app.files()[0].ends_with("/NOTE/Note/Work/Offsite.note"));
}

#[test]
fn a_restore_into_a_taken_place_asks_for_a_name_in_its_row() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    app.files();
    is_taken(&mut app);
    assert_eq!(app.focused(), "Another name");
    let field = app.window.get_by_label("Another name").rect();
    assert!(app.rect("Balcony.note").contains_rect(field));
    app.writes("Terrace");
    app.key(Key::Enter);
    let asked = app.files();
    assert!(
        asked
            .iter()
            .any(|line| line.ends_with("to NOTE/Note/Home/Terrace.note")),
        "{asked:?}"
    );
}

#[test]
fn a_restore_asks_in_its_job_when_the_bin_is_not_shown() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    app.press("New, 3");
    app.files();
    is_taken(&mut app);
    let field = app.window.get_by_label("Another name").rect();
    assert!(field.top() > app.rect("Garden plan").bottom());
    // It is one field, in the row of the job. In the bin it moves to the row of the item.
    app.press("Recycle bin");
    let field = app.window.get_by_label("Another name").rect();
    assert!(app.rect("Balcony.note").contains_rect(field));
    app.press("New, 3");
    let field = app.window.get_by_label("Another name").rect().center();
    app.click_at(field, PointerButton::Primary);
    app.keys(Modifiers::COMMAND, Key::A);
    app.writes("Terrace.note");
    app.after(400);
    app.key(Key::Enter);
    let asked = app.files();
    assert!(
        asked
            .iter()
            .any(|line| line.ends_with("to NOTE/Note/Home/Terrace.note")),
        "{asked:?}"
    );
}

#[test]
fn a_small_window_has_room_for_names_in_the_bin() {
    let width = |size| in_bin(Theme::Light, size).painted("Timetable.pdf")[0].width();
    assert_eq!(width(metrics::LIBRARY_MIN), width(WIDE));
}

#[test]
fn the_field_of_a_restore_leaves_room_for_the_reason() {
    let width = |size| {
        let mut app = in_bin(Theme::Light, size);
        app.press_of("Restore", "Balcony.note");
        is_taken(&mut app);
        let field = app.window.get_by_label("Another name").rect();
        field.width()
    };
    assert_eq!(width(WIDE), metrics::FIELD_W);
    let small = width(metrics::LIBRARY_MIN);
    assert!((metrics::SHORT_FIELD_W..metrics::FIELD_W).contains(&small));
}

#[test]
fn the_jobs_take_at_most_half_of_a_low_window() {
    let size = metrics::LIBRARY_MIN;
    let mut app = asked_app(Theme::Light, size);
    app.change(|state| {
        for id in 1..=20 {
            let job = clash(upload(id, JobState::Asking), true);
            state.office.hear(job);
        }
    });
    app.window.run_steps(4);
    let head = app.window.get_by_role_and_label(Role::Heading, "Jobs");
    assert!(head.rect().top() >= size.y * 0.5, "{}", head.rect());
}

#[test]
fn escape_ends_the_name_of_a_restore() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press_of("Restore", "Balcony.note");
    is_taken(&mut app);
    app.key(Key::Escape);
    assert!(app.window.query_by_label("Another name").is_none());
    assert_eq!(app.at(), At::Bin);
    assert_eq!(app.focused(), "Recycle bin");
}

#[test]
fn return_never_empties_the_bin() {
    let mut app = in_bin(Theme::Light, WIDE);
    app.press("Empty Recycle Bin");
    assert_eq!(app.focused(), "Cancel");
    assert_eq!(app.rests(), app_rest(&app));
    app.key(Key::Enter);
    assert!(app.files().is_empty());
    assert!(app.state.borrow().office.work.bin.question().is_none());
    app.press("Empty Recycle Bin");
    app.key(Key::Escape);
    assert!(app.files().is_empty());
    assert!(app.state.borrow().office.work.bin.question().is_none());
    assert_eq!(app.at(), At::Bin);
    app.press("Empty Recycle Bin");
    app.press("Empty");
    assert_eq!(app.files(), ["empty"]);
}

#[test]
fn an_empty_bin_has_nothing_to_empty() {
    let mut app = App::light(garden());
    app.change(|state| state.model.act(|library| library.show(At::Bin)));
    app.bin_has(&[]);
    let button = app
        .window
        .get_by_role_and_label(Role::Button, "Empty Recycle Bin");
    assert!(button.accesskit_node().is_disabled());
}

// The order of Escape and the focus

#[test]
fn all_of_it_works_with_the_keys_alone() {
    let mut app = App::light(in_document());
    app.hear(failed(
        running(1, "Star chart.pdf", 40),
        "The server does not answer.",
    ));
    let mut seen = Vec::new();
    for _ in 0..40 {
        app.key(Key::Tab);
        let name = app.focused();
        if seen.contains(&name) {
            break;
        }
        seen.push(name);
    }
    for name in [
        "New Folder",
        "Add Files...",
        "Retry",
        "Folders",
        "Files and folders",
        "Recycle bin",
    ] {
        assert!(seen.iter().any(|seen| seen == name), "{name} in {seen:?}");
    }
    assert!(name_clashes(&app.window.ctx).is_empty());
}

#[test]
fn a_failure_is_read_out_and_progress_is_not() {
    let mut app = App::light(in_document());
    let said = |app: &App| {
        let live = app.nodes().filter(|(_, node)| node.live().is_some());
        let said =
            live.map(|(_, node)| node.value().or(node.label()).unwrap_or_default().to_owned());
        said.last().unwrap()
    };
    app.hear(running(1, "Star chart.pdf", 40));
    assert_eq!(said(&app), "");
    app.hear(failed(running(1, "Star chart.pdf", 40), "It is too large."));
    assert_eq!(said(&app), "Star chart.pdf: It is too large.");
}

// The pictures

pub(super) fn picture_of(results: &mut SnapshotResults, name: &str, make: impl Fn(Theme) -> App) {
    for (theme, ending) in THEMES {
        let mut app = make(theme);
        app.window.snapshot(format!("{name}-{ending}"));
        results.extend_harness(&mut app.window);
    }
}

#[test]
fn picture_of_a_folder_with_a_job() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-files", |theme| {
        let mut app = App::new(theme, WIDE, in_document());
        app.click("Bread basics.epub");
        app.hear(running(1, "Star chart.pdf", 40));
        app
    });
}

#[test]
fn picture_of_a_menu() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-menu", |theme| {
        let mut app = App::new(theme, WIDE, at_home());
        app.right_click("Garden plan.note");
        app
    });
    picture_of(&mut results, "library-menu-keys", |theme| {
        let mut app = App::new(theme, WIDE, at_home());
        app.click("Seeds.pdf");
        app.keys(Modifiers::CTRL, Key::Enter);
        app
    });
}

#[test]
fn picture_of_the_fields_for_a_name() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-name-field", |theme| {
        let mut app = App::new(theme, WIDE, in_document());
        app.click("City map.pdf");
        app.key(Key::F2);
        app
    });
    picture_of(&mut results, "library-name-new", |theme| {
        let mut app = App::new(theme, metrics::LIBRARY_MIN, in_document());
        app.press("New Folder");
        app
    });
    picture_of(&mut results, "library-name-card", |theme| {
        let mut app = App::new(theme, WIDE, with_note());
        app.key(Key::F2);
        app
    });
}

#[test]
fn picture_of_a_drag() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-drag", |theme| {
        let mut app = App::new(theme, WIDE, in_document());
        let (from, to) = (
            app.rect("City map.pdf").center(),
            app.rect("Recipes").center(),
        );
        app.drag(from, to);
        app
    });
}

#[test]
fn picture_of_the_bin() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-bin-question", |theme| {
        let mut app = in_bin(theme, WIDE);
        app.click("Balcony.note");
        app.press("Empty Recycle Bin");
        app
    });
    picture_of(&mut results, "library-bin-restore", |theme| {
        let mut app = in_bin(theme, metrics::LIBRARY_MIN);
        app.press_of("Restore", "Balcony.note");
        is_taken(&mut app);
        app
    });
}

/// Long names, names from the right and pictures in names.
#[test]
fn picture_of_jobs_of_all_kinds_beside_a_note() {
    let mut results = SnapshotResults::new();
    picture_of(&mut results, "library-files-names", |theme| {
        let mut app = App::new(theme, metrics::LIBRARY_MIN, with_note());
        for script in ["ש", "🌱"] {
            notedown_gui::fonts::ensure(&app.window.ctx, script);
        }
        let names = [
            &format!("{LONG}.pdf"),
            "רשימת קניות לשבת.pdf",
            "Ideas 🌱 for spring.pdf",
        ];
        for (id, name) in (1..).zip(names) {
            app.hear(failed(running(id, name, 10), "The server does not answer, and Notedown does not know why. Look into the log of the server."));
        }
        app.press("Show All");
        app
    });
}
