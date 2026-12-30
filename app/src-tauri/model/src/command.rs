//! What the core shall do for the library.
//!
//! The model never calls the core. Its methods return these commands, and `gui` runs them:
//!
//! - **In the order they come.** [`Command::Shown`] only takes short locks, but the last one wins,
//!   so all of them run on one thread. The others block: they run on workers and can overtake each
//!   other.
//! - **Each one with an answer gets it**, also when the call failed or panicked (then an error or
//!   `None`). The command holds an "ask" for this. It cannot be copied, and the method that takes
//!   the answer takes the ask too, so nothing is answered twice. An answer that comes too late, for
//!   an account of before or for a window that is closed does nothing.
//! - **What an answer returns are commands again.**

use std::sync::atomic::{AtomicU64, Ordering};

use notedown_app_core::actions::ShownListing;
use notedown_app_core::library::Key;

/// One call of the core.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// `AppCore::library_shown`, without an answer.
    Shown {
        listings: Vec<ShownListing>,
        bin: bool,
    },
    /// `Library::list` with the path, the cursor and `folders_only` of the ask. Make a
    /// [`crate::listings::FolderRead`] of it on the worker and give it to `Library::listed`.
    List(ListAsk),
    /// `Notes::read_lists`. Make a [`crate::notes_lists::NotesRead`] of it on the worker and give it
    /// to `Library::notes_read`.
    ReadNotes(NotesAsk),
    /// `Notes::seen`, without an answer. A failure is only logged.
    Seen { key: String },
    /// `Notes::seen_all`. The answer goes to `Library::seen_all`.
    SeenAll(SeenAllAsk),
    /// `Notes::first_lines` with [`crate::text::LINES`]. The answer goes to `Library::first_lines`.
    FirstLines(LinesAsk),
}

/// The number of a call. No two in this process are the same, so the answer for a window that was
/// closed never fits the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Run(u64);

impl Run {
    pub(crate) fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }
}

/// Asks for the first page of a listing, or for the one at the cursor.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "the listing counts as loading until this is answered"]
pub struct ListAsk {
    pub(crate) key: Key,
    pub(crate) cursor: Option<String>,
    pub(crate) run: Run,
}

impl ListAsk {
    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }
}

/// Asks for both lists of notes.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "the lists are not read again until this is answered"]
pub struct NotesAsk {
    pub(crate) run: Run,
}

/// Asks to mark all notes as seen.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "New stays empty until this is answered"]
pub struct SeenAllAsk {
    pub(crate) run: Run,
}

/// Asks for the first lines of a note.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "it counts as running until this is answered"]
pub struct LinesAsk {
    pub(crate) path: String,
    pub(crate) run: Run,
}

impl LinesAsk {
    pub fn path(&self) -> &str {
        &self.path
    }
}
