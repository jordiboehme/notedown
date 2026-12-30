//! The library as a whole: what a click, a key or a message of the core does. The names L3 to L48
//! are the ones of the feature list.

mod common;

use std::collections::BTreeMap;

use common::{MINUTE, NOW, Utc, dir, file, folder_read, listed, note, notes_read};
use notedown_app_core::library::{
    Entry, EntryKind, LibraryError, LibraryEvent, LibraryState, RecycleItem, StateView,
};
use notedown_app_core::notes::{NOTES_NOT_READ, NoteSummary, NotesChanged, SEEN_NOT_SAVED};
use notedown_app_core::notify::LibraryAt;
use notedown_app_model::SettingsPage;
use notedown_app_model::actions::{Action, MenuItem};
use notedown_app_model::command::Command;
use notedown_app_model::first_lines::ASKED_AT_ONCE;
use notedown_app_model::library::{Focus, Library, Memory, News, OPEN_AFTER_MS};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::place::{At, Block, Change};
use notedown_app_model::rows::{BinRead, Form, Heights, Move, RowId};
use notedown_app_model::sort::{Column, ListKind, Sort, Sorts};

const PAGE: usize = 100;

/// The window with a core that answers at once, unless a test holds an answer back.
struct Window {
    library: Library,
    /// Folders with their files. A folder that is not in here cannot be listed.
    folders: BTreeMap<String, Vec<Entry>>,
    notes: Vec<NoteSummary>,
    new: Vec<String>,
    /// What was asked, for the tests.
    log: Vec<String>,
    revision: u64,
    held: Vec<Command>,
    holding: bool,
}

impl Window {
    fn with(memory: Memory) -> Self {
        let (library, first) = Library::new(memory);
        let mut w = Self {
            library,
            folders: BTreeMap::new(),
            notes: Vec::new(),
            new: Vec::new(),
            log: Vec::new(),
            revision: 0,
            held: Vec::new(),
            holding: false,
        };
        w.folder(
            "INBOX",
            vec![dir("INBOX/a"), file("INBOX/b.note"), file("INBOX/c.pdf")],
        );
        w.folder("INBOX/a", vec![file("INBOX/a/x.note")]);
        w.folder("NOTE/Note", vec![dir("NOTE/Note/Work")]);
        w.folder("NOTE/Note/Work", vec![file("NOTE/Note/Work/Plan.note")]);
        w.notes = vec![
            note("Plan", "NOTE/Note/Work/Plan.note", NOW - MINUTE),
            note("b", "INBOX/b.note", NOW - 2 * MINUTE),
            note("List", "NOTE/Note/List.note", NOW - 3 * MINUTE),
        ];
        w.new = vec!["key of Plan".to_owned(), "key of b".to_owned()];
        w.library.set_heights(Heights {
            row: 24.0,
            card: 96.0,
            line: 36.0,
        });
        w.run(first);
        w.act(|l| l.scrolled(0.0, 480.0));
        w.act(|l| l.visible(true, NOW));
        w
    }

    fn new() -> Self {
        Self::with(Memory::default())
    }

    /// With the library ready.
    fn ready() -> Self {
        let mut w = Self::new();
        w.bind(false);
        w
    }

    /// Ready, at `path`.
    fn at(path: &str) -> Self {
        let mut w = Self::ready();
        w.show(path);
        w
    }

    fn folder(&mut self, path: &str, entries: Vec<Entry>) {
        self.folders.insert(path.to_owned(), entries);
    }

    /// What the core sends when it binds.
    fn bind(&mut self, leave: bool) {
        self.state(LibraryState::Ready);
        self.act(|l| l.news(News::Relist { leave }));
    }

    fn state(&mut self, state: LibraryState) {
        self.act(|l| l.news(News::State(StateView::of(state))));
    }

    fn show(&mut self, path: &str) {
        self.act(|l| l.show(At::Folder(path.to_owned())));
    }

    fn act(&mut self, act: impl FnOnce(&mut Library) -> Vec<Command>) {
        let commands = act(&mut self.library);
        self.run(commands);
    }

    /// A frame of the window after the user scrolled.
    fn scroll(&mut self, top: f32) {
        self.library.take_jump();
        self.act(|l| l.scrolled(top, 480.0));
    }

    fn run(&mut self, commands: Vec<Command>) {
        let mut waiting = commands;
        waiting.reverse();
        while let Some(command) = waiting.pop() {
            self.log.push(said(&command));
            assert!(
                self.log.len() < 5_000,
                "it asks and asks: {:?}",
                &self.log[..20]
            );
            if self.holding && !matches!(command, Command::Shown { .. }) {
                self.held.push(command);
                continue;
            }
            waiting.extend(self.answer(command));
        }
    }

    fn release(&mut self) {
        self.holding = false;
        let held = std::mem::take(&mut self.held);
        self.log.clear();
        for command in held {
            let next = self.answer(command);
            self.run(next);
        }
    }

    fn answer(&mut self, command: Command) -> Vec<Command> {
        match command {
            Command::Shown { .. } | Command::Seen { .. } => Vec::new(),
            Command::List(ask) => {
                let key = ask.key().clone();
                let answer = match self.folders.get(&key.path) {
                    None => Err(LibraryError::NotReady(LibraryState::Unreachable)),
                    Some(all) => {
                        let kind = |e: &&Entry| !key.folders_only || e.kind == EntryKind::Folder;
                        let all: Vec<_> = all.iter().filter(kind).cloned().collect();
                        let from: usize = ask.cursor().map_or(0, |cursor| cursor.parse().unwrap());
                        let to = (from + PAGE).min(all.len());
                        let next = (to < all.len()).then(|| to.to_string());
                        self.revision += 1;
                        let entries = all[..to].to_vec();
                        Ok(folder_read(
                            &key.path,
                            entries,
                            next.as_deref(),
                            self.revision,
                        ))
                    }
                };
                self.library.listed(ask, answer)
            }
            Command::ReadNotes(ask) => {
                let new: Vec<_> = self
                    .notes
                    .iter()
                    .filter(|n| self.new.contains(&n.key))
                    .collect();
                self.library
                    .notes_read(ask, Ok(notes_read(&self.notes, &new)))
            }
            Command::SeenAll(ask) => {
                self.new.clear();
                self.library.seen_all(ask, Ok(()))
            }
            Command::FirstLines(ask) => {
                let text = format!("text of {}", ask.path());
                self.library.first_lines(ask, Some(&text))
            }
        }
    }

    /// The core marked `key` and tells it.
    fn saw(&mut self, key: &str) {
        self.new.retain(|new| new != key);
        self.act(|l| l.notes_changed(&NotesChanged::default()));
    }

    fn names(&self) -> Vec<String> {
        let rows = self.library.rows();
        (0..rows.len())
            .map(|i| rows.path(i).unwrap().rsplit('/').next().unwrap().to_owned())
            .collect()
    }

