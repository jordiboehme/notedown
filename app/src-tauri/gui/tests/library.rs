//! The library window: its pictures, its keys, its focus and what VoiceOver knows.
//! `UPDATE_SNAPSHOTS=1` writes the pictures, and then somebody looks at them.

mod common;
#[path = "library/drops.rs"]
mod drops;
/// The library with a small core, the same as in the tests of the model.
#[path = "../../model/tests/common/mod.rs"]
mod facts;
#[path = "library/files.rs"]
mod files;
#[path = "library/info.rs"]
mod info;
#[path = "library/menus.rs"]
mod menus;
#[path = "library/names.rs"]
mod names;
#[path = "library/note_diagrams.rs"]
mod note_diagrams;
#[path = "library/note_large_diagram.rs"]
mod note_large_diagram;
#[path = "library/note_text.rs"]
mod note_text;
#[path = "library/note.rs"]
mod notes;
#[path = "library/questions.rs"]
mod questions;
#[path = "library/search.rs"]
mod searching;

use std::cell::RefCell;
use std::rc::Rc;

use common::{THEMES, cmd, press, window_with_frames_of};
use egui::accesskit::{
    Action as NodeAction, ActionRequest, Node as NodeData, NodeId, Role, Toggled, TreeId,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Theme, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable, by};
use egui_kittest::{Harness, Node, SnapshotResults};
use facts::office::Office;
use facts::window::Window as Model;
use facts::{DAY, HOUR, MINUTE, NOW, Utc, agent, all_read, dir, file, note};
use notedown_app_core::library::{Entry, JobState, LibraryState};
use notedown_app_core::status::Status;
use notedown_app_model::SettingsPage;
use notedown_app_model::command::Command;
use notedown_app_model::library::Memory;
use notedown_app_model::panel::{Known, NewNotes, PanelView, view};
use notedown_app_model::place::At;
use notedown_app_model::rows::Form;
use notedown_app_model::sort::Column;
use notedown_app_model::time::{Clock, LocalTime};
use notedown_gui::icons::Icon;
use notedown_gui::library::{Action, Around, Columns, Commands, LibraryUi, show};
use notedown_gui::metrics;
use notedown_gui::widgets::name_clashes;

const WIDE: Vec2 = vec2(1200.0, 760.0);

struct State {
    model: Model,
    /// The jobs and the bin. What they ask of the core waits in it.
    office: Office,
    /// Where macOS says that the pointer is while files hover.
    pointer: Option<Pos2>,
    ui: LibraryUi,
    status: PanelView,
    now_ms: u64,
    /// How much later each frame is.
    ticks_ms: u64,
    asked: Vec<Action>,
    /// What went to the core.
    log: Vec<String>,
    /// The core does not answer.
    is_slow: bool,
    /// The same of the jobs and the bin.
    files: Vec<String>,
}

/// New as a new window shows it, with more notes than there is room for.
fn many_new() -> Model {
    let mut model = many(400);
    let notes = std::mem::take(&mut model.notes);
    let mut model = Model::with(Memory::default());
    fill(&mut model);
    model.new = notes.iter().map(|note| note.key.clone()).collect();
    model.notes = notes;
    model.bind(false);
    model.act(|library| library.notes_changed(&Default::default()));
    model
}

/// Many folders in the tree, more than there is room for.
fn deep() -> Model {
    let mut model = garden();
    let folders = (10..70).map(|i| dir(&format!("NOTE/Note/Folder {i}")));
    model.folder("NOTE/Note", folders.collect());
    model.bind(false);
    model
}

/// UTC with dates as macOS writes them.
struct Calendar;

impl LocalTime for Calendar {
    fn clock(&self, ms: u64) -> String {
        Utc.clock(ms)
    }

    fn date(&self, ms: u64) -> String {
        self.short_date(ms, true)
    }

    /// The day number of the tests is in December 2026.
    fn short_date(&self, ms: u64, year: bool) -> String {
        const MONTHS: [(&str, u64); 12] = [
            ("Dec", 31),
            ("Nov", 30),
            ("Oct", 31),
            ("Sep", 30),
            ("Aug", 31),
            ("Jul", 31),
            ("Jun", 30),
            ("May", 31),
            ("Apr", 30),
            ("Mar", 31),
            ("Feb", 28),
            ("Jan", 31),
        ];
        let mut before = 20_818_u64.saturating_sub(ms / DAY);
        let mut at = 2026;
        while before >= 365 {
            before -= 365;
            at -= 1;
        }
        for (month, days) in MONTHS {
            if before < days {
                let day = days - before;
                return if year {
                    format!("{day} {month} {at}")
                } else {
                    format!("{day} {month}")
                };
            }
            before -= days;
        }
        unreachable!("a year has 365 days here")
    }

    fn long_date(&self, ms: u64, _clock: Clock) -> String {
        const WHOLE: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let short = self.short_date(ms, true);
        let mut parts = short.split(' ');
        let (day, month) = (parts.next().unwrap(), parts.next().unwrap());
        let whole = WHOLE.iter().find(|whole| whole.starts_with(month));
        format!("{day} {} {}", whole.unwrap(), parts.next().unwrap())
    }

    fn midnight(&self, ms: u64, days: i32) -> u64 {
        Utc.midnight(ms, days)
    }
}

type Shared = Rc<RefCell<State>>;

struct App {
    state: Shared,
    window: Harness<'static>,
}

fn status(change: impl FnOnce(&mut Status)) -> PanelView {
    let mut status = facts::status();
    change(&mut status);
    let known = Known {
        status: Some(&status),
        address: None,
        update: None,
        notes: &NewNotes::read(&all_read(&[]), |_| None),
        quit_asked: false,
        running: &[],
        failed: None,
    };
    view(&known, NOW, &Utc)
}

impl App {
    fn new(theme: Theme, size: Vec2, model: Model) -> Self {
        Self::with_frames_of(0.25, theme, size, model)
    }

    /// Fast enough for two clicks.
    fn quick(model: Model) -> Self {
        Self::with_frames_of(0.05, Theme::Light, WIDE, model)
    }

    fn with_frames_of(seconds: f32, theme: Theme, size: Vec2, model: Model) -> Self {
        let state = Rc::new(RefCell::new(State {
            model,
            office: Office::new(),
            pointer: None,
            ui: LibraryUi::new(Columns::default()),
            status: status(|_| {}),
            now_ms: NOW,
            ticks_ms: 0,
            asked: Vec::new(),
            log: Vec::new(),
            is_slow: false,
            files: Vec::new(),
        }));
        let shared = state.clone();
        let window = window_with_frames_of(seconds, theme, size, move |ui| {
            let state = &mut *shared.borrow_mut();
            state.now_ms += state.ticks_ms;
            let pointer = state.pointer;
            let around = Around {
                now_ms: state.now_ms,
                local: &Calendar,
                status: &state.status,
                pointer: &|_| pointer,
            };
            let mut commands = Commands::default();
            let library = &mut state.model.library;
            let work = &mut state.office.work;
            show(ui, &mut state.ui, library, work, &around, &mut commands);
            state.asked.append(&mut commands.app);
            let files = commands.files.iter();
            state.files.extend(files.map(facts::office::said));
            state.office.held.append(&mut commands.files);
            for command in commands.core {
                state.log.push(facts::window::said(&command));
                if state.is_slow {
                    continue;
                }
                state.model.run(vec![command]);
                ui.ctx().request_repaint();
            }
        });
        Self { state, window }
    }

    fn light(model: Model) -> Self {
        Self::new(Theme::Light, WIDE, model)
    }

