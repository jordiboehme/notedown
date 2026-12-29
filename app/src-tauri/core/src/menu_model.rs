//! What the menus show, before they are made into native ones: the tray menu, the Pause OCR menu
//! and the context menus of the library window. Also which tray icon shows.

use serde::Deserialize;

use crate::notes::Notes;
use crate::pause::{self, OcrPause, PauseChoice};
use crate::status::Attention;

/// Menu item ids. The app menu's own Quit uses [`QUIT_ID`] too.
pub const OPEN_LIBRARY_ID: &str = "open-library";
pub const SETTINGS_ID: &str = "settings";
pub const CHECK_UPDATES_ID: &str = "check-updates";
pub const QUIT_ID: &str = "quit";
/// The Pause OCR submenu, and the lines while a pause holds.
pub const PAUSE_1M_ID: &str = "pause-1m";
pub const PAUSE_5M_ID: &str = "pause-5m";
pub const PAUSE_1H_ID: &str = "pause-1h";
pub const PAUSE_UNTIL_RESUMED_ID: &str = "pause-until-resumed";
pub const RESUME_OCR_ID: &str = "resume-ocr";
/// The disabled line that says until when the OCR is paused.
pub const PAUSE_STATUS_ID: &str = "pause-status";

/// One entry of the tray menu, before it is made into a native one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntry {
    Item {
        id: String,
        text: String,
        enabled: bool,
    },
    Submenu {
        text: String,
        items: Vec<TrayEntry>,
    },
    Separator,
}

fn entry(id: &str, text: &str, enabled: bool) -> TrayEntry {
    TrayEntry::Item {
        id: id.to_owned(),
        text: text.to_owned(),
        enabled,
    }
}

/// The tray menu with the OCR pause `pause` at `now_ms`. While it holds, a disabled line says
/// until when (`clock` gives the clock time of its end) and Resume OCR Now ends it. The Pause
/// OCR submenu is always there, also to change a pause.
pub fn tray_entries(
    pause: Option<&OcrPause>,
    now_ms: u64,
    clock: impl Fn(u64) -> String,
) -> Vec<TrayEntry> {
    let mut entries = vec![
        entry(OPEN_LIBRARY_ID, "Open Library", true),
        entry(SETTINGS_ID, "Settings...", true),
        entry(CHECK_UPDATES_ID, "Check for Updates...", true),
        TrayEntry::Separator,
    ];
    if let Some(p) = pause.filter(|p| pause::active(Some(p), now_ms)) {
        entries.push(entry(PAUSE_STATUS_ID, &pause::pause_line(p, clock), false));
        entries.push(entry(RESUME_OCR_ID, "Resume OCR Now", true));
    }
    entries.extend([
        TrayEntry::Submenu {
            text: "Pause OCR".to_owned(),
            items: pause_items(),
        },
        TrayEntry::Separator,
        entry(QUIT_ID, "Quit Notedown", true),
    ]);
    entries
}

/// The items of the Pause OCR menu: the tray's submenu and the panel's menu
/// ([`crate::pause_control::panel_pause_menu_with`]). The app's menu handler pauses for the one
/// picked ([`crate::pause_control::pause_pick_with`]).
pub fn pause_items() -> Vec<TrayEntry> {
    vec![
        entry(PAUSE_1M_ID, "For 1 Minute", true),
        entry(PAUSE_5M_ID, "For 5 Minutes", true),
        entry(PAUSE_1H_ID, "For 1 Hour", true),
        entry(PAUSE_UNTIL_RESUMED_ID, "Until I Resume", true),
    ]
}

/// The pause a menu item id picks.
pub fn pause_choice(id: &str) -> Option<PauseChoice> {
    match id {
        PAUSE_1M_ID => Some(PauseChoice::OneMinute),
        PAUSE_5M_ID => Some(PauseChoice::FiveMinutes),
        PAUSE_1H_ID => Some(PauseChoice::OneHour),
        PAUSE_UNTIL_RESUMED_ID => Some(PauseChoice::UntilResumed),
        _ => None,
    }
}

/// Which tray image to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconKind {
    Normal,
    /// The image with the dot: something needs a look.
    Attention,
}

/// The tray image for the attention list of the status.
pub fn tray_icon_for(attention: &[Attention]) -> TrayIconKind {
    if attention.is_empty() {
        TrayIconKind::Normal
    } else {
        TrayIconKind::Attention
    }
}