    fn id(&self, name: &str) -> RowId {
        let names = self.names();
        let index = names.iter().position(|n| n == name);
        self.library
            .rows()
            .id(index.unwrap_or_else(|| panic!("{name} in {names:?}")))
            .unwrap()
    }

    fn click(&mut self, name: &str) {
        let id = self.id(name);
        self.act(|l| l.click(&id));
    }

    fn picked(&self) -> Option<&str> {
        let rows = self.library.rows();
        rows.path(rows.picked()?)
            .and_then(|path| path.rsplit('/').next())
    }

    fn note(&self) -> Option<&str> {
        self.library.place().note().map(|note| note.path.as_str())
    }

    fn instead(&self) -> Option<String> {
        self.library.list().instead.map(|instead| instead.text)
    }

    /// What was asked since the last look, without the listings that are told.
    fn asked(&mut self) -> Vec<String> {
        let log = std::mem::take(&mut self.log);
        log.into_iter()
            .filter(|line| !line.starts_with("shown"))
            .collect()
    }

    fn told(&mut self) -> Vec<String> {
        let log = std::mem::take(&mut self.log);
        log.into_iter()
            .filter(|line| line.starts_with("shown"))
            .collect()
    }
}

fn said(command: &Command) -> String {
    match command {
        Command::Shown { listings, bin } => {
            let mut line = "shown".to_owned();
            for l in listings {
                line += if l.folders_only { " tree:" } else { " list:" };
                line += &l.path;
            }
            if *bin { line + " bin" } else { line }
        }
        Command::List(ask) => {
            let kind = if ask.key().folders_only {
                "tree"
            } else {
                "list"
            };
            let cursor = ask
                .cursor()
                .map(|c| format!(" from {c}"))
                .unwrap_or_default();
            format!("{kind}:{}{cursor}", ask.key().path)
        }
        Command::ReadNotes(_) => "notes".to_owned(),
        Command::SeenAll(_) => "seen all".to_owned(),
        Command::Seen { key } => format!("seen {key}"),
        Command::FirstLines(ask) => format!("lines {}", ask.path()),
    }
}

fn folder(path: &str) -> At {
    At::Folder(path.to_owned())
}

const SILENT: &str = "The server does not answer.";

// The window and the server.

#[test]
fn l3_it_opens_at_new() {
    let w = Window::new();
    assert_eq!(w.library.place().at(), &At::New);
    assert_eq!(w.log[..2], ["shown", "notes"]);
    assert_eq!(w.names(), ["Plan.note", "b.note"]);
    assert_eq!(w.library.list().title, "New notes");
}

#[test]
fn l3_the_app_opens_it_at_a_place() {
    let mut w = Window::at("INBOX");
    w.click("c.pdf");
    // Plainly: nothing changes.
    w.act(|l| l.open_at(None));
    assert_eq!(w.picked(), Some("c.pdf"));
    w.act(|l| l.open_at(Some(LibraryAt::All)));
    assert_eq!(w.library.place().at(), &At::All);
    assert_eq!(w.picked(), None);
    w.act(|l| l.open_at(Some(LibraryAt::Bin)));
    assert_eq!(w.library.place().at(), &At::Bin);
    w.act(|l| l.open_at(Some(LibraryAt::New)));
    assert_eq!(w.library.place().at(), &At::New);
    // A path that names nothing is no place.
    w.act(|l| {
        l.open_at(Some(LibraryAt::Note {
            path: String::new(),
        }))
    });
    assert_eq!(w.note(), None);
}

#[test]
fn l3_a_note_opens_beside_the_list_it_is_in() {
    let at_note = |path: &str| {
        Some(LibraryAt::Note {
            path: path.to_owned(),
        })
    };
    // In the shown list.
    let mut w = Window::at("INBOX");
    w.act(|l| l.open_at(at_note("INBOX/b.note")));
    assert_eq!(w.library.place().at(), &folder("INBOX"));
    assert_eq!(
        (w.picked(), w.note()),
        (Some("b.note"), Some("INBOX/b.note"))
    );
    // Not in it: New.
    w.act(|l| l.open_at(at_note("NOTE/Note/Work/Plan.note")));
    assert_eq!(w.library.place().at(), &At::New);
    assert_eq!(w.picked(), Some("Plan.note"));
    // One that is not new either is open without a row.
    w.act(|l| l.open_at(at_note("NOTE/Note/List.note")));
    assert_eq!(w.library.place().at(), &At::New);
    assert_eq!((w.picked(), w.note()), (None, Some("NOTE/Note/List.note")));

    // Opened again is read again.
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.open_at(at_note("NOTE/Note/List.note")));
    assert_ne!(w.library.place().note().unwrap().opening, opening);

    // Before the lists are read: the row is picked once it is there.
    let (mut library, first) = Library::new(Memory::default());
    library.open_at(at_note("INBOX/b.note"));
    let Some(Command::ReadNotes(ask)) = first.into_iter().last() else {
        panic!()
    };
    let notes = Window::new().notes;
    library.notes_read(ask, Ok(notes_read(&notes, &[&notes[0], &notes[1]])));
    assert_eq!(library.rows().picked(), Some(1));
}

#[test]
fn it_comes_back_as_it_was() {
    let mut sorts = Sorts::default();
    let by_size = Sort {
        by: Column::Size,
        ascending: false,
    };
    sorts.set(ListKind::Folder, by_size);
    let memory = Memory {
        at: folder("INBOX/a"),
        open: vec!["INBOX".to_owned(), "gone/x".to_owned()],
        note: Some("INBOX/a/x.note".to_owned()),
        sorts,
    };
    let mut w = Window::with(memory);
    w.bind(false);
    assert_eq!(w.names(), ["x.note"]);
    assert_eq!(
        (w.note(), w.picked()),
        (Some("INBOX/a/x.note"), Some("x.note"))
    );
    let again = w.library.memory();
    assert_eq!(again.at, folder("INBOX/a"));
    assert_eq!(again.open, ["INBOX"]);
    assert_eq!(again.note.as_deref(), Some("INBOX/a/x.note"));
    assert_eq!(again.sorts.get(ListKind::Folder), by_size);
}

#[test]
fn l7_a_new_binding_lists_again_in_one_step() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.toggle("NOTE/Note"));
    w.click("b.note");
    w.log.clear();
    // The same account at a new address: the note stays open.
    w.act(|l| l.news(News::Relist { leave: false }));
    let shown = "shown list:INBOX tree:NOTE/Note";
    assert_eq!(w.log[0], shown);
    let mut asked = w.asked();
    asked.sort();
    asked.dedup();
    assert_eq!(
        asked,
        [
            "lines INBOX/b.note",
            "list:INBOX",
            "notes",
            "tree:NOTE/Note"
        ]
    );
    assert_eq!(w.note(), Some("INBOX/b.note"));
    assert_eq!(w.picked(), Some("b.note"));
}

