//! The own hand: finds the written lines in the notes of an account, so that `gargot-learn` can
//! learn a handwriting from them. The learning, the practice sentences and the private folder
//! are in that crate.

mod base;
mod collect;
mod text;

pub use base::{base_path, load_base, pull_base};
pub use collect::{Collected, collect};
/// The items exported from here fail with this error. As an [`Error`] it has the words of Notedown.
pub use gargot_learn::Error as LearnError;
pub use gargot_learn::{
    Answer, BASE, Control, ENOUGH, HandFolder, HandLock, Line, Look, Model, Pair, Stroke, Went,
    ink_lines, known, learn, line_id, look, pair, practice, threads, write,
};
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
    Write(gargot_learn::WriteError),
}

fn file_name(path: &std::path::Path) -> std::borrow::Cow<'_, str> {
    path.file_name().unwrap_or_default().to_string_lossy()
}

/// The words of Notedown for the errors of `gargot-learn`.
impl From<LearnError> for Error {
    fn from(e: LearnError) -> Error {
        match e {
            LearnError::Io { path, source } => Error::Io { path, source },
            LearnError::Damaged { path } => Error::Damaged { path },
            LearnError::Version { path } => Error::Version { path },
            LearnError::Name => Error::Slug,
            LearnError::NoModelBefore => Error::NoModelBefore,
            LearnError::Learning => Error::Learning,
            LearnError::Link { path } => Error::Symlink { path },
            LearnError::Busy { path } => Error::Io {
                path,
                source: std::io::ErrorKind::ResourceBusy.into(),
            },
            LearnError::Gone => Error::Gone,
            LearnError::BaseDamaged => Error::BaseDamaged,
            LearnError::TooFew { good } => Error::TooFew { good },
            LearnError::Stopped => Error::Stopped,
            LearnError::NoGain => Error::NoGain,
            LearnError::Unreadable => Error::Unreadable,
            LearnError::LearnFailed => Error::LearnFailed,
            LearnError::Write(e) => Error::Write(e),
            // The version is pinned: a new error shows up with an update of the crate.
            other => Error::Io {
                path: "hand".into(),
                source: std::io::Error::other(other),
            },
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

#[cfg(test)]
mod tests {
    use std::io::{Error as IoError, ErrorKind};
    use std::path::PathBuf;

    use gargot_learn::{Error as Learn, WriteError};

    use super::*;

    /// The app shows these sentences.
    #[test]
    fn the_errors_of_gargot_learn_have_the_words_of_notedown() {
        let path = || PathBuf::from("data/hand/me/look.json");
        for (error, wanted) in [
            (
                Learn::Io {
                    path: path(),
                    source: IoError::new(ErrorKind::PermissionDenied, "not allowed"),
                },
                "data/hand/me/look.json: not allowed",
            ),
            (
                Learn::Damaged { path: path() },
                "The file look.json of your handwriting is damaged. Delete the handwriting data \
                 and start again.",
            ),
            (
                Learn::Version { path: path() },
                "The file look.json of your handwriting comes from a newer Notedown. Update \
                 Notedown to use it.",
            ),
            (
                Learn::Name,
                "invalid account slug: use 1 to 64 of a-z, 0-9, - and _, starting with a letter \
                 or digit",
            ),
            (
                Learn::NoModelBefore,
                "There is no model before this one. Learn again to get one.",
            ),
            (
                Learn::Learning,
                "A learning of this account runs already. Wait until it is done or stop it.",
            ),
            (
                Learn::Link { path: path() },
                "data/hand/me/look.json: the folder is a symlink, nothing was changed",
            ),
            // Only on Windows, where Notedown does not run.
            (
                Learn::Busy { path: path() },
                "data/hand/me/look.json: resource busy",
            ),
            (
                Learn::Gone,
                "The handwriting data was deleted meanwhile. Nothing was saved.",
            ),
            (
                Learn::BaseDamaged,
                "The base model is damaged. Download it again.",
            ),
            (
                Learn::TooFew { good: 7 },
                "7 good lines are there, 50 are needed.",
            ),
            (
                Learn::Stopped,
                "It was stopped. You can start it again at any time.",
            ),
            (
                Learn::NoGain,
                "The new model is no better at this hand than the base model. Add more lines and \
                 learn again.",
            ),
            (
                Learn::Unreadable,
                "The words of the new model cannot be read. Check the lines it asks about, add \
                 more lines and learn again.",
            ),
            (
                Learn::LearnFailed,
                "The learning failed and gave no model. Learn again.",
            ),
            (
                Learn::Write(WriteError::TooLong(201)),
                "the line has 201 characters, at most 200 can be written - change the text and \
                 try again",
            ),
        ] {
            assert_eq!(Error::from(error).to_string(), wanted);
        }
    }
}