    /// Changes something from outside and draws.
    fn change(&mut self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.borrow_mut());
        self.window.run();
    }

    fn model<R>(&self, read: impl FnOnce(&Model) -> R) -> R {
        read(&self.state.borrow().model)
    }

    fn names(&self) -> Vec<String> {
        self.model(Model::names)
    }

    fn picked(&self) -> Option<String> {
        self.model(|model| model.picked().map(str::to_owned))
    }

    fn note(&self) -> Option<String> {
        self.model(|model| model.note().map(str::to_owned))
    }

    fn at(&self) -> At {
        self.model(|model| model.library.place().at().clone())
    }

    /// The node of a row by the start of its words.
    fn row<'a>(&'a self, name: &'a str) -> Node<'a> {
        self.window
            .get_by(|node| node.role() == Role::ListBoxOption && starts(node.label(), name))
    }

    /// The list of the rows. The pages of an open note are a list too.
    fn list(&self) -> Option<Node<'_>> {
        self.window.query_by(|node| {
            node.role() == Role::ListBox && node.label().as_deref() != Some("Pages")
        })
    }

    fn rows(&self) -> Vec<String> {
        let is_page = |row: &String| row.starts_with("Page ") && row.contains(" of ");
        let rows = self
            .window
            .query_all(by().role(Role::ListBoxOption))
            .filter_map(|row| row.accesskit_node().label())
            .filter(|row| !is_page(row));
        rows.map(|row| row.replace('\u{a0}', " ")).collect()
    }

    fn folder<'a>(&'a self, name: &'a str) -> Node<'a> {
        self.window.get_by_role_and_label(Role::TreeItem, name)
    }

    fn click_at(&mut self, at: Pos2, button: PointerButton) {
        self.window.event(Event::PointerMoved(at));
        for pressed in [true, false] {
            self.window.event(Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        self.window.run();
    }

    fn click(&mut self, row: &str) {
        let at = self.row(row).rect().center();
        self.click_at(at, PointerButton::Primary);
        // The next click is not the second one of two.
        self.window.run_steps(4);
    }

    /// In a window with [`App::quick`] frames.
    fn double_click_at(&mut self, at: Pos2) {
        self.window.event(Event::PointerMoved(at));
        for pressed in [true, false, true, false] {
            self.window.event(Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.window.step();
        }
        self.window.run_steps(20);
    }

    fn press(&mut self, name: &str) {
        self.window
            .get_by_role_and_label(Role::Button, name)
            .click();
        self.window.run();
        self.window.run_steps(4);
    }

    /// What the window draws after the pointer rested at a place.
    fn texts_after_a_rest_at(&mut self, at: Pos2) -> Vec<String> {
        self.window.event(Event::PointerMoved(at));
        self.window.run_steps(20);
        let shapes = &self.window.output().shapes;
        let texts = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        });
        texts.collect()
    }

    fn key(&mut self, key: Key) {
        press(&mut self.window, key);
    }

    /// Turns the wheel over the list.
    fn scroll(&mut self, by: f32) {
        self.window
            .event(Event::PointerMoved(Pos2::new(700.0, 400.0)));
        self.window.event(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: Modifiers::NONE,
        });
        self.window.run_steps(20);
    }

    /// The core bound the library for somebody else.
    fn leave_account(&mut self) {
        self.state.borrow_mut().model.leave_for("somebody else");
    }

    /// Where a text is painted.
    fn painted(&self, text: &str) -> Vec<Rect> {
        let shapes = &self.window.output().shapes;
        let places = shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(it) if it.galley.job.text == text => {
                Some(it.galley.rect.translate(it.pos.to_vec2()))
            }
            _ => None,
        });
        places.collect()
    }

    /// The names of the icons left of a text, for each place where it is painted.
    fn icons_before(&self, text: &str) -> Vec<Vec<String>> {
        let textures = self.window.ctx.tex_manager();
        let shapes = &self.window.output().shapes;
        let icons = shapes.iter().filter_map(|shape| {
            let name = textures.read().meta(shape.shape.texture_id())?.name.clone();
            let (icon, _) = name.split_once(' ')?;
            let is_icon = Icon::ALL.iter().any(|one| one.file() == icon);
            is_icon.then(|| (shape.shape.visual_bounding_rect(), icon.to_owned()))
        });
        let icons: Vec<_> = icons.collect();
        let before = |text: Rect| {
            let near = icons.iter().filter(move |(at, _)| {
                at.y_range().contains(text.center().y)
                    && at.right() <= text.left()
                    && at.left() > text.left() - 60.0
            });
            near.map(|(_, icon)| icon.clone()).collect()
        };
        self.painted(text).into_iter().map(before).collect()
    }

    fn has(&self, text: &str) -> bool {
        !self.painted(text).is_empty()
    }

    /// What the window tells macOS of each node.
    fn nodes(&self) -> impl Iterator<Item = (NodeId, &NodeData)> {
        self.window.query_all(by()).map(|node| {
            let node = node.accesskit_node();
            (node.locate().0, node.data())
        })
    }

    fn node(&self, role: Role, name: &str) -> &NodeData {
        let is_it = |node: &NodeData| node.role() == role && node.label() == Some(name);
        let mut nodes = self.nodes().map(|(_, node)| node);
        nodes.find(|node| is_it(node)).expect("the node")
    }

    /// The name of what has the focus, and of the row that it names.
    fn focus(&self) -> (String, Option<String>) {
        let focus = self.window.ctx.memory(|memory| memory.focused());
        let find = |id| self.nodes().find(|(node, _)| *node == id);
        let name = |node: &NodeData| node.label().unwrap_or_default().to_owned();
        let Some((_, node)) = focus.and_then(|id| find(id.accesskit_id())) else {
            return Default::default();
        };
        let row = node.active_descendant().and_then(find);
        (name(node), row.map(|(_, row)| name(row)))
    }

    fn focused(&self) -> String {
        self.focus().0
    }

    /// Where the middle of a picture stands, so that a test sees what scrolled.
    fn rect(&self, row: &str) -> Rect {
        self.row(row).rect()
    }
}

fn starts(label: Option<String>, name: &str) -> bool {
    label.is_some_and(|label| label == name || label.starts_with(&format!("{name}, ")))
}

const TEXTS: &[(&str, &str)] = &[
    (
        "NOTE/Note/Home/Garden plan.note",
        "Two raised beds by the fence.\nTomatoes need the sunny side.",
    ),
    (
        "NOTE/Note/Work/Workshop ideas.note",
        "Start with the question, not with the tool.",
    ),
    (
        "NOTE/Note/Home/Reading list.note",
        "The Left Hand of Darkness, then something short.",
    ),
];

fn changed(mut entry: Entry, size: u64, ms: u64) -> Entry {
    if entry.size.is_some() {
        entry.size = Some(size);
    }
    entry.mtime_ms = ms as i64;
    entry
}

/// The library of the approved pictures.
fn garden() -> Model {
    let memory = Memory {
        open: vec!["NOTE/Note".to_owned()],
        ..Memory::default()
    };
    let mut model = Model::with(memory);
    model.draws = |_, size| {
        let size = size.map(|side| side as usize);
        std::sync::Arc::new(egui::ColorImage::filled(size, egui::Color32::WHITE))
    };
    fill(&mut model);
    model.bind(false);
    model.act(|library| library.notes_changed(&Default::default()));
    model
}

fn fill(model: &mut Model) {
    let texts = TEXTS
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()));
    model.texts = texts.collect();
    let days = |days: u64| NOW - days * DAY;
    model.folders.clear();
    model.folder(
        "NOTE/Note",
        vec![dir("NOTE/Note/Home"), dir("NOTE/Note/Work")],
    );
    model.folder(
        "NOTE/Note/Home",
        vec![
            changed(dir("NOTE/Note/Home/Old"), 0, days(40)),
            changed(file("NOTE/Note/Home/Garden plan.note"), 81_000, NOW),
            changed(file("NOTE/Note/Home/Reading list.note"), 9_000, days(1)),
            changed(file("NOTE/Note/Home/Seeds.pdf"), 1_200_000, days(3)),
        ],
    );
    model.folder("NOTE/Note/Home/Old", vec![]);
    model.folder(
        "NOTE/Note/Work",
        vec![file("NOTE/Note/Work/Workshop ideas.note")],
    );
    let document = |name: &str, size, ago| {
        let path = format!("DOCUMENT/Document/{name}");
        let entry = if name.contains('.') {
            file(&path)
        } else {
            dir(&path)
        };
        changed(entry, size, ago)
    };
    model.folder(
        "DOCUMENT/Document",
        vec![
            document("Manuals", 0, days(15)),
            document("Recipes", 0, days(27)),
            document("Bike repair.pdf", 4_200_000, NOW - 22 * HOUR),
            document("Bread basics.epub", 1_800_000, days(6)),
            document("City map.pdf", 11_600_000, days(16)),
            document("Garden calendar.pdf", 860_000, days(20)),
            document("Knots.epub", 3_100_000, days(29)),
            document("Train times.pdf", 240_000, days(40)),
        ],
    );
    model.folder("DOCUMENT/Document/Manuals", vec![]);
    model.folder("INBOX", vec![]);
    model.folder("EXPORT", vec![]);
    model.notes = vec![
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
        note("Reading list", "NOTE/Note/Home/Reading list.note", days(1)),
    ];
    model.new = model.notes.iter().map(|note| note.key.clone()).collect();
}

fn in_document() -> Model {
    let mut model = garden();
    model.show("DOCUMENT/Document");
    model
}

/// New with the first note open.
fn with_note() -> Model {
    let mut model = garden();
    model.click("Garden plan.note");
    model
}

fn many(count: usize) -> Model {
    let mut model = garden();
    model.notes = (0..count)
        .map(|i| {
            let title = format!("Note {i}");
            let path = format!("NOTE/Note/Home/{title}.note");
            note(&title, &path, NOW - i as u64 * HOUR)
        })
        .collect();
    model.act(|library| library.notes_changed(&Default::default()));
    model.act(|library| library.show(At::All));
    model
}

// The pictures

fn picture(
    results: &mut SnapshotResults,
    name: &str,
    size: Vec2,
    model: fn() -> Model,
    change: impl Fn(&mut App),
) {
    for (theme, ending) in THEMES {
        let mut app = App::new(theme, size, model());
        change(&mut app);
        app.window.snapshot(format!("{name}-{ending}"));
        results.extend_harness(&mut app.window);
    }
}

const SIZES: [(Vec2, &str); 2] = [(WIDE, ""), (metrics::LIBRARY_MIN, "-small")];

