//! The search in the library. The names L48 to L99 are the ones of the feature list.

mod common;

use common::window::*;
use common::{MINUTE, NOW, Utc, file, note};
use notedown_app_core::library::{Found, LibraryError, LibraryState};
use notedown_app_core::notes::NotesChanged;
use notedown_app_core::search::{ContentHit, NOT_SEARCHED};
use notedown_app_model::command::{Command, FindAsk, TextAsk};
use notedown_app_model::library::{Focus, OPEN_AFTER_MS};
use notedown_app_model::place::{At, Block, Change};
use notedown_app_model::rows::{Form, Move, RowId, RowKind};
use notedown_app_model::search::{Line, NamesRead, Scope, TextRead, WAIT_MS};

fn hit(title: &str, path: &str, line: &str) -> ContentHit {
    ContentHit {
        key: format!("key of {title}"),
        path: path.to_owned(),
        title: title.to_owned(),
        page: 2,
        page_id: "P2".to_owned(),
        block_id: "B7".to_owned(),
        context: line.to_owned(),
    }
}

/// In the folder NOTE/Note/Work, with one name and two notes to find.
fn window() -> Window {
    let mut w = Window::ready();
    w.hits = vec![
        hit("b", "INBOX/b.note", "the plan for today"),
        hit("List", "NOTE/Note/List.note", "a plan"),
    ];
    w.show("NOTE/Note/Work");
    w.asked();
    w
}

fn type_text(w: &mut Window, text: &str) {
    w.act(|l| l.search_for(text));
}

/// Two frames: the first one starts the wait and the second one ends it.
fn wait(w: &mut Window) {
    w.act(|l| l.tick(NOW));
    w.act(|l| l.tick(NOW + WAIT_MS));
}

fn search(w: &mut Window, text: &str) {
    type_text(w, text);
    wait(w);
}

/// The rows and the lines between them, from top to bottom.
fn shown(w: &Window) -> Vec<String> {
    let rows = w.library.rows();
    let mut all: Vec<(f32, String)> = (0..rows.len())
        .map(|row| {
            let kind = match rows.id(row).unwrap() {
                RowId::Name(_) => "name",
                RowId::Text(_) => "text",
                other => panic!("{other:?}"),
            };
            (
                rows.offset(row),
                format!("{kind} {}", rows.path(row).unwrap()),
            )
        })
        .collect();
    all.extend(rows.lines().iter().map(|(top, line)| {
        let (Line::Heading(text) | Line::Text(text)) = line;
        (*top, (*text).to_owned())
    }));
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter().map(|(_, text)| text).collect()
}

fn error(w: &Window) -> Option<String> {
    w.library.list().error
}

fn is_busy(w: &Window) -> bool {
    w.library.search().is_busy
}

/// The asks of the run that was started last.
fn held(w: &mut Window) -> (Option<FindAsk>, Option<TextAsk>) {
    let (mut names, mut text) = (None, None);
    for command in std::mem::take(&mut w.held) {
        match command {
            Command::FindNames(ask) => names = Some(ask),
            Command::FindText(ask) => text = Some(ask),
            _ => {}
        }
    }
    (names, text)
}

fn names(paths: &[&str]) -> Result<NamesRead, LibraryError> {
    Ok(NamesRead::new(Found {
        entries: paths.iter().map(|path| file(path)).collect(),
        more: false,
    }))
}

fn texts(hits: &[ContentHit]) -> Result<TextRead, String> {
    Ok(TextRead::new(hits.to_vec(), "plan"))
}

const EMPTY: [&str; 4] = [
    "Names",
    "No names match.",
    "In the Text",
    "No text matches.",
];

// The field and the place.

