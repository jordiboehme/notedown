//! Names that are typed in place.

use notedown_app_model::names::{ANOTHER, End, NameField, OWN_FOLDER, UNTITLED, restore_target};

/// What a field with `old` in it gives when `typed` stands there at the end.
fn typed(old: &str, typed: &str, how: End) -> Option<String> {
    let mut field = NameField::rename(old);
    typed.clone_into(&mut field.text);
    field.end(how).expect("it ends")
}

#[test]
fn l65_the_name_before_the_last_dot_is_selected() {
    for (name, wanted) in [
        ("Plan.note", 0..4),
        ("a.tar.gz", 0..5),
        (".hidden", 0..7),
        ("Work", 0..4),
        ("a.", 0..1),
        ("", 0..0),
        // Characters and not bytes.
        ("Bücher.note", 0..6),
    ] {
        let mut field = NameField::rename(name);
        assert_eq!(field.text, name);
        assert_eq!(field.take_selection(), Some(wanted), "{name}");
        assert_eq!(field.take_selection(), None, "only at the start");
    }
}

#[test]
fn l64_a_new_folder_has_a_name_to_type_over() {
    let mut field = NameField::new_folder();
    assert_eq!(field.text, "untitled folder");
    assert_eq!(field.take_selection(), Some(0..15));
    // It can stay as it is.
    assert_eq!(field.end(End::Return), Some(Some(UNTITLED.to_owned())));
    let mut field = NameField::new_folder();
    "  ".clone_into(&mut field.text);
    assert_eq!(field.end(End::Return), Some(None));
}

#[test]
fn return_and_leaving_take_the_name_and_escape_does_not() {
    let new = Some("b.note".to_owned());
    assert_eq!(typed("a.note", "b.note", End::Return), new);
    assert_eq!(typed("a.note", "b.note", End::Left), new);
    assert_eq!(typed("a.note", "b.note", End::Escape), None);
}

/// Return takes the focus away too.
#[test]
fn a_field_ends_once() {
    for first in [End::Return, End::Left, End::Escape] {
        let mut field = NameField::rename("a.note");
        "b.note".clone_into(&mut field.text);
        assert!(field.end(first).is_some());
        for then in [End::Return, End::Left, End::Escape] {
            assert_eq!(field.end(then), None);
        }
    }
}

#[test]
fn an_empty_or_unchanged_name_is_no_new_name() {
    for (old, new, wanted) in [
        ("Work", "Work", None),
        ("Work", "", None),
        ("Work", "   ", None),
        ("Work", " Work ", None),
        ("Work", " Play ", Some("Play")),
        ("Work", "work", Some("work")),
        // Nobody touched it.
        (" Work", " Work", None),
        // The same name in the form of the server and in the one of the keyboard.
        ("Bu\u{308}cher", "B\u{fc}cher", None),
        ("Work", "Bu\u{308}cher", Some("B\u{fc}cher")),
        // The core has the word about these.
        ("Work", ".hidden", Some(".hidden")),
        ("Work", "a/b", Some("a/b")),
    ] {
        assert_eq!(typed(old, new, End::Return).as_deref(), wanted, "{new}");
    }
}

#[test]
fn l78_a_restore_stays_in_its_folder() {
    let path = "NOTE/Note/Work/Plan.note";
    let to = |typed| restore_target(path, typed, "Plan.note");
    assert_eq!(
        to(" Plan 2.note "),
        Ok("NOTE/Note/Work/Plan 2.note".to_owned())
    );
    assert_eq!(to("plan.note"), Ok("NOTE/Note/Work/plan.note".to_owned()));
    for same in ["", "  ", "Plan.note", " Plan.note "] {
        assert_eq!(to(same), Err(ANOTHER));
    }
    assert_eq!(to("a/b"), Err(OWN_FOLDER));
    assert_eq!(restore_target("a", "b", "a"), Ok("b".to_owned()));
    // The taken name in another form of Unicode.
    assert_eq!(
        restore_target("x/u\u{308}", "\u{fc}", "u\u{308}"),
        Err(ANOTHER)
    );
}

#[test]
fn no_log_has_the_name() {
    let field = NameField::rename("secret.note");
    assert!(!format!("{field:?}").contains("secret"));
}
