use notedown_app_core::notify::store::SyncCount;
use notedown_app_core::status::{ImportState, Status};
use notedown_app_model::panel::Mark;
use notedown_app_model::settings::{Row, Words};

use super::common::{DAY, MINUTE, Utc, status};
use super::*;

const LAST: &str = "The last sync that ended well.";
const FILES: &str = "The files the Supernote changed in the last sync.";
const ONLINE: &str = "The Supernote keeps a connection for automatic sync while it is on.";

fn words(status: Option<&Status>) -> Words {
    Words::new(status, &local(), NOW, &Utc)
}

/// The rows in short: title, note, value and mark.
fn rows(rows: &[Row]) -> Vec<(&str, &str, &str, Option<Mark>)> {
    let rows = rows.iter().map(|row| {
        let note = row.note.as_deref().unwrap_or("");
        let value = row.value.as_deref().unwrap_or("");
        (row.title.as_str(), note, value, row.mark)
    });
    rows.collect()
}

fn count(files: Option<u64>) -> Option<SyncCount> {
    Some(SyncCount {
        at_ms: 1,
        files,
        counted_at_ms: None,
    })
}

#[test]
fn a_device_that_synced_has_all_rows() {
    let mut now = status();
    now.device.files_changed = count(Some(12));
    let said = words(Some(&now));
    assert_eq!(
        rows(&said.supernote),
        [
            ("Device", "", "Nomad", None),
            ("Last sync", LAST, "4\u{a0}min ago", None),
            ("Files changed", FILES, "12\u{a0}files changed", None),
            ("Syncing now", "", "No", Some(Mark::Off)),
            ("Online", ONLINE, "Online", Some(Mark::Fine)),
        ]
    );
    assert_eq!(said.next_change_ms, Some(NOW + MINUTE));
}

#[test]
fn a_device_that_never_synced_has_no_count() {
    let mut now = status();
    now.device.name = None;
    now.device.last_sync_ms = None;
    now.device.syncing = true;
    now.device.online = false;
    let said = words(Some(&now));
    assert_eq!(
        rows(&said.supernote),
        [
            ("Device", "", "Supernote", None),
            ("Last sync", LAST, "Not synced yet", None),
            ("Syncing now", "", "Syncing", Some(Mark::Waits)),
            ("Online", ONLINE, "Offline", Some(Mark::Off)),
        ]
    );
    assert_eq!(said.next_change_ms, None);
}

#[test]
fn it_says_how_many_files_the_last_sync_changed() {
    for (changed, text) in [
        (count(Some(1_204)), "1,204\u{a0}files changed"),
        (count(Some(1)), "1\u{a0}file changed"),
        (count(Some(0)), "No files changed"),
        (count(None), "Not known"),
        (None, "Not known"),
    ] {
        let mut now = status();
        now.device.files_changed = changed;
        let said = words(Some(&now));
        assert_eq!(said.supernote[2].value.as_deref(), Some(text));
    }
}

#[test]
fn without_a_status_or_with_a_problem_there_is_one_line() {
    let looking = "Looking at the status...";
    let said = words(None);
    assert_eq!(rows(&said.supernote), [("Status", looking, "", None)]);
    let line = "Log in to see the Supernote.";
    let mut now = status();
    now.device.line = Some(line.to_owned());
    let said = words(Some(&now));
    assert_eq!(rows(&said.supernote), [("Status", line, "", None)]);
}

#[test]
fn it_says_how_far_the_import_is() {
    for (imported, app_data, text) in [
        (Some(true), Some(true), "Imported"),
        (Some(true), Some(false), "Files imported, digests not yet"),
        (Some(false), Some(false), "Not imported yet"),
        (Some(false), Some(true), "Not imported yet"),
        (None, Some(true), "Not known. Update the server."),
        (Some(true), None, "Not known. Update the server."),
    ] {
        let mut now = status();
        now.account = Some(ImportState {
            imported,
            app_data_imported: app_data,
        });
        assert_eq!(words(Some(&now)).import, text);
    }
    assert_eq!(words(None).import, "Not known yet.");
    let mut now = status();
    now.account = None;
    assert_eq!(words(Some(&now)).import, "Not known yet.");
}

#[test]
fn the_steps_name_the_address_of_this_mac_when_it_is_known() {
    let mut now = status();
    let steps = words(Some(&now)).connect;
    let titles: Vec<_> = steps.iter().map(|row| row.title.as_str()).collect();
    let wanted = ["Ratta's cloud", "Private Cloud", "Log in", "Folders"];
    assert_eq!(titles, wanted);
    let notes = steps.iter().map(|row| row.note.as_deref().unwrap());
    let general = "Open Private Cloud and enter the address of the server from step 1.";
    assert_eq!(
        notes.collect::<Vec<_>>(),
        [
            "On the Supernote, log out of Ratta's cloud and choose \"Retain locally\".",
            general,
            "Log in with the e-mail and the password from step 2.",
            "Select the folders Note, Document, MyStyle, EXPORT, SCREENSHOT and INBOX.",
        ]
    );
    let url = "http://192.168.1.10:19072";
    now.server.device_urls = vec![url.to_owned(), "http://other".to_owned()];
    let said = words(Some(&now));
    let own = format!("Open Private Cloud and enter the address from step 1: {url}");
    assert_eq!(said.connect[1].note.as_deref(), Some(own.as_str()));
    assert_eq!(said.device_urls, [url, "http://other"]);
    // On another machine nobody knows it from here.
    let there = Words::new(Some(&now), &remote(), NOW, &Utc);
    assert_eq!(there.connect[1].note.as_deref(), Some(general));
}

#[test]
fn a_long_time_ago_is_a_date_that_stays() {
    let mut now = status();
    now.device.last_sync_ms = Some(NOW - 30 * DAY);
    let said = words(Some(&now));
    assert_eq!(said.supernote[1].value.as_deref(), Some("day 20770"));
    assert_eq!(said.next_change_ms, None);
}

/// The worker looks for the fonts of these before the window draws them.
#[test]
fn the_texts_from_outside_are_named_for_the_fonts() {
    let mut now = status();
    now.device.name = Some("ノマド".to_owned());
    now.server.line = "Läuft".to_owned();
    now.server.device_urls = vec!["http://a".to_owned()];
    let config = AppConfig {
        account: Some("さくら".to_owned()),
        ..local()
    };
    let said = Words::new(Some(&now), &config, NOW, &Utc);
    let texts: Vec<_> = said.texts().collect();
    for text in ["ノマド", "Läuft", "http://a", "さくら", "mia@example.com"] {
        assert!(texts.contains(&text), "{text}");
    }
}