#[test]
fn l48_the_results_take_the_place_of_the_list() {
    let mut w = window();
    let list = w.names();
    type_text(&mut w, "  ");
    assert!(!w.library.search().is_on);
    assert_eq!(w.names(), list);
    type_text(&mut w, " p");
    let search = w.library.search();
    assert!(search.is_on && search.is_busy);
    // The spaces stay in the field.
    assert_eq!(search.text, " p");
    assert_eq!(
        shown(&w),
        [
            "Names",
            "In the Text",
            "Type 2 characters or more to search the text."
        ]
    );
    type_text(&mut w, " ");
    assert_eq!((w.names(), w.library.search().text), (list, " "));
}

#[test]
fn l49_the_names_come_first_and_a_note_can_be_in_both() {
    let mut w = window();
    w.hits
        .push(hit("Plan", "NOTE/Note/Work/Plan.note", "Plan."));
    search(&mut w, "plan");
    assert_eq!(
        shown(&w),
        [
            "Names",
            "name NOTE/Note/Work/Plan.note",
            "In the Text",
            "text INBOX/b.note",
            "text NOTE/Note/List.note",
            "text NOTE/Note/Work/Plan.note",
        ]
    );
    let rows = w.library.rows_in_view(NOW, &Utc);
    let name = &rows[0];
    assert_eq!(
        (name.name.as_str(), name.marks.is_none()),
        ("Plan.note", true)
    );
    let text = &rows[1];
    assert_eq!((text.name.as_str(), text.pages.as_str()), ("b", "Page 2"));
    let line = text.text.as_ref().unwrap().as_str();
    assert_eq!(line, "the plan for today");
    let marks = text.marks.as_ref().unwrap();
    assert_eq!(
        marks.iter().map(|at| &line[at.clone()]).collect::<Vec<_>>(),
        ["plan"]
    );
    assert!(!is_busy(&w) && error(&w).is_none());
}

