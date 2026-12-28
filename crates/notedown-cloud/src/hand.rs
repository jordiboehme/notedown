//! `<data>/hand/<slug>`: the own hand of an account (`notedown-hand`), its most private data.
//! Here are only the name of the folder, its write lock and its removal. The removal belongs
//! to the account, as that of its note text does, and this crate is below `notedown-hand`.
//!
//! A symlink in place of `hand` or of `hand/<slug>` is never followed: what it points to is
//! not ours.

use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::auth::validate_slug;
use crate::fsutil::rename_durable;
use crate::{Error, Result, io_err};

/// `<data>/hand`: one folder for each account.
pub const HAND_DIR: &str = "hand";
/// `<data>/hand/.lock`: held for each change below `<data>/hand`, only for a moment.
pub const LOCK_FILE: &str = ".lock";
/// The name start of a folder that is being removed (`.removed-<slug>-<16 hex digits>`).
const TOMBSTONE_PREFIX: &str = ".removed-";

/// The held write lock. It is free again when this is dropped or the process dies.
#[derive(Debug)]
#[must_use = "the lock is free again when this is dropped"]
pub struct WriteLock {
    _file: File,
}

/// Take the write lock of `<data>/hand`, which must be there. Waits for its turn.
pub fn write_lock(data: &Path) -> Result<WriteLock> {
    let path = data.join(HAND_DIR).join(LOCK_FILE);
    let file = open_lock(&path)?;
    file.lock().map_err(io_err(&path))?;
    Ok(WriteLock { _file: file })
}

/// Opens a lock file and creates it when it is missing, only for its owner. Not its folder.
pub fn open_lock(path: &Path) -> Result<File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).truncate(false).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path).map_err(io_err(path))
}

/// Whether account `slug` has a folder. [`Error::HandLink`] for a symlink in place of
/// `<data>/hand` or of the folder. Links above are fine, the data folder can be kept elsewhere.
pub fn exists(data: &Path, slug: &str) -> Result<bool> {
    validate_slug(slug)?;
    Ok(root_exists(data)? && is_there(&data.join(HAND_DIR).join(slug))?.is_some())
}

/// A file with the name `hand` is not ours: then there is no handwriting.
fn root_exists(data: &Path) -> Result<bool> {
    Ok(is_there(&data.join(HAND_DIR))?.is_some_and(|meta| meta.is_dir()))
}

fn is_there(path: &Path) -> Result<Option<std::fs::Metadata>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => Err(Error::HandLink(path.to_path_buf())),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_err(path)(e)),
    }
}

/// Remove `<data>/hand/<slug>` with everything in it, also while a learning runs: that one
/// finds its folder gone and writes nothing. Creates nothing when there is nothing to remove.
/// Returns whether there was something.
pub fn remove(data: &Path, slug: &str) -> Result<bool> {
    if !exists(data, slug)? && !has_leftover(data, slug)? {
        return Ok(false);
    }
    let lock = write_lock(data)?;
    remove_locked(data, slug, &lock)
}

/// [`remove`] under the write lock of the same `data`. The folder is first renamed, so it is
/// gone as a whole. An error also when the renamed folder cannot be deleted: another call
/// tries it again, and so does [`sweep`].
pub fn remove_locked(data: &Path, slug: &str, _lock: &WriteLock) -> Result<bool> {
    let root = data.join(HAND_DIR);
    let there = exists(data, slug)?;
    if there {
        let mut raw = [0u8; 8];
        rand::fill(&mut raw[..]);
        let name = format!("{TOMBSTONE_PREFIX}{slug}-{}", const_hex::encode(raw));
        rename_durable(&root.join(slug), &root.join(name))?;
    }
    let left = tombstones(data, Some(slug))?;
    for path in &left {
        delete(path).map_err(io_err(path))?;
    }
    Ok(there || !left.is_empty())
}

/// Whether a removal of `slug` was not finished.
pub fn has_leftover(data: &Path, slug: &str) -> Result<bool> {
    Ok(!tombstones(data, Some(slug))?.is_empty())
}

/// Finish the removals that a crash or a failed delete left. Returns those that failed again.
/// It touches nothing else.
pub fn sweep(data: &Path) -> Vec<Error> {
    // Without a leftover not even the lock is taken.
    let found = match tombstones(data, None) {
        Ok(found) if found.is_empty() => return Vec::new(),
        // What is behind a link is not ours.
        Err(Error::HandLink(_)) => return Vec::new(),
        Ok(found) => found,
        Err(e) => return vec![e],
    };
    let _lock = match write_lock(data) {
        Ok(lock) => lock,
        Err(e) => return vec![e],
    };
    let failed = |path: &PathBuf| delete(path).err().map(io_err(path));
    found.iter().filter_map(failed).collect()
}

