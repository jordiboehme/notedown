//! The library as a whole: what a click, a key or a message of the core does. The names L3 to L48
//! are the ones of the feature list.

mod common;

use common::window::*;

use common::{MINUTE, NOW, Utc, dir, file, folder_read, listed, note, notes_read};
use notedown_app_core::library::{
    Entry, EntryKind, LibraryError, LibraryEvent, LibraryState, RecycleItem, StateView,
};
use notedown_app_core::notes::{NOTES_NOT_READ, NotesChanged, SEEN_NOT_SAVED};
use notedown_app_core::notify::LibraryAt;
use notedown_app_core::rest::RestError;
use notedown_app_model::SettingsPage;
use notedown_app_model::actions::{Action, MenuItem};
use notedown_app_model::bin::BinNow;
use notedown_app_model::command::Command;
use notedown_app_model::first_lines::ASKED_AT_ONCE;
use notedown_app_model::library::{Focus, Library, Memory, News, OPEN_AFTER_MS};
use notedown_app_model::listings::FolderRead;
use notedown_app_model::place::{At, Block, Change};
use notedown_app_model::rows::{BinRead, Form, Move};
use notedown_app_model::sort::{Column, ListKind, Sort, Sorts};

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
    let (mut library, first) = Library::new(Memory::default(), None, true);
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
        account: None,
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
    assert_eq!(again.account.as_deref(), Some(ACCOUNT));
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
    w.relist(false);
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
    w.relist(true);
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
    assert_eq!(w.library.rows_in_view(NOW, &Utc)[0].name, "mine");
}

#[test]
fn l9_an_event_wins_over_the_first_answer() {
    let mut w = Window::new();
    w.state(LibraryState::LoggedOut);
    w.act(|l| {
        l.first_state(
            Some(StateView::of(LibraryState::Ready)),
            &binding(1, ACCOUNT),
        )
    });
    assert!(w.library.sidebar().tree.is_none());
    let mut w = Window::new();
    w.act(|l| l.first_state(None, &binding(1, ACCOUNT)));
    w.act(|l| {
        l.first_state(
            Some(StateView::of(LibraryState::Ready)),
            &binding(1, ACCOUNT),
        )
    });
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
    assert!(w.name_at().is_some());
    w.act(|l| l.show(folder("NOTE/Note/Work")));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    assert_eq!((w.name_at(), w.picked()), (None, None));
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
    let card = seen.iter().find(|row| row.name == "b").unwrap();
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
    assert_eq!(list.error.unwrap(), SILENT);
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
    assert_eq!(list.error.unwrap(), SILENT);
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
    let (library, _) = Library::new(Memory::default(), None, true);
    assert_eq!(library.list().instead.unwrap().text, "Loading...");
    w.bind(false);
    w.act(|l| l.show(At::Bin));
    assert_eq!(w.library.list().title, "Recycle bin");
    w.show("NOTE/Note/Work");
    assert_eq!(w.library.list().title, "Work");
}

#[test]
fn l36_notes_that_cannot_be_read() {
    let (mut library, first) = Library::new(Memory::default(), None, true);
    let Some(Command::ReadNotes(ask)) = first.into_iter().last() else {
        panic!()
    };
    library.notes_read(ask, Err(NOTES_NOT_READ.to_owned()));
    let list = library.list();
    let error = list.error.unwrap();
    assert_eq!(error, NOTES_NOT_READ);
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
    assert_eq!(library.list().error.unwrap(), NOTES_NOT_READ);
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
    let (library, _) = Library::new(Memory::default(), None, true);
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
    w.act(|l| l.note_text_shown(opening, "key of Plan", 1, NOW));
    assert_eq!(w.library.next_change_ms(), Some(NOW + 1_000));
    w.act(|l| l.tick(NOW + 999));
    assert!(w.asked().is_empty());
    w.act(|l| l.tick(NOW + 1_000));
    assert_eq!(w.asked(), ["seen key of Plan"]);
    w.act(|l| l.tick(NOW + 9_000));
    assert!(w.asked().is_empty());

    // The text of a note that is not open any more.
    w.click("b.note");
    w.act(|l| l.note_text_shown(opening, "key of Plan", 1, NOW + 10_000));
    w.act(|l| l.tick(NOW + 20_000));
    // And a note that closed before its second was over.
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW + 20_000));
    w.act(|l| l.close_note());
    w.act(|l| l.tick(NOW + 30_000));
    assert!(!w.asked().iter().any(|line| line.starts_with("seen")));
}

