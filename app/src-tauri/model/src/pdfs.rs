//! The notes that are saved as a PDF now. It can take a while, so it goes on without a window, and the
//! same note is not saved twice at a time.

use std::sync::{Arc, Weak};

use crate::actions::Item;
use crate::command::Run;
use crate::text::silent;

/// Why a note is not saved again.
pub const SAVES: &str = "This note is being saved as a PDF.";
/// Nothing is known of the server yet.
pub(crate) const NOT_READY: &str = "The library is not ready yet.";

/// The question where the PDF of a note goes, from `Work::ask_pdf`. Give it to `Work::save_pdf` with the
/// place, or drop it after Cancel. As long as it is there the dialog counts as open.
#[must_use = "the dialog counts as closed when it is dropped"]
pub struct PdfPlace {
    pub(crate) run: Run,
    file_name: String,
    _open: Arc<()>,
}

impl PdfPlace {
    pub(crate) fn new(run: Run, file_name: String) -> (Self, Weak<()>) {
        let open = Arc::new(());
        let is_open = Arc::downgrade(&open);
        let place = Self {
            run,
            file_name,
            _open: open,
        };
        (place, is_open)
    }

    /// The name that the dialog proposes.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }
}

impl PartialEq for PdfPlace {
    fn eq(&self, other: &Self) -> bool {
        self.run == other.run
    }
}

/// A note that goes into a PDF, from the question for the place to the end.
pub(crate) struct Pdf {
    pub(crate) run: Run,
    pub(crate) item: Item,
    /// While the question is there, and `None` when it has its answer.
    pub(crate) dialog: Option<Weak<()>>,
}

impl Pdf {
    /// Whether the dialog was closed without a place.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.dialog
            .as_ref()
            .is_some_and(|open| open.strong_count() == 0)
    }
}

silent!(PdfPlace);
