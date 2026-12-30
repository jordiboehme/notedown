//! The notes that are saved as a PDF now. It can take a while, so it goes on without a window, and the
//! same note is not saved twice at a time.

use crate::actions::Item;
use crate::command::Run;
use crate::text::silent;

/// Why a note is not saved again.
pub const SAVES: &str = "This note is being saved as a PDF.";
/// Nothing is known of the server yet.
pub(crate) const NOT_READY: &str = "The library is not ready yet.";

/// One save, from the question for the place to its end. Give it back to `Work::pdf_saved`.
#[derive(Clone, PartialEq, Eq)]
#[must_use = "the note counts as busy until `Work::pdf_saved` has it"]
pub struct PdfSave {
    pub(crate) run: Run,
    /// The note, for `AppCore::save_pdf`.
    pub item: Item,
}

silent!(PdfSave);