/// Whole words, as the search of the text takes them.
#[test]
fn the_found_words_are_marked() {
    let marked = |line: &str, query: &str| {
        let mut w = window();
        w.hits = vec![hit("b", "INBOX/b.note", line)];
        search(&mut w, query);
        let rows = w.library.rows_in_view(NOW, &Utc);
        let row = rows.iter().find(|row| row.marks.is_some()).unwrap();
        let line = row.text.as_ref().unwrap().as_str().to_owned();
        let marks = row.marks.clone().unwrap();
        marks
            .into_iter()
            .map(|at| line[at].to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(marked("Plan, plans and a PLAN", "plan"), ["Plan", "PLAN"]);
    assert_eq!(
        marked("milk  and\n Bread", "bread, milk"),
        ["milk", "Bread"]
    );
    assert_eq!(marked("Über das Öl", "öl über"), ["Über", "Öl"]);
    assert_eq!(marked("שלום עולם", "עולם"), ["עולם"]);
    assert_eq!(marked("nothing here", "plan"), Vec::<String>::new());
}

#[test]
fn l50_the_scope() {
    let mut w = window();
    let scope = |w: &Window| {
        let search = w.library.search();
        (search.scope, search.can_be_here)
    };
    assert_eq!(Scope::ALL.map(Scope::label), ["This folder", "Everywhere"]);
    assert_eq!(scope(&w), (Scope::Everywhere, true));
    search(&mut w, "plan");
    assert_eq!(w.asked(), ["names plan", "text plan"]);
    w.act(|l| l.set_scope(Scope::Here));
    wait(&mut w);
    let below = [
        "names plan below NOTE/Note/Work",
        "text plan below NOTE/Note/Work",
    ];
    assert_eq!(w.asked(), below);
    // The same one again asks nothing.
    w.act(|l| l.set_scope(Scope::Here));
    assert!(!is_busy(&w));
    // An empty field keeps it.
    w.act(|l| l.end_search());
    assert_eq!(scope(&w), (Scope::Here, true));
    // The bin cannot be searched.
    w.act(|l| l.show(At::Bin));
    assert_eq!(scope(&w), (Scope::Everywhere, false));
    w.asked();
    search(&mut w, "plan");
    w.act(|l| l.set_scope(Scope::Here));
    assert_eq!(scope(&w), (Scope::Everywhere, false));
    assert_eq!(w.asked(), ["names plan", "text plan"]);
}

// How it runs.

#[test]
fn l51_fast_typing_asks_once_after_the_wait() {
    let mut w = window();
    for (n, text) in ["p", "pl", "pla", "plan"].into_iter().enumerate() {
        type_text(&mut w, text);
        assert_eq!(
            w.library.next_change_ms(),
            Some(0),
            "a frame starts the wait"
        );
        w.act(|l| l.tick(NOW + n as u64 * 50));
        assert_eq!(
            w.library.next_change_ms(),
            Some(NOW + n as u64 * 50 + WAIT_MS)
        );
    }
    w.act(|l| l.tick(NOW + 150 + WAIT_MS - 1));
    assert!(w.asked().is_empty() && is_busy(&w));
    w.act(|l| l.tick(NOW + 150 + WAIT_MS));
    assert_eq!(w.asked(), ["names plan", "text plan"]);
    // Nothing wakes the window any more.
    assert_eq!(w.library.next_change_ms(), None);
    // Spaces around the text are no other question.
    type_text(&mut w, " plan ");
    assert_eq!((is_busy(&w), w.library.next_change_ms()), (false, None));
}

#[test]
fn a_hidden_window_waits_without_a_frame() {
    let mut w = window();
    type_text(&mut w, "plan");
    w.act(|l| l.visible(false, NOW));
    assert_eq!(w.library.next_change_ms(), None);
    w.act(|l| l.visible(true, NOW + MINUTE));
    wait(&mut w);
    assert_eq!(w.asked(), ["names plan", "text plan"]);
}

#[test]
fn the_wait_ends_also_when_the_clock_is_set_back() {
    let mut w = window();
    type_text(&mut w, "plan");
    w.act(|l| l.tick(NOW));
    w.act(|l| l.tick(NOW - MINUTE));
    assert_eq!(w.asked(), ["names plan", "text plan"]);
}

#[test]
fn l51_a_slow_old_answer_does_not_replace_a_new_one() {
    let mut w = window();
    w.holding = true;
    search(&mut w, "plan");
    let (old_names, old_text) = held(&mut w);
    search(&mut w, "plant");
    assert!(w.asked().contains(&"end".to_owned()));
    let (new_names, new_text) = held(&mut w);
    w.act(|l| l.found_names(new_names.unwrap(), names(&["INBOX/plant.note"])));
    assert!(is_busy(&w));
    w.act(|l| l.found_text(new_text.unwrap(), texts(&[])));
    assert!(!is_busy(&w));
    let new = shown(&w);
    assert_eq!(
        new,
        [
            "Names",
            "name INBOX/plant.note",
            "In the Text",
            "No text matches."
        ]
    );
    w.act(|l| l.found_names(old_names.unwrap(), names(&["INBOX/plan.note"])));
    w.act(|l| l.found_text(old_text.unwrap(), Err("old".to_owned())));
    assert_eq!((shown(&w), error(&w), is_busy(&w)), (new, None, false));
}

/// The old answers come while the new search still waits for its own.
#[test]
fn l51_an_old_answer_is_not_taken_for_the_new_one() {
    let mut w = window();
    let before = {
        search(&mut w, "plan");
        shown(&w)
    };
    w.holding = true;
    search(&mut w, "plant");
    let (old_names, old_text) = held(&mut w);
    search(&mut w, "plants");
    let (new_names, new_text) = held(&mut w);
    w.act(|l| l.found_names(old_names.unwrap(), names(&["INBOX/old plant.note"])));
    w.act(|l| l.found_text(old_text.unwrap(), Err("old".to_owned())));
    assert_eq!((shown(&w), error(&w), is_busy(&w)), (before, None, true));
    w.act(|l| l.found_names(new_names.unwrap(), names(&[])));
    w.act(|l| l.found_text(new_text.unwrap(), texts(&[])));
    assert_eq!(
        (shown(&w), is_busy(&w)),
        (EMPTY.map(str::to_owned).to_vec(), false)
    );
}

#[test]
fn l51_the_rows_stay_until_the_new_ones_are_there() {
    let mut w = window();
    search(&mut w, "plan");
    let before = shown(&w);
    w.holding = true;
    search(&mut w, "plan b");
    assert_eq!(shown(&w), before);
    let (asked_names, asked_text) = held(&mut w);
    // Each part comes when it is there.
    w.act(|l| l.found_names(asked_names.unwrap(), names(&[])));
    assert_eq!(shown(&w)[..2], ["Names", "In the Text"]);
    w.act(|l| l.found_text(asked_text.unwrap(), texts(&[])));
    assert_eq!(shown(&w), EMPTY);
}

#[test]
fn l51_l53_short_texts() {
    let mut w = window();
    w.hits.clear();
    search(&mut w, "q");
    assert_eq!(w.asked(), ["names q"]);
    assert_eq!(
        shown(&w)[1..],
        [
            "No names match.",
            "In the Text",
            "Type 2 characters or more to search the text."
        ]
    );
    search(&mut w, "--");
    assert_eq!(w.asked(), ["names --"]);
    assert_eq!(
        (shown(&w), error(&w)),
        (EMPTY.map(str::to_owned).to_vec(), None)
    );
    w.more_names = true;
    search(&mut w, "plan");
    assert_eq!(
        shown(&w)[2],
        "More than 200 names. Type more to narrow the list."
    );
}

#[test]
fn l51_the_names_of_a_list_come_with_each_key() {
    let mut w = window();
    w.act(|l| l.show(At::New));
    w.hits = vec![
        hit("List", "NOTE/Note/List.note", "x"),
        hit("b", "INBOX/b.note", "x"),
    ];
    w.act(|l| l.set_scope(Scope::Here));
    w.asked();
    type_text(&mut w, "PLAN.n");
    assert_eq!(
        shown(&w),
        ["Names", "name NOTE/Note/Work/Plan.note", "In the Text"]
    );
    assert!(is_busy(&w));
    wait(&mut w);
    // The text is asked without a folder, and only the notes of the list count.
    assert_eq!(w.asked(), ["text PLAN.n"]);
    assert_eq!(shown(&w)[2..], ["In the Text", "text INBOX/b.note"]);
    // In the order of the core, whatever the list is sorted by.
    search(&mut w, "note");
    let found = ["name NOTE/Note/Work/Plan.note", "name INBOX/b.note"];
    assert_eq!(shown(&w)[1..3], found);
}

#[test]
fn l51_a_failed_part_leaves_the_other_one() {
    let mut w = window();
    w.holding = true;
    search(&mut w, "plan");
    let (asked_names, asked_text) = held(&mut w);
    w.act(|l| l.found_names(asked_names.unwrap(), names(&["INBOX/plan.note"])));
    // What the program says can have a path in it.
    w.act(|l| {
        l.found_text(
            asked_text.unwrap(),
            Err(format!("{NOT_SEARCHED} /Users/me")),
        )
    });
    assert_eq!(error(&w).as_deref(), Some(NOT_SEARCHED));
    assert_eq!(shown(&w), ["Names", "name INBOX/plan.note", "In the Text"]);

    // The later error shows. "Try Again" asks again.
    search(&mut w, "plans");
    assert_eq!(error(&w), None);
    let (asked_names, asked_text) = held(&mut w);
    let failed = asked_text.as_ref().unwrap().failed();
    w.act(|l| l.found_text(asked_text.unwrap(), Err(failed)));
    let silent = LibraryError::NotReady(LibraryState::Unreachable);
    w.act(|l| l.found_names(asked_names.unwrap(), Err(silent.clone())));
    assert_eq!((error(&w), is_busy(&w)), (Some(silent.to_string()), false));
    assert_eq!(shown(&w), ["Names", "In the Text"]);
    w.holding = false;
    w.asked();
    w.act(|l| l.try_again());
    wait(&mut w);
    assert_eq!(w.asked(), ["names plans", "text plans"]);
    assert_eq!(error(&w), None);
}

#[test]
fn l51_a_list_that_is_not_loaded() {
    let mut w = Window::new();
    w.act(|l| l.set_scope(Scope::Here));
    // Another account came, and its notes are still read.
    w.holding = true;
    w.bind(true);
    type_text(&mut w, "plan");
    assert_eq!(w.library.search().scope, Scope::Here);
    assert!(is_busy(&w));
    assert_eq!(shown(&w), ["Names", "In the Text"]);
    assert_eq!(w.library.next_change_ms(), None);
    // The list fails.
    let at = w
        .held
        .iter()
        .position(|c| matches!(c, Command::ReadNotes(_)));
    let Command::ReadNotes(ask) = w.held.remove(at.unwrap()) else {
        panic!()
    };
    w.act(|l| l.notes_read(ask, Err("The store is gone.".to_owned())));
    assert!(!is_busy(&w));
    assert_eq!(error(&w).as_deref(), Some("The store is gone."));
    // It comes after all, and the search runs in it.
    w.release();
    w.asked();
    w.act(|l| l.try_again());
    assert_eq!((error(&w), w.names()), (None, vec!["Plan.note".to_owned()]));
    wait(&mut w);
    assert_eq!(w.asked(), ["notes", "text plan"]);
}

#[test]
fn l52_it_runs_again_when_what_it_looks_through_changed() {
    let mut w = window();
    w.act(|l| l.show(At::New));
    w.act(|l| l.set_scope(Scope::Here));
    search(&mut w, "b");
    w.click("b.note");
    let opening = w.library.place().note().unwrap().opening;
    w.act(|l| l.note_text_shown(opening, "key of b", 1, NOW));
    w.act(|l| l.tick(NOW + 1_000));
    w.asked();
    // The same notes, also when one of them is seen: it stays in New until New is left.
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    w.saw("key of b");
    wait(&mut w);
    assert_eq!(w.asked(), ["notes", "notes"]);
    assert_eq!(w.names(), ["b.note"]);
    w.notes.push(note("bb", "INBOX/bb.note", NOW));
    w.new.push("key of bb".to_owned());
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert!(w.names().contains(&"bb.note".to_owned()));
    // With "Everywhere" nothing runs again.
    w.act(|l| l.set_scope(Scope::Everywhere));
    wait(&mut w);
    w.asked();
    w.notes.pop();
    w.act(|l| l.notes_changed(&NotesChanged::default()));
    assert!(!is_busy(&w));
    assert_eq!(w.asked(), ["notes"]);
}

/// The binding of the library ends its calls, and the search runs again in the new one.
#[test]
fn a_new_binding_ends_no_search() {
    let mut w = window();
    w.holding = true;
    search(&mut w, "plan");
    let (asked, _) = held(&mut w);
    w.act(|l| l.found_names(asked.unwrap(), Err(LibraryError::Changed)));
    assert_eq!((is_busy(&w), error(&w)), (true, None));
    w.holding = false;
    w.asked();
    w.bind(false);
    wait(&mut w);
    let asked = w.asked();
    assert!(asked.contains(&"names plan".to_owned()), "{asked:?}");
    assert!(!is_busy(&w));
}

// The results as a list.

#[test]
fn l55_a_click_on_a_note_opens_it_and_the_results_stay() {
    let mut w = window();
    search(&mut w, "plan");
    let results = shown(&w);
    let id = w.library.rows().id(1).unwrap();
    w.act(|l| l.click(&id));
    let block = Block {
        page: "P2".to_owned(),
        block: "B7".to_owned(),
    };
    let open = w.library.place().note().unwrap().clone();
    assert_eq!(
        (open.path.as_str(), open.block.as_ref()),
        ("INBOX/b.note", Some(&block))
    );
    assert_eq!(shown(&w), results);
    assert_eq!(w.library.rows().form(), Form::Cards);
    assert_eq!(w.library.rows().picked(), Some(1));
    // The same one again goes to its place again.
    w.act(|l| l.click(&id));
    assert_ne!(w.library.place().note().unwrap().opening, open.opening);
    // A note that was found by its name opens at its start.
    let id = w.library.rows().id(0).unwrap();
    w.act(|l| l.click(&id));
    let open = w.library.place().note().unwrap();
    assert_eq!(
        (open.path.as_str(), &open.block),
        ("NOTE/Note/Work/Plan.note", &None)
    );
    // The note closes and the results stay.
    w.act(|l| l.close_note());
    assert_eq!(shown(&w), results);
    assert_eq!(w.library.rows().form(), Form::Table);
}

#[test]
fn l55_another_file_is_picked_and_shows_in_its_folder() {
    for keys in [false, true] {
        let mut w = window();
        w.library.search_for("c.pdf");
        wait(&mut w);
        let id = w.library.rows().id(0).unwrap();
        assert_eq!(w.library.rows().kind(0), Some(RowKind::File));
        w.act(|l| l.click(&id));
        assert_eq!((w.picked(), w.note()), (Some("c.pdf"), None));
        assert!(w.library.search().is_on);
        w.act(|l| if keys { l.enter() } else { l.double_click(&id) });
        assert!(!w.library.search().is_on && w.library.search().text.is_empty());
        assert_eq!(w.library.place().at(), &folder("INBOX"));
        assert_eq!(w.picked(), Some("c.pdf"));
    }
}

/// The file can be on a page that is not loaded yet.
#[test]
fn a_file_is_found_on_a_late_page_of_its_folder() {
    let mut w = window();
    let mut paths: Vec<_> = (0..350).map(|n| format!("INBOX/{n:03}.pdf")).collect();
    paths.sort();
    w.folder("INBOX", paths.iter().map(|path| file(path)).collect());
    search(&mut w, "349");
    w.act(|l| l.key(Move::Down, NOW));
    w.act(|l| l.enter());
    assert_eq!((w.library.rows().len(), w.picked()), (350, Some("349.pdf")));
}

#[test]
fn the_keys_go_through_the_results() {
    let mut w = window();
    search(&mut w, "plan");
    w.act(|l| l.key(Move::Down, NOW));
    w.act(|l| l.key(Move::Down, NOW));
    assert_eq!((w.library.rows().picked(), w.note()), (Some(1), None));
    w.act(|l| l.enter());
    assert_eq!(
        (w.library.take_focus(), w.note()),
        (None, Some("INBOX/b.note"))
    );
    // Beside a note the next one opens after a rest.
    w.act(|l| l.key(Move::Down, NOW));
    assert_eq!(w.note(), Some("INBOX/b.note"));
    w.act(|l| l.tick(NOW + OPEN_AFTER_MS));
    assert_eq!(w.note(), Some("NOTE/Note/List.note"));
    assert!(w.library.place().note().unwrap().block.is_some());
    w.act(|l| l.enter());
    assert_eq!(w.library.take_focus(), Some(Focus::Note));
}

#[test]
fn the_heading_comes_with_the_first_row_below_it() {
    let mut w = window();
    w.folder(
        "INBOX",
        (0..60)
            .map(|n| file(&format!("INBOX/plan {n}.pdf")))
            .collect(),
    );
    w.hits = (0..60)
        .map(|n| hit(&n.to_string(), &format!("INBOX/{n}.note"), "plan"))
        .collect();
    search(&mut w, "plan");
    w.act(|l| l.key(Move::End, NOW));
    w.library.take_jump();
    let last_names = w.library.rows().len() - w.hits.len();
    let id = w.library.rows().id(last_names).unwrap();
    w.scroll(w.library.rows().offset(last_names));
    w.act(|l| l.right_click(&id));
    let lines = w.library.rows().lines();
    let heading = lines
        .iter()
        .find(|(_, line)| *line == Line::Heading("In the Text"));
    let top = heading.unwrap().0;
    assert_eq!(w.library.take_jump(), Some(top));
    w.act(|l| l.key(Move::Home, NOW));
    assert_eq!(w.library.take_jump(), Some(0.0));
}

#[test]
fn another_question_starts_at_the_top_and_the_same_one_stays() {
    let mut w = window();
    w.folder(
        "INBOX",
        (0..90)
            .map(|n| file(&format!("INBOX/plan {n}.pdf")))
            .collect(),
    );
    search(&mut w, "plan");
    w.library.take_jump();
    w.scroll(800.0);
    let id = w.library.rows().id(40).unwrap();
    w.act(|l| l.right_click(&id));
    w.library.take_jump();
    // It fails and runs again by itself.
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/none".to_owned(),
            to: None,
        })
    });
    wait(&mut w);
    assert_eq!(
        (w.library.take_jump(), w.library.rows().picked()),
        (None, Some(40))
    );
    search(&mut w, "plan 1");
    assert_eq!(
        (w.library.take_jump(), w.library.rows().picked()),
        (Some(0.0), None)
    );
}

