//! Asks for the newest release: one file that names its version, its notes and its download.

use std::collections::BTreeMap;
use std::time::Duration;

use semver::Version;
use serde::Deserialize;

use super::{Checked, UpdateInfo};

/// The file of the newest release. GitHub sends the reader on to the one of that release.
pub const LATEST: &str =
    "https://github.com/jordiboehme/notedown/releases/latest/download/latest.json";
/// How long a check may take, from the first byte to the last.
pub const LIMIT: Duration = Duration::from_secs(30);

// The reasons. They end a sentence, and none has an address in it.
const NO_ANSWER: &str = "the server did not answer";
const TOO_SLOW: &str = "the server did not answer in time";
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
    if version <= running {
        return Ok(None);
    }
    let mut platforms = release.platforms;
    let download = platforms.remove(PLATFORM).ok_or(NO_DOWNLOAD)?;
    let info = UpdateInfo {
        version: version.to_string(),
        notes: release.notes.filter(|notes| !notes.trim().is_empty()),
    };
    Ok(Some((info, download)))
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

async fn get(address: &str) -> Result<Vec<u8>, String> {
    let mut client = reqwest::Client::builder()
        .user_agent("Notedown")
        // Also where the server sends it.
        .https_only(address.starts_with("https://"));
    if crate::poller::is_loopback(address) {
        client = client.no_proxy();
    }
    let client = client.build().map_err(|_| NO_ANSWER)?;
    let answer = client.get(address).send().await;
    let mut answer = answer.map_err(|_| NO_ANSWER)?;
    let status = answer.status();
    if !status.is_success() {
        return Err(format!("the server answered with {}", status.as_u16()));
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
