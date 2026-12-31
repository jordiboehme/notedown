//! Where the running app is, and whether it can be replaced there.

use std::ffi::CString;
use std::fmt;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The folder where macOS runs a hidden copy of an app that was not moved since its download.
const COPIES: &str = "AppTranslocation";

/// Why the app cannot be replaced. The words end a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotWritable {
    /// It was moved or deleted since its start.
    Moved,
    /// The program runs without its app.
    NoApp,
    /// macOS runs a copy of it.
    Copy,
    /// A disk image, for example.
    ReadOnly,
    /// The folder or the app belongs to somebody else.
    NoRight,
    /// The user has the right, and macOS says no. It guards apps against changes, for example.
    Refused,
}

impl fmt::Display for NotWritable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Moved => "Notedown is not where it was when it started",
            Self::NoApp => "this Notedown is not in an app",
            Self::Copy => "Notedown was not moved out of the folder of the download",
            Self::ReadOnly => "Notedown runs from a disk that cannot be changed",
            Self::NoRight => "you have no right to change the folder of Notedown",
            Self::Refused => "macOS did not allow Notedown to replace its app",
        })
    }
}

/// The app around a running program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPlace {
    /// The path of the app itself, not of a link to it.
    pub app: PathBuf,
}

impl AppPlace {
    /// Finds the app of `program` and looks whether this user can replace it.
    pub fn of(program: &Path) -> Result<Self, NotWritable> {
        if program.iter().any(|part| part == COPIES) {
            return Err(NotWritable::Copy);
        }
        let program = program.canonicalize().map_err(|_| NotWritable::Moved)?;
        let folder = program
            .parent()
            .filter(|one| one.ends_with("Contents/MacOS"));
        let app = folder.and_then(|folder| folder.ancestors().nth(2));
        let app = app.filter(|app| app.extension().is_some_and(|end| end == "app"));
        let around = app.and_then(|app| Some((app, app.parent()?)));
        let (app, parent) = around.ok_or(NotWritable::NoApp)?;
        if is_read_only(app).map_err(|_| NotWritable::Moved)? {
            return Err(NotWritable::ReadOnly);
        }
        // A new name needs the right to write in the folder, and the end of the old app in the app.
        let parts = [parent, app, &app.join("Contents")];
        if !parts.into_iter().all(can_write) {
            return Err(NotWritable::NoRight);
        }
        Ok(Self {
            app: app.to_owned(),
        })
    }
}

/// The path for a call of the system.
pub(super) fn c_path(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)
}

fn is_read_only(path: &Path) -> io::Result<bool> {
    let path = c_path(path)?;
    let mut about = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends with a zero byte, and there is room for the answer.
    if unsafe { libc::statfs(path.as_ptr(), about.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call filled it.
    let about = unsafe { about.assume_init() };
    Ok(about.f_flags & libc::MNT_RDONLY as u32 != 0)
}

fn can_write(path: &Path) -> bool {
    // SAFETY: the path ends with a zero byte.
    c_path(path).is_ok_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

#[cfg(test)]
mod tests;
