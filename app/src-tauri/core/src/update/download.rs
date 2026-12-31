//! Loads the file of an update onto the disk.

use std::fs::File;
use std::io::{self, Write};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::install::{InstallError, disk};
use super::latest::{NO_ANSWER, TOO_SLOW, client, refused};

const TOO_LARGE: &str = "the download is too large";
const NOT_SAFE: &str = "the address of the download is not safe";
/// How soon a download hears that it has to stop.
const LOOKS: Duration = Duration::from_millis(100);

pub struct Rules<'a> {
    /// The most bytes.
    pub most: u64,
    /// How long the server may say nothing. The whole download may take as long as it needs.
    pub quiet: Duration,
    pub https_only: bool,
    /// Ends the download.
    pub stops: &'a AtomicBool,
    /// Whether there is room for so many bytes.
    pub fits: &'a dyn Fn(u64) -> Result<(), InstallError>,
    /// Asked with each piece.
    pub goes_on: &'a dyn Fn() -> io::Result<()>,
}

/// Writes what is at `url` into `file`. `progress` gets the bytes that are there, and all of them when the
/// server said how many there are. The first word comes before the server answers, and the last one always
/// says that this is all.
pub fn load(
    url: &str,
    file: &mut File,
    rules: &Rules<'_>,
    progress: &dyn Fn(u64, Option<u64>),
) -> Result<(), InstallError> {
    let scheme = reqwest::Url::parse(url)
        .ok()
        .map(|url| url.scheme().to_owned());
    let is_safe = match scheme.as_deref() {
        Some("https") => true,
        Some("http") => !rules.https_only,
        _ => false,
    };
    if !is_safe {
        return Err(failed(NOT_SAFE));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|why| disk(&why))?;
    let done = runtime.block_on(get(url, file, rules, progress));
    // A name that is still looked up would hold the end of the runtime.
    runtime.shutdown_background();
    done
}

fn failed(why: &str) -> InstallError {
    InstallError::Failed(why.to_owned())
}

async fn get(
    url: &str,
    file: &mut File,
    rules: &Rules<'_>,
    progress: &dyn Fn(u64, Option<u64>),
) -> Result<(), InstallError> {
    progress(0, None);
    let client = client(url).map_err(|_| failed(NO_ANSWER))?;
    let answer = waits(client.get(url).send(), rules).await?;
    let mut answer = answer.map_err(|_| failed(NO_ANSWER))?;
    if !answer.status().is_success() {
        return Err(InstallError::Failed(refused(answer.status())));
    }
    let total = answer.content_length();
    if total.is_some_and(|total| total > rules.most) {
        return Err(failed(TOO_LARGE));
    }
    (rules.fits)(total.unwrap_or_default())?;
    let mut done = 0;
    while let Some(piece) = waits(answer.chunk(), rules)
        .await?
        .map_err(|_| failed("the download broke off"))?
    {
        done += piece.len() as u64;
        if done > rules.most {
            return Err(failed(TOO_LARGE));
        }
        (rules.goes_on)()
            .and_then(|()| file.write_all(&piece))
            .map_err(|why| disk(&why))?;
        progress(done, total);
    }
    if total != Some(done) {
        progress(done, Some(done));
    }
    Ok(())
}

/// Waits for the next word of the server, but not for ever.
async fn waits<T>(work: impl Future<Output = T>, rules: &Rules<'_>) -> Result<T, InstallError> {
    let mut work = pin!(work);
    let until = Instant::now() + rules.quiet;
    loop {
        if rules.stops.load(Ordering::SeqCst) {
            return Err(InstallError::Stopped);
        }
        if let Ok(word) = tokio::time::timeout(LOOKS, work.as_mut()).await {
            return Ok(word);
        }
        if Instant::now() >= until {
            return Err(failed(TOO_SLOW));
        }
    }
}