#[test]
fn picture_of_the_table() {
    let mut results = SnapshotResults::new();
    for (size, ending) in SIZES {
        picture(
            &mut results,
            &format!("library-table{ending}"),
            size,
            in_document,
            |app| app.click("Bread basics.epub"),
        );
    }
}

#[test]
fn picture_of_the_cards() {
    let mut results = SnapshotResults::new();
    for (size, ending) in SIZES {
        picture(
            &mut results,
            &format!("library-note{ending}"),
            size,
            with_note,
            |_| {},
        );
    }
    picture(
        &mut results,
        "library-note-unfolded",
        metrics::LIBRARY_MIN,
        with_note,
        |app| app.press("Show Sidebar"),
    );
    picture(
        &mut results,
        "library-note-list",
        vec2(1000.0, 620.0),
        with_note,
        |_| {},
    );
}

#[test]
fn picture_of_new_and_of_a_folder_beside_a_note() {
    let mut results = SnapshotResults::new();
    picture(&mut results, "library-new", WIDE, garden, |app| {
        app.key(Key::ArrowDown);
    });
    picture(&mut results, "library-folder-note", WIDE, garden, |app| {
        app.change(|state| state.model.show("NOTE/Note/Home"));
        app.click("Garden plan.note");
        app.key(Key::ArrowUp);
    });
}

#[test]
fn picture_of_what_is_empty_or_loads() {
    let mut results = SnapshotResults::new();
    picture(&mut results, "library-empty", WIDE, garden, |app| {
        app.change(|state| {
            state.model.new.clear();
            state.model.show("INBOX");
        });
    });
    picture(
        &mut results,
        "library-no-new",
        metrics::LIBRARY_MIN,
        garden,
        |app| {
            app.change(|state| {
                state.model.new.clear();
                state.model.notes.clear();
                let read = Default::default();
                state.model.act(|library| library.notes_changed(&read));
            });
        },
    );
    picture(&mut results, "library-loading", WIDE, garden, |app| {
        app.change(|state| {
            state.model.holding = true;
            state.model.show("DOCUMENT/Document");
        });
    });
}

fn fails(app: &mut App) {
    app.change(|state| {
        let model = &mut state.model;
        model.folders.remove("INBOX");
        model.show("INBOX");
        model.act(|library| library.toggle("INBOX"));
    });
}

#[test]
fn picture_of_what_went_wrong() {
    let mut results = SnapshotResults::new();
    picture(
        &mut results,
        "library-error",
        metrics::LIBRARY_MIN,
        garden,
        fails,
    );
    picture(&mut results, "library-not-ready", WIDE, garden, |app| {
        app.change(|state| {
            state.model.show("INBOX");
            state.model.state(LibraryState::LoggedOut);
            state.status = status(facts::token_refused);
        });
    });
    picture(&mut results, "library-notice", WIDE, with_note, |app| {
        app.change(|state| {
            notice(&mut state.model);
            state.status = status(|status| {
                status.agents = vec![agent("Claude", 3), agent("A quite long agent name", 12)];
            });
        });
    });
}

const NOT_SAVED: &str = "Notedown could not save which notes you have seen.";

fn notice(model: &mut Model) {
    model.holding = true;
    model.act(notedown_app_model::library::Library::mark_all_seen);
    let held = std::mem::take(&mut model.held);
    model.holding = false;
    for command in held {
        if let Command::SeenAll(ask) = command {
            model.act(|library| library.seen_all(ask, Err(NOT_SAVED.to_owned())));
        } else {
            model.run(vec![command]);
        }
    }
}

const LONG: &str = "Minutes of the meeting about the garden behind the house and all that \
                    we want to plant there in the next two years";

fn scripts() -> Model {
    let mut model = garden();
    let names = [
        LONG,
        "Müller und Söhne",
        "読書メモと買い物リスト",
        "רשימת קניות לשבת",
        "قائمة التسوق",
        "Ideas 🌱 for spring",
    ];
    let folder = "NOTE/Note/A folder with a name that is too long for the sidebar";
    let entries: Vec<_> = names
        .iter()
        .map(|name| changed(file(&format!("{folder}/{name}.note")), 5_000, NOW - HOUR))
        .collect();
    model.notes = names
        .iter()
        .map(|name| note(name, &format!("{folder}/{name}.note"), NOW - HOUR))
        .collect();
    model.new = vec![model.notes[1].key.clone(), model.notes[3].key.clone()];
    model.folder("NOTE/Note", vec![dir(folder), dir("NOTE/Note/עבודה")]);
    model.folder(folder, entries);
    model.folder("NOTE/Note/עבודה", vec![]);
    model.bind(false);
    model.act(|library| library.notes_changed(&Default::default()));
    model.act(|library| library.show(At::All));
    model
}

#[test]
fn picture_of_names_of_all_kinds() {
    let mut results = SnapshotResults::new();
    let texts = |app: &mut App| {
        for script in ["読", "ש", "ق", "🌱"] {
            notedown_gui::fonts::ensure(&app.window.ctx, script);
        }
        app.change(|state| {
            let paths: Vec<_> = state
                .model
                .notes
                .iter()
                .map(|note| note.path.clone())
                .collect();
            for path in paths {
                let name = path.rsplit('/').next().unwrap().trim_end_matches(".note");
                let text = format!("{name}\nעוד שורה");
                state.model.texts.insert(path, text);
            }
        });
    };
    picture(
        &mut results,
        "library-names",
        metrics::LIBRARY_MIN,
        scripts,
        texts,
    );
    picture(&mut results, "library-names-note", WIDE, scripts, |app| {
        texts(app);
        app.key(Key::ArrowDown);
        app.key(Key::Enter);
    });
}

#[test]
fn picture_of_many_rows() {
    let mut results = SnapshotResults::new();
    picture(
        &mut results,
        "library-many",
        WIDE,
        || many(400),
        |app| {
            for _ in 0..3 {
                app.key(Key::PageDown);
            }
        },
    );
}

// The two forms

#[test]
fn the_table_and_the_cards_have_the_same_order_row_and_place() {
    let mut app = App::light(many(400));
    let all = app.names();
    for _ in 0..4 {
        app.key(Key::PageDown);
    }
    let picked = app.picked().unwrap();
    let name = picked.trim_end_matches(".note").to_owned();
    let before = app.rect(&name);
    app.key(Key::Enter);
    assert_eq!(app.model(|model| model.library.rows().form()), Form::Cards);
    assert_eq!(app.names(), all);
    assert_eq!(app.picked(), Some(picked.clone()));
    let card = app.rect(&name);
    assert!(
        card.top() > metrics::TOP_BAR && card.bottom() <= WIDE.y,
        "{card}"
    );
    assert!(card.height() > before.height());

    app.key(Key::Escape);
    app.key(Key::Escape);
    assert_eq!(app.model(|model| model.library.rows().form()), Form::Table);
    assert_eq!(app.picked(), Some(picked));
    let after = app.rect(&name);
    assert!(
        after.top() > metrics::TOP_BAR && after.bottom() <= WIDE.y,
        "{after}"
    );
}

#[test]
fn only_the_rows_near_the_view_are_there() {
    let app = App::light(many(10_000));
    let rows = app.rows();
    assert!((20..60).contains(&rows.len()), "{}", rows.len());
    let row = app.nodes().find_map(|(_, node)| {
        let row = node.role() == Role::ListBoxOption;
        row.then(|| (node.position_in_set(), node.size_of_set()))
    });
    // How many there are belongs to the list.
    assert_eq!(row, Some((Some(0), None)));
    let list = app.node(Role::ListBox, "All notes");
    assert_eq!(list.size_of_set(), Some(10_000));
}

// The mouse

#[test]
fn a_click_opens_a_note_and_picks_the_rest() {
    let mut app = App::light(garden());
    app.change(|state| state.model.show("NOTE/Note/Home"));
    app.click("Old");
    assert_eq!((app.picked().as_deref(), app.note()), (Some("Old"), None));
    app.click("Seeds.pdf");
    assert_eq!(app.note(), None);
    app.click("Garden plan.note");
    let note = Some("NOTE/Note/Home/Garden plan.note".to_owned());
    assert_eq!(app.note(), note);
    // Beside the note the ending is gone.
    app.click("Seeds.pdf");
    assert_eq!(app.picked().as_deref(), Some("Seeds.pdf"));
    assert_eq!(app.note(), note);
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home".to_owned()));
}

#[test]
fn a_double_click_opens_a_folder() {
    for beside_a_note in [false, true] {
        let mut app = App::quick(if beside_a_note { with_note() } else { garden() });
        app.change(|state| state.model.show("NOTE/Note/Home"));
        app.double_click_at(app.rect("Old").center());
        assert_eq!(app.at(), At::Folder("NOTE/Note/Home/Old".to_owned()));
        assert_eq!(app.note().is_some(), beside_a_note);
    }
}

/// After the first click the list is narrow, and another card can be under the pointer.
#[test]
fn a_double_click_on_a_note_opens_only_that_note() {
    let mut app = App::quick(many(400));
    let y = app.rect("Note 9").center().y;
    app.double_click_at(Pos2::new(metrics::SIDEBAR_W + 100.0, y));
    let note = app.note();
    assert_eq!(note.as_deref(), Some("NOTE/Note/Home/Note 9.note"));
    assert_eq!(app.picked().as_deref(), Some("Note 9.note"));
}

