//! What the windows remember over a restart, in `windows.json`.

use notedown_app_model::SettingsPage;
use notedown_app_model::library::Memory;
use notedown_app_model::memory::{ColumnsMemory, FILE, Frame, OpensWith, WindowMemory};
use notedown_app_model::place::At;
use notedown_app_model::sort::{Column, ListKind, Sort, Sorts};

const FRAME: Frame = Frame {
    x: -1440.0,
    y: 25.5,
    width: 1180.0,
    height: 760.0,
};

fn full() -> WindowMemory {
    let mut sorts = Sorts::default();
    let by = Sort {
        by: Column::Size,
        ascending: false,
    };
    sorts.set(ListKind::Folder, by);
    WindowMemory {
        library: Memory {
            account: Some("local|someone".to_owned()),
            at: At::Folder("NOTE/Note/Work".to_owned()),
            open: vec!["NOTE/Note".to_owned(), "NOTE/Note/Work".to_owned()],
            note: Some("NOTE/Note/Work/Plan.note".to_owned()),
            sorts,
        },
        opens_with: OpensWith::New,
        library_frame: Some(FRAME),
        columns: ColumnsMemory {
            sidebar: Some(240.0),
            list: Some(320.0),
            pages: Some(0.4),
            markdown: Some(true),
        },
        settings_page: SettingsPage::Ocr,
        settings_frame: Some(Frame { x: 10.0, ..FRAME }),
        update: Some("0.5.0".to_owned()),
    }
}

#[test]
fn all_of_it_comes_back() {
    for at in [At::New, At::All, At::Bin, full().library.at] {
        let mut memory = full();
        memory.library.at = at;
        assert_eq!(WindowMemory::of_text(&memory.to_text()), memory);
    }
    let empty = WindowMemory::default();
    assert_eq!(WindowMemory::of_text(&empty.to_text()), empty);
}

#[test]
fn a_file_that_is_no_memory_gives_the_defaults() {
    for text in [
        "",
        "{",
        "null",
        "[]",
        "7",
        "\"library\"",
        "{\"library\": 3}",
    ] {
        assert_eq!(
            WindowMemory::of_text(text),
            WindowMemory::default(),
            "{text}"
        );
    }
}

/// One broken value takes no other with it.
#[test]
fn bad_values_fall_back_one_by_one() {
    let whole: serde_json::Value = serde_json::from_str(&full().to_text()).unwrap();
    let broken = |at: &str, value: serde_json::Value| {
        let mut json = whole.clone();
        *json.pointer_mut(at).unwrap_or_else(|| panic!("{at}")) = value;
        WindowMemory::of_text(&json.to_string())
    };
    let mut cases = 0;
    let mut check = |at: &str, value: serde_json::Value, change: &dyn Fn(&mut WindowMemory)| {
        let mut want = full();
        change(&mut want);
        assert_eq!(broken(at, value.clone()), want, "{at} {value}");
        cases += 1;
    };
    use serde_json::json;
    let first = Sorts::default();
    for bad in [
        json!(null),
        json!(7),
        json!("elsewhere"),
        json!({"folder": 3}),
    ] {
        check("/library/at", bad, &|m| m.library.at = At::New);
    }
    check("/library/at/folder", json!("../../etc"), &|m| {
        m.library.at = At::New
    });
    for bad in [json!("elsewhere"), json!(1)] {
        check("/library/opensWith", bad, &|m| {
            m.opens_with = OpensWith::Last
        });
    }
    check("/library/open", json!("NOTE"), &|m| m.library.open.clear());
    check("/library/open/0", json!(5), &|m| {
        drop(m.library.open.remove(0))
    });
    check("/library/open/0", json!("/etc"), &|m| {
        drop(m.library.open.remove(0))
    });
    check("/library/note", json!([]), &|m| m.library.note = None);
    check("/library/note", json!(""), &|m| m.library.note = None);
    check("/library/account", json!(1), &|m| m.library.account = None);
    let folder = first.get(ListKind::Folder);
    check("/library/sorts/folder/by", json!("deleted"), &|m| {
        m.library.sorts.set(ListKind::Folder, folder);
    });
    check("/library/sorts/folder/ascending", json!("no"), &|m| {
        m.library.sorts.set(ListKind::Folder, folder);
    });
    check("/library/frame", json!([1, 2, 3, 4]), &|m| {
        m.library_frame = None
    });
    for part in ["x", "y", "width", "height"] {
        for bad in [json!("1"), json!(1e300), json!(null)] {
            check(&format!("/library/frame/{part}"), bad, &|m| {
                m.library_frame = None
            });
        }
    }
    check("/library/frame/width", json!(0), &|m| {
        m.library_frame = None
    });
    check("/library/frame/height", json!(-5), &|m| {
        m.library_frame = None
    });
    check("/library/columns/sidebar", json!("wide"), &|m| {
        m.columns.sidebar = None
    });
    check("/library/columns/list", json!(-1), &|m| {
        m.columns.list = None
    });
    check("/library/columns/pages", json!(1.5), &|m| {
        m.columns.pages = None
    });
    check("/library/columns/markdown", json!("yes"), &|m| {
        m.columns.markdown = None
    });
    check("/settings/page", json!("elsewhere"), &|m| {
        m.settings_page = SettingsPage::General
    });
    check("/settings/frame/x", json!({}), &|m| m.settings_frame = None);
    check("/update", json!(5), &|m| m.update = None);
    check("/update", json!("a version\nof two lines"), &|m| {
        m.update = None
    });
    assert_eq!(cases, 38);
}

#[test]
fn what_a_later_version_writes_does_no_harm() {
    let mut json: serde_json::Value = serde_json::from_str(&full().to_text()).unwrap();
    json["version"] = 9.into();
    json["library"]["zoom"] = "big".into();
    json["more"] = serde_json::json!({"a": 1});
    assert_eq!(WindowMemory::of_text(&json.to_string()), full());
}

#[test]
fn the_file_is_read_and_written_whole() {
    let folder = tempfile::tempdir().unwrap();
    // There is none yet.
    assert_eq!(WindowMemory::read(folder.path()), WindowMemory::default());
    full().write(folder.path()).unwrap();
    assert_eq!(WindowMemory::read(folder.path()), full());
    let files: Vec<_> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, [FILE]);
    // It names notes, so nobody else reads it.
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(folder.path().join(FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // Broken letters in it.
    std::fs::write(folder.path().join(FILE), [0xff, 0xfe, 0x00]).unwrap();
    assert_eq!(WindowMemory::read(folder.path()), WindowMemory::default());
    // A folder that is not there yet: it is made.
    let new = folder.path().join("new/config");
    full().write(&new).unwrap();
    assert_eq!(WindowMemory::read(&new), full());
}

#[test]
fn it_says_nothing_of_the_notes_in_debug() {
    let text = format!("{:?}", full());
    assert!(
        !text.contains("Plan") && !text.contains("someone"),
        "{text}"
    );
}

#[test]
fn every_page_of_the_settings_has_the_id_of_the_released_app() {
    let ids: Vec<_> = SettingsPage::ALL.iter().map(|page| page.id()).collect();
    assert_eq!(
        ids,
        [
            "general",
            "notifications",
            "supernote",
            "agents",
            "ocr",
            "handwriting",
            "server",
            "account",
            "setup",
            "about"
        ]
    );
    for page in SettingsPage::ALL {
        assert_eq!(SettingsPage::of_id(page.id()), Some(page));
    }
    assert_eq!(SettingsPage::of_id("General"), None);
}
