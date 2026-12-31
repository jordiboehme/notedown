//! The `.app.tar.gz` of a release: one app, made of files and folders. Anything else in it is refused, also
//! links, which our apps do not have.

use std::ffi::OsString;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Seek};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::{Archive, EntryType};

/// The most bytes of all files. The app has about 80 MB.
pub const MOST_BYTES: u64 = 1 << 30;
/// The most files and folders. The app has about ten.
pub const MOST_ENTRIES: usize = 10_000;

pub const BROKEN: &str = "the download is broken";

#[derive(Debug, Clone, Copy)]
pub struct Most {
    pub bytes: u64,
    pub entries: usize,
}

fn broken(why: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, why)
}

/// Whether an error of [`unpack`] is about the archive and not about the disk. A name that is there already
/// is one too: most disks of a Mac take two names for one that differ only in capital letters.
pub fn is_broken(why: &io::Error) -> bool {
    use ErrorKind::{AlreadyExists, InvalidData, InvalidInput, UnexpectedEof};
    matches!(
        why.kind(),
        AlreadyExists | InvalidData | InvalidInput | UnexpectedEof
    )
}

/// Goes through the whole archive and gives how many bytes its files have. Writes nothing.
pub fn look(file: &mut File, most: Most) -> Result<u64, String> {
    let mut bytes = 0;
    let done = each(file, most, |_, entry| {
        bytes += entry.map_or(0, |entry| entry.size());
        Ok(())
    });
    done.map(|()| bytes).map_err(|why| {
        eprintln!("notedown: the file of the update was refused: {why}");
        BROKEN.to_owned()
    })
}

/// Makes the app of the archive at `to`, which must not be there. The files are on the disk when this
/// returns, also after a power cut. `goes_on` is asked before each file and folder.
pub fn unpack(
    file: &mut File,
    to: &Path,
    most: Most,
    goes_on: &dyn Fn() -> io::Result<()>,
) -> io::Result<()> {
    folder(to)?;
    each(file, most, |path, entry| {
        goes_on()?;
        let own = to.join(path);
        let Some(entry) = entry else {
            return folders(to, path);
        };
        folders(to, path.parent().unwrap_or(Path::new("")))?;
        let mut new = OpenOptions::new()
            .write(true)
            // No file comes twice, and none goes through something that is there.
            .create_new(true)
            .mode(0o600)
            .open(own)?;
        // One that is cut has no next entry, and that is an error of its own.
        io::copy(entry, &mut new)?;
        let is_program = entry.header().mode()? & 0o100 != 0;
        new.set_permissions(Permissions::from_mode(if is_program {
            0o755
        } else {
            0o644
        }))?;
        // No test sees when this is missing: only a power cut right after the swap does.
        new.sync_all()
    })
}

/// Makes each folder of `path` below `root` that is not there.
fn folders(root: &Path, path: &Path) -> io::Result<()> {
    let mut own = root.to_owned();
    for part in path {
        own.push(part);
        if !own.is_dir() {
            folder(&own)?;
        }
    }
    Ok(())
}

/// Whatever the user's own rules for new folders are: each user of the Mac may start the app.
fn folder(path: &Path) -> io::Result<()> {
    std::fs::create_dir(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(0o755))
}

type Entry<'a, 'b> = tar::Entry<'a, GzDecoder<&'b mut File>>;

/// Calls `act` with the path of each file and folder inside of the app. A folder has no entry.
fn each(
    file: &mut File,
    most: Most,
    mut act: impl FnMut(&Path, Option<&mut Entry<'_, '_>>) -> io::Result<()>,
) -> io::Result<()> {
    file.rewind()?;
    let mut archive = Archive::new(GzDecoder::new(file));
    let mut app: Option<OsString> = None;
    let (mut bytes, mut files) = (0u64, 0);
    for (n, entry) in archive.entries()?.enumerate() {
        let mut entry = entry?;
        if n >= most.entries {
            return Err(broken("it has too many files"));
        }
        let (name, path) = parts(&entry.path()?)?;
        if app.get_or_insert_with(|| name.clone()) != &name {
            return Err(broken("it has more than one app"));
        }
        match entry.header().entry_type() {
            EntryType::Directory => act(&path, None)?,
            EntryType::Regular if !path.as_os_str().is_empty() => {
                bytes = bytes.saturating_add(entry.size());
                if bytes > most.bytes {
                    return Err(broken("its files are too large"));
                }
                files += 1;
                act(&path, Some(&mut entry))?;
            }
            _ => return Err(broken("it has something that is no file and no folder")),
        }
    }
    if files == 0 {
        return Err(broken("it has no app"));
    }
    // The checksum stands at the very end.
    let mut rest = archive.into_inner().take(most.bytes);
    io::copy(&mut rest, &mut io::sink()).map(|_| ())
}

/// The name of the app and the path inside of it.
fn parts(path: &Path) -> io::Result<(OsString, PathBuf)> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            _ => return Err(broken("a path leads outside")),
        }
    }
    let app = parts.first().filter(|name| {
        let name = Path::new(name);
        name.extension().is_some_and(|end| end == "app")
    });
    let app = app.ok_or_else(|| broken("something is beside the app"))?;
    Ok(((*app).to_owned(), parts[1..].iter().collect()))
}

#[cfg(test)]
mod tests;
