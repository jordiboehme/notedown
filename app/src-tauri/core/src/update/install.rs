//! The app installs its own update.
//!
//! [`Installer::prepare`] loads the file, checks its signature, unpacks it into a folder of its own on the
//! volume of the app and checks the new app. Until then nothing of the running app changed.
//! [`Installer::install`] lets the two apps change places in one step, looks at the new one again and only
//! then deletes the old one. When something fails, the old one is in its place, whole.
//!
//! The running program does not care that its app moved: macOS keeps the files open that it runs from, also
//! after they were deleted. But everything that it starts or reads by a path from now on is the new one, so
//! the app starts again right after.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use semver::Version;
use tempfile::TempDir;

use super::archive::{self, MOST_BYTES, MOST_ENTRIES, Most};
use super::download::{self, Rules};
use super::latest::{Download, KEY};
use super::place::{AppPlace, NotWritable, c_path};
use super::verify::{self, About};

/// The folder of an update is called this and [`LETTERS`] random letters and digits.
const FOLDER: &str = ".notedown-update-";
const LETTERS: usize = 12;
// What is in it.
const ARCHIVE: &str = "archive";
const NEW: &str = "new.app";
const OLD: &str = "old.app";
/// An old app that could not go back to its place gets this name beside it.
const KEPT: &str = "Notedown (old).app";

/// What stays free on the disk.
const SPARE: u64 = 50_000_000;
/// A program that macOS does not let run ends within this time.
const STARTS: Duration = Duration::from_secs(1);

const NO_SPACE: &str = "there is not enough space on the disk";
const NO_CHANGE: &str = "macOS did not let Notedown change its files";
const NOT_NEWER: &str = "the update is not newer than this Notedown";
const NEWER_THERE: &str = "a newer Notedown is there already, open that one";
const OTHER_THERE: &str = "another app is in the place of Notedown";
const OTHER_APP: &str = "the download has another app in it";
const OTHER_VERSION: &str = "the download has another version in it";
const NOTHING: &str = "there is no update to install";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// The app cannot be replaced where it is. The user can do it by hand.
    NotWritable(NotWritable),
    /// The app quits.
    Stopped,
    /// The words end a sentence.
    Failed(String),
}

/// The words for an error of the disk. What macOS said is for the log.
pub(super) fn disk(why: &io::Error) -> InstallError {
    eprintln!("notedown: the update met an error: {why}");
    match why.kind() {
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            InstallError::NotWritable(NotWritable::NoRight)
        }
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
            InstallError::Failed(NO_SPACE.to_owned())
        }
        _ => InstallError::Failed(NO_CHANGE.to_owned()),
    }
}

/// What an update has to be.
pub struct Trust {
    /// Who signs it, as [`KEY`].
    pub key: String,
    /// The bundle id of the app.
    pub id: String,
    /// The version that runs. An update is newer.
    pub running: String,
    pub https_only: bool,
}

impl Trust {
    /// For the released app. Nothing outside of the program changes it.
    pub fn release(running: &str) -> Self {
        Self {
            key: KEY.to_owned(),
            id: crate::identifier().to_owned(),
            running: running.to_owned(),
            https_only: true,
        }
    }
}

#[derive(Clone, Copy)]
struct Limits {
    /// The most bytes of the download.
    download: u64,
    /// How long the server may say nothing.
    quiet: Duration,
    /// The free bytes on the volume of a folder.
    free: fn(&Path) -> io::Result<u64>,
}

impl Limits {
    const USUAL: Self = Self {
        download: 300_000_000,
        quiet: Duration::from_secs(30),
        free,
    };
}

/// What comes next. A test looks at the app at each of them, and lets each one fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Folder,
    Download,
    Piece,
    Verify,
    Look,
    Unpack,
    Entry,
    Check,
    Swap,
    MoveOld,
    MoveNew,
    InPlace,
    SwapBack,
    MoveBack,
    Delete,
}

#[cfg(test)]
type Hook = Box<dyn Fn(Step) -> io::Result<()> + Send + Sync>;

