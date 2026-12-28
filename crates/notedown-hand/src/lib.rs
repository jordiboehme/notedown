//! The own hand: pairs the pen strokes of a page with the text that was read
//! from it, so that a handwriting can be learned from the two.

mod collect;
mod ink;
mod text;

pub use collect::{Collected, Line, collect, line_id};
pub use ink::{Pair, Stroke, ink_lines, pair};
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
