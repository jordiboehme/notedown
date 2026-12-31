//! What a check was about. An import gives it back, so that it does what somebody saw in the check: the
//! folder of the backup can be exchanged in the Finder meanwhile, and somebody else can log in.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::config::AppConfig;
use crate::token::token_key;

/// What an import says when the backup or the account is another one now.
pub const BACKUP_CHANGED: &str = "The backup changed since the check. Check it again.";
/// The same for the digests.
pub const SNBAK_CHANGED: &str = "The .snbak file changed since the check. Choose it again.";

/// The server, the account and what is to be imported, as they were when a check began.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Checked {
    /// The server and the account, see [`token_key`].
    account: Option<String>,
    data_dir: PathBuf,
    /// The folder of the backup or the .snbak file, `None` for no digests.
    source: Option<PathBuf>,
    mark: Option<Mark>,
}

/// Another one for another file, also when it has the same name.
#[derive(Clone, PartialEq, Eq)]
struct Mark {
    inode: u64,
    bytes: u64,
    written: (i64, i64),
    /// Of what is in it, for the record of a backup.
    content: u64,
}

/// Without what is in it: an account and a path.
impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Checked")
    }
}

impl Mark {
    fn of(file: &Path, content: &[u8]) -> Option<Self> {
        let known = std::fs::metadata(file).ok()?;
        let mut hasher = DefaultHasher::new();
        content.hash(&mut hasher);
        Some(Self {
            inode: known.ino(),
            bytes: known.size(),
            written: (known.mtime(), known.mtime_nsec()),
            content: hasher.finish(),
        })
    }
}

impl Checked {
    /// The backup in `folder`, by the record that the backup wrote at its end.
    pub fn backup(config: &AppConfig, folder: &Path) -> Self {
        let record = folder.join("backup.json");
        let content = std::fs::read(&record).ok();
        let mark = content.and_then(|content| Mark::of(&record, &content));
        Self::new(config, Some(folder), mark)
    }

    /// The .snbak file, or no digests at all.
    pub fn snbak(config: &AppConfig, file: Option<&Path>) -> Self {
        Self::new(config, file, file.and_then(|file| Mark::of(file, &[])))
    }

    fn new(config: &AppConfig, source: Option<&Path>, mark: Option<Mark>) -> Self {
        Self {
            account: token_key(config),
            data_dir: config.data_dir.clone(),
            source: source.map(Path::to_owned),
            mark,
        }
    }

    /// Whether `now` is the same. What is gone or cannot be read is not.
    fn is_still(&self, now: &Self) -> bool {
        self == now && (now.source.is_none() || now.mark.is_some())
    }

    /// Refuses with `why` when `now` is not what was checked.
    pub(super) fn or(&self, now: &Self, why: &str) -> Result<(), String> {
        match self.is_still(now) {
            true => Ok(()),
            false => Err(why.to_owned()),
        }
    }
}
