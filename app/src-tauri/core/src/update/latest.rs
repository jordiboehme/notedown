//! Asks for the newest release: one file that names its version, its notes and its download.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use semver::Version;
use serde::Deserialize;

use super::{Checked, UpdateInfo};

/// The file of the newest release. GitHub sends the reader on to the one of that release.
pub const LATEST: &str =
    "https://github.com/jordiboehme/notedown/releases/latest/download/latest.json";
/// The public key of the releases, the one of the old app too: a minisign key file in base64. An update
/// that this key did not sign is never unpacked.
pub const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEYwNDE0N0EwNEY5QzM0REEKUldUYU5KeFBvRWRCOEJuMmJYODBmb2NKK2ZXa3hkSmRPTVozVkppMzBqVW1qTmM3Q2ZXY0gvVjQK";
/// How long a check may take, from the first byte to the last.
pub const LIMIT: Duration = Duration::from_secs(30);

// The reasons. They end a sentence, and none has an address in it.
pub(super) const NO_ANSWER: &str = "the server did not answer";
pub(super) const TOO_SLOW: &str = "the server did not answer in time";
const NOT_READ: &str = "the answer of the server was not readable";
const NO_DOWNLOAD: &str = "the new version has no download for this Mac";

/// The name of this kind of Mac in the file.
const PLATFORM: &str = if cfg!(target_arch = "aarch64") {
    "darwin-aarch64"
} else {
    "darwin-x86_64"
};
/// The most bytes of the file. The one of a release has a few thousand.
const MOST: usize = 1 << 20;
/// The most bytes of a version. It goes into a file and into the window.
const MOST_VERSION: usize = 64;
/// The most bytes, lines and different characters of the notes. The window lays all of them out at once
/// and draws each character for its first time.
const MOST_NOTES: usize = 20_000;
const MOST_LINES: usize = 400;
const MOST_CHARACTERS: usize = 300;

/// Where the new version is, and what proves that it is ours.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Download {
    pub url: String,
    pub signature: String,
}

#[derive(Deserialize)]
struct Release {
    version: String,
    notes: Option<String>,
    #[serde(default)]
    platforms: BTreeMap<String, Download>,
}

/// Reads the file at `address`, usually [`LATEST`], and gives the release in it when its version is
/// higher than `running`. It blocks for `limit` at most, usually [`LIMIT`].
pub fn check(address: &str, running: &str, limit: Duration) -> Checked<Download> {
    let text = read(address, limit)?;
    let release: Release = serde_json::from_slice(&text).map_err(|_| NOT_READ)?;
    let version = Version::parse(release.version.trim_start_matches('v')).map_err(|_| NOT_READ)?;
    let running = Version::parse(running).map_err(|why| why.to_string())?;
    let shown = version.to_string();
    if shown.len() > MOST_VERSION {
        return Err(NOT_READ.to_owned());
    }
    if version <= running {
        return Ok(None);
    }
    let mut platforms = release.platforms;
    let download = platforms.remove(PLATFORM).ok_or(NO_DOWNLOAD)?;
    let info = UpdateInfo {
        version: shown,
        notes: release.notes.and_then(|notes| shown_notes(&notes)),
    };
    Ok(Some((info, download)))
}

/// The notes as the window can show them: with an end, and only text. Characters that steer a terminal
/// or turn the direction of the text around are left out. `None` when nothing is left.
fn shown_notes(notes: &str) -> Option<String> {
    let mut text = String::new();
    let mut lines = 1;
    let mut seen = HashSet::new();
    for c in notes.trim_end().chars() {
        let is_full = seen.len() >= MOST_CHARACTERS && !seen.contains(&c);
        if text.len() >= MOST_NOTES || lines > MOST_LINES || is_full {
            text.truncate(text.trim_end().len());
            text.push_str("...");
            break;
        }
        match c {
            '\n' => lines += 1,
            '\t' => {
                text.push(' ');
                continue;
            }
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => continue,
            _ if c.is_control() => continue,
            _ => {}
        }
        seen.insert(c);
        text.push(c);
    }
    (!text.trim().is_empty()).then_some(text)
}

fn read(address: &str, limit: Duration) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|why| why.to_string())?;
    let read = runtime.block_on(async { tokio::time::timeout(limit, get(address)).await });
    // A name that is still looked up would hold the end of the runtime.
    runtime.shutdown_background();
    read.unwrap_or_else(|_| Err(TOO_SLOW.to_owned()))
}

/// Asks at `address`, and goes from https to nowhere without it.
pub(super) fn client(address: &str) -> reqwest::Result<reqwest::Client> {
    let mut client = reqwest::Client::builder()
        .user_agent("Notedown")
        // Also where the server sends it.
        .https_only(address.starts_with("https://"));
    if crate::poller::is_loopback(address) {
        client = client.no_proxy();
    }
    client.build()
}

pub(super) fn refused(status: reqwest::StatusCode) -> String {
    format!("the server answered with {}", status.as_u16())
}

async fn get(address: &str) -> Result<Vec<u8>, String> {
    let client = client(address).map_err(|_| NO_ANSWER)?;
    let answer = client.get(address).send().await;
    let mut answer = answer.map_err(|_| NO_ANSWER)?;
    if !answer.status().is_success() {
        return Err(refused(answer.status()));
    }
    let mut text = Vec::new();
    while let Some(part) = answer.chunk().await.map_err(|_| NO_ANSWER)? {
        if text.len() + part.len() > MOST {
            return Err(NOT_READ.to_owned());
        }
        text.extend_from_slice(&part);
    }
    Ok(text)
}

#[cfg(test)]
mod tests;