#[test]
fn l40_seen_notes_stay_in_new_until_you_leave_it() {
    let mut w = Window::ready();
    w.click("Plan.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of Plan", 1, NOW));
    w.act(|l| l.tick(NOW + 1_000));
    w.saw("key of Plan");
    assert_eq!(w.names(), ["Plan.note", "b.note"]);
    let seen = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(
        seen.iter().map(|row| row.new).collect::<Vec<_>>(),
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
    let binding = w.library.binding();
    w.act(|l| l.bin_changed(binding, read.clone().into()));
    assert_eq!(w.names(), ["b", "a"]);
    w.click("a");
    assert_eq!((w.picked(), w.note()), (Some("a"), None));
    // A page of the old account that comes too late.
    for leave in [true, false] {
        w.relist(leave);
        assert_eq!(w.library.rows().len(), 0);
        w.act(|l| l.bin_changed(binding, read.clone().into()));
        assert_eq!(w.library.rows().len(), 0);
        let now = w.library.binding();
        w.act(|l| l.bin_changed(now, read.clone().into()));
        assert_eq!(w.library.rows().len(), 2);
        w.act(|l| l.bin_changed(binding, BinNow::default()));
        assert_eq!(w.library.rows().len(), 2);
    }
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
        enabled(&w.library.row_menu().unwrap().items)
    };
    assert_eq!(
        menu(&mut w, "b.note"),
        "Open, Save Markdown..., Save as PDF..., Rename, Download, Info, Delete"
    );
    assert_eq!(menu(&mut w, "c.pdf"), "Rename, Download, Info, Delete");
    assert_eq!(
        menu(&mut w, "a"),
        "Open, New Folder, Add Files..., Rename, Info, Delete"
    );
    // A note without text has nothing to save.
    w.show("INBOX/a");
    assert_eq!(
        menu(&mut w, "x.note"),
        "Open, (Save Markdown...), Save as PDF..., Rename, Download, Info, Delete"
    );
    w.act(|l| l.show(At::New));
    assert_eq!(
        menu(&mut w, "Plan.note"),
        "Open, Save Markdown..., Save as PDF..., Rename, Download, Info, Delete"
    );
    // The empty part of the list.
    assert!(w.library.list_menu().is_empty());
    w.show("INBOX");
    assert_eq!(enabled(&w.library.list_menu()), "New Folder, Add Files...");
    // The tree: a folder of the device takes files and is never changed.
    let tree = |w: &Window, path: &str| enabled(&w.library.tree_menu(path).items);
    assert_eq!(tree(&w, "INBOX"), "New Folder, Add Files...");
    assert_eq!(
        tree(&w, "INBOX/a"),
        "Open, New Folder, Add Files..., Rename, Info, Delete"
    );
    // New.
    assert_eq!(enabled(&w.library.new_menu()), "Mark All as Seen");
    w.act(|l| l.mark_all_seen());
    assert_eq!(enabled(&w.library.new_menu()), "(Mark All as Seen)");
    let (library, _) = Library::new(Memory::default(), None, true);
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

/// A card that waits for its text looks other than one that has none.
#[test]
fn a_card_knows_whether_its_text_is_still_to_come() {
    let mut w = Window::ready();
    let path = "NOTE/Note/Work/Plan.note".to_owned();
    w.texts.insert(path.clone(), String::new());
    w.holding = true;
    w.click("Plan.note");
    let card = |w: &mut Window| {
        let row = &w.library.rows_in_view(NOW, &Utc)[0];
        (row.text.is_some(), row.text_is_known)
    };
    assert_eq!(card(&mut w), (false, false));
    w.holding = false;
    w.release();
    assert_eq!(card(&mut w), (false, true));
    // The core reads the note again. Until its answer nothing on the card changes.
    w.holding = true;
    let changed = NotesChanged { paths: vec![path] };
    w.act(|library| library.notes_changed(&changed));
    w.library.words_changed();
    assert_eq!(card(&mut w), (false, true));
}

