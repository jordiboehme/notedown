//! Asks macOS about the signature of an app.

use std::ffi::OsStr;
use std::io::{Read, Seek};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const CODESIGN: &str = "/usr/bin/codesign";
/// Between two looks whether it is through.
const LOOKS: Duration = Duration::from_millis(10);

/// Why there is no yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    /// It said no, or it did not run.
    Said,
    TooLong,
    /// The app quits.
    Stopped,
}

pub struct Codesign<'a> {
    pub program: &'a Path,
    /// For one call.
    pub limit: Duration,
    /// Ends a call at once.
    pub stops: &'a AtomicBool,
}

impl Codesign<'_> {
    /// Its words when it says yes. A call that takes too long is ended: codesign asks other parts of macOS, and
    /// one of them can hang.
    pub fn says<S: AsRef<OsStr>>(&self, arguments: &[S]) -> Result<String, No> {
        let failed = |why: &dyn std::fmt::Display| {
            eprintln!("notedown: codesign did not run: {why}");
            No::Said
        };
        // A file never makes it wait for a reader.
        let mut words = tempfile::tempfile().map_err(|why| failed(&why))?;
        let into = words.try_clone().map_err(|why| failed(&why))?;
        let mut codesign = Command::new(self.program);
        codesign.args(arguments).stdin(Stdio::null());
        codesign.stdout(Stdio::null()).stderr(into);
        let begins = Instant::now();
        let mut runs = codesign.spawn().map_err(|why| failed(&why))?;
        let end = loop {
            if let Some(end) = runs.try_wait().map_err(|why| failed(&why))? {
                break end;
            }
            let no = if self.stops.load(Ordering::SeqCst) {
                No::Stopped
            } else if begins.elapsed() >= self.limit {
                eprintln!("notedown: codesign took too long");
                No::TooLong
            } else {
                std::thread::sleep(LOOKS);
                continue;
            };
            let _ = runs.kill();
            // One that waits for a disk does not end at once, and nobody here waits for that.
            let _ = std::thread::Builder::new().spawn(move || runs.wait());
            return Err(no);
        };
        let mut said = Vec::new();
        let read = words.rewind().and_then(|()| words.read_to_end(&mut said));
        read.map_err(|why| failed(&why))?;
        let said = String::from_utf8_lossy(&said).into_owned();
        if !end.success() {
            eprintln!("notedown: codesign said no: {said}");
            return Err(No::Said);
        }
        Ok(said)
    }
}
