//! What the core shall do with files. [`crate::work::Work`] returns these, and `gui` runs them for the
//! whole app and not for a window.
//!
//! The rules are those of [`crate::command`]: a command with an ask gets its answer, once, also after a
//! panic, and then it is `ask.failed()`. What an answer returns are commands again.
//!
//! - [`FileCommand::Change`], [`FileCommand::Download`], [`FileCommand::Upload`],
//!   [`FileCommand::SavePdf`], [`FileCommand::Reveal`] and [`FileCommand::ListBin`] block, a change as
//!   long as the Supernote syncs and a PDF for minutes. Each needs a thread at once: a change that waits
//!   for one has no row that says so.
//! - The others take a short lock. Run them in the order they come.
//!
//! What names a file, a folder or the bin has a `generation`: the binding of the library in which the
//! window showed it. Call `Library::within` of the core with it. The core does nothing in another one.

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use notedown_app_core::library::CHANGED;
use notedown_app_core::library::{Choice, EntryKind, Job, LibraryError, UploadAsk};

use crate::actions::{FolderAt, Item};
use crate::command::{Run, no_answer};
use crate::paths::{is_in, name_of, parent_of};
use crate::place::Change;
use crate::rows::BinRead;
use crate::text::silent;

/// One call of the core.
#[derive(PartialEq)]
pub enum FileCommand {
    /// A change of the library, see [`Doing`]. The answer goes to `Work::changed`.
    Change(ChangeAsk),
    /// `download` with [`Item::which`]. The answer is the number of the job and goes to
    /// `Work::downloaded`.
    Download(DownloadAsk),
    /// `AppCore::save_pdf`. The answer goes to `Work::pdf_saved`.
    SavePdf(PdfAsk),
    /// `look_up`. The answer goes to `Work::looked_up`.
    LookUp(EntryAsk),
    /// `add_files` for paths, then `upload`. When it fails, `Library::cancel_drop`.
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
    /// `recycle` with the cursor of the ask. Make a [`crate::bin::BinPage`] of it on the
    /// worker and give it to `Work::bin_listed`.
    ListBin(BinAsk),
}

impl Doing {
    /// The change in words, as the core says it.
    pub(crate) fn label(&self) -> String {
        let name = |item: &Item| name_of(&item.path).to_owned();
        match self {
            Self::NewFolder { name, .. } => format!("New folder {name}"),
            Self::Rename { item, name: to } => format!("Rename {} to {to}", name(item)),
            Self::Move { item, to } => format!("Move {} to {}", name(item), name_of(to)),
            Self::Delete { item } => format!("Delete {}", name(item)),
            Self::Restore { from, .. } => format!("Restore {}", name_of(from)),
            Self::EmptyBin => "Empty the recycle bin".to_owned(),
        }
    }

    /// The file or folder that is another one after it, or at another place.
    fn item(&self) -> Option<&Item> {
        match self {
            Self::Rename { item, .. } | Self::Move { item, .. } | Self::Delete { item } => {
                Some(item)
            }
            Self::NewFolder { .. } | Self::Restore { .. } | Self::EmptyBin => None,
        }
    }

    /// The folder that something comes into.
    fn into(&self) -> Option<&str> {
        match self {
            Self::NewFolder { parent, .. } => Some(parent),
            Self::Move { to, .. } => Some(to),
            Self::Restore { from, .. } => parent_of(from),
            Self::Rename { .. } | Self::Delete { .. } | Self::EmptyBin => None,
        }
    }

    /// Whether something comes into the bin or out of it.
    pub(crate) fn uses_bin(&self) -> bool {
        matches!(
            self,
            Self::Delete { .. } | Self::Restore { .. } | Self::EmptyBin
        )
    }