/// After the first click a new list can come, and then something else is under the pointer.
#[test]
fn a_double_click_counts_only_for_the_row_of_its_first_click() {
    let mut app = App::quick(in_document());
    let at = app.rect("City map.pdf").center();
    app.window.event(Event::PointerMoved(at));
    for pressed in [true, false, true, false] {
        app.window.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        app.window.step();
        if !pressed {
            let folders = ["a", "b", "c", "d", "e", "f"];
            let folders = folders.map(|name| dir(&format!("DOCUMENT/Document/{name}")));
            let mut state = app.state.borrow_mut();
            state.model.folder("DOCUMENT/Document", folders.to_vec());
            state.model.bind(false);
            drop(state);
            app.window.step();
            assert!(app.row("e").rect().contains(at));
        }
    }
    app.window.run_steps(20);
    assert_eq!(app.at(), At::Folder("DOCUMENT/Document".to_owned()));
}

#[test]
fn a_held_return_opens_one_thing() {
    let mut app = App::light(garden());
    app.change(|state| state.model.show("NOTE/Note"));
    app.key(Key::Home);
    app.window.event(Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    app.window.run();
    let home = At::Folder("NOTE/Note/Home".to_owned());
    assert_eq!(app.at(), home);
    app.key(Key::Home);
    assert_eq!(app.picked().as_deref(), Some("Old"));
    for _ in 0..3 {
        app.window.event(Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: Modifiers::NONE,
        });
        app.window.run();
    }
    assert_eq!(app.at(), home);
}

#[test]
fn a_right_click_picks_a_row_and_opens_nothing() {
    let mut app = App::light(garden());
    let at = app.rect("Workshop ideas").center();
    app.click_at(at, PointerButton::Secondary);
    assert_eq!(app.picked().as_deref(), Some("Workshop ideas.note"));
    assert_eq!(app.note(), None);
}

#[test]
fn a_click_on_a_head_sorts() {
    let mut app = App::light(in_document());
    app.press("Sort by Size");
    let sort = app.model(|model| model.library.sort());
    assert_eq!((sort.by, sort.ascending), (Column::Size, true));
    app.press("Size, sorted ascending");
    let names = app.names();
    assert_eq!(names[2], "City map.pdf");
    app.window
        .get_by_role_and_label(Role::Button, "Size, sorted descending");
}

#[test]
fn beside_a_note_a_menu_sorts() {
    let mut app = App::light(with_note());
    assert!(app.window.query_by_label("Sort by Name").is_none());
    app.press("Sort");
    let items: Vec<_> = app
        .window
        .query_all(by().role(Role::MenuItemRadio))
        .map(|item| {
            let item = item.accesskit_node();
            (item.label().unwrap(), item.toggled())
        })
        .collect();
    let ticked: Vec<_> = items
        .iter()
        .filter(|item| item.1 == Some(Toggled::True))
        .collect();
    assert_eq!(items.len(), 6);
    assert_eq!(
        (ticked[0].0.as_str(), ticked[1].0.as_str()),
        ("Changed", "Descending")
    );
    app.window
        .get_by_role_and_label(Role::MenuItemRadio, "Name")
        .click();
    app.window.run();
    assert_eq!(app.names()[2], "Workshop ideas.note");
    assert!(app.note().is_some());
}

// The keys