/// Two accounts can have a note with the same path.
#[test]
fn the_text_of_a_card_is_not_of_another_account() {
    let mut w = Window::ready();
    w.click("Plan.note");
    assert!(w.library.rows_in_view(NOW, &Utc)[0].text.is_some());
    w.relist(true);
    w.holding = true;
    w.click("Plan.note");
    let seen = w.library.rows_in_view(NOW, &Utc);
    assert_eq!((seen[0].name.as_str(), &seen[0].text), ("Plan", &None));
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
    let read = BinRead::new(vec![item], true, &common::places);
    let binding = w.library.binding();
    w.act(|l| l.bin_changed(binding, read.into()));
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
    w.relist(true);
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
    assert_eq!(seen.last().unwrap().name, "n0");
    assert!(seen.iter().all(|row| row.text.is_some()));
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
        assert!(seen.len() < 30);
        // The rows of this frame, not the ones of the first.
        assert!(seen[0].top <= top && top < seen[0].top + 96.0 * 10.0);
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

    // The folder with all of them is moved.
    let start = std::time::Instant::now();
    w.library.follow(&Change {
        from: "NOTE/Note".to_owned(),
        to: Some("INBOX/Note".to_owned()),
    });
    println!("a move of all notes takes {:?}", start.elapsed());
    let start = std::time::Instant::now();
    for frame in 0..100 {
        w.library.scrolled(frame as f32 * 900.0, 480.0);
        let seen = w.library.rows_in_view(NOW, &Utc);
        assert!(seen[0].path.starts_with("INBOX/Note/"));
    }
    let per_frame = start.elapsed() / 100;
    println!("a frame after it takes {per_frame:?}");
    assert!(per_frame.as_millis() < most);
}

#[test]
fn an_event_of_another_part_is_handed_on() {
    let news = News::of(LibraryEvent::Recycle, &common::places);
    assert!(matches!(news, News::Other(LibraryEvent::Recycle)));
    assert!(matches!(
        News::of(
            LibraryEvent::Relist {
                leave: true,
                binding: binding(3, ACCOUNT)
            },
            &common::places
        ),
        News::Relist { leave: true, binding: of } if of == binding(3, ACCOUNT)
    ));
    let read = FolderRead::new(
        listed("INBOX", vec![file("INBOX/a.pdf")], None, 1),
        &common::places,
    );
    assert_eq!(read.texts().collect::<Vec<_>>(), ["a.pdf"]);
}

// Faults that a review found.

/// The list can be folded away while its rows still hold words that run out.
#[test]
fn a_list_that_is_not_drawn_does_not_wake_the_window_again_and_again() {
    let mut w = Window::ready();
    w.library.rows_in_view(NOW, &Utc);
    for now in [
        NOW + common::DAY,
        NOW + common::DAY + 1,
        NOW + 9 * common::DAY,
    ] {
        w.act(|l| l.tick(now));
        let next = w.library.next_change_ms();
        assert!(next.is_none_or(|next| next > now), "{next:?} at {now}");
    }
    // At the very moment, too.
    w.library.rows_in_view(NOW, &Utc);
    let due = w.library.next_change_ms().unwrap();
    w.act(|l| l.tick(due));
    assert_eq!(w.library.next_change_ms(), None);
    // Drawn again, the words are right.
    let later = NOW + common::DAY;
    assert_eq!(
        w.library.rows_in_view(later, &Utc)[0].when,
        "Yesterday, 14:05"
    );
}

fn unrelated() -> NotesChanged {
    NotesChanged::default()
}

/// The lists come from files that are older than the rename until the pipeline wrote them anew.
#[test]
fn an_open_note_keeps_its_new_path_until_the_lists_know_it() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    let to = |from: &str, to: &str| Change {
        from: from.to_owned(),
        to: Some(to.to_owned()),
    };
    w.act(|l| l.follow(&to("INBOX/b.note", "INBOX/new.note")));
    w.act(|l| l.notes_changed(&unrelated()));
    assert_eq!(w.note(), Some("INBOX/new.note"));
    // Renamed once more, and then the lists learn the name in the middle first.
    w.act(|l| l.follow(&to("INBOX/new.note", "INBOX/last.note")));
    for path in ["INBOX/new.note", "INBOX/last.note"] {
        w.notes[1].path = path.to_owned();
        w.act(|l| l.notes_changed(&unrelated()));
        assert_eq!(w.note(), Some("INBOX/last.note"));
    }
    // And from then on a rename on the Supernote counts, also back to an old name.
    for path in ["INBOX/other.note", "INBOX/b.note"] {
        w.notes[1].path = path.to_owned();
        w.act(|l| l.notes_changed(&unrelated()));
        assert_eq!(w.note(), Some(path));
    }
}