/// No note, row or text of the old account stays, not for one frame.
#[test]
fn l7_another_account_leaves_nothing_of_the_old_one() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.library.rows_in_view(NOW, &Utc);
    w.holding = true;
    // Answers for the old account are on their way.
    w.act(|l| {
        l.notes_changed(&NotesChanged {
            paths: vec!["INBOX/b.note".to_owned()],
        })
    });
    w.act(|l| l.news(News::Relist { leave: true }));
    assert_eq!(w.note(), None);
    assert_eq!(w.library.place().at(), &folder("INBOX"));
    assert_eq!(w.library.rows().len(), 0);
    assert_eq!(w.instead().as_deref(), Some("Loading..."));
    let sidebar = w.library.sidebar();
    assert_eq!((sidebar.new.count, sidebar.all.count), (None, None));
    w.act(|l| l.show(At::All));
    assert_eq!(w.library.rows().len(), 0);

    // Only the answers for the new one count.
    let held = std::mem::take(&mut w.held);
    let mut reads = 0;
    for command in held {
        if let Command::ReadNotes(ask) = command {
            reads += 1;
            let title = if reads == 1 { "old" } else { "mine" };
            let notes = [note(title, "NOTE/Note/n.note", NOW)];
            w.library.notes_read(ask, Ok(notes_read(&notes, &[])));
            assert_eq!(w.library.rows().len(), reads - 1);
        }
    }
    assert_eq!(reads, 2);
    assert_eq!(w.library.rows_in_view(NOW, &Utc).rows[0].name, "mine");
}

#[test]
fn l9_an_event_wins_over_the_first_answer() {
    let mut w = Window::new();
    w.state(LibraryState::LoggedOut);
    w.act(|l| l.first_state(Some(StateView::of(LibraryState::Ready))));
    assert!(w.library.sidebar().tree.is_none());
    let mut w = Window::new();
    w.act(|l| l.first_state(None));
    w.act(|l| l.first_state(Some(StateView::of(LibraryState::Ready))));
    assert!(w.library.sidebar().tree.is_some());
}

#[test]
fn l10_a_library_that_cannot_be_read() {
    let mut w = Window::new();
    let state = w.library.sidebar().state.unwrap();
    assert_eq!(
        (state.text.as_str(), state.settings),
        ("Looking at the library...", None)
    );
    for (state, text, page) in [
        (
            LibraryState::NotSetUp,
            "Choose where the server runs in Settings.",
            SettingsPage::Server,
        ),
        (
            LibraryState::LoggedOut,
            "Log in to see your library.",
            SettingsPage::Account,
        ),
        (LibraryState::Unreachable, SILENT, SettingsPage::Server),
        (
            LibraryState::NotImported,
            "The Supernote has not been imported yet.",
            SettingsPage::Setup,
        ),
        (
            LibraryState::Refused,
            "The server refused the login. Log in again.",
            SettingsPage::Account,
        ),
    ] {
        // Also without the words of the core.
        for words in [true, false] {
            let mut view = StateView::of(state);
            if !words {
                view.text = None;
            }
            w.act(|l| l.news(News::State(view)));
            let sidebar = w.library.sidebar();
            assert!(sidebar.tree.is_none() && sidebar.bin.is_none());
            let line = sidebar.state.unwrap();
            assert_eq!((line.text.as_str(), line.settings), (text, Some(page)));
        }
        // The notes are on this Mac.
        assert_eq!(w.names(), ["Plan.note", "b.note"]);
        assert_eq!(w.library.list().instead, None);
    }
    // A folder and the bin show the state in place of the rows, and nothing is asked.
    w.asked();
    for at in [folder("INBOX"), At::Bin] {
        w.act(|l| l.show(at));
        assert!(w.instead().unwrap().starts_with("The server refused"));
    }
    assert!(w.asked().is_empty());
    let strange = StateView::with_text(LibraryState::Unreachable, "a\n\u{202e}b");
    w.act(|l| l.news(News::State(strange)));
    assert_eq!(w.instead().as_deref(), Some("a b"));
}

#[test]
fn l12_the_rows_of_the_sidebar() {
    let mut w = Window::ready();
    let sidebar = w.library.sidebar();
    assert_eq!(
        (sidebar.new.label, sidebar.new.count.as_deref()),
        ("New", Some("2"))
    );
    assert!(sidebar.new.selected && !sidebar.all.selected);
    assert_eq!(
        (sidebar.all.label, sidebar.all.count.as_deref()),
        ("All notes", Some("3"))
    );
    let bin = sidebar.bin.unwrap();
    assert_eq!(
        (bin.label, bin.count, bin.selected),
        ("Recycle bin", None, false)
    );
    // No count for none, and thousands with a comma.
    w.new.clear();
    let many = |n: usize| note(&n.to_string(), &format!("INBOX/{n}.note"), 1);
    w.notes = (0..1_214).map(many).collect();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    let sidebar = w.library.sidebar();
    assert_eq!(sidebar.new.count, None);
    assert_eq!(sidebar.all.count.as_deref(), Some("1,214"));
}

// The tree and the places.

#[test]
fn l15_a_click_in_the_sidebar_keeps_the_note() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.act(|l| l.begin_rename());
    assert!(w.library.place().renaming().is_some());
    w.act(|l| l.show(folder("NOTE/Note/Work")));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    assert_eq!((w.picked(), w.library.place().renaming()), (None, None));
    // The folders above it open, itself does not.
    let tree = w.library.tree();
    assert_eq!(tree.opened().collect::<Vec<_>>(), ["NOTE/Note"]);
    assert!(
        tree.rows()
            .iter()
            .any(|row| row.path == "NOTE/Note/Work" && row.selected)
    );
    // It was clicked there, so nothing scrolls.
    assert_eq!(w.library.take_tree_scroll(), None);
    w.act(|l| l.show(At::All));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    assert_eq!(w.library.rows().form(), Form::Cards);
}

#[test]
fn l24_the_bin_closes_the_note() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.act(|l| l.show(At::Bin));
    assert_eq!(w.note(), None);
    assert_eq!(w.library.rows().form(), Form::Table);
}

#[test]
fn l16_the_tree_does_not_follow_the_note() {
    let mut w = Window::ready();
    w.click("Plan.note");
    assert_eq!(w.library.tree().opened().count(), 0);
    assert!(w.library.tree().rows().iter().all(|row| !row.selected));
}

#[test]
fn l19_a_part_of_the_path() {
    let mut w = Window::ready();
    w.click("Plan.note");
    assert_eq!(w.library.place().path().full, "Note / Work / Plan");
    // The folder of the open note, with its row picked. The note stays open.
    w.act(|l| l.open_part("NOTE/Note/Work"));
    assert_eq!(w.library.place().at(), &folder("NOTE/Note/Work"));
    assert_eq!(
        (w.picked(), w.note()),
        (Some("Plan.note"), Some("NOTE/Note/Work/Plan.note"))
    );
    // The tree shows where that is.
    assert_eq!(w.library.take_tree_scroll(), Some(1));
    // Any other folder.
    w.act(|l| l.open_part("NOTE/Note"));
    assert_eq!((w.picked(), w.note().is_some()), (None, true));
}

