//! What the core shall do with files. [`crate::work::Work`] returns these, and `gui` runs them for the
//! whole app and not for a window.
//!
//! The rules are those of [`crate::command`]: a command with an ask gets its answer, once, also after a
//! panic, and then it is `ask.failed()`. What an answer returns are commands again.
//!
//! - [`FileCommand::Change`], [`FileCommand::Download`], [`FileCommand::Upload`],
//!   [`FileCommand::Reveal`] and [`FileCommand::ListBin`] block, a change as long as the Supernote
//!   syncs. Each needs a thread at once: a change that waits for one has no row that says so.
//! - The others take a short lock. Run them in the order they come.

use std::path::PathBuf;
use std::sync::Arc;

use notedown_app_core::library::{Choice, Job, LibraryError, UploadAsk};

use crate::actions::Item;
use crate::command::{Run, no_answer};
use crate::rows::BinRead;
use crate::text::silent;

/// One call of the core.
#[derive(PartialEq)]
pub enum FileCommand {
    /// A change of the library, see [`Doing`]. The answer goes to `Work::changed`.
    Change(ChangeAsk),
    /// `Library::download` with the id of the item. The answer goes to `Work::downloaded`.
    Download(DownloadAsk),
    /// `Library::add_files` for paths, then `Library::upload`. When it fails, `Library::cancel_drop`.
    /// The answer goes to `Work::uploaded`.
    Upload(SendAsk),
    /// `Library::answer`. The answer goes to `Work::pressed`.
    Answer(PressAsk, Choice),
    /// `Library::retry`. The answer goes to `Work::pressed`.
    Retry(PressAsk),
    /// `Library::cancel`, without an answer.
    Cancel { job: u64 },
    /// `Library::cancel_drop`, without an answer.
    CancelDrop { drop: u64 },
    /// Runs `Library::reveal_command`. The answer goes to `Work::revealed`.
    Reveal(RevealAsk),
    /// `Library::recycle` with the cursor of the ask. Make a [`crate::bin::BinPage`] of it on the
    /// worker and give it to `Work::bin_listed`.
    ListBin(BinAsk),
}

/// Without names and paths.
impl std::fmt::Debug for FileCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Change(ask) => return ask.fmt(f),
            Self::Download(_) => "Download(..)",
            Self::Upload(_) => "Upload(..)",
            Self::Answer(..) => "Answer(..)",
            Self::Retry(_) => "Retry(..)",
            Self::Cancel { .. } => "Cancel(..)",
            Self::CancelDrop { .. } => "CancelDrop(..)",
            Self::Reveal(_) => "Reveal(..)",
            Self::ListBin(_) => "ListBin(..)",
        })
    }
}

/// A change of the library. The first item of each says what is changed: by its id, else look the
/// entry up by its path first.
#[derive(Clone, PartialEq, Eq)]
pub enum Doing {
    NewFolder {
        parent: String,
        name: String,
    },
    Rename {
        item: Item,
        name: String,
    },
    Move {
        item: Item,
        to: String,
    },
    /// The answer names the item in the bin when that is sure, see [`crate::bin::found_in_bin`].
    Delete {
        item: Item,
    },
    Restore {
        key: String,
        /// Where it was.
        from: String,
        /// Where it goes. `None` for the place where it was.
        to: Option<String>,
    },
    EmptyBin,
}

/// Which account and which binding of the library something was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Of {
    pub account: Run,
    pub binding: Run,
}

impl Of {
    pub fn new() -> Self {
        Self {
            account: Run::next(),
            binding: Run::next(),
        }
    }
}

fn words() -> String {
    no_answer().to_string()
}

silent!(
    Doing,
    Ended,
    DownloadAsk,
    SendAsk,
    Files,
    Sent,
    RevealAsk,
    BinAsk
);

/// Asks for a change.
#[derive(PartialEq, Eq)]
#[must_use = "it counts as running until this is answered"]
pub struct ChangeAsk {
    pub(crate) of: Of,
    pub(crate) run: Run,
    pub(crate) what: Doing,
}

/// With the kind of the change and nothing else.
impl std::fmt::Debug for ChangeAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.what {
            Doing::NewFolder { .. } => "NewFolder(..)",
            Doing::Rename { .. } => "Rename(..)",
            Doing::Move { .. } => "Move(..)",
            Doing::Delete { .. } => "Delete(..)",
            Doing::Restore { .. } => "Restore(..)",
            Doing::EmptyBin => "EmptyBin",
        })
    }
}

impl ChangeAsk {
    pub fn what(&self) -> &Doing {
        &self.what
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        words()
    }
}

/// How a change ended.
#[derive(Clone, PartialEq, Eq)]
pub struct Ended {
    pub job: Job,
    /// The key of what was deleted in the bin, when it is sure.
    pub in_bin: Option<String>,
}

/// Asks for a file of the server.
#[derive(PartialEq, Eq)]
#[must_use = "it needs its answer"]
pub struct DownloadAsk {
    pub(crate) of: Of,
    pub(crate) item: Item,
}

impl DownloadAsk {
    pub fn item(&self) -> &Item {
        &self.item
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// What is uploaded.
#[derive(Clone, PartialEq, Eq)]
pub enum Files {
    /// Files and folders of this Mac, from a drop or from the dialog.
    Paths(Vec<PathBuf>),
    /// The core has them already, under this number.
    Drop(u64),
}

/// Asks to upload files into a folder.
#[derive(PartialEq, Eq)]
#[must_use = "it needs its answer"]
pub struct SendAsk {
    pub(crate) of: Of,
    pub(crate) files: Files,
    pub(crate) folder: String,
    pub(crate) many: bool,
    pub(crate) packages: Option<bool>,
}

impl SendAsk {
    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    pub fn many(&self) -> bool {
        self.many
    }

    pub fn packages(&self) -> Option<bool> {
        self.packages
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// What an upload answers.
#[derive(Clone, PartialEq, Eq)]
pub struct Sent {
    /// The number that the core gave the files.
    pub drop: u64,
    /// What must be answered first.
    pub ask: Option<UploadAsk>,
}

/// Asks to go on with a job.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "it needs its answer"]
pub struct PressAsk {
    pub(crate) of: Of,
    pub(crate) job: u64,
}

impl PressAsk {
    pub fn job(&self) -> u64 {
        self.job
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// Asks to show a file that was downloaded in the Finder.
#[derive(PartialEq, Eq)]
#[must_use = "it needs its answer"]
pub struct RevealAsk {
    pub(crate) of: Of,
    pub(crate) path: String,
}

impl RevealAsk {
    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// Asks for a page of the bin.
#[must_use = "the bin counts as loading until this is answered"]
pub struct BinAsk {
    pub(crate) run: Run,
    pub(crate) cursor: Option<String>,
    /// What is loaded already.
    pub(crate) before: Option<Arc<BinRead>>,
}

impl PartialEq for BinAsk {
    fn eq(&self, other: &Self) -> bool {
        self.run == other.run
    }
}

impl BinAsk {
    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn failed(&self) -> LibraryError {
        no_answer()
    }
}