pub struct Installer {
    /// The program that runs.
    program: PathBuf,
    /// The folder for temporary files.
    temp: PathBuf,
    trust: Trust,
    limits: Limits,
    /// The app quits. Nothing new begins, and what runs ends soon.
    stops: AtomicBool,
    /// One at a time. Whoever quits waits for it, so the app never ends between two moves.
    work: Mutex<Work>,
    #[cfg(test)]
    hook: Hook,
}

#[derive(Default)]
struct Work {
    /// The file that was loaded, for this try and the next one.
    kept: Option<Kept>,
    ready: Option<Ready>,
    /// The app that was replaced.
    installed: Option<PathBuf>,
}

struct Kept {
    /// Tells it from the file of another release.
    signature: String,
    file: File,
    folder: Folder,
}

/// A folder of ours. It is deleted with this.
struct Folder {
    dir: TempDir,
    /// As long as this is locked, no other Notedown takes the folder for a leftover.
    _lock: File,
}

impl Folder {
    fn new(within: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix(FOLDER)
            .rand_bytes(LETTERS)
            .tempdir_in(within)?;
        let lock = File::open(dir.path())?;
        // Some network volumes cannot lock. Then only another user's Notedown could take it away.
        if let Err(TryLockError::WouldBlock) = lock.try_lock() {
            return Err(io::Error::other("somebody took the new folder"));
        }
        Ok(Self { dir, _lock: lock })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

/// An app that was checked and waits for its place.
struct Ready {
    place: AppPlace,
    version: Version,
    team: Option<String>,
}

impl Installer {
    /// `program` is the one that runs, and `temp` the folder for temporary files. Does nothing yet.
    pub fn new(program: PathBuf, temp: PathBuf, trust: Trust) -> Self {
        Self {
            program,
            temp,
            trust,
            limits: Limits::USUAL,
            stops: AtomicBool::new(false),
            work: Mutex::default(),
            #[cfg(test)]
            hook: Box::new(|_| Ok(())),
        }
    }

    #[cfg(test)]
    fn at(&self, step: Step) -> io::Result<()> {
        (self.hook)(step)
    }

    #[cfg(not(test))]
    #[allow(clippy::unused_self, reason = "the one of the tests needs it")]
    fn at(&self, _: Step) -> io::Result<()> {
        Ok(())
    }

    fn begins(&self, step: Step) -> Result<(), InstallError> {
        self.goes_on()?;
        self.at(step).map_err(|why| disk(&why))
    }

    fn goes_on(&self) -> Result<(), InstallError> {
        match self.stops.load(Ordering::SeqCst) {
            true => Err(InstallError::Stopped),
            false => Ok(()),
        }
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Loads the update to `version` and checks it, until only the swap is left. A file that an earlier try
    /// loaded is taken again. It blocks for as long as the download needs.
    pub fn prepare(
        &self,
        version: &str,
        download: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<(), InstallError> {
        let mut work = self.work();
        self.goes_on()?;
        let place = AppPlace::of(&self.program).map_err(InstallError::NotWritable)?;
        let failed = |why: &str| InstallError::Failed(why.to_owned());
        let version = Version::parse(version).map_err(|_| failed(NOT_NEWER))?;
        let running = Version::parse(&self.trust.running).map_err(|_| failed(NOT_NEWER))?;
        if version <= running {
            return Err(failed(NOT_NEWER));
        }
        self.may_go(&place, &version)?;
        let team = verify::team(&place.app).map_err(InstallError::Failed)?;

        // From here on the app of an earlier try is not ready any more.
        work.ready = None;
        let kept = work.kept.take();
        let mut kept = match kept.filter(|kept| kept.signature == download.signature) {
            Some(kept) => kept,
            None => self.load(&place, download, progress)?,
        };
        // Before anything is read out of the file, also when it waited for a while. One that is not ours goes
        // away with `kept`.
        self.begins(Step::Verify)?;
        verify::is_signed(&mut kept.file, &kept.signature, &self.trust.key)
            .map_err(InstallError::Failed)?;
        let new = kept.folder.path(NEW);
        let unpacked = self.unpack(&mut kept, &new, &version, team.as_deref());
        if unpacked.is_err() {
            remove(&new);
        }
        work.kept = Some(kept);
        unpacked?;
        work.ready = Some(Ready {
            place,
            version,
            team,
        });
        Ok(())
    }

    /// Whether the app in `place` is the one to replace: ours, and older than `version`. Somebody can have put
    /// another one there since this one started.
    fn may_go(&self, place: &AppPlace, version: &Version) -> Result<(), InstallError> {
        let there = verify::about(&place.app).ok();
        let ours = there.filter(|there| there.id == self.trust.id);
        match ours {
            None => Err(InstallError::Failed(OTHER_THERE.to_owned())),
            Some(there) if there.version >= *version => {
                Err(InstallError::Failed(NEWER_THERE.to_owned()))
            }
            Some(_) => Ok(()),
        }
    }

    fn load(
        &self,
        place: &AppPlace,
        download: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<Kept, InstallError> {
        self.begins(Step::Folder)?;
        let folder = self.folder(place).map_err(|why| disk(&why))?;
        let mut file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(folder.path(ARCHIVE))
            .map_err(|why| disk(&why))?;
        self.begins(Step::Download)?;
        let rules = Rules {
            most: self.limits.download,
            quiet: self.limits.quiet,
            https_only: self.trust.https_only,
            stops: &self.stops,
            fits: &|bytes| self.fits(&folder, bytes),
            goes_on: &|| self.at(Step::Piece),
        };
        download::load(&download.url, &mut file, &rules, progress)?;
        Ok(Kept {
            signature: download.signature.clone(),
            file,
            folder,
        })
    }

    /// A new folder on the volume of the app, because only there the two can change places: with the other
    /// temporary files, or else beside the app.
    fn folder(&self, place: &AppPlace) -> io::Result<Folder> {
        let volume = fs::metadata(&place.app)?.dev();
        let is_near = |folder: &&Path| fs::metadata(folder).is_ok_and(|one| one.dev() == volume);
        let temp = Some(self.temp.as_path()).filter(is_near);
        if let Some(Ok(folder)) = temp.map(Folder::new) {
            return Ok(folder);
        }
        let beside = place.app.parent().filter(is_near);
        Folder::new(beside.ok_or_else(|| io::Error::other("the app is a volume"))?)
    }

    fn fits(&self, folder: &Folder, bytes: u64) -> Result<(), InstallError> {
        let free = (self.limits.free)(folder.dir.path()).map_err(|why| disk(&why))?;
        match free < bytes.saturating_add(SPARE) {
            true => Err(InstallError::Failed(NO_SPACE.to_owned())),
            false => Ok(()),
        }
    }

    /// Makes the app of `kept` at `new` and checks it.
    fn unpack(
        &self,
        kept: &mut Kept,
        new: &Path,
        version: &Version,
        team: Option<&str>,
    ) -> Result<(), InstallError> {
        // Of a try that was cut off.
        remove(new);
        let most = Most {
            bytes: MOST_BYTES,
            entries: MOST_ENTRIES,
        };
        self.begins(Step::Look)?;
        let bytes = archive::look(&mut kept.file, most).map_err(InstallError::Failed)?;
        self.fits(&kept.folder, bytes)?;
        self.begins(Step::Unpack)?;
        let goes_on = || match self.stops.load(Ordering::SeqCst) {
            true => Err(io::Error::other("the app quits")),
            false => self.at(Step::Entry),
        };
        let unpacked = archive::unpack(&mut kept.file, new, most, &goes_on);
        self.goes_on()?;
        unpacked.map_err(|why| disk(&why))?;
        self.begins(Step::Check)?;
        self.check(new, version, team).map(|_| ())
    }

    /// Whether `app` is the promised one, whole, and runs on this Mac.
    fn check(
        &self,
        app: &Path,
        version: &Version,
        team: Option<&str>,
    ) -> Result<About, InstallError> {
        let look = || {
            let about = verify::about(app)?;
            if about.id != self.trust.id {
                return Err(OTHER_APP.to_owned());
            }
            if about.version != *version {
                return Err(OTHER_VERSION.to_owned());
            }
            verify::runs_here(app, &about)?;
            verify::seal(app, team)?;
            Ok(about)
        };
        look().map_err(InstallError::Failed)
    }

    /// Puts the app that [`prepare`](Self::prepare) made in the place of the old one, and deletes the old one.
    /// After this [`start_again`](Self::start_again) is all that is left to do.
    pub fn install(&self) -> Result<(), InstallError> {
        let mut work = self.work();
        self.goes_on()?;
        let nothing = || InstallError::Failed(NOTHING.to_owned());
        let ready = work.ready.take().ok_or_else(nothing)?;
        let folder = &work.kept.as_ref().ok_or_else(nothing)?.folder;
        let app = &ready.place.app;
        if let Err(why) = self.may_go(&ready.place, &ready.version) {
            remove(&folder.path(NEW));
            return Err(why);
        }
        let done = self.swap(app, folder).and_then(|old| {
            // From here on the new one is in place, so nothing may just return.
            let is_well = self.at(Step::InPlace).map_err(|why| disk(&why));
            let is_well =
                is_well.and_then(|()| self.check(app, &ready.version, ready.team.as_deref()));
            is_well.or_else(|why| self.back(app, &old, folder).and(Err(why)))
        });
        if let Err(why) = done {
            // Only with an app in place: else the old one can be in the folder.
            match self.may_go(&ready.place, &ready.version) {
                Ok(()) => remove(&folder.path(NEW)),
                Err(_) => leave(work.kept.take()),
            }
            return Err(why);
        }
        work.installed = Some(ready.place.app);
        // The old app goes with its folder. When that does not work, the next start tries it again.
        match self.at(Step::Delete) {
            Ok(()) => work.kept = None,
            Err(_) => leave(work.kept.take()),
        }
        Ok(())
    }

    /// The new app takes the place of `app`. Gives where the old one is now.
    fn swap(&self, app: &Path, folder: &Folder) -> Result<PathBuf, InstallError> {
        let (new, old) = (folder.path(NEW), folder.path(OLD));
        match self.at(Step::Swap).and_then(|()| exchange(&new, app)) {
            Ok(()) => return Ok(new),
            Err(why) if !cannot_swap(&why) => return Err(disk(&why)),
            Err(_) => {}
        }
        // Between these two there is no app for a moment.
        let moved = self.at(Step::MoveOld).and_then(|()| fs::rename(app, &old));
        moved.map_err(|why| disk(&why))?;
        match self.at(Step::MoveNew).and_then(|()| fs::rename(&new, app)) {
            Ok(()) => Ok(old),
            Err(why) => self.back(app, &old, folder).and(Err(disk(&why))),
        }
    }

    /// Brings the old app back to its place. The error says where it is when that does not work.
    fn back(&self, app: &Path, old: &Path, folder: &Folder) -> Result<(), InstallError> {
        if app.exists() {
            let swapped = self.at(Step::SwapBack).and_then(|()| exchange(old, app));
            if swapped.is_ok() {
                return Ok(());
            }
            // When this fails, the next one does too.
            let _ = fs::rename(app, folder.path("broken.app"));
        }
        let Err(why) = self.at(Step::MoveBack).and_then(|()| fs::rename(old, app)) else {
            return Ok(());
        };
        eprintln!("notedown: the old app did not go back: {why}");
        let beside = app.parent().unwrap_or(&self.temp);
        for near in [beside, &self.temp] {
            let kept = near.join(KEPT);
            if !kept.exists() && fs::rename(old, &kept).is_ok() {
                let near = near.file_name().unwrap_or_default().to_string_lossy();
                return Err(InstallError::Failed(format!(
                    "{NO_CHANGE}. The old one is now called {KEPT}, in the folder {near}"
                )));
            }
        }
        Err(InstallError::Failed(NO_CHANGE.to_owned()))
    }

    /// Starts the new app, after [`install`](Self::install) and after all of the old one has stopped. The error
    /// ends a sentence.
    pub fn start_again(&self) -> Result<(), String> {
        let app = self.work().installed.clone().ok_or(NOTHING)?;
        let about = verify::about(&app)?;
        let started = Command::new(app.join("Contents/MacOS").join(about.program))
            .current_dir("/")
            // When macOS started this app at the login, it ends the whole group with it.
            .process_group(0)
            .spawn();
        let mut started = started.map_err(|why| {
            eprintln!("notedown: the new app did not start: {why}");
            "macOS did not start it".to_owned()
        })?;
        let until = Instant::now() + STARTS;
        while Instant::now() < until {
            match started.try_wait() {
                // It ends without an error when it found another one that runs.
                Ok(Some(end)) if !end.success() => {
                    return Err(format!("it ended at once ({end})"));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                _ => return Ok(()),
            }
        }
        Ok(())
    }

    /// Removes what an update left behind that was cut off, for example by a power cut. Call it at the start,
    /// when no other Notedown of this user runs.
    pub fn clean(&self) {
        // An update of this one makes no folder meanwhile.
        let _work = self.work();
        let place = AppPlace::of(&self.program).ok();
        let beside = place.as_ref().and_then(|place| place.app.parent());
        for folder in [Some(self.temp.as_path()), beside].into_iter().flatten() {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            for entry in entries.filter(|one| one.file_name().to_str().is_some_and(is_ours)) {
                if is_leftover(&entry.path()) {
                    remove(&entry.path());
                }
            }
        }
    }

    /// The app quits. Ends a download, waits for a swap that runs, and deletes what waited for one.
    pub fn stop(&self) {
        self.stops.store(true, Ordering::SeqCst);
        let mut work = self.work();
        (work.ready, work.kept) = (None, None);
    }
}

/// Lets the folder of an update stay on the disk.
fn leave(kept: Option<Kept>) {
    if let Some(kept) = kept {
        let _ = kept.folder.dir.keep();
    }
}

/// The name of a folder that [`Folder::new`] made.
fn is_ours(name: &str) -> bool {
    name.strip_prefix(FOLDER).is_some_and(|rest| {
        rest.len() == LETTERS && rest.bytes().all(|one| one.is_ascii_alphanumeric())
    })
}

/// Whether it is a folder of this user that no update uses now.
fn is_leftover(folder: &Path) -> bool {
    // SAFETY: it has no conditions and cannot fail.
    let user = unsafe { libc::geteuid() };
    let is_own = |one: fs::Metadata| one.is_dir() && one.uid() == user;
    let in_use = || {
        let lock = File::open(folder).map(|file| file.try_lock());
        !matches!(lock, Ok(Ok(())))
    };
    fs::symlink_metadata(folder).is_ok_and(is_own) && !in_use()
}

fn remove(folder: &Path) {
    match fs::remove_dir_all(folder) {
        Err(why) if why.kind() != ErrorKind::NotFound => {
            eprintln!("notedown: a folder of an update stays: {why}");
        }
        _ => {}
    }
}

/// Lets two folders change places in one step.
fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    let (one, other) = (c_path(one)?, c_path(other)?);
    // SAFETY: both paths end with a zero byte.
    match unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Whether the volume cannot do that at all, as those that are not APFS.
fn cannot_swap(why: &io::Error) -> bool {
    let no = [libc::ENOTSUP, libc::EOPNOTSUPP, libc::ENOSYS, libc::EINVAL];
    why.raw_os_error().is_some_and(|code| no.contains(&code))
}

fn free(folder: &Path) -> io::Result<u64> {
    let folder = c_path(folder)?;
    let mut about = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the path ends with a zero byte, and there is room for the answer.
    if unsafe { libc::statvfs(folder.as_ptr(), about.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call filled it.
    let about = unsafe { about.assume_init() };
    Ok(u64::from(about.f_bavail).saturating_mul(about.f_frsize))
}

#[cfg(test)]
mod tests;