#[test]
fn it_has_no_menus_and_no_actions_of_the_list_behind_it() {
    let mut w = window();
    w.click("Plan.note");
    assert!(!w.library.can().is_empty());
    search(&mut w, "plan");
    let id = w.library.rows().id(0).unwrap();
    w.act(|l| l.right_click(&id));
    assert!(w.library.can().is_empty());
    assert!(w.library.row_menu().is_empty() && w.library.list_menu().is_empty());
}

// The end.

#[test]
fn l56_the_list_comes_back_as_it_was() {
    let mut w = window();
    w.folder(
        "INBOX",
        (0..90).map(|n| file(&format!("INBOX/{n}.pdf"))).collect(),
    );
    w.show("INBOX");
    w.click("40.pdf");
    w.library.take_jump();
    w.scroll(700.0);
    search(&mut w, "plan");
    w.scroll(10.0);
    let id = w.library.rows().id(0).unwrap();
    w.act(|l| l.right_click(&id));
    w.holding = true;
    type_text(&mut w, "plan b");
    wait(&mut w);
    w.asked();
    w.act(|l| l.end_search());
    assert_eq!(w.asked(), ["end"]);
    let search = w.library.search();
    assert!(search.text.is_empty() && !search.is_busy);
    assert_eq!((w.library.rows().len(), w.picked()), (90, Some("40.pdf")));
    assert_eq!(w.library.take_jump(), Some(700.0));
    // Late answers change nothing.
    let (asked, _) = held(&mut w);
    w.act(|l| l.found_names(asked.unwrap(), names(&["INBOX/plan.note"])));
    assert_eq!(w.library.rows().len(), 90);
}

