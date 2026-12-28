//! The own hand: pairs the pen strokes of a page with the text that was read
//! from it, so that a handwriting can be learned from the two.

mod base;
mod collect;
mod folder;
mod ink;
mod learn;
mod practice;
mod text;

pub use base::{BASE, BASE_URL, base_path, load_base, pull_base};
pub use collect::{Collected, Line, collect, line_id};
pub use folder::{Answer, Drawn, HandFolder, HandLock};
pub use gargot::{Control, Model};
pub use ink::{Pair, Stroke, ink_lines, pair};
pub use learn::{ENOUGH, Look, Went, learn, look, practice, threads, write};
pub use practice::{known, sentences};
pub use text::text_lines;

/// Errors of this crate. They never hold a text or strokes. Only [`Error::Write`] names
/// characters: those of a typed text that cannot be written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    /// Without the message of the JSON parser: it can quote the file.
    #[error("{path}: cannot be read")]
    Corrupt { path: std::path::PathBuf },
    #[error("the text store cannot be read")]
    Store,
    /// Without its address, as the next two.
    #[error("The server cannot be reached. Try again when it is on.")]
    NoServer,
    #[error("The folder with the notes is not there. Connect it and try again.")]
    NoFolder,
    #[error("The server no longer accepts the OCR's login. Connect the OCR again, then try again.")]
    LoginRefused,
    #[error("The OCR has no login for this account. Connect the OCR again, then try again.")]
    NoLogin,
    /// A file of the private folder that is no valid JSON or not of the expected shape. It stays
    /// as it is.
    #[error(
        "The file {} of your handwriting is damaged. Delete the handwriting data and start again.",
        file_name(path)
    )]
    Damaged { path: std::path::PathBuf },
    /// A file of the private folder with a version that is not known here. It stays as it is.
    #[error(
        "The file {} of your handwriting comes from a newer Notedown. Update Notedown to use it.",
        file_name(path)
    )]
    Version { path: std::path::PathBuf },
    #[error(
        "invalid account slug: use 1 to 64 of a-z, 0-9, - and _, starting with a letter or digit"
    )]
    Slug,
    #[error("a drawn line has a point that is not a number, nothing was changed")]
    Point,
    #[error("There is no model before this one. Learn again to get one.")]
    NoModelBefore,
    #[error("A learning of this account runs already. Wait until it is done or stop it.")]
    Learning,
    #[error("{path}: the folder is a symlink, nothing was changed")]
    Symlink { path: std::path::PathBuf },
    /// The folder that this process began with was deleted, with the account or by the person.
    #[error("The handwriting data was deleted meanwhile. Nothing was saved.")]
    Gone,
    #[error("The base model is missing. Download it first.")]
    BaseMissing,
    /// Its size, its SHA-256 or its content is wrong.
    #[error("The base model is damaged. Download it again.")]
    BaseDamaged,
    #[error("The base model could not be downloaded. Check the internet connection and try again.")]
    Download(#[source] notedown_ocr::error::OcrError),
    #[error("There is no folder for the base model. Set NOTEDOWN_MODEL_DIR to one.")]
    NoModelFolder,
    /// Too few good lines to learn from.
    #[error("{good} good lines are there, {} are needed.", crate::ENOUGH)]
    TooFew { good: usize },
    /// The work was cancelled.
    #[error("It was stopped. You can start it again at any time.")]
    Stopped,
    #[error(
        "The new model is no better at this hand than the base model. Add more lines and learn again."
    )]
    NoGain,
    #[error(
        "The words of the new model cannot be read. Check the lines it asks about, add more lines and learn again."
    )]
    Unreadable,
    /// The learned model has impossible numbers, or a cause that this notedown does not know.
    #[error("The learning failed and gave no model. Learn again.")]
    LearnFailed,
    /// A typed text that cannot be written.
    #[error("{0} - change the text and try again")]
    Write(gargot::WriteError),
}

fn file_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// Without the message of Gargot: the texts here say what to do next.
impl From<gargot::train::TrainError> for Error {
    fn from(e: gargot::train::TrainError) -> Error {
        use gargot::train::TrainError;
        match e {
            TrainError::Cancelled => Error::Stopped,
            TrainError::TooLittle { found, .. } => Error::TooFew { good: found },
            TrainError::NoGain => Error::NoGain,
            TrainError::Unreadable => Error::Unreadable,
            _ => Error::LearnFailed,
        }
    }
}

impl From<notedown_pipeline::Error> for Error {
    fn from(e: notedown_pipeline::Error) -> Error {
        match e {
            notedown_pipeline::Error::Io { path, source } => Error::Io { path, source },
            notedown_pipeline::Error::Corrupt { path, .. } => Error::Corrupt { path },
            notedown_pipeline::Error::NoAnswer(_) => Error::NoServer,
            notedown_pipeline::Error::NoFolder(_) => Error::NoFolder,
            notedown_pipeline::Error::TokenRefused(_) => Error::LoginRefused,
            notedown_pipeline::Error::NotConnected(_) => Error::NoLogin,
            _ => Error::Store,
        }
    }
}