/// The lists can miss a name in the middle. Then the names of before are over, too.
#[test]
fn a_note_can_go_back_to_a_name_it_had() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    for (from, to) in [("b", "new"), ("new", "last")] {
        let change = Change {
            from: format!("INBOX/{from}.note"),
            to: Some(format!("INBOX/{to}.note")),
        };
        w.act(|l| l.follow(&change));
    }
    for path in ["INBOX/last.note", "INBOX/b.note"] {
        w.notes[1].path = path.to_owned();
        w.act(|l| l.notes_changed(&unrelated()));
        assert_eq!(w.note(), Some(path));
    }
}

#[test]
fn a_note_that_was_renamed_on_the_supernote_keeps_the_path_it_was_opened_at() {
    let mut w = Window::ready();
    w.folder("INBOX", vec![file("INBOX/z.note")]);
    w.show("INBOX");
    w.click("z.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    for _ in 0..2 {
        w.act(|l| l.notes_changed(&unrelated()));
        assert_eq!(w.note(), Some("INBOX/z.note"));
    }
    w.notes[1].path = "INBOX/y.note".to_owned();
    w.act(|l| l.notes_changed(&unrelated()));
    assert_eq!(w.note(), Some("INBOX/y.note"));
}

/// INBOX with its first page, in the tree or in the list, where the next page failed.
fn failed_page(in_tree: bool, answers_first: bool) -> (Window, Vec<Entry>) {
    let mut w = Window::ready();
    w.answers_first = answers_first;
    let all: Vec<_> = (0..350).map(|i| dir(&format!("INBOX/{i:03}"))).collect();
    w.folder("INBOX", all.clone());
    if in_tree {
        w.holding = true;
        w.act(|l| l.toggle("INBOX"));
        let first = w.held.pop().unwrap();
        let next = w.answer(first);
        w.folders.remove("INBOX");
        w.holding = false;
        w.run(next);
        assert_eq!(w.library.tree().rows()[2].error.as_deref(), Some(SILENT));
    } else {
        w.show("INBOX");
        w.folders.remove("INBOX");
        w.scroll(24.0 * 70.0);
        assert_eq!(w.library.list().error.unwrap(), SILENT);
    }
    w.asked();
    w.state(LibraryState::Unreachable);
    assert!(w.asked().is_empty());
    w.folders.insert("INBOX".to_owned(), all.clone());
    (w, all)
}

#[test]
fn a_next_page_that_failed_is_tried_again() {
    type Try = fn(&mut Library) -> Vec<Command>;
    let ready: Try = |l| l.news(News::State(StateView::of(LibraryState::Ready)));
    let focus: Try = Library::window_focused;
    let click: Try = |l| l.show(folder("INBOX"));
    let again: Try = Library::try_again;
    let sort: Try = |l| l.sort_by(Column::Size);
    for answers_first in [false, true] {
        for (name, by) in [("ready", ready), ("focus", focus)] {
            let (mut w, all) = failed_page(true, answers_first);
            w.act(by);
            assert_eq!(w.library.tree().rows().len(), 6 + all.len(), "{name}");
            assert_eq!(w.library.tree().rows()[2].error, None);
        }
        for (name, by) in [
            ("ready", ready),
            ("focus", focus),
            ("click", click),
            ("again", again),
            ("sort", sort),
        ] {
            let (mut w, _) = failed_page(false, answers_first);
            if !["ready", "focus"].contains(&name) {
                // The state is told, and the page fails once more.
                let all = w.folders.remove("INBOX").unwrap();
                w.state(LibraryState::Ready);
                assert_eq!(w.library.list().error.unwrap(), SILENT);
                w.folders.insert("INBOX".to_owned(), all);
            }
            w.asked();
            w.act(by);
            if name == "click" {
                // At the top nothing is asked yet, but the error is gone.
                assert_eq!(w.library.list().error, None);
                w.scroll(24.0 * 70.0);
            }
            w.state(LibraryState::Ready);
            assert!(
                w.asked().contains(&"list:INBOX from 100".to_owned()),
                "{name}"
            );
            assert_eq!(w.library.list().error, None, "{name}");
            assert!(w.library.rows().len() >= 200, "{name}");
        }
    }
}

