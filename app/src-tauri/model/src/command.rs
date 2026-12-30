//! What the core shall do for the library.
//!
//! The model never calls the core. Its methods return these commands, and `gui` runs them:
//!
//! - **In the order they come.** [`Command::Shown`] only takes short locks, but the last one wins,
//!   so all of them run on one thread. The others block: they run on workers and can overtake each
//!   other. But a command after a `Shown`, of the same list or of a later one, starts only when the
//!   call of that `Shown` returned: the core drops a listing that it does not know as shown.
//! - **Each one with an answer gets it**, also when the call failed or panicked: a listing without
//!   an answer loads for ever. After a panic the answer is `ask.failed()`. It has words of ours. The
//!   text of the panic is never shown or logged, because it can hold a path or handwriting.
//! - **Nothing is answered twice.** The command holds an "ask" that cannot be copied, and the method
//!   that takes the answer takes the ask too. An answer that comes too late, for an account of before
//!   or for a window that is closed does nothing.
//! - **What an answer returns are commands again.**

use std::sync::atomic::{AtomicU64, Ordering};

use notedown_app_core::actions::ShownListing;
use notedown_app_core::info::{Info, Wanted};
use notedown_app_core::library::{Key, LibraryError};
use notedown_app_core::notes::{NOTES_NOT_READ, SEEN_NOT_SAVED};
use notedown_app_core::rest::RestError;
use notedown_app_core::review::{NO_IMAGE, NOT_READ};
use notedown_app_core::search::NOT_SEARCHED;

use crate::page_images::{Png, Size};
use crate::text::silent;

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
    /// The names of the files on the server, `AppCore::find_names`. Make a
    /// [`crate::search::NamesRead`] of it on the worker and give it to `Library::found_names`.
    ///
    /// The commands of one search come together and have one number of `Searches::begin`. Take it
    /// when they come, on the thread that runs them, so that a newer search ends the walk of an
    /// older one.
    FindNames(FindAsk),
    /// The text of the notes, `AppCore::notes_search`. Make a [`crate::search::TextRead`] of it on
    /// the worker and give it to `Library::found_text`.
    FindText(TextAsk),
    /// Nobody waits for the search of before any more. Take a new number, so that its walk ends.
    /// Without an answer.
    EndSearch,
    /// `Review::open_as`. Make a [`crate::note::NoteRead`] of it on the worker and give it to
    /// `Library::note_read`.
    OpenNote(OpenAsk),
    /// `Review::close`, without an answer. The same note can be opened after it, and the core ends what
    /// was opened before. So run it in its turn, before the next command starts. It does not block.
    CloseNote { path: String },
    /// `Review::renamed`, without an answer: the open note is at another path, and its pages are asked
    /// for there. Run it in its turn, as [`Command::CloseNote`].
    NoteRenamed { from: String, to: String },
    /// `Review::page_png`. The answer goes to `Library::page_file`.
    PageFile(PageAsk),
    /// `Review::drop_page`, without an answer: nobody waits for this page any more. Run it in its turn,
    /// as [`Command::CloseNote`], because the same page can be asked for again after it.
    DropPage { path: String, index: usize },
    /// Makes the picture of a page from its file. The answer goes to `Library::page_drawn`. Only one
    /// is asked for at a time, so only one is in memory before it is with the graphics card.
    DrawPage(DrawAsk),
    /// `AppCore::info`, which can wait for the server. The answer goes to `Library::info_read`. Only the
    /// newest one counts.
    ReadInfo(InfoAsk),
}

/// Which binding of the library something was read for. Take it from `Library::binding` before the
/// call, because the library can bind again while the call runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding(pub(crate) Run);

/// The number of a call. No two in this process are the same, so the answer for a window that was
/// closed never fits the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Run(u64);

impl Run {
    pub(crate) fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Self(LAST.fetch_add(1, Ordering::Relaxed))
    }

    pub(crate) fn number(self) -> u64 {
        self.0
    }
}

pub(crate) fn no_answer() -> LibraryError {
    LibraryError::Rest(RestError::Failed("an error in Notedown".to_owned()))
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

    /// The answer when the call ended without one.
    pub fn failed(&self) -> LibraryError {
        no_answer()
    }
}