#[test]
fn the_keys_move_in_the_table_and_return_opens() {
    let mut app = App::light(garden());
    app.change(|state| state.model.show("NOTE/Note/Home"));
    assert_eq!(app.focused(), "Files and folders");
    let mut at = |key, name: &str| {
        app.key(key);
        assert_eq!(app.picked().as_deref(), Some(name), "{key:?}");
        assert_eq!(app.note(), None);
    };
    at(Key::ArrowDown, "Old");
    at(Key::ArrowDown, "Garden plan.note");
    at(Key::ArrowUp, "Old");
    at(Key::End, "Seeds.pdf");
    at(Key::Home, "Old");
    at(Key::PageDown, "Seeds.pdf");
    at(Key::PageUp, "Old");
    // No letters.
    at(Key::S, "Old");
    app.key(Key::Enter);
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home/Old".to_owned()));
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn beside_a_note_a_note_opens_when_the_keys_rest() {
    let mut app = App::light(with_note());
    app.key(Key::ArrowDown);
    assert_eq!(app.picked().as_deref(), Some("Workshop ideas.note"));
    let first = Some("NOTE/Note/Home/Garden plan.note".to_owned());
    assert_eq!(app.note(), first);
    app.change(|state| state.now_ms += 149);
    assert_eq!(app.note(), first);
    app.change(|state| state.now_ms += 1);
    let second = "NOTE/Note/Work/Workshop ideas.note";
    assert_eq!(app.note().as_deref(), Some(second));
    // The list has the focus all the time, and names the row.
    let (list, row) = app.focus();
    assert_eq!(list, "New notes");
    assert!(starts(row, "Workshop ideas"));
}

#[test]
fn return_goes_into_the_note_and_escape_back_and_out() {
    let mut app = App::light(with_note());
    app.click("Garden plan");
    app.key(Key::Enter);
    assert_eq!(app.focused(), "Pages");
    app.key(Key::Escape);
    assert_eq!(app.focused(), "New notes");
    assert!(app.note().is_some());
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
    assert_eq!(app.focused(), "New notes");
    assert_eq!(app.picked().as_deref(), Some("Garden plan.note"));
    // Nothing is left to end.
    app.key(Key::Escape);
    assert_eq!(app.focused(), "New notes");
}

#[test]
fn escape_ends_one_thing_in_its_order() {
    let mut app = App::light(with_note());
    cmd(&mut app.window, Key::F);
    assert_eq!(app.focused(), "Search");
    app.window.event(Event::Text("beds".to_owned()));
    app.window.run();
    assert_eq!(search(&app).as_deref(), Some("beds"));

    // A menu goes before the text.
    let field = app.window.get_by_role(Role::SearchInput).rect().center();
    app.click_at(field, PointerButton::Secondary);
    let menu = |app: &App| app.window.query_all(by().role(Role::MenuItem)).count();
    assert!(menu(&app) > 0);
    app.key(Key::Escape);
    assert_eq!(menu(&app), 0);
    assert_eq!(search(&app).as_deref(), Some("beds"));
    assert!(app.note().is_some());

    cmd(&mut app.window, Key::F);
    app.key(Key::Escape);
    assert_eq!(search(&app).as_deref(), Some(""));
    assert_eq!(app.focused(), "Search");
    assert!(app.note().is_some());
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
}

fn search(app: &App) -> Option<String> {
    let field = app
        .window
        .get_by_role_and_label(Role::SearchInput, "Search");
    field.accesskit_node().value()
}

#[test]
fn cmd_f_selects_the_text_from_everywhere() {
    let mut app = App::light(garden());
    cmd(&mut app.window, Key::F);
    for text in ["beds", "seeds"] {
        app.window.event(Event::Text(text.to_owned()));
        app.window.run();
        // The second text takes the place of the first one.
        assert_eq!(search(&app).as_deref(), Some(text));
        app.list().unwrap().focus();
        app.window.run();
        cmd(&mut app.window, Key::F);
    }
}

#[test]
fn a_column_is_dragged_and_escape_takes_it_back() {
    let mut app = App::light(garden());
    let line = Pos2::new(metrics::SIDEBAR_W - 0.5, 300.0);
    let width = |app: &App| app.state.borrow().ui.columns().sidebar;
    app.window.drag_at(line);
    app.window.run();
    app.window.hover_at(line + vec2(40.0, 0.0));
    app.window.run();
    assert!((width(&app) - 260.0).abs() < 1.0, "{}", width(&app));
    app.key(Key::Escape);
    assert_eq!(width(&app), metrics::SIDEBAR_W);
    app.window.drop_at(line + vec2(80.0, 0.0));
    app.window.run();
    assert_eq!(width(&app), metrics::SIDEBAR_W);

    // It has an end on both sides.
    for (to, least) in [(5.0, metrics::SIDEBAR_MIN), (900.0, metrics::SIDEBAR_MAX)] {
        let from = Pos2::new(width(&app) - 0.5, 300.0);
        app.window.drag_at(from);
        app.window.run();
        app.window.hover_at(Pos2::new(to, 300.0));
        app.window.run();
        app.window.drop_at(Pos2::new(to, 300.0));
        app.window.run();
        assert_eq!(width(&app), least);
    }

    let line = app
        .window
        .get_by_role_and_label(Role::Splitter, "Width of the sidebar");
    line.focus();
    app.window.run();
    app.key(Key::ArrowLeft);
    assert_eq!(width(&app), metrics::SIDEBAR_MAX - metrics::SPACE_16);
}

/// The line goes with the note while the button of the mouse is still down.
#[test]
fn a_drag_ends_with_its_line() {
    let mut app = App::light(with_note());
    let width = |app: &App| app.state.borrow().ui.columns().list;
    let line = Pos2::new(metrics::SIDEBAR_W + metrics::LIST_W - 0.5, 300.0);
    app.window.drag_at(line);
    app.window.run();
    let to = line + vec2(60.0, 0.0);
    app.window.hover_at(to);
    app.window.run();
    let wide = width(&app);
    assert!(wide > metrics::LIST_W, "{wide}");
    app.change(|state| state.model.act(|library| library.close_note()));
    app.key(Key::Escape);
    assert_eq!(width(&app), wide);
    app.window.drop_at(to);
    app.window.run();
    app.click("Garden plan");
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
    assert_eq!(width(&app), wide);
}

// The sidebar

#[test]
fn the_tree_goes_by_its_own_keys() {
    let mut app = App::light(garden());
    let tree = app.window.get_by_role_and_label(Role::Tree, "Folders");
    tree.focus();
    app.window.run();
    let on = |app: &App| app.focus().1.unwrap();
    assert_eq!(app.focus(), ("Folders".to_owned(), Some("Note".to_owned())));
    app.key(Key::ArrowRight);
    assert_eq!(on(&app), "Home");
    // The folder is known to have a folder only when it opens.
    app.key(Key::ArrowRight);
    app.key(Key::ArrowRight);
    assert_eq!(on(&app), "Old");
    // It is empty, so there is nothing to open.
    app.key(Key::ArrowRight);
    assert_eq!(on(&app), "Old");
    let old = app.node(Role::TreeItem, "Old");
    assert_eq!(old.is_expanded(), None);
    // Nothing is shown before Return.
    assert_eq!(app.at(), At::New);
    app.key(Key::Enter);
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home/Old".to_owned()));
    app.key(Key::ArrowLeft);
    app.key(Key::ArrowLeft);
    app.key(Key::ArrowLeft);
    assert_eq!(on(&app), "Note");
    app.key(Key::ArrowLeft);
    let home = app.window.query_by_role_and_label(Role::TreeItem, "Home");
    assert!(home.is_none());
    app.key(Key::End);
    assert_eq!(on(&app), "MyStyle");
    assert_eq!(app.focused(), "Folders");
}

/// The keys start from the folder that is shown, also when something else than the tree chose it.
#[test]
fn the_keys_of_the_tree_follow_the_shown_folder() {
    let mut app = App::light(garden());
    app.window
        .get_by_role_and_label(Role::Tree, "Folders")
        .focus();
    app.window.run();
    app.key(Key::End);
    assert_eq!(app.focus().1.as_deref(), Some("MyStyle"));
    app.change(|state| state.model.show("DOCUMENT/Document"));
    assert_eq!(app.focus().1.as_deref(), Some("Document"));
    app.key(Key::ArrowDown);
    assert_eq!(app.focus().1.as_deref(), Some("Inbox"));
    // They stay where they are when no folder is shown.
    app.change(|state| state.model.act(|library| library.show(At::All)));
    assert_eq!(app.focus().1.as_deref(), Some("Inbox"));
}

#[test]
fn a_click_in_the_sidebar_shows_a_place_and_keeps_the_note() {
    let mut app = App::light(with_note());
    app.folder("Document").click();
    app.window.run();
    assert_eq!(app.at(), At::Folder("DOCUMENT/Document".to_owned()));
    assert!(app.note().is_some());
    let tree = app.node(Role::TreeItem, "Document");
    assert_eq!(
        (tree.is_selected(), tree.is_expanded()),
        (Some(true), Some(false))
    );
    app.press("Open Document");
    app.folder("Manuals");
    app.press("Close Document");
    assert!(
        app.window
            .query_by_role_and_label(Role::TreeItem, "Manuals")
            .is_none()
    );
    app.press("All notes, 3");
    assert_eq!(app.at(), At::All);
    assert!(app.note().is_some());
}

#[test]
fn mark_all_as_seen_is_a_button_and_a_menu() {
    let mut app = App::light(garden());
    let at = app
        .window
        .get_by_role_and_label(Role::Button, "New, 3")
        .rect()
        .center();
    app.click_at(at, PointerButton::Secondary);
    app.window
        .get_by_role_and_label(Role::MenuItem, "Mark All as Seen")
        .click();
    app.window.run();
    assert!(app.names().is_empty());
    app.window.get_by_role_and_label(Role::Button, "New");
    let button = app
        .window
        .get_by_role_and_label(Role::Button, "Mark All as Seen");
    assert!(button.accesskit_node().is_disabled());
    app.click_at(at, PointerButton::Secondary);
    assert!(app.window.query_by_role(Role::MenuItem).is_none());

    let mut app = App::light(garden());
    app.press("Mark All as Seen");
    assert!(app.names().is_empty());
}

#[test]
fn the_foot_says_how_it_is_and_opens_the_settings() {
    let mut app = App::light(garden());
    app.window.get_by_label_contains("All in sync, 4");
    app.press("Settings");
    assert_eq!(
        app.state.borrow_mut().asked.split_off(0),
        [Action::OpenSettings(None)]
    );
    app.change(|state| {
        state.status = status(|status| status.agents = vec![agent("Claude", 3)]);
    });
    app.window.get_by_label_contains("Claude: 3");
}

#[test]
fn the_state_at_the_foot_opens_the_small_window() {
    let opens = [Action::OpenSmallWindow];
    let mut app = App::light(garden());
    let state = |app: &App| {
        let is_it = |node: &NodeData| {
            let name = node.label().unwrap_or_default();
            node.role() == Role::Button && name.starts_with("All in sync")
        };
        let node = app
            .nodes()
            .find(|(_, node)| is_it(node))
            .expect("the state");
        node.1.label().unwrap().to_owned()
    };
    let name = state(&app);
    app.press(&name);
    assert_eq!(app.state.borrow_mut().asked.split_off(0), opens);
    let node = app.window.get_by_role_and_label(Role::Button, &name);
    let says = node.accesskit_node().description();
    assert_eq!(says.as_deref(), Some("Opens the small window."));
    // The keyboard comes to it, too.
    let place = node.rect();
    node.focus();
    app.window.run();
    let ring = app.window.output().shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Rect(ring)
            if ring.stroke.width == metrics::FOCUS_LINE && ring.rect.contains_rect(place))
    });
    assert!(ring);
    app.key(Key::Enter);
    assert_eq!(app.state.borrow_mut().asked.split_off(0), opens);
    // It gets a ground under the pointer.
    app.window.event(Event::PointerMoved(place.center()));
    app.window.run();
    let grounds = app.window.output().shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::Shape::Rect(ground) if ground.rect == place && ground.fill.a() > 0)
    });
    assert!(grounds);

    // The second line of a problem has no room here, so VoiceOver and the tooltip have it.
    app.change(|state| state.status = status(facts::ocr_error));
    let entry = app.state.borrow().status.entries[0].clone();
    let (title, more) = (entry.title, entry.text.unwrap());
    let node = app
        .window
        .get_by(|node| node.role() == Role::Button && starts(node.label(), &title));
    let says = node.accesskit_node().description().unwrap();
    assert_eq!(says, format!("{more} Opens the small window."));
    let texts = app.texts_after_a_rest_at(node.rect().center());
    assert!(texts.iter().any(|text| text.contains(&more)), "{texts:?}");
}

#[test]
fn only_an_open_folder_of_the_tree_looks_open() {
    let mut app = App::light(in_document());
    let closed = ["chevron-right", "folder"];
    let open = ["chevron-down", "folder-open"];
    assert_eq!(app.icons_before("Note"), [open]);
    assert_eq!(app.icons_before("Home"), [closed]);
    let toggle = |app: &mut App, path: &str| {
        app.change(|state| state.model.act(|library| library.toggle(path)));
    };
    toggle(&mut app, "NOTE/Note/Home");
    assert_eq!(app.icons_before("Home"), [open]);
    toggle(&mut app, "NOTE/Note/Home");
    assert_eq!(app.icons_before("Home"), [closed]);
    // Open, but no folder is in it that could show.
    toggle(&mut app, "NOTE/Note/Work");
    assert_eq!(app.icons_before("Work"), [["folder"]]);
    // In a list all are closed.
    assert_eq!(app.icons_before("Recipes"), [["folder"]]);
}

// What is not there

#[test]
fn a_library_that_cannot_be_read_says_why_and_helps() {
    let mut app = App::light(garden());
    app.change(|state| state.model.state(LibraryState::LoggedOut));
    assert!(app.window.query_by_role(Role::Tree).is_none());
    // The notes are on this Mac.
    assert_eq!(app.rows().len(), 3);
    app.window
        .get_by_role_and_label(Role::Button, "All notes, 3");
    let buttons = app
        .window
        .query_all_by_role_and_label(Role::Button, "Settings");
    let helps = buttons.min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
    helps.unwrap().click();
    app.window.run();
    let asked = [Action::OpenSettings(Some(SettingsPage::Account))];
    assert_eq!(app.state.borrow().asked, asked);
}

#[test]
fn an_error_of_a_folder_has_a_way_out() {
    let mut app = App::light(garden());
    fails(&mut app);
    let error = "The server does not answer.";
    assert!(app.window.query_all_by_label_contains(error).count() >= 2);
    app.change(|state| state.model.folder("INBOX", vec![file("INBOX/a.pdf")]));
    app.press("Try Again");
    assert_eq!(app.names(), ["a.pdf"]);
    // The button is gone, and the focus is in the list.
    assert_eq!(app.focused(), "Files and folders");
}