/// The error can overtake the event that says that the page loads.
#[test]
fn a_late_event_does_not_ask_for_a_failed_page_again() {
    let (mut w, _) = failed_page(true, true);
    w.folders.remove("INBOX");
    w.state(LibraryState::Ready);
    assert_eq!(w.asked(), ["tree:INBOX from 100"], "once");
}

#[test]
fn a_row_that_is_deleted_here_is_not_picked_any_more() {
    let mut w = Window::at("INBOX");
    w.click("c.pdf");
    let gone = Change {
        from: "INBOX/c.pdf".to_owned(),
        to: None,
    };
    w.act(|l| l.follow(&gone));
    assert_eq!((w.picked(), w.library.place().picked()), (None, None));
    assert_eq!(w.library.can(), [Action::NewFolder, Action::AddFiles]);
}

#[test]
fn l35_a_first_listing_that_failed_has_try_again() {
    // The server is silent, or it says that the folder is not there. The core tells that one with
    // an event too.
    for is_told in [false, true] {
        let mut w = Window::ready();
        let inbox = w.folders.remove("INBOX").unwrap();
        w.show("INBOX");
        if is_told {
            let mut gone = listed("INBOX", vec![], None, 900);
            gone.folder.complete = false;
            gone.folder.error = Some("This folder is not there anymore.".to_owned());
            let read = FolderRead::new(gone, &common::places);
            w.act(|l| {
                l.news(News::Folder {
                    folders_only: false,
                    read,
                })
            });
        }
        assert!(w.library.list().error.is_some());
        w.folder("INBOX", inbox);
        w.asked();
        w.revision = 900;
        w.act(Library::try_again);
        assert_eq!(w.asked(), ["list:INBOX"]);
        assert_eq!((w.library.rows().len(), w.library.list().error), (3, None));
    }
}

/// The name of a folder of the old account says something about it.
#[test]
fn l7_a_folder_that_the_new_account_does_not_have() {
    for is_told in [false, true] {
        let mut w = Window::at("INBOX/a");
        w.folders.remove("INBOX/a");
        w.failure = LibraryError::Rest(RestError::NotFound);
        w.holding = true;
        w.relist(true);
        assert_eq!(w.library.place().at(), &folder("INBOX/a"));
        if is_told {
            let mut gone = listed("INBOX/a", vec![], None, 900);
            gone.folder.complete = false;
            gone.folder.error = Some("This folder is not there anymore.".to_owned());
            let read = FolderRead::new(gone, &common::places);
            w.act(|l| {
                l.news(News::Folder {
                    folders_only: false,
                    read,
                })
            });
            assert_eq!(w.library.place().at(), &At::New);
        }
        w.release();
        assert_eq!(w.library.place().at(), &At::New);
        assert_eq!(w.names(), ["Plan.note", "b.note"]);
    }
    // For the same account it says so.
    let mut w = Window::at("INBOX/a");
    w.folders.remove("INBOX/a");
    w.relist(false);
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert!(w.library.list().error.is_some());
}

/// Once the new account listed the folder, one that goes says so.
#[test]
fn l7_a_folder_that_the_new_account_has_is_like_all_others() {
    let mut w = Window::at("INBOX/a");
    w.relist(true);
    assert_eq!(w.names(), ["x.note"]);
    let mut gone = listed("INBOX/a", vec![], None, 900);
    gone.folder.complete = false;
    gone.folder.error = Some("This folder is not there anymore.".to_owned());
    let read = FolderRead::new(gone, &common::places);
    w.act(|l| {
        l.news(News::Folder {
            folders_only: false,
            read,
        })
    });
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert!(w.library.list().error.is_some());
}

/// A folder with pages is there, and a folder that was clicked after the change is no old name.
#[test]
fn l7_the_new_account_leaves_only_the_folder_that_is_not_there() {
    let mut w = Window::at("INBOX/a");
    w.folder(
        "INBOX/a",
        (0..150).map(|i| file(&format!("INBOX/a/{i}"))).collect(),
    );
    w.relist(true);
    assert_eq!(w.library.place().at(), &folder("INBOX/a"));
    assert_eq!(w.library.rows().len(), 100);

    w.failure = LibraryError::Rest(RestError::NotFound);
    w.holding = true;
    w.relist(true);
    w.show("INBOX/not here");
    w.release();
    assert_eq!(w.library.place().at(), &folder("INBOX/not here"));
    assert!(w.library.list().error.is_some());
}

