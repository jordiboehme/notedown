//! Where the window is, and what a path is called.

use notedown_app_model::paths::{Part, folder_label, parts, takes_files};
use notedown_app_model::place::{At, Change, PathView, Place};

fn part(label: &str, path: Option<&str>) -> Part {
    Part {
        label: label.to_owned(),
        path: path.map(str::to_owned),
    }
}

fn at(path: &str) -> At {
    At::Folder(path.to_owned())
}

#[test]
fn a_folder_of_the_device_is_one_part() {
    assert_eq!(
        parts("DOCUMENT/Document/Books/Sci-Fi"),
        [
            part("Document", Some("DOCUMENT/Document")),
            part("Books", Some("DOCUMENT/Document/Books")),
            part("Sci-Fi", Some("DOCUMENT/Document/Books/Sci-Fi")),
        ]
    );
    assert_eq!(
        parts("NOTE/MyStyle"),
        [part("MyStyle", Some("NOTE/MyStyle"))]
    );
    assert_eq!(
        parts("INBOX/a"),
        [part("Inbox", Some("INBOX")), part("a", Some("INBOX/a"))]
    );
    assert!(parts("").is_empty());
}

/// Each step holds its whole path, so a deep one must not fill the memory.
#[test]
fn a_path_without_end_is_cut() {
    let deep = format!("NOTE/Note{}", "/a".repeat(200_000));
    let steps = parts(&deep);
    assert_eq!(steps.len(), 101);
    assert_eq!(steps[0].label, "Note");
    assert_eq!(steps[100].path.as_ref(), Some(&deep));
    assert!(folder_label(&deep).chars().count() <= 203);
    let doubled = parts("INBOX//a/");
    assert_eq!(
        doubled.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
        ["Inbox", "a"]
    );
}

#[test]
fn a_path_outside_the_six_shows_each_part() {
    assert_eq!(
        parts("NOTE/Other"),
        [
            part("NOTE", Some("NOTE")),
            part("Other", Some("NOTE/Other"))
        ]
    );
    // Only a whole name counts.
    assert_eq!(parts("INBOXES"), [part("INBOXES", Some("INBOXES"))]);
}

#[test]
fn the_folder_of_a_note_in_words() {
    assert_eq!(folder_label("NOTE/Note/Work/Meeting.note"), "Note / Work");
    assert_eq!(folder_label("INBOX/a.pdf"), "Inbox");
    assert_eq!(folder_label("a.pdf"), "");
    assert_eq!(folder_label("INBOX/a\n\u{202e}b/c.pdf"), "Inbox / a b");
}

#[test]
fn where_files_may_go() {
    for (path, takes) in [
        ("NOTE/Note", true),
        ("INBOX/a/b", true),
        ("NOTE", false),
        ("NOTE/Other", false),
        ("INBOXES", false),
        ("INBOX/.hidden", false),
        ("INBOX/.hidden/a", false),
        ("INBOX/a.b", true),
        ("", false),
    ] {
        assert_eq!(takes_files(path), takes, "{path}");
    }
}

fn path_at(place: At) -> PathView {
    let mut here = Place::default();
    here.show(place);
    here.path()
}

#[test]
fn the_path_of_a_shown_folder() {
    let view = path_at(at("NOTE/Note/Work/2026"));
    assert_eq!(
        view.parts,
        [
            part("Note", Some("NOTE/Note")),
            part("Work", Some("NOTE/Note/Work")),
            part("2026", Some("NOTE/Note/Work/2026")),
        ]
    );
    assert_eq!(view.full, "Note / Work / 2026");
}

#[test]
fn the_path_of_the_open_note_wins() {
    let mut place = Place::default();
    place.show(At::New);
    place.open_note("DOCUMENT/Document/a/Plan.note", None);
    let view = place.path();
    assert_eq!(
        view.parts,
        [
            part("Document", Some("DOCUMENT/Document")),
            part("a", Some("DOCUMENT/Document/a")),
            part("Plan", None),
        ]
    );
    assert_eq!(view.full, "Document / a / Plan");
    place.close_note();
    assert_eq!(place.path().full, "New");
}