/// Asks for both lists of notes.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "the lists are not read again until this is answered"]
pub struct NotesAsk {
    pub(crate) run: Run,
    pub(crate) paths: Vec<String>,
}

impl NotesAsk {
    /// Paths that the lists do not know yet. [`crate::notes_lists::NotesRead::new`] needs them for
    /// the order.
    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        NOTES_NOT_READ.to_owned()
    }
}

/// Asks to mark all notes as seen.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "New stays empty until this is answered"]
pub struct SeenAllAsk {
    pub(crate) run: Run,
}

impl SeenAllAsk {
    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        SEEN_NOT_SAVED.to_owned()
    }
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

    /// The answer when the call ended without one: a card without a text.
    pub fn failed(&self) -> Option<&'static str> {
        None
    }
}

/// Asks for the files whose names hold a text.
#[derive(PartialEq, Eq)]
#[must_use = "the search goes on until this is answered"]
pub struct FindAsk {
    pub(crate) run: Run,
    pub(crate) text: String,
    pub(crate) under: Option<String>,
}

impl FindAsk {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Only below this folder.
    pub fn under(&self) -> Option<&str> {
        self.under.as_deref()
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> LibraryError {
        no_answer()
    }
}

/// Asks for the notes whose text holds all words of a query.
#[derive(PartialEq, Eq)]
#[must_use = "the search goes on until this is answered"]
pub struct TextAsk {
    pub(crate) run: Run,
    pub(crate) text: String,
    pub(crate) under: Option<String>,
}

impl TextAsk {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Only below this folder.
    pub fn under(&self) -> Option<&str> {
        self.under.as_deref()
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        NOT_SEARCHED.to_owned()
    }
}

/// Asks for the text of the open note.
#[derive(PartialEq, Eq)]
#[must_use = "the note is not read again until this is answered"]
pub struct OpenAsk {
    pub(crate) run: Run,
    pub(crate) path: String,
    pub(crate) stored: Option<String>,
}

impl OpenAsk {
    /// Where the note is on the server.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Where the store has its text, see `Library::stored_path`.
    pub fn stored(&self) -> Option<&str> {
        self.stored.as_deref()
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        NOT_READ.to_owned()
    }
}

/// Asks for the file of a page.
#[derive(PartialEq, Eq)]
#[must_use = "the page counts as loading until this is answered"]
pub struct PageAsk {
    pub(crate) run: Run,
    pub(crate) path: String,
    pub(crate) index: usize,
}

impl PageAsk {
    pub fn path(&self) -> &str {
        &self.path
    }

    /// From 0.
    pub fn index(&self) -> usize {
        self.index
    }

    /// The answer when the call ended without one.
    pub fn failed(&self) -> String {
        NO_IMAGE.to_owned()
    }
}

/// Asks for the picture of a page at the size it is shown at.
#[derive(PartialEq, Eq)]
#[must_use = "no other picture is made until this is answered"]
pub struct DrawAsk {
    pub(crate) run: Run,
    pub(crate) png: Png,
    pub(crate) size: Size,
    pub(crate) limit: u32,
}

impl DrawAsk {
    pub fn png(&self) -> &Png {
        &self.png
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// The longest side that the graphics card takes.
    pub fn limit(&self) -> u32 {
        self.limit
    }

    /// The answer when the file is no picture, or when the call ended without an answer.
    pub fn failed(&self) -> String {
        NO_IMAGE.to_owned()
    }
}

/// Asks for what the open panel "Info" does not know yet.
#[derive(PartialEq, Eq)]
#[must_use = "its lines wait until this is answered"]
pub struct InfoAsk {
    pub(crate) run: Run,
    pub(crate) path: String,
    pub(crate) entry: bool,
    pub(crate) stored: Option<String>,
}

impl InfoAsk {
    pub fn wanted(&self) -> Wanted<'_> {
        Wanted {
            path: &self.path,
            entry: self.entry,
            stored: self.stored.as_deref(),
        }
    }

    /// The answer when the call ended without one: nothing more is known.
    pub fn failed(&self) -> Info {
        Info::default()
    }
}

silent!(OpenAsk, PageAsk, DrawAsk, InfoAsk);

/// Without what was typed.
impl std::fmt::Debug for FindAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FindAsk(..)")
    }
}

/// Without what was typed.
impl std::fmt::Debug for TextAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TextAsk(..)")
    }
}
