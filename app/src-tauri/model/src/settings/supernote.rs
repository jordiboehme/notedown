//! The page Supernote: the last sync, the import and how the device connects.

use notedown_app_core::config::{AppConfig, Mode};
use notedown_app_core::setup::sync_state;
use notedown_app_core::status::{ImportState, Status};

use super::{Row, Tone};
use crate::panel::Mark;
use crate::text::{ERROR, NAME, count, one_line};
use crate::time::Times;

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
    let login = "Log in with the e-mail and the password of your Notedown account.";
    device_rows(&address, login)
}

fn device_rows(address: &str, login: &str) -> Vec<Row> {
    vec![
        Row::new("Ratta's cloud")
            .note("On the Supernote, log out of Ratta's cloud and choose \"Retain locally\"."),
        Row::new("Private Cloud").note(address),
        Row::new("Log in").note(login),
        Row::new("Folders")
            .note("Select the folders Note, Document, MyStyle, EXPORT, SCREENSHOT and INBOX."),
    ]
}

/// The same in step 6 of the setup, where the earlier steps have what is needed. After the first sync the
/// Supernote is connected. What comes then is in the line of the step, but not when nobody checked that sync.
pub(super) fn setup_rows(config: &AppConfig, url: Option<&str>, is_done: bool) -> Vec<Row> {
    let auto_sync = |note| Row::new("Auto Sync").note(note);
    if sync_state(config).checked.is_some() {
        return Vec::new();
    }
    if is_done {
        return vec![auto_sync("Turn Auto Sync on, on the Supernote.")];
    }
    let mode = config.mode;
    let address = match url.filter(|_| mode == Mode::Local) {
        Some(url) => {
            let url = one_line(url, NAME);
            format!("Open Private Cloud and enter the address from step 1: {url}")
        }
        None => "Open Private Cloud and enter the address of the server from step 1.".to_owned(),
    };
    let login = "Log in with the e-mail and the password from step 2.";
    let mut rows = device_rows(&address, login);
    rows.push(auto_sync("Leave Auto Sync off for now."));
    rows.push(Row::new("Sync").note("Sync once by hand."));
    rows
}

/// What step 6 says of the first sync after the import.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirstSync {
    /// Something to look at: the lines above the row of the recycle bin.
    pub banner: Vec<String>,
    /// The row "First sync" when there is nothing to look at.
    pub note: Option<(String, Tone)>,
}

pub(super) fn first_sync(config: &AppConfig) -> FirstSync {
    let state = sync_state(config);
    let Some(checked) = state.checked else {
        return FirstSync::default();
    };
    let fine = |text: String| FirstSync {
        banner: Vec::new(),
        note: Some((text, Tone::Fine)),
    };
    let banner = |banner| FirstSync { banner, note: None };
    let digests = checked.digests.unwrap_or(0);
    let not_counted = config.mode == Mode::Remote || checked.digests.is_none();
    let not_counted = not_counted
        .then_some("Deleted digests are not checked for a server on another machine.".to_owned());
    let auto_sync = "Now turn Auto Sync on, on the Supernote.";
    let deletes = [
        (checked.files, "file", "files"),
        (checked.folders, "folder", "folders"),
        (digests, "digest", "digests"),
    ];
    let deletes = deletes.into_iter().filter(|(n, ..)| *n > 0);
    let mut deletes = deletes.map(|(n, one, many)| count(n, one, many));
    let first = deletes.next();
    if !checked.cannot_tell && first.is_none() {
        let line = format!("The first sync worked. Nothing was deleted. {auto_sync}");
        return fine(
            [Some(line), not_counted]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
        );
    }
    if state.acknowledged {
        return fine(auto_sync.to_owned());
    }
    if checked.cannot_tell {
        let line = "Notedown cannot tell what the first sync changed. Check the recycle bin.";
        return banner(vec![line.to_owned()]);
    }
    let first = first.unwrap_or_default();
    let mut lines = vec![format!(
        "The Supernote deleted {first} on the server. They are in the recycle bin."
    )];
    let rest: Vec<_> = deletes.collect();
    if !rest.is_empty() {
        lines.push(format!("It also deleted {}.", rest.join(" and ")));
    }
    lines.extend(not_counted);
    banner(lines)
}