#[test]
fn l56_what_ends_a_search_and_what_does_not() {
    let started = || {
        let mut w = window();
        search(&mut w, "plan");
        let id = w.library.rows().id(1).unwrap();
        w.act(|l| l.click(&id));
        w
    };
    let mut w = started();
    w.act(|l| l.toggle("INBOX"));
    assert!(w.library.search().is_on);
    w.act(|l| l.show(At::All));
    assert_eq!(
        (w.library.search().is_on, w.note()),
        (false, Some("INBOX/b.note"))
    );
    let mut w = started();
    w.act(|l| l.open_part("NOTE/Note"));
    assert_eq!(
        (w.library.search().is_on, w.note()),
        (false, Some("INBOX/b.note"))
    );
    // From the bin the list is New, because the note does not open beside the bin.
    let mut w = window();
    w.act(|l| l.show(At::Bin));
    search(&mut w, "plan");
    let id = w.library.rows().id(1).unwrap();
    w.act(|l| l.click(&id));
    assert_eq!(w.library.rows().form(), Form::Cards);
    w.act(|l| l.end_search());
    assert_eq!(
        (w.library.place().at(), w.note()),
        (&At::New, Some("INBOX/b.note"))
    );
}

#[test]
fn another_account_ends_the_search() {
    let mut w = window();
    w.act(|l| l.set_scope(Scope::Here));
    w.holding = true;
    search(&mut w, "plan");
    let (asked_names, asked_text) = held(&mut w);
    w.asked();
    w.act(|l| l.news(relist(true)));
    assert_eq!(w.asked()[0], "end");
    let is_empty = |w: &Window| {
        let search = w.library.search();
        search.text.is_empty() && !search.is_on && !search.is_busy && error(w).is_none()
    };
    assert!(is_empty(&w));
    w.act(|l| l.found_names(asked_names.unwrap(), names(&["INBOX/plan.note"])));
    w.act(|l| l.found_text(asked_text.unwrap(), Err("x".to_owned())));
    assert!(is_empty(&w));
    type_text(&mut w, "p");
    assert!(w.library.rows().is_empty());
}

