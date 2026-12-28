//! The own hand: pairs the pen strokes of a page with the text that was read
//! from it, so that a handwriting can be learned from the two.

mod collect;
mod folder;
mod ink;
mod practice;
mod text;

pub use collect::{Collected, Line, collect, line_id};
pub use folder::{Answer, Drawn, HandFolder, HandLock};
pub use ink::{Pair, Stroke, ink_lines, pair};
pub use practice::{known, sentences};
pub use text::text_lines;

/// Errors of this crate. They never hold a text or strokes.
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
    /// A file of the private folder that is no valid JSON or not of the expected shape.
    #[error("{path}: the file is damaged, nothing was changed")]
    Damaged { path: std::path::PathBuf },
    #[error("{path}: the file has a version that this notedown does not know, nothing was changed")]
    Version { path: std::path::PathBuf },
    #[error(
        "invalid account slug: use 1 to 64 of a-z, 0-9, - and _, starting with a letter or digit"
    )]
    Slug,
    #[error("a drawn line has a point that is not a number, nothing was changed")]
    Point,
    #[error("there is no model before this one")]
    NoModelBefore,
    #[error("a learning of this account runs already")]
    Learning,
    #[error("{path}: the folder is a symlink, nothing was changed")]
    Symlink { path: std::path::PathBuf },
}

impl From<notedown_pipeline::Error> for Error {
    fn from(e: notedown_pipeline::Error) -> Error {
        match e {
            notedown_pipeline::Error::Io { path, source } => Error::Io { path, source },
            notedown_pipeline::Error::Corrupt { path, .. } => Error::Corrupt { path },
            _ => Error::Store,
        }
    }
}
