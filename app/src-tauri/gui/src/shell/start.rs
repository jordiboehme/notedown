//! What this program starts: the real app, or one with made-up notes.
//!
//! A Mac that builds this app often runs the real one too, with real notes. So the two never mix:
//!
//! - A build with the cargo feature `fake` has no code that starts the real app (`shell/real.rs` is
//!   not in it), and starts only with `--fake FOLDER`.
//! - A build without the feature knows no `--fake`. It starts only out of the bundle of an app, or
//!   when somebody asks for the real data by name.

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::single::Place;

/// Starts the app with made-up notes in this folder.
const FAKE: &str = "--fake";
/// After [`FAKE`]: runs through everything by itself, measures, and quits.
const SCRIPT: &str = "--script";
/// Starts the real app although it is in no bundle.
const REAL: &str = "--real-data";
/// This file says that a folder was made by [`fake_folder`].
const MARK: &str = ".notedown-fake";

/// Which program this is. The cargo feature `fake` decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Build {
    Real,
    Fake,
}

impl Build {
    pub const THIS: Self = if cfg!(feature = "fake") {
        Self::Fake
    } else {
        Self::Real
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Real,
    Fake { folder: PathBuf, script: bool },
}

/// What to start for the arguments `args`, without the name of the program. `in_bundle` says that the
/// program is in the bundle of an app. The error is for the person at the terminal.
pub fn what_to_start(args: &[OsString], build: Build, in_bundle: bool) -> Result<Start, String> {
    let has = |name: &str| args.iter().any(|arg| arg == name);
    match build {
        Build::Fake => {
            let (folder, script) = match args {
                [fake, folder] if fake == FAKE => (folder, false),
                [fake, folder, script] if fake == FAKE && script == SCRIPT => (folder, true),
                _ => {
                    return Err(format!(
                        "This build starts only with {FAKE} FOLDER [{SCRIPT}]."
                    ));
                }
            };
            if folder.is_empty() {
                return Err(format!("{FAKE} needs a folder."));
            }
            Ok(Start::Fake {
                folder: folder.into(),
                script,
            })
        }
        Build::Real if has(FAKE) => Err(format!(
            "{FAKE} needs a build with the cargo feature fake. Nothing was started."
        )),
        Build::Real if in_bundle || has(REAL) => Ok(Start::Real),
        Build::Real => Err(format!(
            "This program is in no app. With {REAL} it starts with the real notes of this Mac."
        )),
    }
}

/// The folders where a fake start may have its own: those for temporary files.
pub fn temporary_folders() -> Vec<PathBuf> {
    [PathBuf::from("/private/tmp"), std::env::temp_dir()]
        .iter()
        .filter_map(|folder| folder.canonicalize().ok())
        .collect()
}

/// Makes the folder of a fake start, or takes one that this made before. It must be below one of
/// `allowed`, without links on its way.
pub fn fake_folder(folder: &Path, allowed: &[PathBuf]) -> Result<PathBuf, String> {
    let is_plain = folder.is_absolute()
        && folder
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_)));
    let parent = folder.parent().filter(|_| is_plain);
    // Compared with what is really there, so a link on the way does not count as inside.
    let is_inside = parent.is_some_and(|parent| {
        parent.canonicalize().is_ok_and(|real| real == parent)
            && allowed.iter().any(|root| parent.starts_with(root))
    });
    if !is_inside || folder.is_symlink() {
        return Err("The folder for made-up notes must be a temporary one.".to_owned());
    }
    let not_made = |why: std::io::Error| format!("The folder for made-up notes: {why}");
    let mark = folder.join(MARK);
    if folder.exists() && !mark.is_file() {
        return Err("The folder for made-up notes must be a new one.".to_owned());
    }
    fs::create_dir_all(folder).map_err(not_made)?;
    fs::write(mark, "").map_err(not_made)?;
    Ok(folder.to_owned())
}

/// Where the app keeps its things.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    /// `config.json` and `windows.json`.
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
    pub downloads: PathBuf,
    /// Where a second start finds the first one.
    pub socket: PathBuf,
    /// For the file that starts the app at login.
    pub agents: PathBuf,
    /// Where the setup looks for an earlier Notedown and offers a folder for a backup.
    pub home: PathBuf,
}

impl Places {
    /// Where the starts of this app find each other.
    pub fn starts(&self) -> Place {
        Place {
            socket: self.socket.clone(),
            lock: self.config.join("app.lock"),
        }
    }

    /// All of them below `folder`.
    pub fn within(folder: &Path) -> Self {
        Self {
            config: folder.join("config"),
            data: folder.join("data"),
            cache: folder.join("cache"),
            downloads: folder.join("downloads"),
            // The path of a socket has room for 100 letters only.
            socket: folder.join("s"),
            agents: folder.join("agents"),
            home: folder.join("home"),
        }
    }

    /// Makes the folders. Only for a start with made-up notes: the core makes the real ones.
    pub fn make(&self) -> std::io::Result<()> {
        for folder in [
            &self.config,
            &self.data,
            &self.cache,
            &self.downloads,
            &self.agents,
            &self.home,
        ] {
            fs::create_dir_all(folder)?;
        }
        Ok(())
    }
}