/// A note that was renamed here shows with its new name before the store has it.
#[test]
fn a_found_note_has_the_path_of_the_lists() {
    let mut w = window();
    w.act(|l| {
        l.follow(&Change {
            from: "INBOX/b.note".to_owned(),
            to: Some("NOTE/Note/new.note".to_owned()),
        })
    });
    search(&mut w, "plan");
    assert_eq!(shown(&w)[3], "text NOTE/Note/new.note");
    let rows = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(rows[1].name, "new");
}

#[test]
fn nothing_private_is_in_a_log() {
    let mut w = window();
    w.folder("INBOX", vec![file("INBOX/secret.note")]);
    w.hits = vec![hit("secret", "INBOX/secret.note", "a secret line")];
    w.holding = true;
    search(&mut w, "secret");
    let mut words = format!("{:?}", w.held);
    w.release();
    let rows = w.library.rows_in_view(NOW, &Utc);
    assert_eq!(rows.len(), 2);
    words += &format!("{rows:?}");
    words += &format!("{:?}", w.library.rows().id(0));
    words += &format!("{:?}", w.library.search());
    words += &format!("{:?}", names(&["INBOX/secret.note"]));
    words += &format!("{:?}", texts(&w.hits));
    assert!(!words.contains("secret"), "{words}");
}

/// 200 names and 1000 notes cost nothing in a frame.
#[test]
fn a_large_result() {
    let mut w = window();
    w.folder(
        "INBOX",
        (0..200)
            .map(|n| file(&format!("INBOX/plan {n}.pdf")))
            .collect(),
    );
    w.hits = (0..1_000)
        .map(|n| {
            hit(
                &n.to_string(),
                &format!("INBOX/{n}.note"),
                &"plan ".repeat(40),
            )
        })
        .collect();
    search(&mut w, "plan");
    assert_eq!(w.library.rows().len(), 1_201);
    let start = std::time::Instant::now();
    for frame in 0..200 {
        w.library.take_jump();
        w.library.scrolled(frame as f32 * 250.0, 480.0);
        assert!(w.library.rows_in_view(NOW, &Utc).len() < 60);
        w.library.list();
        w.library.search();
    }
    let per_frame = start.elapsed() / 200;
    println!("a frame with other rows takes {per_frame:?}");
    assert!(per_frame.as_millis() < if cfg!(debug_assertions) { 20 } else { 1 });
}