/// The unfinished removals, of all accounts or only of `slug`.
fn tombstones(data: &Path, slug: Option<&str>) -> Result<Vec<PathBuf>> {
    if !root_exists(data)? {
        return Ok(Vec::new());
    }
    let root = data.join(HAND_DIR);
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&root).map_err(io_err(&root))? {
        let entry = entry.map_err(io_err(&root))?;
        let name = entry.file_name();
        if let Some(of) = name.to_str().and_then(tombstone_of)
            && slug.is_none_or(|slug| slug == of)
        {
            found.push(entry.path());
        }
    }
    Ok(found)
}

/// The account of a tombstone, `None` for any other name.
fn tombstone_of(name: &str) -> Option<&str> {
    let (slug, hex) = name.strip_prefix(TOMBSTONE_PREFIX)?.rsplit_once('-')?;
    let is_hex = hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    (is_hex && validate_slug(slug).is_ok()).then_some(slug)
}

/// A folder or a file. Links in it are removed and never followed.
fn delete(path: &Path) -> std::io::Result<()> {
    let deleted = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match deleted {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn add(data: &Path, name: &str) -> PathBuf {
        let dir = data.join(HAND_DIR).join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("mine.fchw"), "model").unwrap();
        dir
    }

    #[test]
    fn only_a_tombstone_has_an_account() {
        let hex = "0123456789abcdef";
        assert_eq!(tombstone_of(&format!(".removed-a-{hex}")), Some("a"));
        assert_eq!(tombstone_of(&format!(".removed-a-b-{hex}")), Some("a-b"));
        for name in [
            "a",
            ".lock",
            ".removed-a",
            ".removed-a-0123",
            ".removed--0123456789abcdef",
            ".removed-a-0123456789abcdeg",
        ] {
            assert_eq!(tombstone_of(name), None, "{name}");
        }
    }

    #[test]
    fn nothing_to_remove_creates_nothing() {
        let data = tempfile::tempdir().unwrap();
        assert!(!remove(data.path(), "anna").unwrap());
        assert!(sweep(data.path()).is_empty());
        assert_eq!(fs::read_dir(data.path()).unwrap().count(), 0);
        // A file of that name is not ours.
        fs::write(data.path().join(HAND_DIR), "mine").unwrap();
        assert!(!remove(data.path(), "anna").unwrap());
        assert!(sweep(data.path()).is_empty());
        assert_eq!(fs::read(data.path().join(HAND_DIR)).unwrap(), b"mine");
    }

    #[test]
    fn a_slug_never_leads_out_of_the_folder() {
        let data = tempfile::tempdir().unwrap();
        let kept = add(data.path(), "anna");
        let beside = data.path().join("beside");
        fs::create_dir(&beside).unwrap();
        for slug in ["", ".", "..", "../beside", "anna/..", "/", ".lock"] {
            assert!(remove(data.path(), slug).is_err(), "{slug}");
        }
        assert!(kept.is_dir() && beside.is_dir());
    }

    #[test]
    fn an_unfinished_removal_is_finished_by_the_next() {
        let data = tempfile::tempdir().unwrap();
        let left = add(data.path(), ".removed-anna-0123456789abcdef");
        let other = add(data.path(), ".removed-anna-b-0123456789abcdef");
        assert!(has_leftover(data.path(), "anna").unwrap());
        assert!(remove(data.path(), "anna").unwrap());
        assert!(!left.exists() && other.exists());
        assert!(!has_leftover(data.path(), "anna").unwrap());
        assert!(!remove(data.path(), "anna").unwrap());
        assert!(sweep(data.path()).is_empty());
        assert!(!other.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folder_is_removed_and_not_followed() {
        let data = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let kept = add(outside.path(), "kept");
        let dir = add(data.path(), "anna");
        std::os::unix::fs::symlink(&kept, dir.join("link")).unwrap();
        assert!(remove(data.path(), "anna").unwrap());
        assert!(!dir.exists());
        assert!(kept.join("mine.fchw").is_file());
    }

    #[cfg(unix)]
    #[test]
    fn a_removal_that_cannot_be_finished_is_an_error_until_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir().unwrap();
        let locked = add(data.path(), "anna").join("sub");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("file"), "").unwrap();
        let mode = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(&locked, 0o555);
        if fs::write(locked.join("probe"), "").is_ok() {
            eprintln!("skipped: running as root, a read-only folder can be written");
            return;
        }
        assert!(remove(data.path(), "anna").is_err());
        // Its name is free at once.
        assert!(!exists(data.path(), "anna").unwrap());
        assert!(remove(data.path(), "anna").is_err());
        assert_eq!(sweep(data.path()).len(), 1);
        let left = tombstones(data.path(), Some("anna")).unwrap();
        mode(&left[0].join("sub"), 0o755);
        assert!(remove(data.path(), "anna").unwrap());
        assert!(!has_leftover(data.path(), "anna").unwrap());
    }
}
