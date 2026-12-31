//! One Notedown at a time. A second start tells the first one, which shows its small window, and ends.
//!
//! The words are those of 0.3.1, in both directions, because an old app can run beside a new one while an
//! update is installed: a start connects to the socket of the running app, writes its working folder, two
//! zero bytes and its arguments with a zero byte between them. The first app listens there and does not
//! care about the words.
//!
//! The socket alone is not enough. macOS deletes old files in its folder, and two starts at the same time
//! could each take the place of the other. So a new app also holds a lock on a file of its own, and macOS
//! takes the lock away when the app ends, however it ends.

use std::ffi::OsString;
use std::fs::{File, TryLockError};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a start waits for an app that quits, or for another start that does not listen yet. An OCR that
/// is in the middle of a page needs that long to stop.
pub const WAITS: Duration = Duration::from_secs(15);
/// Between two looks in that time.
const AGAIN: Duration = Duration::from_millis(50);
/// How long the words of a second start may take.
const READS: Duration = Duration::from_secs(2);
/// The most bytes of them.
const WORDS: u64 = 64 * 1024;

/// Where the starts find each other.
#[derive(Clone, Debug)]
pub struct Place {
    pub socket: PathBuf,
    /// Only the new app knows this file.
    pub lock: PathBuf,
}

/// What a start found.
#[must_use]
pub enum First {
    /// No other app runs.
    Alone(Own),
    /// The one that runs was told. This start ends.
    Handed,
    /// Another one runs and cannot be told. This start ends too: two apps would take each other's
    /// server away.
    Runs,
}

/// Whether an app has the place now. It hears nothing of this. A start at the same moment tries the lock
/// again a little later.
pub fn is_taken(place: &Place) -> bool {
    match File::open(&place.lock).map(|file| file.try_lock()) {
        Ok(Ok(())) => false,
        Ok(Err(TryLockError::WouldBlock)) => true,
        // Without a file to lock the socket has to do.
        Ok(Err(TryLockError::Error(_))) | Err(_) => id_of(&place.socket).is_some(),
    }
}

/// The place of the only app.
pub struct Own {
    socket: Option<(PathBuf, UnixListener)>,
    lock: Option<File>,
}

/// Keeps the place as long as the app runs, and takes the socket away at the end.
#[must_use]
pub struct Guard {
    /// The socket, with what tells it from one that another app made there since.
    socket: Option<(PathBuf, (u64, u64))>,
    _lock: Option<File>,
}

/// Looks for a running app and hands over to it. Call it before anything else starts: the core stops
/// what an earlier run left behind, and that looks the same as the children of a running app. It waits at
/// most `waits` for a start that is under way.
pub fn start_as_one(place: &Place, waits: Duration) -> First {
    let until = Instant::now() + waits;
    loop {
        let found = match hand_over(&place.socket) {
            Ok(()) => return First::Handed,
            Err(why) => why.kind(),
        };
        let lock = match lock(&place.lock) {
            Ok(lock) => Some(lock),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= until {
                    return First::Runs;
                }
                std::thread::sleep(AGAIN);
                continue;
            }
            // Without a file to lock the socket has to do.
            Err(TryLockError::Error(_)) => None,
        };
        // Whoever had the lock until now may listen, and an old app may have come.
        if hand_over(&place.socket).is_ok() {
            return First::Handed;
        }
        let is_free = matches!(found, ErrorKind::NotFound | ErrorKind::ConnectionRefused);
        let socket = is_free.then(|| listen_at(&place.socket)).flatten();
        return First::Alone(Own { socket, lock });
    }
}

fn hand_over(socket: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(READS))?;
    let folder = std::env::current_dir().unwrap_or_default();
    let arguments: Vec<OsString> = std::env::args_os().collect();
    let arguments: Vec<&[u8]> = arguments.iter().map(|one| one.as_bytes()).collect();
    let words = [folder.as_os_str().as_bytes(), &arguments.join(&0)].join(&b"\0\0"[..]);
    // It listens, so it runs: it opens its window for the connection alone.
    let _ = stream.write_all(&words);
    Ok(())
}

fn lock(file: &Path) -> Result<File, TryLockError> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(TryLockError::Error)?;
    }
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file)
        .map_err(TryLockError::Error)?;
    file.try_lock()?;
    Ok(file)
}

/// The file of a socket stays when its app is killed, and nobody can listen there until it is gone.
fn listen_at(socket: &Path) -> Option<(PathBuf, UnixListener)> {
    let _ = std::fs::remove_file(socket);
    match UnixListener::bind(socket) {
        Ok(listener) => Some((socket.to_owned(), listener)),
        Err(why) => {
            eprintln!("notedown: a second start will not find this one: {why}");
            None
        }
    }
}

impl Own {
    /// Calls `asked` for each start that finds this app, on a thread of its own.
    pub fn listen(self, asked: impl Fn() + Send + 'static) -> Guard {
        let socket = self.socket.and_then(|(path, listener)| {
            let id = id_of(&path)?;
            let listens = std::thread::Builder::new()
                .name("starts".to_owned())
                .spawn(move || {
                    for stream in listener.incoming() {
                        match stream {
                            Ok(stream) => {
                                read(stream);
                                asked();
                            }
                            // Out of file handles, for example: no reason to run hot.
                            Err(_) => std::thread::sleep(AGAIN),
                        }
                    }
                });
            listens.is_ok().then_some((path, id))
        });
        Guard {
            socket,
            _lock: self.lock,
        }
    }
}

/// Takes the words, so that the other side can write them. Nobody needs them.
fn read(stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(READS));
    let _ = stream.take(WORDS).read_to_end(&mut Vec::new());
}

fn id_of(file: &Path) -> Option<(u64, u64)> {
    let about = std::fs::symlink_metadata(file).ok()?;
    Some((about.dev(), about.ino()))
}

impl Guard {
    /// The app quits now, which takes a while. From now on a start does not hand over to it, but waits for
    /// the lock.
    pub fn quits(&mut self) {
        if let Some((path, id)) = self.socket.take()
            && id_of(&path) == Some(id)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.quits();
    }
}