    /// Whether one must wait for the other: they are about the same thing or about a folder above it,
    /// or one of them empties the bin. Empty itself never waits: it is off while one of the others is
    /// there.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        if matches!(self, Self::EmptyBin) || matches!(other, Self::EmptyBin) {
            return self.uses_bin() && other.uses_bin();
        }
        if let (Some(one), Some(two)) = (self.item(), other.item())
            && (one.id.is_some() && one.id == two.id
                || is_in(&one.path, &two.path)
                || is_in(&two.path, &one.path))
        {
            return true;
        }
        let goes_into = |one: &Self, two: &Self| match (one.into(), two.item()) {
            (Some(folder), Some(item)) => is_in(folder, &item.path),
            _ => false,
        };
        goes_into(self, other) || goes_into(other, self)
    }

    /// Follows a change that was made before it. False when what it needs is gone.
    pub(crate) fn follow(&mut self, change: &Change) -> bool {
        let (item, folder) = match self {
            Self::Rename { item, .. } | Self::Delete { item } => (Some(item), None),
            Self::Move { item, to } => (Some(item), Some(to)),
            Self::NewFolder { parent, .. } => (None, Some(parent)),
            // The key says where it was, and it goes back there.
            Self::Restore { .. } | Self::EmptyBin => (None, None),
        };
        item.is_none_or(|item| item.follow(change))
            && folder.is_none_or(|folder| change.takes_along(folder))
    }

    /// What to say when a look did not find its file or folder.
    pub(crate) fn gone(&self) -> Option<&'static str> {
        let item = self.item().filter(|item| item.is_gone())?;
        Some(item.gone())
    }
}

/// Without names and paths.
impl std::fmt::Debug for FileCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Change(ask) => return ask.fmt(f),
            Self::Download(_) => "Download(..)",
            Self::SavePdf(_) => "SavePdf(..)",
            Self::LookUp(_) => "LookUp(..)",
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

/// Says of a change whose file or folder another one took away before it.
pub(crate) const GONE: &str = "This is not there anymore.";

/// A change of the library. [`Item::which`] says what is changed.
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
    /// The core gives a `Look` with its answer. Answer the change at once, and look then: that is the
    /// answer to [`ChangeAsk::look`].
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

fn words() -> String {
    no_answer().to_string()
}

silent!(
    Doing,
    Ended,
    LookAsk,
    DownloadAsk,
    PdfAsk,
    EntryAsk,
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
    pub(crate) generation: u64,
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

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Asks for the key of what this deleted with `job`, for "Undo".
    pub fn look(&self, job: &Job) -> LookAsk {
        LookAsk {
            generation: self.generation,
            job: job.id,
            path: job.result.clone(),
        }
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
    /// The answer to [`ChangeAsk::look`] follows. The row waits for it.
    pub looks: bool,
}

/// Asks where something is in the bin that was deleted. The answer goes to `Work::looked`: the key, or
/// none when it is not sure or the call ended without one.
#[derive(PartialEq, Eq)]
#[must_use = "the row of the delete waits for it"]
pub struct LookAsk {
    pub(crate) generation: u64,
    pub(crate) job: u64,
    /// Where it was, as the core said it.
    pub(crate) path: Option<String>,
}

/// Asks for a file of the server.
#[derive(PartialEq, Eq)]
#[must_use = "it needs its answer"]
pub struct DownloadAsk {
    pub(crate) item: Item,
}

impl DownloadAsk {
    pub fn item(&self) -> &Item {
        &self.item
    }

    pub fn generation(&self) -> u64 {
        self.item.generation
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// Asks to save a note as a PDF.
#[derive(PartialEq, Eq)]
#[must_use = "the note counts as busy until this is answered"]
pub struct PdfAsk {
    pub(crate) run: Run,
    pub(crate) item: Item,
    pub(crate) target: PathBuf,
}

impl PdfAsk {
    pub fn item(&self) -> &Item {
        &self.item
    }

    pub fn generation(&self) -> u64 {
        self.item.generation
    }

    /// The file that the user picked.
    pub fn target(&self) -> &Path {
        &self.target
    }

    pub fn failed(&self) -> String {
        words()
    }
}

/// Asks for the id of an item of a list that has none.
#[derive(PartialEq, Eq)]
#[must_use = "the item has no id until this is answered"]
pub struct EntryAsk {
    pub(crate) item: Item,
}

impl EntryAsk {
    pub fn path(&self) -> &str {
        &self.item.path
    }

    pub fn kind(&self) -> EntryKind {
        self.item.entry_kind()
    }

    pub fn generation(&self) -> u64 {
        self.item.generation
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
    pub(crate) files: Files,
    pub(crate) folder: FolderAt,
    pub(crate) many: bool,
    pub(crate) packages: Option<bool>,
}

impl SendAsk {
    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn folder(&self) -> &str {
        &self.folder.path
    }

    pub fn generation(&self) -> u64 {
        self.folder.generation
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
    pub(crate) generation: u64,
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
    pub(crate) generation: u64,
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
    pub(crate) generation: u64,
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
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }

    pub fn failed(&self) -> LibraryError {
        no_answer()
    }
}
