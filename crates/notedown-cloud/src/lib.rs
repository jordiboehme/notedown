//! notedown-cloud: a file-based Supernote Private Cloud server.
//!
//! This crate currently holds the configuration, the always-on protocol log, the accounts, login
//! codes and tokens, the HTTP routes (login, server queries, in accept mode the sync session,
//! listing, queries, signed downloads and uploads, refusal of every other file operation), the
//! auto-sync socket, the file store of each account with its recycle bin and upload staging, the
//! change journal, the page index of notes, the app data (digests and to-dos), the read-only
//! folder readers that the pipeline and the REST read API share, and the REST read API itself.

pub mod fsutil;

pub mod api;
pub mod appdata;
pub mod auth;
pub mod config;
pub mod device_backup;
pub mod diag;
pub mod import;
pub mod journal;
pub mod localtime;
pub mod pages;
pub mod push;
pub mod put;
pub mod read;
pub mod render;
pub mod rest;
pub mod server;
pub mod socket;
pub mod store;
pub mod sync;
pub mod watch;

pub use config::{Config, PushMode, SyncMode};
pub use diag::{Clock, LogEntry, LogKind, ProtocolLog, SystemClock};

/// Errors of the cloud crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("i/o error on {path}: {source}")]
    Io {
        path: std::path::PathBuf,
        source: std::io::Error,
    },
    #[error("invalid {path}: {message}")]
    Config {
        path: std::path::PathBuf,
        message: String,
    },
    #[error("invalid {what}: {message}")]
    Invalid { what: &'static str, message: String },
    #[error("account {0} already exists")]
    AccountExists(String),
    #[error("email {email} is already used by account {slug}")]
    EmailInUse { email: String, slug: String },
    #[error("account {0} does not exist")]
    NoAccount(String),
    #[error(
        "{new:?} collides with {existing:?}: the names differ only in case or Unicode normalization"
    )]
    NameCollision { existing: String, new: String },
    /// The protect gate of the account closed while a request waited for the store lock (an
    /// import cleared the `imported` marker). Routes answer `E0079` with `protect_refused`.
    #[error("the protect gate of account {0} is closed (no imported marker)")]
    GateClosed(String),
    /// The tree of an imported account is not what the import left: `files/` is missing, a
    /// symlink or no folder, or a native folder is missing. The server never answers a listing
    /// from such a tree (the device would delete its own files); routes answer `E0079` with
    /// `store_damaged`.
    #[error("the store of account {slug} is damaged: {reason}")]
    StoreDamaged { slug: String, reason: String },
    /// A scan of the account holds (`accounts/<slug>/scan-hold.json`): too many files are gone
    /// from the data folder. Device file routes answer `E0079` with `scan_hold`.
    #[error("device sync of account {0} is on hold: files are gone from the data folder")]
    ScanHold(String),
    /// An upload's precondition (`If-None-Match: *`, `If-Match`) does not hold for the file
    /// at this wire path. The REST upload answers 412 `precondition_failed`.
    #[error("the file {0} is not what the upload expects (precondition failed)")]
    PreconditionFailed(String),
    /// What a request names is not there: an item of the recycle bin whose slot is gone (it
    /// was restored, pruned or removed by hand).
    #[error("{0} is not there")]
    NotFound(String),
    /// The slot of an item of the recycle bin is a symlink, holds one, or lies below one. A
    /// restore never follows or moves a symlink.
    #[error("the recycle bin slot {0} is or holds a symlink")]
    RecycleSlotDamaged(String),
    /// A symlink in place of `<data>/hand` or of the folder of an account in it. It is never
    /// followed, so the handwriting data behind it stays.
    #[error("{} is a link: Notedown does not delete the handwriting data behind it, remove the link yourself", .0.display())]
    HandLink(std::path::PathBuf),
    #[error("cannot listen on {addr}: {source}")]
    Bind {
        addr: std::net::SocketAddr,
        source: std::io::Error,
    },
    #[error("server on {addr} stopped: {source}")]
    Serve {
        addr: String,
        source: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

/// For the removal of the own hand (`<data>/hand/<slug>`), the only part of `gargot-learn` that is
/// used here and in `notedown-pipeline`.
impl From<gargot_learn::Error> for Error {
    fn from(e: gargot_learn::Error) -> Error {
        match e {
            gargot_learn::Error::Io { path, source } => Error::Io { path, source },
            gargot_learn::Error::Link { path } => Error::HandLink(path),
            gargot_learn::Error::Name => auth::invalid_slug(),
            // Any other error of a removal, such as a folder in use on Windows.
            other => Error::Io {
                path: "hand".into(),
                source: std::io::Error::other(other),
            },
        }
    }
}

pub(crate) fn io_err(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_errors_of_a_hand_removal_have_the_words_of_notedown() {
        let data = tempfile::tempdir().unwrap();
        let e = Error::from(gargot_learn::remove(data.path(), "../a").unwrap_err());
        assert!(matches!(e, Error::Invalid { .. }));
        assert_eq!(
            e.to_string(),
            "invalid account slug: use 1 to 64 of a-z, 0-9, - and _, starting with a letter or digit"
        );
    }
}