#[test]
fn l32_the_core_hears_what_is_shown() {
    let mut w = Window::ready();
    w.told();
    w.act(|l| l.toggle("INBOX"));
    w.show("INBOX");
    assert_eq!(
        w.told(),
        ["shown tree:INBOX", "shown tree:INBOX list:INBOX"]
    );
    // With a note open the list is still there.
    w.click("b.note");
    w.act(|l| l.scrolled(0.0, 480.0));
    assert!(w.told().is_empty());
    w.act(|l| l.show(At::Bin));
    assert_eq!(w.told(), ["shown tree:INBOX bin"]);
    w.act(|l| l.toggle("INBOX"));
    assert_eq!(w.told(), ["shown bin"]);
}

#[test]
fn the_tree_loads_all_its_pages() {
    let mut w = Window::ready();
    let many = (0..PAGE * 3 - 10).map(|i| dir(&format!("INBOX/{i}")));
    w.folder("INBOX", many.collect());
    w.asked();
    w.act(|l| l.toggle("INBOX"));
    assert_eq!(
        w.asked(),
        ["tree:INBOX", "tree:INBOX from 100", "tree:INBOX from 200"]
    );
    assert_eq!(w.library.tree().rows().len(), 6 + PAGE * 3 - 10);
}

// The list.

#[test]
fn l23_l24_the_list_is_the_same_beside_a_note() {
    let mut w = Window::at("INBOX");
    assert_eq!(w.library.rows().form(), Form::Table);
    let names = w.names();
    w.click("b.note");
    assert_eq!(w.library.rows().form(), Form::Cards);
    assert_eq!(w.names(), names);
    assert_eq!(w.picked(), Some("b.note"));
    w.act(|l| l.close_note());
    assert_eq!(w.library.rows().form(), Form::Table);
    assert_eq!((w.names(), w.picked()), (names, Some("b.note")));
    assert_eq!(w.library.take_focus(), Some(Focus::List));
}

#[test]
fn l25_cards_show_the_first_lines() {
    let mut w = Window::at("INBOX");
    assert!(!w.asked().iter().any(|line| line.starts_with("lines")));
    w.click("c.pdf");
    w.click("b.note");
    assert_eq!(w.asked(), ["lines INBOX/b.note"]);
    let seen = w.library.rows_in_view(NOW, &Utc);
    let card = seen.rows.iter().find(|row| row.name == "b").unwrap();
    assert_eq!(card.text.as_ref().unwrap().as_str(), "text of INBOX/b.note");
    // New text of this note, and of another one.
    let changed = |path: &str| NotesChanged {
        paths: vec![path.to_owned()],
    };
    w.act(|l| l.notes_changed(&changed("INBOX/other.note")));
    assert_eq!(w.asked(), ["notes"]);
    w.act(|l| l.notes_changed(&changed("INBOX/b.note")));
    let mut asked = w.asked();
    asked.sort();
    assert_eq!(asked, ["lines INBOX/b.note", "notes"]);
}

fn many_files(n: usize) -> Vec<Entry> {
    // The order of the server is the one of the bytes.
    let mut names: Vec<_> = (0..n).map(|i| format!("INBOX/{i}.pdf")).collect();
    names.sort();
    names.iter().map(|name| file(name)).collect()
}

#[test]
fn l27_pages_come_as_you_scroll() {
    let mut w = Window::ready();
    w.folder("INBOX", many_files(350));
    w.asked();
    w.show("INBOX");
    assert_eq!(w.asked(), ["list:INBOX"]);
    assert_eq!(w.library.list().below, Some("Loading more..."));
    w.scroll(24.0 * 50.0);
    assert_eq!(w.asked(), ["list:INBOX from 100"]);
    assert_eq!(
        w.names()[..3],
        ["0.pdf", "1.pdf", "10.pdf"],
        "the order of the server"
    );
    // Then sorted once.
    w.scroll(24.0 * 150.0);
    w.scroll(24.0 * 260.0);
    assert_eq!(w.library.rows().len(), 350);
    assert_eq!(w.names()[..3], ["0.pdf", "1.pdf", "2.pdf"]);
    assert_eq!(w.library.list().below, None);
}

#[test]
fn l27_an_error_stops_the_pages_until_you_scroll() {
    let mut w = Window::ready();
    w.folder("INBOX", many_files(350));
    w.show("INBOX");
    w.folders.remove("INBOX");
    w.asked();
    w.act(|l| l.sort_by(Column::Size));
    // Once, not again and again.
    assert_eq!(w.asked(), ["list:INBOX from 100"]);
    let list = w.library.list();
    assert_eq!(list.error.unwrap().text, SILENT);
    assert_eq!((list.instead, list.below), (None, None));
    assert_eq!(w.library.rows().len(), 100);
    // The same place again is no scroll.
    w.act(|l| l.scrolled(0.0, 480.0));
    assert!(w.asked().is_empty());
    w.scroll(24.0 * 70.0);
    assert_eq!(w.asked(), ["list:INBOX from 100"]);
}

#[test]
fn l27_a_page_without_rows_asks_for_the_next() {
    let mut w = Window::ready();
    w.holding = true;
    w.show("INBOX");
    for cursor in ["1", "2"] {
        let Some(Command::List(ask)) = w.held.pop() else {
            panic!("{:?}", w.held)
        };
        w.act(|l| l.listed(ask, Ok(folder_read("INBOX", vec![], Some(cursor), 1))));
        assert_eq!(w.instead().as_deref(), Some("Loading..."));
    }
    let Some(Command::List(ask)) = w.held.pop() else {
        panic!()
    };
    assert_eq!(ask.cursor(), Some("2"));
    w.act(|l| l.listed(ask, Ok(folder_read("INBOX", vec![], None, 1))));
    assert_eq!(w.instead().as_deref(), Some("This folder is empty."));
}

#[test]
fn l35_a_folder_that_failed_is_tried_again_with_the_window() {
    let mut w = Window::ready();
    let inbox = w.folders.remove("INBOX").unwrap();
    w.show("INBOX");
    w.act(|l| l.toggle("INBOX"));
    let list = w.library.list();
    assert_eq!(list.error.unwrap().text, SILENT);
    assert_eq!(list.instead, None, "it does not load");
    w.asked();
    w.state(LibraryState::Unreachable);
    assert!(w.asked().is_empty());
    // The focus tries, also while the server is silent: any call that works makes it ready.
    w.act(|l| l.window_focused());
    let mut asked = w.asked();
    asked.sort();
    assert_eq!(asked, ["list:INBOX", "tree:INBOX"]);
    w.folder("INBOX", inbox);
    w.state(LibraryState::Ready);
    assert_eq!(w.library.rows().len(), 3);
    assert_eq!(w.library.list().error, None);
    // A click on the folder tries too.
    let inbox = w.folders.remove("NOTE/Note").unwrap();
    w.show("NOTE/Note");
    w.folder("NOTE/Note", inbox);
    w.show("NOTE/Note");
    assert_eq!(w.library.rows().len(), 1);
}