/// A window says it in each frame that draws the note.
#[test]
fn l39_the_same_text_in_each_frame_is_seen_after_one_second() {
    let mut w = Window::ready();
    w.click("Plan.note");
    let opening = w.library.place().note().unwrap().opening;
    w.asked();
    let mut frame = |now: u64, revision: u64| {
        w.act(|l| l.note_text_shown(opening, "key of Plan", revision, now));
        w.act(|l| l.tick(now));
        w.asked()
    };
    for ms in (0..1_000).step_by(16) {
        assert!(frame(NOW + ms, 1).is_empty());
    }
    assert_eq!(frame(NOW + 1_000, 1), ["seen key of Plan"]);
    // Once, until the text is another one.
    assert!(frame(NOW + 5_000, 1).is_empty());
    assert!(frame(NOW + 6_000, 2).is_empty());
    assert!(frame(NOW + 6_900, 2).is_empty());
    assert_eq!(frame(NOW + 7_000, 2), ["seen key of Plan"]);
    // The same note opened again counts again.
    let id = w.id("Plan.note");
    w.act(|l| l.close_note());
    w.act(|l| l.click(&id));
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of Plan", 2, NOW + 8_000));
    assert_eq!(w.library.next_change_ms(), Some(NOW + 9_000));
}

#[test]
fn a_window_knows_from_the_start_whether_it_can_be_seen() {
    for visible in [true, false] {
        let mut w = Window::new();
        let (library, first) = Library::new(Memory::default(), None, visible);
        w.library = library;
        w.run(first);
        w.click("Plan.note");
        let opening = w.library.place().note().unwrap().opening;
        w.act(|l| l.note_text_shown(opening, "key of Plan", 1, NOW));
        w.act(|l| l.scrolled(0.0, 480.0));
        w.library.rows_in_view(NOW, &Utc);
        let due = visible.then_some(NOW + 1_000);
        assert_eq!(w.library.next_change_ms(), due);
        // Hidden, nothing was counted.
        w.act(|l| l.visible(true, NOW + 700));
        let due = if visible { NOW + 1_000 } else { NOW + 1_700 };
        assert_eq!(w.library.next_change_ms(), Some(due));
    }
}

/// The names of folders and notes are of the account.
#[test]
fn what_is_remembered_of_another_account_is_dropped() {
    let mut sorts = Sorts::default();
    let by_size = Sort {
        by: Column::Size,
        ascending: false,
    };
    sorts.set(ListKind::Folder, by_size);
    let memory = |account: Option<&str>| Memory {
        account: account.map(str::to_owned),
        at: folder("INBOX/a"),
        open: vec!["INBOX".to_owned()],
        note: Some("INBOX/a/x.note".to_owned()),
        sorts,
    };
    let (library, _) = Library::new(memory(Some("me")), Some("me"), true);
    assert_eq!(library.memory(), memory(Some("me")));
    // Nobody is not the same as nobody.
    for (before, now) in [
        (Some("me"), Some("you")),
        (Some("me"), None),
        (None, Some("you")),
        (None, None),
    ] {
        let (library, _) = Library::new(memory(before), now, true);
        let only_sorts = Memory {
            account: now.map(str::to_owned),
            sorts,
            ..Memory::default()
        };
        assert_eq!(library.memory(), only_sorts);
    }
    // The account changes while the window is open.
    let mut w = Window::at("INBOX/a");
    w.relist(false);
    assert_eq!(w.library.memory().account.as_deref(), Some(ACCOUNT));
    w.act(|l| l.toggle("INBOX/a"));
    assert_eq!(w.library.memory().open, ["INBOX", "INBOX/a"]);
    // Until the new account answers, nothing of the old one is saved under its name.
    w.holding = true;
    w.leave_for("you");
    let you = Memory {
        account: Some("you".to_owned()),
        open: vec!["INBOX".to_owned()],
        ..Memory::default()
    };
    assert_eq!(w.library.memory(), you);
    w.release();
    assert_eq!(w.library.memory().at, folder("INBOX/a"));
    // All notes says nothing about an account.
    w.act(|l| l.show(At::All));
    w.relist(true);
    assert_eq!(w.library.memory().at, At::All);
}