#[test]
fn a_notice_stays_until_somebody_says_ok() {
    let mut app = App::light(garden());
    app.change(|state| notice(&mut state.model));
    assert!(app.window.query_all_by_label(NOT_SAVED).count() >= 1);
    // Beside a note the line between the columns ends above it.
    app.click("Garden plan");
    let top = WIDE.y - metrics::FOOT_BAR;
    let line = app.window.get_by_label("Width of the list").rect();
    assert!(line.bottom() <= top, "{line}");
    app.press("OK");
    assert!(app.window.query_by_label(NOT_SAVED).is_none());
}

#[test]
fn only_what_went_wrong_is_read_out() {
    let mut app = App::light(garden());
    let said = |app: &App| {
        let live = app.nodes().filter(|(_, node)| node.live().is_some());
        let live =
            live.map(|(_, node)| node.value().or(node.label()).unwrap_or_default().to_owned());
        live.collect::<Vec<_>>()
    };
    assert_eq!(said(&app), ["", ""]);
    app.key(Key::ArrowDown);
    assert_eq!(said(&app), ["", ""]);
    fails(&mut app);
    assert_eq!(said(&app), ["The server does not answer.", ""]);

    // A window that opens does not know the state yet. That is nothing to say.
    let mut model = Model::with(Memory::default());
    fill(&mut model);
    let mut app = App::light(model);
    app.window.get_by_label("Looking at the library...");
    assert_eq!(said(&app), ["", ""]);
    app.change(|state| state.model.state(LibraryState::LoggedOut));
    assert_eq!(said(&app), ["Log in to see your library.", ""]);
}

// Folding

fn parts(app: &App) -> (bool, bool, bool) {
    let has = |role| app.window.query_by_role(role).is_some();
    let note = app.window.query_by_role_and_label(Role::ListBox, "Pages");
    (has(Role::Tree), app.list().is_some(), note.is_some())
}

#[test]
fn beside_a_note_the_sidebar_folds_first_and_then_the_list() {
    for (width, sidebar, list) in [
        (1100.0, true, true),
        (1099.0, false, true),
        (900.0, false, true),
        (899.0, false, false),
        (880.0, false, false),
    ] {
        let size = vec2(width, 560.0);
        let mut app = App::new(Theme::Light, size, with_note());
        assert_eq!(parts(&app), (sidebar, list, true), "{width}");
        if !sidebar {
            app.press("Show Sidebar");
            assert_eq!(parts(&app), (true, true, true), "{width}");
            // The name of the note is still there as a whole.
            let named = by().role(Role::Heading).label("Garden plan");
            let name = app.window.get(named).rect().width();
            assert!(name >= 70.0, "{width}: {name}");
            app.press("Hide Sidebar");
            assert_eq!(parts(&app), (false, list, true), "{width}");
        }
        app.press("Close");
        assert_eq!(parts(&app), (true, true, false), "{width}");
        assert_eq!(app.focused(), "New notes");
    }
}

/// The title is in one line with the path, right of the buttons of macOS. What has no room beside it
/// stands in a line below.
#[test]
fn beside_a_folded_sidebar_the_title_is_on_top() {
    let size = vec2(1000.0, 620.0);
    let mut app = App::new(Theme::Light, size, with_note());
    let middle = metrics::TOP_BAR * 0.5;
    let heading = |app: &App, name| {
        let title = by().role(Role::Heading).label(name);
        app.window.get(title).rect()
    };
    let button = |app: &App, name| app.window.get_by_role_and_label(Role::Button, name).rect();
    let show = "Show Sidebar";
    let title = heading(&app, "New notes");
    let path = heading(&app, "Garden plan");
    assert!((title.center().y - middle).abs() <= 1.0, "{title}");
    assert!((path.center().y - middle).abs() <= 1.0, "{path}");
    assert!(title.left() > button(&app, show).right(), "{title}");
    // The buttons are below, so the title has all of the line.
    let whole = heading(&App::light(with_note()), "New notes").width();
    assert_eq!(title.width(), whole);
    for name in ["Mark All as Seen", "Sort"] {
        let button = button(&app, name);
        assert!(button.top() >= metrics::TOP_BAR, "{name}: {button}");
        assert!(button.bottom() <= app.rect("Garden plan").top(), "{name}");
    }

    app.change(|state| state.model.act(|library| library.show(At::All)));
    let title = heading(&app, "All notes");
    let sort = button(&app, "Sort");
    assert!((title.center().y - middle).abs() <= 1.0, "{title}");
    assert!((sort.center().y - middle).abs() <= 1.0, "{sort}");
    assert!(title.right() < sort.left());
    let first = app.rect("Garden plan").top();
    assert!(first < metrics::TOP_BAR + metrics::SPACE_12, "{first}");
}

#[test]
fn a_folded_list_gives_its_focus_to_the_note() {
    let mut app = App::new(Theme::Light, metrics::LIBRARY_MIN, garden());
    app.key(Key::ArrowDown);
    app.key(Key::Enter);
    assert_eq!(parts(&app), (false, false, true));
    assert_eq!(app.focused(), "Pages");
    // There is no list to go back to.
    app.key(Key::Escape);
    assert_eq!(app.note(), None);
    assert_eq!(app.focus().0, "New notes");
}

#[test]
fn wide_columns_leave_room_for_the_note() {
    let mut app = App::new(Theme::Light, vec2(1100.0, 560.0), with_note());
    let columns = Columns {
        sidebar: metrics::SIDEBAR_MAX,
        list: metrics::LIST_MAX,
        pages: 0.5,
        ..Columns::default()
    };
    app.change(|state| state.ui = LibraryUi::new(columns));
    let part = |role, name| app.window.get_by_role_and_label(role, name).rect();
    let note = part(Role::ListBox, "Pages").union(part(Role::ScrollView, "Text of the note"));
    assert!(note.width() >= metrics::NOTE_MIN, "{note}");
    assert_eq!(app.state.borrow().ui.columns(), columns);
}

// The path

#[test]
fn a_folder_of_the_path_changes_the_list() {
    // Wide enough for the folder beside the buttons of the note.
    let mut app = App::new(Theme::Light, vec2(1400.0, 760.0), with_note());
    let path = app.window.get_by_role_and_label(Role::Group, "Path");
    assert_eq!(
        path.accesskit_node().value().as_deref(),
        Some("Note / Home / Garden plan")
    );
    app.press("Home");
    assert_eq!(app.at(), At::Folder("NOTE/Note/Home".to_owned()));
    assert_eq!(app.picked().as_deref(), Some("Garden plan.note"));
    assert!(app.note().is_some());
}

#[test]
fn a_long_path_is_cut_on_the_left() {
    let mut model = garden();
    let mut path = "NOTE/Note".to_owned();
    for name in [
        "One long folder name",
        "Two long folder names",
        "Three long folder names",
    ] {
        let next = format!("{path}/{name}");
        model.folder(&path, vec![dir(&next)]);
        path = next;
    }
    model.folder(&path, vec![]);
    let mut app = App::new(Theme::Light, vec2(1080.0, 620.0), model);
    app.change(|state| state.model.show(&path));
    let there = |name| {
        app.window
            .query_by_role_and_label(Role::Button, name)
            .is_some()
    };
    assert!(there("Two long folder names"));
    assert!(!there("One long folder name"));
    let whole = "Note / One long folder name / Two long folder names / Three long folder names";
    let node = app.window.get_by_role_and_label(Role::Group, "Path");
    assert_eq!(node.accesskit_node().value().as_deref(), Some(whole));
}

/// The folder beside the name is cut before it is left out.
#[test]
fn the_last_folder_of_a_path_is_cut_to_the_room_that_is_left() {
    let long = "Plans for the garden behind the house and for the yard in front of it";
    let folder = format!("NOTE/Note/{long}");
    let path = format!("{folder}/Ideas.note");
    let mut model = garden();
    model.folder("NOTE/Note", vec![dir(&folder)]);
    model.folder(&folder, vec![file(&path)]);
    let mut app = App::new(Theme::Light, vec2(1099.0, 620.0), model);
    app.change(|state| state.model.act(|library| library.open_note(&path, None)));
    let name = by().role(Role::Heading).label("Ideas");
    let name = app.window.get(name).rect();
    let cut = app.window.get_by_role_and_label(Role::Button, long).rect();
    assert!(cut.width() >= metrics::PATH_PART_MIN, "{cut}");
    assert!(cut.right() < name.left(), "{cut} {name}");
    let end = app.window.get_by_label("Zoom Out").rect().left();
    assert!(name.right() <= end - metrics::SPACE_12, "{name}");
    assert!(name.right() >= end - metrics::SPACE_24, "{name}");
    assert_eq!(app.painted(long).len(), 1);
    app.texts_after_a_rest_at(cut.center());
    assert_eq!(app.painted(long).len(), 2, "the path and the tooltip");
    app.press(long);
    assert_eq!(app.at(), At::Folder(folder.clone()));

    // A longer name takes its room, until nothing that can be read is left of it.
    let mut is_there = true;
    for more in 1..40 {
        let path = format!("{folder}/{}.note", "Ideas ".repeat(more).trim());
        app.change(|state| state.model.act(|library| library.open_note(&path, None)));
        let cut = app.window.query_by_role_and_label(Role::Button, long);
        is_there = cut.is_some();
        let Some(cut) = cut else { break };
        let width = cut.rect().width();
        assert!(width >= metrics::PATH_PART_MIN, "{width}");
    }
    assert!(!is_there);
}