#[test]
fn the_other_places_have_a_name() {
    for (place, name) in [
        (At::New, "New"),
        (At::All, "All notes"),
        (At::Bin, "Recycle bin"),
    ] {
        let view = path_at(place);
        assert_eq!(view.parts, [part(name, None)]);
        assert_eq!(view.full, name);
    }
}

#[test]
fn a_note_opened_again_is_another_opening() {
    let mut place = Place::default();
    place.open_note("INBOX/a.note", None);
    let first = place.note().unwrap().opening;
    place.open_note("INBOX/a.note", None);
    assert_ne!(place.note().unwrap().opening, first);
}

fn change(from: &str, to: Option<&str>) -> Change {
    Change {
        from: from.to_owned(),
        to: to.map(str::to_owned),
    }
}

/// Shows INBOX/a/b with INBOX/a/b/x.note picked and open, and lets it follow the change.
fn after(from: &str, to: Option<&str>) -> (At, Option<String>, Option<String>) {
    let mut place = Place::default();
    place.show(at("INBOX/a/b"));
    place.pick("INBOX/a/b/x.note");
    place.open_note("INBOX/a/b/x.note", None);
    place.follow(&change(from, to));
    let note = place.note().map(|note| note.path.clone());
    (place.at().clone(), place.picked().map(str::to_owned), note)
}

#[test]
fn what_is_shown_follows_a_change() {
    let own = |path: &str| Some(path.to_owned());
    // The shown folder, and one above it: it is shown anew, with nothing picked.
    assert_eq!(
        after("INBOX/a/b", Some("INBOX/z")),
        (at("INBOX/z"), None, own("INBOX/z/x.note"))
    );
    assert_eq!(
        after("INBOX/a", Some("EXPORT/a")),
        (at("EXPORT/a/b"), None, own("EXPORT/a/b/x.note"))
    );
    // Deleted: the folder above it.
    assert_eq!(after("INBOX/a", None), (at("INBOX"), None, None));
    assert_eq!(after("INBOX/a/b", None), (at("INBOX/a"), None, None));
    // The note itself.
    assert_eq!(
        after("INBOX/a/b/x.note", Some("INBOX/a/b/y.note")),
        (
            at("INBOX/a/b"),
            own("INBOX/a/b/y.note"),
            own("INBOX/a/b/y.note")
        )
    );
    assert_eq!(
        after("INBOX/a/b/x.note", None),
        (at("INBOX/a/b"), None, None)
    );
    // Into another folder: its row is not here any more, but the note stays open.
    assert_eq!(
        after("INBOX/a/b/x.note", Some("EXPORT/x.note")),
        (at("INBOX/a/b"), None, own("EXPORT/x.note"))
    );
    // Others, also with a name that begins the same.
    let same = (
        at("INBOX/a/b"),
        own("INBOX/a/b/x.note"),
        own("INBOX/a/b/x.note"),
    );
    assert_eq!(after("INBOX/a/b/x", None), same);
    assert_eq!(after("INBOX/a/bc", Some("INBOX/q")), same);
}

#[test]
fn another_place_ends_a_name_that_is_typed() {
    let mut place = Place::default();
    place.show(at("INBOX"));
    place.pick("INBOX/a.pdf");
    place.begin_rename("INBOX/a.pdf");
    assert_eq!(place.renaming(), Some("INBOX/a.pdf"));
    // One name at a time.
    place.begin_new_folder();
    assert_eq!((place.renaming(), place.is_naming()), (None, true));
    // The place it is at already counts: a click on it clears too.
    place.show(at("INBOX"));
    assert_eq!(
        (place.picked(), place.renaming(), place.is_naming()),
        (None, None, false)
    );
    place.begin_rename("INBOX/a.pdf");
    place.end_name();
    assert_eq!(place.renaming(), None);
}