#[test]
fn l33_events_change_the_shown_folder() {
    let mut w = Window::at("INBOX");
    w.click("c.pdf");
    let mut renamed = file("INBOX/c.pdf");
    renamed.name = "z.pdf".to_owned();
    renamed.path = "INBOX/z.pdf".to_owned();
    let event = LibraryEvent::Folder {
        folder: listed("INBOX", vec![file("INBOX/n.pdf"), renamed], None, 0).folder,
        folders_only: false,
        next: None,
        revision: 1_000,
    };
    w.act(|l| l.news(News::of(event, &common::places)));
    assert_eq!(w.names(), ["n.pdf", "z.pdf"]);
    // The picked row is still the same file.
    assert_eq!(w.picked(), Some("z.pdf"));
    assert_eq!(w.library.place().picked(), Some("INBOX/z.pdf"));
    // Once it is gone, a new file with its name is another one.
    for names in [vec!["INBOX/n.pdf"], vec!["INBOX/n.pdf", "INBOX/z.pdf"]] {
        let entries = names.into_iter().map(file).collect();
        let read = folder_read("INBOX", entries, None, 1_001);
        w.act(|l| {
            l.news(News::Folder {
                folders_only: false,
                read,
            })
        });
        assert_eq!((w.picked(), w.library.place().picked()), (None, None));
    }
}

#[test]
fn l36_the_words_of_the_lists() {
    let mut w = Window::new();
    w.notes.clear();
    w.new.clear();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.instead().as_deref(), Some("No new notes."));
    w.act(|l| l.show(At::All));
    assert_eq!(w.instead().as_deref(), Some("No notes with text yet."));
    assert_eq!(w.library.list().title, "All notes");
    let (library, _) = Library::new(Memory::default());
    assert_eq!(library.list().instead.unwrap().text, "Loading...");
    w.bind(false);
    w.act(|l| l.show(At::Bin));
    assert_eq!(w.library.list().title, "Recycle bin");
    w.show("NOTE/Note/Work");
    assert_eq!(w.library.list().title, "Work");
}

#[test]
fn l36_notes_that_cannot_be_read() {
    let (mut library, first) = Library::new(Memory::default());
    let Some(Command::ReadNotes(ask)) = first.into_iter().last() else {
        panic!()
    };
    library.notes_read(ask, Err(NOTES_NOT_READ.to_owned()));
    let list = library.list();
    let error = list.error.unwrap();
    assert_eq!((error.text.as_str(), error.again), (NOTES_NOT_READ, true));
    assert_eq!(list.instead, None);
    // Try Again shows that it reads.
    let mut again = library.try_again();
    assert_eq!(library.list().error, None);
    assert_eq!(library.list().instead.unwrap().text, "Loading...");
    let Some(Command::ReadNotes(ask)) = again.pop() else {
        panic!()
    };
    let notes = [note("a", "INBOX/a.note", 1)];
    library.notes_read(ask, Ok(notes_read(&notes, &[&notes[0]])));
    assert_eq!(library.rows().len(), 1);
    // A later failure keeps the rows and says it above them.
    let Some(Command::ReadNotes(ask)) = library.notes_changed(&NotesChanged::default()).pop()
    else {
        panic!()
    };
    library.notes_read(ask, Err(NOTES_NOT_READ.to_owned()));
    assert_eq!(library.rows().len(), 1);
    assert_eq!(library.list().error.unwrap().text, NOTES_NOT_READ);
}

#[test]
fn l38_mark_all_as_seen() {
    let mut w = Window::ready();
    assert_eq!(w.library.list().mark_all, Some(true));
    w.holding = true;
    w.act(|l| l.mark_all_seen());
    assert_eq!(w.library.rows().len(), 0);
    assert_eq!(w.instead().as_deref(), Some("No new notes."));
    assert_eq!(w.library.list().mark_all, Some(false));
    w.release();
    assert_eq!(w.library.rows().len(), 0);
    // Only New has it, and it needs something new.
    w.act(|l| l.show(At::All));
    assert_eq!(w.library.list().mark_all, None);
    let (library, _) = Library::new(Memory::default());
    assert_eq!(library.list().mark_all, Some(false));

    // A failure brings the notes back and says why.
    let mut w = Window::ready();
    w.holding = true;
    w.act(|l| l.mark_all_seen());
    let Some(Command::SeenAll(ask)) = w.held.pop() else {
        panic!()
    };
    w.act(|l| l.seen_all(ask, Err(SEEN_NOT_SAVED.to_owned())));
    assert_eq!(w.library.rows().len(), 2);
    assert_eq!(w.library.notice(), Some(SEEN_NOT_SAVED));
    w.library.dismiss_notice();
    assert_eq!(w.library.notice(), None);
}

#[test]
fn l39_a_note_is_seen_a_second_after_its_text() {
    let mut w = Window::ready();
    w.click("Plan.note");
    let opening = w.library.place().note().unwrap().opening;
    w.asked();
    w.act(|l| l.note_text_shown(opening, "key of Plan", NOW));
    assert_eq!(w.library.next_change_ms(), Some(NOW + 1_000));
    w.act(|l| l.tick(NOW + 999));
    assert!(w.asked().is_empty());
    w.act(|l| l.tick(NOW + 1_000));
    assert_eq!(w.asked(), ["seen key of Plan"]);
    w.act(|l| l.tick(NOW + 9_000));
    assert!(w.asked().is_empty());

    // The text of a note that is not open any more.
    w.click("b.note");
    w.act(|l| l.note_text_shown(opening, "key of Plan", NOW + 10_000));
    w.act(|l| l.tick(NOW + 20_000));
    // And a note that closed before its second was over.
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", NOW + 20_000));
    w.act(|l| l.close_note());
    w.act(|l| l.tick(NOW + 30_000));
    assert!(!w.asked().iter().any(|line| line.starts_with("seen")));
}

#[test]
fn l40_seen_notes_stay_in_new_until_you_leave_it() {
    let mut w = Window::ready();
    w.click("Plan.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of Plan", NOW));
    w.act(|l| l.tick(NOW + 1_000));
    w.saw("key of Plan");
    assert_eq!(w.names(), ["Plan.note", "b.note"]);
    let seen = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(
        seen.rows.iter().map(|row| row.new).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(w.library.sidebar().new.count.as_deref(), Some("1"));
    assert_eq!(w.picked(), Some("Plan.note"));
    w.act(|l| l.show(At::All));
    w.act(|l| l.show(At::New));
    assert_eq!(w.names(), ["b.note"]);
}