/// The first lines come one after the other while the list scrolls. Each one is for one card.
#[test]
fn the_first_lines_of_a_note_change_only_its_card() {
    use notedown_app_model::time::{Clock, LocalTime};
    use std::cell::Cell;

    struct Counting(Cell<u32>);
    impl LocalTime for Counting {
        fn clock(&self, ms: u64) -> String {
            self.0.set(self.0.get() + 1);
            Utc.clock(ms)
        }
        fn date(&self, ms: u64) -> String {
            self.0.set(self.0.get() + 1);
            Utc.date(ms)
        }
        fn short_date(&self, ms: u64, year: bool) -> String {
            self.0.set(self.0.get() + 1);
            Utc.short_date(ms, year)
        }
        fn long_date(&self, ms: u64, clock: Clock) -> String {
            self.0.set(self.0.get() + 1);
            Utc.long_date(ms, clock)
        }
        fn midnight(&self, ms: u64, days: i32) -> u64 {
            Utc.midnight(ms, days)
        }
    }
    let local = Counting(Cell::new(0));
    let mut w = Window::ready();
    w.holding = true;
    w.click("Plan.note");
    let texts = |w: &mut Window| -> Vec<Option<String>> {
        let rows = w.library.rows_in_view(NOW, &local).iter();
        rows.map(|row| row.text.as_ref().map(|text| text.as_str().to_owned()))
            .collect()
    };
    assert_eq!(texts(&mut w), [None, None]);
    assert_eq!(local.0.replace(0), 2);
    let ask = w.held.remove(0);
    let next = w.answer(ask);
    w.run(next);
    let first = Some("text of NOTE/Note/Work/Plan.note".to_owned());
    assert_eq!(texts(&mut w), [first.clone(), None]);
    assert_eq!(local.0.get(), 0, "no row is built again");
    let ask = w.held.remove(0);
    let next = w.answer(ask);
    w.run(next);
    let second = Some("text of INBOX/b.note".to_owned());
    assert_eq!(texts(&mut w), [first, second]);

    // The table has no first lines, also when they come late.
    w.act(|l| {
        l.notes_changed(&NotesChanged {
            paths: vec!["INBOX/b.note".to_owned()],
        })
    });
    w.act(|l| l.close_note());
    assert_eq!(texts(&mut w), [None, None]);
    let is_lines = |command: &Command| matches!(command, Command::FirstLines(_));
    let at = w.held.iter().position(is_lines).unwrap();
    let ask = w.held.remove(at);
    let next = w.answer(ask);
    w.run(next);
    assert_eq!(texts(&mut w), [None, None]);
}

/// A runner answers each ask, also when the call panicked.
#[test]
fn every_ask_has_an_answer_for_a_call_that_ended_without_one() {
    let mut w = Window::at("INBOX");
    w.click("b.note");
    w.holding = true;
    w.held.clear();
    let mut fresh = Window::with(Memory::default());
    fresh.holding = true;
    fresh.bind(false);
    fresh.show("INBOX");
    fresh.act(|l| l.show(At::New));
    fresh.show("INBOX");
    let failed = |w: &mut Window, kind: &str| {
        let at = w
            .held
            .iter()
            .position(|command| said(command).starts_with(kind));
        let command = w.held.remove(at.unwrap_or_else(|| panic!("{kind}")));
        w.act(|l| match command {
            Command::List(ask) => {
                let answer = Err(ask.failed());
                l.listed(ask, answer)
            }
            Command::ReadNotes(ask) => {
                let answer = Err(ask.failed());
                l.notes_read(ask, answer)
            }
            Command::SeenAll(ask) => {
                let answer = Err(ask.failed());
                l.seen_all(ask, answer)
            }
            Command::FirstLines(ask) => {
                let answer = ask.failed();
                l.first_lines(ask, answer)
            }
            other => panic!("{other:?}"),
        });
    };
    let last = fresh.held.len() - 1;
    fresh.held.swap(0, last);
    failed(&mut fresh, "list:INBOX");
    assert_eq!(
        fresh.library.list().error.as_deref(),
        Some("The request failed (an error in Notedown).")
    );
    failed(&mut fresh, "notes");
    fresh.act(|l| l.show(At::New));
    assert_eq!(fresh.library.list().error.as_deref(), Some(NOTES_NOT_READ));

    w.act(|l| l.show(At::New));
    w.act(|l| l.mark_all_seen());
    failed(&mut w, "seen all");
    assert_eq!(w.library.notice(), Some(SEEN_NOT_SAVED));
    failed(&mut w, "lines");
    let rows = w.library.rows_in_view(NOW, &Utc);
    assert!(rows.iter().any(|row| row.text.is_none()));
}
