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

use std::ffi::OsString;
use std::fs::{self, File, Metadata, Permissions, TryLockError};
use std::io::{self, ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use semver::Version;
use tempfile::TempDir;

use super::archive::{self, MOST_BYTES, MOST_ENTRIES, Most};
use super::codesign::{CODESIGN, Codesign};
use super::download::{self, Rules};
use super::latest::{Download, KEY};
use super::place::{AppPlace, NotWritable, c_path};
use super::verify;

/// The folder of an update is called this and [`LETTERS`] random letters and digits.
const FOLDER: &str = ".notedown-update-";
const LETTERS: usize = 12;
// What is in it.
const ARCHIVE: &str = "archive";
const NEW: &str = "new.app";
const OLD: &str = "old.app";
/// The path of the app, for a later start.
const PLACE: &str = "place";
/// An old app that could not go back to its place gets this name beside it.
const KEPT: &str = "Notedown (old).app";

/// What stays free on the disk.
const SPARE: u64 = 50_000_000;
/// Between two looks at the new app.
const LOOKS: Duration = Duration::from_millis(20);

const NO_SPACE: &str = "there is not enough space on the disk";
const NO_CHANGE: &str = "macOS did not let Notedown change its files";
const NO_RIGHT: &str = "macOS did not let Notedown write the files of the update";
const NOT_NEWER: &str = "the update is not newer than this Notedown";
const NEWER_THERE: &str = "a newer Notedown is there already, open that one";
const OTHER_THERE: &str = "another app is in the place of Notedown";
const OTHER_APP: &str = "the download has another app in it";
const OTHER_VERSION: &str = "the download has another version in it";
const NOTHING: &str = "there is no update to install";
const NOT_UP: &str = "it did not come up in time";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallError {
    /// The app cannot be replaced where it is. The user can do it by hand.
    NotWritable(NotWritable),
    /// The app quits.
    Stopped,
    /// The words end a sentence.
    Failed(String),
}

/// Whether macOS says no, and nothing is broken.
fn is_refused(why: &io::Error) -> bool {
    let no = [ErrorKind::PermissionDenied, ErrorKind::ReadOnlyFilesystem];
    no.contains(&why.kind())
}

/// The words for an error with a file of the update. What macOS said is for the log.
pub(super) fn disk(why: &io::Error) -> InstallError {
    eprintln!("notedown: the update met an error: {why}");
    let words = match why.kind() {
        _ if is_refused(why) => NO_RIGHT,
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => NO_SPACE,
        _ => NO_CHANGE,
    };
    InstallError::Failed(words.to_owned())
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
    /// How long one look of macOS at a signature may take.
    look: Duration,
    /// How long the new app has until it is up.
    start: Duration,
    /// The free bytes on the volume of a folder.
    free: fn(&Path) -> io::Result<u64>,
}

impl Limits {
    const USUAL: Self = Self {
        download: 300_000_000,
        quiet: Duration::from_secs(30),
        look: Duration::from_secs(30),
        start: Duration::from_secs(30),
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
    /// What macOS has for signatures. A test takes another one.
    codesign: PathBuf,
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

impl Kept {
    /// Whether the folder and the file are still the ones that were made. macOS removes what is old in the
    /// folder for temporary files, and the file can still be read then.
    fn is_there(&self) -> bool {
        self.folder.is_there() && is_same(&self.folder.path(ARCHIVE), &self.file)
    }
}

/// A folder of ours. It is deleted with this.
struct Folder {
    dir: TempDir,
    /// As long as this is locked, no other Notedown takes the folder for a leftover.
    lock: File,
}

impl Folder {
    fn new(within: &Path) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix(FOLDER)
            .rand_bytes(LETTERS)
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(within)?;
        let lock = File::open(dir.path())?;
        // Some network volumes cannot lock. Then only another user's Notedown could take it away.
        if let Err(TryLockError::WouldBlock) = lock.try_lock() {
            return Err(io::Error::other("somebody took the new folder"));
        }
        Ok(Self { dir, lock })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn is_there(&self) -> bool {
        is_same(self.dir.path(), &self.lock)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if !self.is_there() {
            // Somebody else has the name now.
            self.dir.disable_cleanup(true);
        }
    }
}

/// Whether `path` still leads to what was opened as `file`.
fn is_same(path: &Path, file: &File) -> bool {
    let id = |one: io::Result<Metadata>| one.map(|one| (one.dev(), one.ino())).ok();
    let there = id(fs::symlink_metadata(path));
    there.is_some() && there == id(file.metadata())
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
            codesign: CODESIGN.into(),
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

    fn codesign(&self) -> Codesign<'_> {
        Codesign {
            program: &self.codesign,
            limit: self.limits.look,
            stops: &self.stops,
        }
    }

    fn work(&self) -> MutexGuard<'_, Work> {
        self.work.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The words for an app that did not move.
    fn not_moved(&self, why: &io::Error) -> InstallError {
        if !is_refused(why) {
            return disk(why);
        }
        eprintln!("notedown: macOS did not let the app move: {why}");
        let place = AppPlace::of(&self.program);
        InstallError::NotWritable(place.err().unwrap_or(NotWritable::Refused))
    }

    /// The words for a look at an app that ended early or said no.
    fn not_good(&self, why: String) -> InstallError {
        self.goes_on().err().unwrap_or(InstallError::Failed(why))
    }

    /// Loads the update to `version` and checks it, until only the swap is left. A file that an earlier try
    /// loaded is taken again when nothing happened to it. It blocks for as long as the download needs.
    pub fn prepare(
        &self,
        version: &str,
        download: &Download,
        progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<(), InstallError> {
        let mut work = self.work();
        // From here on the app of an earlier try is not ready any more.
        work.ready = None;
        self.goes_on()?;
        let place = AppPlace::of(&self.program).map_err(InstallError::NotWritable)?;
        let failed = |why: &str| InstallError::Failed(why.to_owned());
        let version = Version::parse(version).map_err(|_| failed(NOT_NEWER))?;
        let running = Version::parse(&self.trust.running).map_err(|_| failed(NOT_NEWER))?;
        if version <= running {
            return Err(failed(NOT_NEWER));
        }
        self.may_go(&place, &version)?;
        let team = verify::team(&place.app, &self.codesign()).map_err(|why| self.not_good(why))?;

        // Nothing is read out of a file before its signature was checked, also when it waited for a while. One
        // that is not ours goes away with `kept`.
        let mut kept = match self.again(work.kept.take(), download) {
            Some(kept) => kept,
            None => {
                let mut kept = self.load(&place, download, progress)?;
                self.begins(Step::Verify)?;
                verify::is_signed(&mut kept.file, &kept.signature, &self.trust.key)
                    .map_err(InstallError::Failed)?;
                kept
            }
        };
        // After an error of the disk the folder goes too: the next try gets another one.
        self.unpack(&mut kept)?;
        let new = kept.folder.path(NEW);
        let checked = self
            .begins(Step::Check)
            .and_then(|()| self.check(&new, &version, team.as_deref()));
        if checked.is_err() {
            remove(&new);
        }
        work.kept = Some(kept);
        checked?;
        work.ready = Some(Ready {
            place,
            version,
            team,
        });
        Ok(())
    }

    /// The file of an earlier try, when it is the wanted one and still as it was.
    fn again(&self, kept: Option<Kept>, download: &Download) -> Option<Kept> {
        let mut kept = kept.filter(|one| one.signature == download.signature && one.is_there())?;
        let signed = verify::is_signed(&mut kept.file, &kept.signature, &self.trust.key);
        signed.is_ok().then_some(kept)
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

    /// Makes the app of `kept`.
    fn unpack(&self, kept: &mut Kept) -> Result<(), InstallError> {
        let new = kept.folder.path(NEW);
        // Of an earlier try.
        remove(&new);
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
        let unpacked = archive::unpack(&mut kept.file, &new, most, &goes_on);
        self.goes_on()?;
        unpacked.map_err(|why| {
            let words = disk(&why);
            match archive::is_broken(&why) {
                true => InstallError::Failed(archive::BROKEN.to_owned()),
                false => words,
            }
        })
    }

    /// Whether `app` is the promised one, whole, and runs on this Mac.
    fn check(&self, app: &Path, version: &Version, team: Option<&str>) -> Result<(), InstallError> {
        let look = || {
            let about = verify::about(app)?;
            if about.id != self.trust.id {
                return Err(OTHER_APP.to_owned());
            }
            if about.version != *version {
                return Err(OTHER_VERSION.to_owned());
            }
            verify::runs_here(app, &about)?;
            verify::seal(app, team, &self.codesign())
        };
        look().map_err(|why| self.not_good(why))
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
        // For a later start, when this one is cut off without an app in the place.
        note(&folder.path(PLACE), app).map_err(|why| disk(&why))?;
        match self.at(Step::Swap).and_then(|()| exchange(&new, app)) {
            Ok(()) => return Ok(new),
            Err(why) if !cannot_swap(&why) => return Err(self.not_moved(&why)),
            Err(_) => {}
        }
        // Between these two there is no app for a moment.
        let moved = self.at(Step::MoveOld).and_then(|()| fs::rename(app, &old));
        moved.map_err(|why| self.not_moved(&why))?;
        match self.at(Step::MoveNew).and_then(|()| fs::rename(&new, app)) {
            Ok(()) => Ok(old),
            Err(why) => self.back(app, &old, folder).and(Err(self.not_moved(&why))),
        }
    }

    /// Brings the old app back to its place. The error says where it is when that does not work.
    fn back(&self, app: &Path, old: &Path, folder: &Folder) -> Result<(), InstallError> {
        let mut old = old.to_owned();
        if app.exists() {
            let swapped = self.at(Step::SwapBack).and_then(|()| exchange(&old, app));
            if swapped.is_ok() {
                return Ok(());
            }
            // From here on there is no app in the place, so the next start has to find the old one.
            let kept = folder.path(OLD);
            if old != kept && fs::rename(&old, &kept).is_ok() {
                old = kept;
            }
            // When this fails, the next one does too.
            let _ = fs::rename(app, folder.path("broken.app"));
        }
        let Err(why) = self.at(Step::MoveBack).and_then(|()| fs::rename(&old, app)) else {
            return Ok(());
        };
        eprintln!("notedown: the old app did not go back: {why}");
        let beside = app.parent().unwrap_or(&self.temp);
        for near in [beside, &self.temp] {
            let kept = near.join(KEPT);
            if !kept.exists() && fs::rename(&old, &kept).is_ok() {
                let near = near.file_name().unwrap_or_default().to_string_lossy();
                return Err(InstallError::Failed(format!(
                    "{NO_CHANGE}. The old one is now called {KEPT}, in the folder {near}"
                )));
            }
        }
        // The next start brings it back out of the folder, see `clean`.
        Err(InstallError::Failed(format!(
            "{NO_CHANGE}. Notedown is not in its place any more, download it again and put it there"
        )))
    }

    /// Starts the new app, after [`install`](Self::install) and after all of the old one has stopped, and
    /// waits until `is_up` says that it runs. The error ends a sentence. An app that is not up in time is left
    /// alone: it can still come.
    pub fn start_again(&self, is_up: &dyn Fn() -> bool) -> Result<(), String> {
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
        let begins = Instant::now();
        while !is_up() {
            match started.try_wait() {
                // It ends without an error when it found another one that runs.
                Ok(Some(end)) if end.success() => break,
                Ok(Some(end)) => return Err(format!("it ended at once ({end})")),
                _ if begins.elapsed() >= self.limits.start => return Err(NOT_UP.to_owned()),
                _ => std::thread::sleep(LOOKS),
            }
        }
        Ok(())
    }

    /// Removes what an update left behind that was cut off, for example by a power cut. An old app that was cut
    /// off from its place goes back there. Call it at the start, when no other Notedown of this user runs.
    pub fn clean(&self) {
        // An update of this one makes no folder meanwhile.
        let _work = self.work();
        let place = AppPlace::of(&self.program).ok();
        let beside = place.as_ref().and_then(|place| place.app.parent());
        for folder in [Some(self.temp.as_path()), beside].into_iter().flatten() {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            for entry in entries.filter(|one| one.file_name().to_str().is_some_and(is_ours)) {
                if is_leftover(&entry.path()) && self.is_over(&entry.path()) {
                    remove(&entry.path());
                }
            }
        }
    }

    /// Whether nothing in the folder of an update is needed any more. The old app in it can be the only one, and
    /// that one is never deleted: it goes back, or it stays.
    fn is_over(&self, folder: &Path) -> bool {
        let old = folder.join(OLD);
        if matches!(fs::symlink_metadata(&old), Err(why) if why.kind() == ErrorKind::NotFound) {
            return true;
        }
        let Ok(place) = fs::read(folder.join(PLACE)) else {
            return false;
        };
        let place = PathBuf::from(OsString::from_vec(place));
        let is_ours = |app: &Path| verify::about(app).is_ok_and(|one| one.id == self.trust.id);
        match fs::symlink_metadata(&place) {
            Ok(_) => is_ours(&place),
            Err(why) if why.kind() == ErrorKind::NotFound && is_ours(&old) => {
                let back = fs::rename(&old, &place);
                back.inspect_err(|why| eprintln!("notedown: the old app stays away: {why}"))
                    .is_ok()
            }
            Err(_) => false,
        }
    }

    /// The app quits. Ends a download and a look of macOS at a signature, waits for a swap that runs, and
    /// deletes what waited for one.
    pub fn stop(&self) {
        self.stops.store(true, Ordering::SeqCst);
        let mut work = self.work();
        (work.ready, work.kept) = (None, None);
    }
}

/// Lets the folder of an update stay on the disk.
fn leave(kept: Option<Kept>) {
    if let Some(mut kept) = kept {
        kept.folder.dir.disable_cleanup(true);
    }
}

/// Writes down which app is replaced.
fn note(to: &Path, app: &Path) -> io::Result<()> {
    let mut file = File::create(to)?;
    file.write_all(app.as_os_str().as_bytes())?;
    file.sync_all()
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
    let is_own = |one: Metadata| one.is_dir() && one.uid() == user;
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