// Clicks and keys.

#[test]
fn l42_clicks_in_a_folder() {
    let mut w = Window::at("INBOX");
    // One click picks a folder or another file, and opens a note.
    w.click("a");
    assert_eq!((w.picked(), w.note()), (Some("a"), None));
    w.click("b.note");
    assert_eq!(w.note(), Some("INBOX/b.note"));
    let opening = w.library.place().note().unwrap().opening;
    // The second click of a double click does not open it again.
    w.click("b.note");
    let id = w.id("b.note");
    w.act(|l| l.double_click(&id));
    assert_eq!(w.library.place().note().unwrap().opening, opening);
    w.click("c.pdf");
    assert_eq!(
        (w.picked(), w.note()),
        (Some("c.pdf"), Some("INBOX/b.note"))
    );
    // A right click picks without opening.
    w.act(|l| l.close_note());
    let id = w.id("b.note");
    w.act(|l| l.right_click(&id));
    assert_eq!((w.picked(), w.note()), (Some("b.note"), None));
    // A double click opens a folder, and nothing for another file.
    let id = w.id("c.pdf");
    w.act(|l| l.double_click(&id));
    assert_eq!(w.library.place().at(), &folder("INBOX"));
    let id = w.id("a");
    w.act(|l| l.double_click(&id));
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert_eq!(w.names(), ["x.note"]);
    // A row that is gone meanwhile.
    w.act(|l| l.click(&id));
    assert_eq!(w.picked(), None);
}

#[test]
fn l30_keys_in_the_table_only_move() {
    let mut w = Window::at("INBOX");
    w.act(|l| l.key(Move::Down, NOW));
    w.act(|l| l.key(Move::Down, NOW));
    assert_eq!(w.picked(), Some("b.note"));
    assert_eq!(w.library.next_change_ms(), None);
    w.act(|l| l.tick(NOW + 10_000));
    assert_eq!(w.note(), None);
    w.act(|l| l.enter());
    assert_eq!(w.note(), Some("INBOX/b.note"));
    // Return on a folder opens it, on another file it does nothing.
    let mut w = Window::at("INBOX");
    w.click("c.pdf");
    w.act(|l| l.enter());
    assert_eq!(w.library.place().at(), &folder("INBOX"));
    w.act(|l| l.key(Move::Home, NOW));
    w.act(|l| l.enter());
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
}

#[test]
fn l30_keys_beside_a_note_open_it_after_a_rest() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.click("Plan.note");
    w.library.take_focus();
    w.act(|l| l.key(Move::Down, NOW));
    assert_eq!(
        (w.picked(), w.note()),
        (Some("b.note"), Some("NOTE/Note/Work/Plan.note"))
    );
    // A held key opens nothing on the way.
    w.act(|l| l.tick(NOW + OPEN_AFTER_MS - 1));
    w.act(|l| l.key(Move::Down, NOW + OPEN_AFTER_MS - 1));
    assert_eq!(
        w.library.next_change_ms(),
        Some(NOW + 2 * OPEN_AFTER_MS - 1)
    );
    w.act(|l| l.tick(NOW + OPEN_AFTER_MS));
    assert_eq!(w.note(), Some("NOTE/Note/Work/Plan.note"));
    w.act(|l| l.tick(NOW + 2 * OPEN_AFTER_MS - 1));
    assert_eq!(w.note(), Some("NOTE/Note/List.note"));
    assert_eq!(w.library.take_focus(), None, "the focus stays in the list");
    // Return moves into the note, and opens it at once when it waits.
    w.act(|l| l.enter());
    assert_eq!(w.library.take_focus(), Some(Focus::Note));
    w.act(|l| l.key(Move::Up, NOW));
    w.act(|l| l.enter());
    assert_eq!(w.note(), Some("INBOX/b.note"));
    assert_eq!(w.library.take_focus(), Some(Focus::Note));
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.tick(NOW + 60_000));
    assert_eq!(w.library.place().note().unwrap().opening, opening);
}

#[test]
fn a_rest_ends_also_when_the_clock_is_set_back() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::All));
    w.click("Plan.note");
    w.act(|l| l.key(Move::Down, NOW));
    w.act(|l| l.tick(NOW - MINUTE));
    assert_eq!(w.note(), Some("INBOX/b.note"));
}

/// A window that nobody sees does not wake up.
#[test]
fn l5_a_hidden_window_sleeps() {
    let mut w = Window::ready();
    w.library.rows_in_view(NOW, &Utc);
    assert!(w.library.next_change_ms().is_some());
    w.act(|l| l.visible(false, NOW));
    assert_eq!(w.library.next_change_ms(), None);
}

#[test]
fn l30_a_folder_or_a_file_leaves_the_note_open() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.act(|l| l.key(Move::Down, NOW));
    w.act(|l| l.tick(NOW + 60_000));
    assert_eq!(
        (w.picked(), w.note()),
        (Some("c.pdf"), Some("INBOX/b.note"))
    );
    // Over a note to a folder: the note does not open.
    w.act(|l| l.close_note());
    w.click("b.note");
    w.act(|l| l.key(Move::End, NOW));
    w.act(|l| l.key(Move::Up, NOW));
    w.act(|l| l.key(Move::Up, NOW + 1));
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.tick(NOW + 60_000));
    assert_eq!(w.library.place().note().unwrap().opening, opening);
    // What waits ends with another place.
    w.act(|l| l.show(At::All));
    w.act(|l| l.key(Move::Down, NOW));
    assert!(w.library.next_change_ms().is_some());
    w.act(|l| l.show(folder("INBOX")));
    assert_eq!(w.library.next_change_ms(), None);
    w.act(|l| l.tick(NOW + 60_000));

    assert_eq!(w.library.place().note().unwrap().opening, opening);
}

#[test]
fn a_hit_opens_at_its_block() {
    let mut w = Window::ready();
    let block = Block {
        page: "P1".to_owned(),
        block: "B2".to_owned(),
    };
    w.act(|l| l.open_note("INBOX/b.note", Some(block.clone())));
    assert_eq!(w.library.place().note().unwrap().block, Some(block));
}

// Sorting.