// The cards

/// Until the text of a card is there its folder keeps the place that it has below two lines.
#[test]
fn a_card_without_a_text_has_its_folder_below_the_name() {
    let folder_below_name = |app: &App| {
        let card = app.rect("Reading list");
        let name = app.painted("Reading list")[0].bottom();
        let folder = app.painted("Home");
        let folder = folder.iter().find(|place| card.contains_rect(**place));
        folder.expect("the folder").top() - name
    };
    let mut model = garden();
    model.texts.insert(TEXTS[2].0.to_owned(), String::new());
    model.holding = true;
    model.click("Garden plan.note");
    let mut app = App::light(model);
    let waits = folder_below_name(&app);
    assert!(waits > metrics::SPACE_24, "{waits}");
    app.change(|state| {
        state.model.holding = false;
        state.model.release();
    });
    let none = folder_below_name(&app);
    assert!((0.0..=metrics::SPACE_8).contains(&none), "{none}");
}

/// The folder is directly below the text, and what is free is at the foot of the card.
#[test]
fn a_card_has_no_hole_below_a_short_text() {
    let mut app = App::light(with_note());
    app.change(|state| {
        let path = TEXTS[2].0.to_owned();
        state.model.texts.insert(path, "One line".to_owned());
        state.model.bind(false);
    });
    let below = |text: &str, card: &str, folder: &str| {
        let card = app.rect(card);
        let inside = |place: &&Rect| card.contains_rect(**place);
        let text = app.painted(text);
        let text = text.iter().find(inside).expect("the text").bottom();
        let folder = app.painted(folder);
        let folder = folder.iter().find(inside).expect("the folder");
        (folder.top() - text, card.bottom() - folder.bottom())
    };
    let (gap, foot) = below("One line", "Reading list", "Home");
    let (same, less) = below(TEXTS[0].1, "Garden plan", "Home");
    assert!((gap - same).abs() < 1.0, "{gap} {same}");
    assert!((0.0..=metrics::SPACE_8).contains(&gap), "{gap}");
    assert!(foot > less + metrics::SPACE_12, "{foot} {less}");
    let heights = ["Reading list", "Garden plan"].map(|card| app.rect(card).height());
    assert_eq!(heights[0], heights[1]);
}

// VoiceOver and the focus

#[test]
fn the_folder_of_the_keys_is_never_out_of_view() {
    let mut app = App::light(deep());
    let tree = app.window.get_by_role_and_label(Role::Tree, "Folders");
    let place = tree.rect();
    tree.focus();
    app.window.run();
    for (key, name) in [(Key::End, "MyStyle"), (Key::Home, "Note")] {
        app.key(key);
        assert_eq!(app.focus().1.as_deref(), Some(name));
        let folder = app.folder(name).rect();
        assert!(place.contains_rect(folder), "{name}: {folder} in {place}");
    }
    // A window that opens again starts at the top.
    app.key(Key::End);
    app.change(|state| {
        state.model = deep();
        state.ui = LibraryUi::new(Columns::default());
    });
    let folder = app.folder("Note").rect();
    assert!(place.contains_rect(folder), "{folder} in {place}");
}

#[test]
fn what_is_cut_shows_as_a_whole_when_the_pointer_rests_on_it() {
    let has = |texts: &[String], text: &str| texts.iter().any(|one| one.contains(text));
    let path = format!("Note / A folder with a name that is too long for the sidebar / {LONG}");
    let mut app = App::new(Theme::Light, metrics::LIBRARY_MIN, scripts());
    let at = app.rect(LONG).center();
    let texts = app.texts_after_a_rest_at(at);
    assert!(has(&texts, &path), "{texts:?}");

    let mut app = App::light(scripts());
    let card =
        format!("NOTE/Note/A folder with a name that is too long for the sidebar/{LONG}.note");
    app.change(|state| {
        let long = "One line that is much longer than the two lines of a card. ".repeat(3);
        state.model.texts.insert(card.clone(), long);
        state.model.act(|library| library.open_note(&card, None));
    });
    let at = app.rect(LONG).center();
    let texts = app.texts_after_a_rest_at(at);
    let whole = "One line that is much longer than the two lines of a card. ".repeat(3);
    let tooltips: Vec<_> = texts.iter().filter(|text| text.contains(&path)).collect();
    assert!(!tooltips.is_empty(), "{texts:?}");
    assert!(
        tooltips.iter().any(|text| text.contains(whole.trim())),
        "{tooltips:?}"
    );
    // The path on top has its folders cut.
    let at = app.window.get_by_role_and_label(Role::Group, "Path").rect();
    let texts = app.texts_after_a_rest_at(at.right_center() - vec2(4.0, 0.0));
    assert!(has(&texts, &path), "{texts:?}");
}

#[test]
fn a_row_says_all_that_can_be_seen() {
    let app = App::light(garden());
    let rows = app.rows();
    assert_eq!(
        rows[0],
        "Garden plan, new note, Note / Home, 3 pages, 14:02"
    );
    let app = App::light(in_document());
    let rows = app.rows();
    assert_eq!(rows[0], "Manuals, folder, 28 Nov, 14:06");
    assert!(
        rows[2].starts_with("Bike repair.pdf, file, 4.2 MB, "),
        "{rows:?}"
    );

    let app = App::light(with_note());
    let card = app.row("Garden plan").accesskit_node();
    assert_eq!(card.is_selected(), Some(true));
    let last = app.row("Reading list").accesskit_node();
    let places = [card.position_in_set(), last.position_in_set()];
    assert_eq!(places, [Some(0), Some(2)]);
    assert_eq!(app.node(Role::ListBox, "New notes").size_of_set(), Some(3));
    let text = "Two raised beds by the fence.\nTomatoes need the sunny side.";
    assert_eq!(card.description().as_deref(), Some(text));
    assert_eq!(
        app.row("Reading list").accesskit_node().is_selected(),
        Some(false)
    );
}

/// A picked row that scrolled away is still the one that the keys start from.
#[test]
fn the_picked_row_has_its_name_also_out_of_view() {
    let mut app = App::light(many(400));
    app.key(Key::ArrowDown);
    let (list, row) = app.focus();
    assert_eq!(list, "All notes");
    assert!(row.as_deref().unwrap().starts_with("Note 0, "), "{row:?}");
    app.scroll(-4_000.0);
    assert!(!starts(app.rows().first().cloned(), "Note 0"));
    assert_eq!(app.focus(), (list, row));
    // It is not painted, and VoiceOver can press it.
    assert!(app.painted("Note 0").is_empty());
    app.row("Note 0").click_accesskit();
    app.window.run();
    assert_eq!(app.note().as_deref(), Some("NOTE/Note/Home/Note 0.note"));
}

#[test]
fn a_press_of_voiceover_on_a_row_opens_the_note() {
    let mut app = App::light(garden());
    let target_node = app.row("Reading list").accesskit_node().locate().0;
    app.window
        .event(Event::AccessKitActionRequest(ActionRequest {
            action: NodeAction::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        }));
    app.window.run();
    assert_eq!(
        app.note().as_deref(),
        Some("NOTE/Note/Home/Reading list.note")
    );
}

#[test]
fn tab_goes_through_the_window_and_comes_back() {
    let mut app = App::light(with_note());
    let mut seen = Vec::new();
    for _ in 0..30 {
        app.key(Key::Tab);
        let now = app.focused();
        if seen.contains(&now) {
            break;
        }
        seen.push(now);
    }
    for name in [
        "New, 3",
        "All notes, 3",
        "Recycle bin",
        "Folders",
        "All in sync, 4\u{a0}min ago",
        "Settings",
        "Sort",
        "Mark All as Seen",
        "New notes",
        "Pages",
        "Text of the note",
        "Divider between pages and text",
        "Show Markdown",
        "Zoom In",
        "Note",
        "Home",
        "More",
        "Info",
        "Close",
        "Search",
        "Width of the sidebar",
        "Width of the list",
    ] {
        assert!(seen.iter().any(|seen| seen == name), "{name}: {seen:?}");
    }
    // Rows and the folders of the tree are no stops.
    assert_eq!(seen.len(), 22, "{seen:?}");
    assert!(name_clashes(&app.window.ctx).is_empty());
}

