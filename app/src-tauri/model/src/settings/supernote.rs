//! The page Supernote: the last sync, the import and how the device connects.

use notedown_app_core::config::Mode;
use notedown_app_core::status::{ImportState, Status};

use super::Row;
use crate::panel::Mark;
use crate::text::{ERROR, NAME, count, one_line};
use crate::time::Times;

/// Below the addresses of this Mac.
pub const ADDRESS_NOTE: &str = "Enter this address in the private cloud settings of the Supernote.";

pub(super) fn rows(status: Option<&Status>, times: &mut Times<'_>) -> Vec<Row> {
    let Some(device) = status.map(|status| &status.device) else {
        return vec![Row::new("Status").note("Looking at the status...")];
    };
    if let Some(line) = &device.line {
        return vec![Row::new("Status").note(&one_line(line, ERROR))];
    }
    let name = device.name.as_deref().unwrap_or("Supernote");
    let synced = device.last_sync_ms.map(|at| times.ago(at));
    let mut rows = vec![
        Row::new("Device").value(&one_line(name, NAME)),
        Row::new("Last sync")
            .note("The last sync that ended well.")
            .value(synced.as_deref().unwrap_or("Not synced yet")),
    ];
    if synced.is_some() {
        let files = match device.files_changed.and_then(|changed| changed.files) {
            None => "Not known".to_owned(),
            Some(0) => "No files changed".to_owned(),
            Some(n) => count(n, "file changed", "files changed"),
        };
        rows.push(
            Row::new("Files changed")
                .note("The files the Supernote changed in the last sync.")
                .value(&files),
        );
    }
    let (syncs, mark) = match device.syncing {
        true => ("Syncing", Mark::Waits),
        false => ("No", Mark::Off),
    };
    rows.push(Row::new("Syncing now").value(syncs).mark(mark));
    let (online, mark) = match device.online {
        true => ("Online", Mark::Fine),
        false => ("Offline", Mark::Off),
    };
    rows.push(
        Row::new("Online")
            .note("The Supernote keeps a connection for automatic sync while it is on.")
            .value(online)
            .mark(mark),
    );
    rows
}

pub(super) fn import(account: Option<&ImportState>) -> &'static str {
    let Some(account) = account else {
        return "Not known yet.";
    };
    match (account.imported, account.app_data_imported) {
        (None, _) | (_, None) => "Not known. Update the server.",
        (Some(true), Some(true)) => "Imported",
        (Some(true), Some(false)) => "Files imported, digests not yet",
        (Some(false), _) => "Not imported yet",
    }
}

/// What to do on the Supernote. `urls` are the addresses of the server on this Mac.
pub(super) fn connect(mode: Mode, urls: &[String]) -> Vec<Row> {
    let address = match urls.first().filter(|_| mode == Mode::Local) {
        Some(url) => format!("Open Private Cloud and enter this address: {url}"),
        None => "Open Private Cloud and enter the address of the server.".to_owned(),
    };
    vec![
        Row::new("Ratta's cloud")
            .note("On the Supernote, log out of Ratta's cloud and choose \"Retain locally\"."),
        Row::new("Private Cloud").note(&address),
        Row::new("Log in")
            .note("Log in with the e-mail and the password of your Notedown account."),
        Row::new("Folders")
            .note("Select the folders Note, Document, MyStyle, EXPORT, SCREENSHOT and INBOX."),
    ]
}