#[test]
fn l45_l46_a_head_sorts_and_loads_the_rest() {
    let mut w = Window::ready();
    let mut files = many_files(350);
    files[3].size = Some(1);
    w.folder("INBOX", files.clone());
    w.show("INBOX");
    w.click("1.pdf");
    w.asked();
    w.act(|l| l.sort_by(Column::Size));
    assert_eq!(
        w.asked(),
        [
            "list:INBOX from 100",
            "list:INBOX from 200",
            "list:INBOX from 300"
        ]
    );
    assert_eq!(w.names()[0], files[3].name);
    assert_eq!(
        w.library.sort(),
        Sort {
            by: Column::Size,
            ascending: true
        }
    );
    // The picked row stays picked and in view.
    assert_eq!(w.picked(), Some("1.pdf"));
    w.act(|l| l.sort_by(Column::Size));
    assert!(!w.library.sort().ascending);
    w.act(|l| l.sort_by(Column::Name));
    w.act(|l| l.sort_by(Column::Name));
    let top = w.library.take_jump().unwrap();
    let index = w.library.rows().picked().unwrap() as f32;
    assert_eq!(index, 348.0);
    assert_eq!(top, (index + 1.0) * 24.0 - 480.0);
    // It holds for each folder, and not for the notes.
    w.show("INBOX/a");
    assert_eq!(
        w.library.sort(),
        Sort {
            by: Column::Name,
            ascending: false
        }
    );
    w.act(|l| l.show(At::All));
    assert_eq!(w.library.sort(), ListKind::Notes.first_sort());
}

#[test]
fn l46_a_click_that_leads_back_loads_the_rest_too() {
    let mut w = Window::ready();
    w.folder("INBOX", many_files(350));
    w.show("INBOX");
    w.folder("INBOX/a", many_files(350));
    w.act(|l| l.set_sort(ListKind::Folder.first_sort()));
    assert_eq!(w.library.rows().len(), 350);
    // Another folder starts anew.
    w.show("INBOX/a");
    assert_eq!(w.library.rows().len(), 100);
    // Another sort than the first one loads all by itself.
    w.act(|l| l.sort_by(Column::Size));
    w.show("INBOX");
    assert_eq!(w.library.rows().len(), 350);
    // A column of another list changes nothing.
    w.act(|l| l.sort_by(Column::Pages));
    assert_eq!(w.library.sort().by, Column::Size);
}

#[test]
fn the_bin_in_the_same_rows() {
    let mut w = Window::ready();
    let item = |name: &str, deleted_at| RecycleItem {
        key: name.to_owned(),
        path: format!("INBOX/{name}"),
        name: name.to_owned(),
        kind: EntryKind::File,
        deleted_at,
        size: 1,
        files: None,
    };
    w.act(|l| l.show(At::Bin));
    let read = BinRead::new(vec![item("a", 1), item("b", 2)], true, &common::places);
    w.act(|l| l.bin_changed(Some(read)));
    assert_eq!(w.names(), ["b", "a"]);
    w.click("a");
    assert_eq!((w.picked(), w.note()), (Some("a"), None));
    w.act(|l| l.news(News::Relist { leave: true }));
    assert_eq!(w.library.rows().len(), 0);
}

// What can be done.

fn enabled(items: &[MenuItem]) -> String {
    let word = |item: &MenuItem| {
        if item.enabled {
            item.text.to_owned()
        } else {
            format!("({})", item.text)
        }
    };
    items.iter().map(word).collect::<Vec<_>>().join(", ")
}

#[test]
fn l20_the_file_buttons() {
    let on = |w: &Window| {
        let can = w.library.can();
        let all = [
            Action::NewFolder,
            Action::AddFiles,
            Action::Open,
            Action::Rename,
            Action::Delete,
            Action::Download,
        ];
        all.into_iter()
            .filter(|action| can.contains(action))
            .collect::<Vec<_>>()
    };
    use Action::{AddFiles, Delete, Download, NewFolder, Open, Rename};
    let mut w = Window::at("INBOX");
    assert_eq!(on(&w), [NewFolder, AddFiles]);
    w.click("a");
    assert_eq!(on(&w), [NewFolder, AddFiles, Open, Rename, Delete]);
    w.click("c.pdf");
    assert_eq!(on(&w), [NewFolder, AddFiles, Rename, Delete, Download]);
    w.click("b.note");
    assert_eq!(
        on(&w),
        [NewFolder, AddFiles, Open, Rename, Delete, Download]
    );
    let mut fixed = file("INBOX/c.pdf");
    fixed.writable = false;
    w.folder("INBOX/a", vec![fixed]);
    w.show("INBOX/a");
    w.click("c.pdf");
    assert_eq!(on(&w), [NewFolder, AddFiles, Download]);
    // They work on a note of the lists too: its entry is looked up by its path.
    w.act(|l| l.show(At::All));
    assert_eq!(on(&w), []);
    w.click("b.note");
    assert_eq!(on(&w), [Open, Rename, Delete, Download]);
    // Without the server only what needs none.
    w.state(LibraryState::Unreachable);
    assert_eq!(on(&w), [Open]);
}

#[test]
fn l43_the_menus() {
    let mut w = Window::at("INBOX");
    let menu = |w: &mut Window, name: &str| {
        let id = w.id(name);
        w.act(|l| l.right_click(&id));
        enabled(&w.library.row_menu())
    };
    assert_eq!(
        menu(&mut w, "b.note"),
        "Open, Save Markdown..., Rename, Download, Delete"
    );
    assert_eq!(menu(&mut w, "c.pdf"), "Rename, Download, Delete");
    assert_eq!(
        menu(&mut w, "a"),
        "Open, New Folder, Add Files..., Rename, Delete"
    );
    // A note without text has nothing to save.
    w.show("INBOX/a");
    assert_eq!(
        menu(&mut w, "x.note"),
        "Open, (Save Markdown...), Rename, Download, Delete"
    );
    w.act(|l| l.show(At::New));
    assert_eq!(
        menu(&mut w, "Plan.note"),
        "Open, Save Markdown..., Rename, Download, Delete"
    );
    // The empty part of the list.
    assert!(w.library.list_menu().is_empty());
    w.show("INBOX");
    assert_eq!(enabled(&w.library.list_menu()), "New Folder, Add Files...");
    // The tree: a folder of the device takes files and is never changed.
    let tree = |w: &Window, path: &str| enabled(&w.library.tree_menu(path));
    assert_eq!(
        tree(&w, "INBOX"),
        "Open, New Folder, Add Files..., (Rename), (Delete)"
    );
    assert_eq!(
        tree(&w, "INBOX/a"),
        "Open, New Folder, Add Files..., Rename, Delete"
    );
    // New.
    assert_eq!(enabled(&w.library.new_menu()), "Mark All as Seen");
    w.act(|l| l.mark_all_seen());
    assert_eq!(enabled(&w.library.new_menu()), "(Mark All as Seen)");
    let (library, _) = Library::new(Memory::default());
    assert_eq!(
        enabled(&library.new_menu()),
        "Mark All as Seen",
        "the menu does not wait"
    );
}