/// Menu item ids of the context menus start with this, so the app's menu handler can tell them
/// from the menu bar's.
pub const CONTEXT_PREFIX: &str = "ctx-";
pub(crate) const MARK_ALL_SEEN_ID: &str = "ctx-mark-all-seen";
pub const SAVE_MARKDOWN_ID: &str = "ctx-save-markdown";

/// What the user opened a context menu on.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MenuTarget {
    /// The New notes row of the sidebar and the header of its list.
    NewNotes,
    /// A note, by its wire path.
    Note { path: String },
    /// Page `index` (0-based) of the note at `path`, right-clicked at `x`, `y` (CSS pixels of
    /// the window's web view).
    Page {
        path: String,
        index: usize,
        x: f64,
        y: f64,
    },
}

/// One item of a context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub id: &'static str,
    pub text: &'static str,
    pub enabled: bool,
}

/// The items for `target`; `can` says whether its item has something to do: a note target
/// has text, or some note is new for the New notes target.
pub fn context_items(target: &MenuTarget, can: bool) -> Vec<MenuEntry> {
    match target {
        MenuTarget::NewNotes => vec![MenuEntry {
            id: MARK_ALL_SEEN_ID,
            text: "Mark All as Seen",
            enabled: can,
        }],
        MenuTarget::Note { .. } => vec![MenuEntry {
            id: SAVE_MARKDOWN_ID,
            text: crate::save_markdown::MENU_TEXT,
            enabled: can,
        }],
        MenuTarget::Page { .. } => [
            (crate::page_image::COPY_ID, crate::page_image::COPY_TEXT),
            (crate::page_image::SAVE_ID, crate::page_image::SAVE_TEXT),
            (crate::page_image::SHARE_ID, crate::page_image::SHARE_TEXT),
        ]
        .into_iter()
        .map(|(id, text)| MenuEntry {
            id,
            text,
            enabled: can,
        })
        .collect(),
    }
}

/// Whether some note is new, as the New notes list shows it. It does not wait for a scan (the
/// menu opens on the main thread): while one runs the answer is yes.
pub fn has_new(notes: &Notes) -> bool {
    notes.try_new_count().is_none_or(|count| count > 0)
}

/// Whether the notes index knows the note at `path` with text on some page. It does not wait
/// for a scan (the menu opens on the main thread): while one runs the answer is yes, and the
/// save checks again.
pub fn has_text(notes: &Notes, path: &str) -> bool {
    notes
        .try_at_path(path)
        .is_none_or(|note| note.is_some_and(|n| n.pages_with_text > 0))
}