#[test]
fn the_picked_row_is_never_out_of_view() {
    let mut app = App::light(many(400));
    for _ in 0..40 {
        app.key(Key::ArrowDown);
    }
    let row = app.rect("Note 39");
    // With the ring of the focus around it, and nothing that fades over it.
    assert!(row.bottom() + metrics::SPACE_4 <= WIDE.y, "{row}");
    for shape in &app.window.output().shapes {
        if let egui::Shape::Mesh(mesh) = &shape.shape {
            let place = mesh.calc_bounds();
            // The icons are meshes too.
            let is_wide = place.width() > row.width() * 0.5;
            assert!(!(is_wide && place.intersects(row)), "a fade over the row");
        }
    }
    app.key(Key::Home);
    let row = app.rect("Note 0");
    assert!(row.top() >= metrics::TOP_BAR + metrics::TABLE_HEAD, "{row}");
    app.key(Key::End);
    assert!(app.rect("Note 399").bottom() <= WIDE.y);
}

#[test]
fn a_window_that_opens_again_starts_at_the_top_with_the_focus_in_the_list() {
    let mut app = App::light(many_new());
    app.press("Settings");
    app.window.get_by_role_and_label(Role::ListBox, "New notes");
    app.scroll(-4_000.0);
    assert!(!starts(app.rows().first().cloned(), "Note 0"));
    app.change(|state| {
        state.model = many_new();
        state.ui = LibraryUi::new(Columns::default());
    });
    assert!(starts(app.rows().first().cloned(), "Note 0"));
    let row = app.rect("Note 0");
    assert!(row.top() >= metrics::TOP_BAR + metrics::TABLE_HEAD, "{row}");
    assert_eq!(app.focused(), "New notes");
}

// Another account, and rest

#[test]
fn another_account_takes_all_of_the_old_one_with_it() {
    let mut app = App::light(with_note());
    // What was typed, twice so that there is something to undo.
    cmd(&mut app.window, Key::F);
    for text in ["Garden", " secret"] {
        app.window.event(Event::Text(text.to_owned()));
        app.window.run_steps(8);
    }
    assert_eq!(search(&app).as_deref(), Some("Garden secret"));
    app.state.borrow_mut().model.holding = true;
    app.leave_account();
    // One frame, and no answer of the core yet.
    app.window.step();
    assert_eq!(app.note(), None);
    assert!(app.rows().is_empty());
    for (_, node) in app.nodes() {
        for text in [node.label(), node.value(), node.description()]
            .into_iter()
            .flatten()
        {
            for old in ["Garden", "Workshop", "Reading", "beds", "Home", "Work"] {
                assert!(!text.contains(old), "{text}");
            }
        }
    }
    for shape in &app.window.output().shapes {
        if let egui::Shape::Text(text) = &shape.shape {
            assert!(!text.galley.text().contains("Garden"));
        }
    }
    cmd(&mut app.window, Key::F);
    cmd(&mut app.window, Key::Z);
    assert_eq!(search(&app).as_deref(), Some(""));
}

/// The library binds again also for the same person, for example after a new address.
#[test]
fn the_same_account_keeps_what_was_typed() {
    let mut app = App::light(garden());
    cmd(&mut app.window, Key::F);
    app.window.event(Event::Text("beds".to_owned()));
    app.window.run();
    app.change(|state| state.model.bind(false));
    assert_eq!(search(&app).as_deref(), Some("beds"));
}

#[test]
fn a_window_that_comes_to_the_front_tries_again() {
    let mut app = App::light(garden());
    fails(&mut app);
    app.window.input_mut().focused = false;
    app.window.event(Event::WindowFocused(false));
    app.window.run();
    app.change(|state| state.model.folder("INBOX", vec![file("INBOX/a.pdf")]));
    assert!(app.names().is_empty());
    app.window.input_mut().focused = true;
    app.window.event(Event::WindowFocused(true));
    app.window.run();
    assert_eq!(app.names(), ["a.pdf"]);
}

/// `run` of the harness ends only when egui asks for no frame at once. Later ones count here.
#[test]
fn at_rest_no_frame_is_asked_for_before_a_word_changes() {
    for model in [garden(), in_document(), with_note(), many(5_000)] {
        let next = {
            let mut app = App::light(model);
            app.window.run();
            let output = &app.window.output().viewport_output[&egui::ViewportId::ROOT];
            let due = app.model(|model| model.library.next_change_ms());
            (output.repaint_delay, due)
        };
        match next.1 {
            Some(due) => assert_eq!(next.0.as_millis(), u128::from(due - NOW)),
            None => assert_eq!(next.0, std::time::Duration::MAX),
        }
    }
}

#[test]
fn a_hidden_window_waits_for_nothing() {
    let mut app = App::light(garden());
    app.change(|state| state.model.act(|library| library.visible(false, NOW)));
    let output = &app.window.output().viewport_output[&egui::ViewportId::ROOT];
    assert_eq!(output.repaint_delay, std::time::Duration::MAX);
}

/// The work of a frame without the graphics card: the layout, the nodes for VoiceOver and the
/// triangles. Run it alone:
/// `cargo test --release -p notedown-gui --test library -- --ignored --nocapture what_a_frame`.
#[test]
#[ignore = "a measurement, by hand"]
fn what_a_frame_costs() {
    let files = || {
        let mut model = garden();
        let files = (0..5_000).map(|i| {
            let file = file(&format!("DOCUMENT/Document/A file of some length {i}.pdf"));
            changed(file, 1_000 * i, NOW - (i % 300) * DAY)
        });
        model.folder("DOCUMENT/Document", files.collect());
        model.act(|library| library.show(At::Folder("DOCUMENT/Document".to_owned())));
        model
    };
    let notes = || many(10_000);
    let cards = || {
        let mut model = many(10_000);
        let path = "NOTE/Note/Home/Note 0.note";
        model.act(|library| library.open_note(path, None));
        model
    };
    let results = || searching::large(false);
    let results_beside = || searching::large(true);
    let kinds: [(&str, &dyn Fn() -> Model); 6] = [
        ("5,000 files, table", &files),
        (WITH_JOBS, &files),
        ("10,000 notes, table", &notes),
        ("10,000 notes, cards", &cards),
        ("200 names and 1,000 texts, table", &results),
        ("200 names and 1,000 texts, cards", &results_beside),
    ];
    for (name, model) in kinds {
        for scrolls in [false, true] {
            // Each run draws the same frames. The fastest of each leaves out what other programs of
            // this Mac took, and a frame that is slow by itself stays slow.
            let mut times = frames(model(), scrolls, name == WITH_JOBS);
            for _ in 1..7 {
                let again = frames(model(), scrolls, name == WITH_JOBS);
                for (best, time) in times.iter_mut().zip(again) {
                    *best = time.min(*best);
                }
            }
            times.sort_unstable();
            let at = |share: usize| times[(times.len() - 1) * share / 100];
            println!(
                "{name}, {}: middle {:.2?}, 99 of 100 below {:.2?}, longest {:.2?}",
                if scrolls { "scrolling" } else { "at rest" },
                at(50),
                at(99),
                at(100),
            );
        }
    }
}

const WITH_JOBS: &str = "5,000 files, table, 3,000 jobs and a menu";

/// How long 600 frames take, each with its own time. Answers of the core are not in it.
fn frames(mut model: Model, scrolls: bool, with_jobs: bool) -> Vec<std::time::Duration> {
    let ctx = egui::Context::default();
    notedown_gui::theme::install(&ctx);
    ctx.enable_accesskit();
    let mut ui = LibraryUi::new(Columns::default());
    let mut office = Office::new();
    if with_jobs {
        for id in 0..3_000 {
            let job = facts::office::upload(id, JobState::Failed);
            office.hear(facts::office::failed(job, "The server does not answer."));
        }
        if !office.work.jobs.is_open() {
            office.work.jobs.toggle();
        }
    }
    let status = status(|_| {});
    let mut times = Vec::new();
    for frame in 0..660 {
        // The menu does not open where the wheel turns.
        let opens = with_jobs && (10..12).contains(&frame);
        let pos = if opens {
            Pos2::new(900.0, 200.0)
        } else {
            Pos2::new(400.0, 400.0)
        };
        let mut events = vec![Event::PointerMoved(pos)];
        if opens {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed: frame == 10,
                modifiers: Modifiers::NONE,
            });
        }
        if scrolls {
            events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -90.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            });
        }
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WIDE)),
            time: Some(f64::from(frame) / 60.0),
            events,
            ..Default::default()
        };
        let root = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        root.native_pixels_per_point = Some(2.0);
        let mut commands = Commands::default();
        let around = Around {
            now_ms: NOW,
            local: &Calendar,
            status: &status,
            pointer: &|_| None,
        };
        let start = std::time::Instant::now();
        let mut output = ctx.run_ui(input, |place| {
            let work = &mut office.work;
            show(
                place,
                &mut ui,
                &mut model.library,
                work,
                &around,
                &mut commands,
            );
        });
        let shapes = std::mem::take(&mut output.shapes);
        let triangles = ctx.tessellate(shapes, output.pixels_per_point);
        let time = start.elapsed();
        assert!(!triangles.is_empty());
        output.textures_delta.clear();
        model.run(commands.core);
        // The first ones find the fonts and the first place.
        if frame >= 60 {
            times.push(time);
        }
    }
    if scrolls {
        assert!(model.library.rows().visible().rows.start > 100);
    }
    assert_eq!(egui::Popup::is_any_open(&ctx), with_jobs);
    times
}