#[test]
fn l68_the_open_note_follows() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    let opening = w.library.place().note().unwrap().opening;
    // Renamed on the Supernote: the same key at another path.
    w.notes[1].path = "INBOX/z.note".to_owned();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.note(), Some("INBOX/z.note"));
    assert_eq!(w.library.place().note().unwrap().opening, opening);
    // Deleted there: the review says it.
    let deleted = w.notes.remove(1);
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.note(), Some("INBOX/z.note"));
    // Another note with this path is not the open one.
    let mut other = deleted;
    other.key = "another".to_owned();
    w.notes.push(other);
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert_eq!(w.note(), Some("INBOX/z.note"));

    // A folder that was moved here.
    let mut w = Window::at("INBOX/a");
    w.click("x.note");
    let to = Change {
        from: "INBOX/a".to_owned(),
        to: Some("INBOX/y".to_owned()),
    };
    w.folder("INBOX/y", vec![file("INBOX/y/x.note")]);
    w.act(|l| l.follow(&to));
    assert_eq!(w.library.place().at(), &folder("INBOX/y"));
    assert_eq!(w.note(), Some("INBOX/y/x.note"));
    assert_eq!(w.names(), ["x.note"]);
    // Deleted here: it closes.
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/y/x.note".to_owned(),
            to: None,
        })
    });
    assert_eq!(w.note(), None);
    assert_eq!(w.library.rows().form(), Form::Table);
}

#[test]
fn a_note_that_is_deleted_here_gives_the_focus_back() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    assert_eq!(w.library.take_focus(), None);
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/b.note".to_owned(),
            to: None,
        })
    });
    assert_eq!(w.library.take_focus(), Some(Focus::List));
}

/// A notification can be clicked before the list has the note.
#[test]
fn a_note_that_opens_while_the_lists_are_read_gets_its_row() {
    let mut w = Window::ready();
    w.holding = true;
    w.notes.push(note("Fresh", "INBOX/Fresh.note", NOW));
    w.new.push("key of Fresh".to_owned());
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| {
        l.open_at(Some(LibraryAt::Note {
            path: "INBOX/Fresh.note".to_owned(),
        }))
    });
    assert_eq!((w.picked(), w.note()), (None, Some("INBOX/Fresh.note")));
    w.release();
    assert_eq!(w.picked(), Some("Fresh.note"));
}

/// Two accounts can have a note with the same path.
#[test]
fn the_text_of_a_card_is_not_of_another_account() {
    let mut w = Window::ready();
    w.click("Plan.note");
    assert!(w.library.rows_in_view(NOW, &Utc).rows[0].text.is_some());
    w.act(|l| l.news(News::Relist { leave: true }));
    w.holding = true;
    w.click("Plan.note");
    let seen = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(
        (seen.rows[0].name.as_str(), &seen.rows[0].text),
        ("Plan", &None)
    );
}

/// In the bin something with the path of a note can lie.
#[test]
fn a_note_does_not_open_beside_the_bin() {
    let mut w = Window::ready();
    w.act(|l| l.show(At::Bin));
    let item = RecycleItem {
        key: "k".to_owned(),
        path: "INBOX/b.note".to_owned(),
        name: "b.note".to_owned(),
        kind: EntryKind::File,
        deleted_at: 1,
        size: 1,
        files: None,
    };
    w.act(|l| l.bin_changed(Some(BinRead::new(vec![item], true, &common::places))));
    let path = "INBOX/b.note".to_owned();
    w.act(|l| l.open_at(Some(LibraryAt::Note { path })));
    assert_eq!(w.library.place().at(), &At::New);
    assert_eq!(
        (w.picked(), w.note()),
        (Some("b.note"), Some("INBOX/b.note"))
    );
}

#[test]
fn a_failure_of_another_account_is_not_told() {
    let mut w = Window::ready();
    w.holding = true;
    w.act(|l| l.mark_all_seen());
    let Some(Command::SeenAll(ask)) = w.held.pop() else {
        panic!()
    };
    w.act(|l| l.news(News::Relist { leave: true }));
    w.act(|l| l.seen_all(ask, Err(SEEN_NOT_SAVED.to_owned())));
    assert_eq!(w.library.notice(), None);
}

/// The picked row can be far away after a sort. Its card is in view then, with its text.
#[test]
fn cards_that_come_into_view_by_a_sort_get_their_text() {
    let mut w = Window::ready();
    w.notes = (0..500)
        .map(|n| note(&format!("n{n}"), &format!("INBOX/n{n}.note"), 1_000 - n))
        .collect();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.show(At::All));
    w.click("n0.note");
    w.scroll(96.0 * 200.0);
    w.asked();
    w.act(|l| l.sort_by(Column::Changed));
    // Not the ones at the top, which never were in view.
    assert!(!w.asked().contains(&"lines INBOX/n499.note".to_owned()));
    let seen = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(seen.rows.last().unwrap().name, "n0");
    assert!(seen.rows.iter().all(|row| row.text.is_some()));
}

/// With 10,000 notes a frame asks for the rows in view, and nothing else.
#[test]
fn a_large_account() {
    let mut w = Window::ready();
    let many = |n: usize| {
        note(
            &n.to_string(),
            &format!("NOTE/Note/{}/{n}.note", n % 50),
            n as u64,
        )
    };
    w.notes = (0..10_000).map(many).collect();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.act(|l| l.show(At::All));
    assert_eq!(w.library.rows().len(), 10_000);
    w.click("5.note");
    w.library.take_jump();
    let start = std::time::Instant::now();
    let mut lines = 0;
    for frame in 0..1_000 {
        let top = frame as f32 * 900.0;
        for command in w.library.scrolled(top, 480.0) {
            assert!(matches!(command, Command::FirstLines(_)));
            lines += 1;
        }
        let seen = w.library.rows_in_view(NOW, &Utc);
        assert!(seen.rows.len() < 30);
        // The rows of this frame, not the ones of the first.
        assert!(seen.above <= top && top < seen.above + 96.0 * 10.0);
        assert_eq!(w.library.sidebar().all.count.as_deref(), Some("10,000"));
        w.library.list();
        w.library.can();
    }
    let per_frame = start.elapsed() / 1_000;
    println!("a frame with other rows takes {per_frame:?}");
    let most = if cfg!(debug_assertions) { 50 } else { 1 };
    assert!(per_frame.as_millis() < most);
    let start = std::time::Instant::now();
    w.library.sort_by(Column::Name);
    println!("a click on a head takes {:?}", start.elapsed());
    // The core answers none of them, so no more are asked.
    assert!(lines <= ASKED_AT_ONCE, "{lines}");
}

#[test]
fn an_event_of_another_part_is_handed_on() {
    let news = News::of(LibraryEvent::Recycle, &common::places);
    assert!(matches!(news, News::Other(LibraryEvent::Recycle)));
    assert!(matches!(
        News::of(LibraryEvent::Relist { leave: true }, &common::places),
        News::Relist { leave: true }
    ));
    let read = FolderRead::new(
        listed("INBOX", vec![file("INBOX/a.pdf")], None, 1),
        &common::places,
    );
    assert_eq!(read.texts().collect::<Vec<_>>(), ["a.pdf"]);
}