/// Does the work of the context item `id`. Blocking: run it off the main thread.
pub fn run_context(notes: &Notes, id: &str) -> Result<(), String> {
    match id {
        MARK_ALL_SEEN_ID => notes.seen_all().map(|_| ()),
        other => Err(format!("Unknown menu item {other}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_763_300_000_000;

    fn item(id: &str, text: &str, enabled: bool) -> TrayEntry {
        TrayEntry::Item {
            id: id.to_owned(),
            text: text.to_owned(),
            enabled,
        }
    }

    /// The menu with `status` (the pause lines) between the first separator and the submenu.
    fn menu_with(status: Vec<TrayEntry>) -> Vec<TrayEntry> {
        let mut entries = vec![
            item(OPEN_LIBRARY_ID, "Open Library", true),
            item(SETTINGS_ID, "Settings...", true),
            item(CHECK_UPDATES_ID, "Check for Updates...", true),
            TrayEntry::Separator,
        ];
        entries.extend(status);
        entries.extend([
            TrayEntry::Submenu {
                text: "Pause OCR".to_owned(),
                items: vec![
                    item(PAUSE_1M_ID, "For 1 Minute", true),
                    item(PAUSE_5M_ID, "For 5 Minutes", true),
                    item(PAUSE_1H_ID, "For 1 Hour", true),
                    item(PAUSE_UNTIL_RESUMED_ID, "Until I Resume", true),
                ],
            },
            TrayEntry::Separator,
            item(QUIT_ID, "Quit Notedown", true),
        ]);
        entries
    }

    fn clock(ms: u64) -> String {
        assert_eq!(ms, NOW + 60_000);
        "14:32".to_owned()
    }

    #[test]
    fn the_menu_without_a_pause_offers_one() {
        assert_eq!(tray_entries(None, NOW, clock), menu_with(Vec::new()));
        // A pause whose time came is over.
        let over = OcrPause {
            until_ms: Some(NOW),
        };
        assert_eq!(tray_entries(Some(&over), NOW, clock), menu_with(Vec::new()));
    }

    #[test]
    fn the_menu_of_a_timed_pause_says_until_when() {
        let timed = OcrPause {
            until_ms: Some(NOW + 60_000),
        };
        assert_eq!(
            tray_entries(Some(&timed), NOW, clock),
            menu_with(vec![
                item(PAUSE_STATUS_ID, "OCR paused until 14:32", false),
                item(RESUME_OCR_ID, "Resume OCR Now", true),
            ])
        );
    }

    #[test]
    fn the_menu_of_a_pause_until_resumed() {
        let open = OcrPause { until_ms: None };
        assert_eq!(
            tray_entries(Some(&open), NOW, |_| unreachable!()),
            menu_with(vec![
                item(PAUSE_STATUS_ID, "OCR paused", false),
                item(RESUME_OCR_ID, "Resume OCR Now", true),
            ])
        );
    }

    #[test]
    fn the_panels_pause_menu_is_the_tray_submenu() {
        // The panel's Pause OCR menu has the tray's items and ids: a pick goes through
        // on_menu_event to pause_ocr, as one in the tray menu does.
        let submenu = tray_entries(None, NOW, clock)
            .into_iter()
            .find_map(|e| match e {
                TrayEntry::Submenu { text, items } if text == "Pause OCR" => Some(items),
                _ => None,
            })
            .unwrap();
        assert_eq!(pause_items(), submenu);
        let picks: Vec<_> = pause_items()
            .iter()
            .map(|e| match e {
                TrayEntry::Item { id, text, enabled } => {
                    assert!(enabled, "{text}");
                    (text.clone(), pause_choice(id))
                }
                other => panic!("not an item: {other:?}"),
            })
            .collect();
        assert_eq!(
            picks,
            [
                ("For 1 Minute".to_owned(), Some(PauseChoice::OneMinute)),
                ("For 5 Minutes".to_owned(), Some(PauseChoice::FiveMinutes)),
                ("For 1 Hour".to_owned(), Some(PauseChoice::OneHour)),
                ("Until I Resume".to_owned(), Some(PauseChoice::UntilResumed)),
            ]
        );
    }

    #[test]
    fn the_pause_ids_are_the_choices() {
        assert_eq!(pause_choice(PAUSE_1M_ID), Some(PauseChoice::OneMinute));
        assert_eq!(pause_choice(PAUSE_5M_ID), Some(PauseChoice::FiveMinutes));
        assert_eq!(pause_choice(PAUSE_1H_ID), Some(PauseChoice::OneHour));
        assert_eq!(
            pause_choice(PAUSE_UNTIL_RESUMED_ID),
            Some(PauseChoice::UntilResumed)
        );
        assert_eq!(pause_choice(RESUME_OCR_ID), None);
        assert_eq!(pause_choice(QUIT_ID), None);
        assert_eq!(
            [
                PAUSE_1M_ID,
                PAUSE_5M_ID,
                PAUSE_1H_ID,
                PAUSE_UNTIL_RESUMED_ID,
                RESUME_OCR_ID
            ],
            [
                "pause-1m",
                "pause-5m",
                "pause-1h",
                "pause-until-resumed",
                "resume-ocr"
            ]
        );
    }

    #[test]
    fn tray_icon_shows_attention() {
        assert_eq!(tray_icon_for(&[]), TrayIconKind::Normal);
        assert_eq!(
            tray_icon_for(&[Attention::OcrError]),
            TrayIconKind::Attention
        );
        assert_eq!(
            tray_icon_for(&[Attention::ServerUnreachable, Attention::OldSync]),
            TrayIconKind::Attention
        );
    }

    #[test]
    fn context_items_of_each_target() {
        let entry = |id, text, enabled| MenuEntry { id, text, enabled };
        let table = [
            // No new notes: the item would do nothing.
            (
                MenuTarget::NewNotes,
                false,
                vec![entry("ctx-mark-all-seen", "Mark All as Seen", false)],
            ),
            (
                MenuTarget::NewNotes,
                true,
                vec![entry("ctx-mark-all-seen", "Mark All as Seen", true)],
            ),
        ];
        for (target, can, items) in table {
            assert_eq!(context_items(&target, can), items, "{target:?}");
        }
        let note = MenuTarget::Note {
            path: "NOTE/a.note".to_owned(),
        };
        assert_eq!(
            context_items(&note, true),
            [entry("ctx-save-markdown", "Save Markdown...", true)]
        );
        assert_eq!(
            context_items(&note, false),
            [entry("ctx-save-markdown", "Save Markdown...", false)]
        );
    }

    #[test]
    fn a_page_has_copy_save_and_share() {
        let page = MenuTarget::Page {
            path: "NOTE/Note/a.note".to_owned(),
            index: 2,
            x: 10.0,
            y: 20.5,
        };
        let entry = |id, text| MenuEntry {
            id,
            text,
            enabled: true,
        };
        assert_eq!(
            context_items(&page, true),
            [
                entry("ctx-copy-image", "Copy Image"),
                entry("ctx-save-image", "Save Image..."),
                entry("ctx-share-image", "Share..."),
            ]
        );
        let parsed: MenuTarget = serde_json::from_str(
            r#"{"kind":"page","path":"NOTE/Note/a.note","index":2,"x":10,"y":20.5}"#,
        )
        .unwrap();
        assert_eq!(parsed, page);
    }

    #[test]
    fn a_target_comes_from_the_window_as_tagged_json() {
        let new: MenuTarget = serde_json::from_str(r#"{"kind":"newNotes"}"#).unwrap();
        assert_eq!(new, MenuTarget::NewNotes);
        let note: MenuTarget =
            serde_json::from_str(r#"{"kind":"note","path":"NOTE/a.note"}"#).unwrap();
        assert_eq!(
            note,
            MenuTarget::Note {
                path: "NOTE/a.note".to_owned()
            }
        );
    }

    fn notes_with_one_new_note(unreadable: bool) -> (Notes, tempfile::TempDir, tempfile::TempDir) {
        let data = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let notes_dir = data.path().join("pipeline").join("someone").join("notes");
        std::fs::create_dir_all(&notes_dir).unwrap();
        if unreadable {
            // A seen.json that is a folder cannot be read.
            std::fs::create_dir(config.path().join("seen.json")).unwrap();
        }
        let root = data.path().to_path_buf();
        let notes = Notes::new(
            std::sync::Arc::new(move || (root.clone(), Some("someone".to_owned()))),
            config.path().to_path_buf(),
            std::sync::Arc::new(|_| {}),
        );
        // The first scan sees an empty store, so the note written after it is new.
        assert!(notes.new_notes().is_empty());
        let note = serde_json::json!({
            "key": "A",
            "path": "NOTE/Note/a.note",
            "pages": [{"pageId": "P1", "seq": 4, "blocks": [{"id": "b1", "text": "Hello"}]}],
        });
        std::fs::write(notes_dir.join("A.json"), note.to_string()).unwrap();
        if !unreadable {
            assert_eq!(notes.new_notes().len(), 1, "the fixture has one new note");
        }
        (notes, data, config)
    }

    #[test]
    fn a_note_has_text_when_the_index_knows_it_with_text() {
        let (notes, _data, _config) = notes_with_one_new_note(false);
        assert!(has_text(&notes, "NOTE/Note/a.note"));
        assert!(!has_text(&notes, "NOTE/Note/other.note"));
    }

    #[test]
    fn mark_all_as_seen_is_enabled_while_a_note_is_new() {
        let (notes, _data, _config) = notes_with_one_new_note(false);
        assert!(has_new(&notes));
        notes.seen_all().unwrap();
        assert!(!has_new(&notes), "nothing is new after Mark All as Seen");
    }

    #[test]
    fn the_mark_all_seen_item_runs_seen_all_and_an_unknown_item_fails() {
        let (notes, _data, _config) = notes_with_one_new_note(false);
        assert_eq!(run_context(&notes, "ctx-mark-all-seen"), Ok(()));
        assert!(notes.new_notes().is_empty(), "the item marked the note");
        let unknown = run_context(&notes, "ctx-nothing").unwrap_err();
        assert!(unknown.contains("ctx-nothing"), "{unknown}");
    }

    #[test]
    fn a_failing_item_hands_its_error_back() {
        let (notes, _data, _config) = notes_with_one_new_note(true);
        assert_eq!(
            run_context(&notes, "ctx-mark-all-seen"),
            Err(crate::notes::SEEN_NOT_READ.to_owned())
        );
    }
}
