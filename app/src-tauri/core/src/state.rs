//! The live config and how it is changed and saved, and the checks of what the user enters: paths
//! and addresses.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

use crate::config::{self, AppConfig, Mode, NotificationChoices, StartView};
use crate::pause::{self, OcrPause};
use crate::token::token_key;

/// How the config is written to its folder: [`config::save`], or a slow one in tests.
pub type SaveFn = Arc<dyn Fn(&Path, &AppConfig) -> std::io::Result<()> + Send + Sync>;

/// The config after a change, and a Keychain problem that the change could not fix (an old
/// login that could not be removed), as a sentence to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigAnswer {
    pub config: AppConfig,
    pub keychain: Option<String>,
}

/// Why [`ConfigState::try_update`] changed nothing.
pub enum TryUpdateError<E> {
    /// The change refused.
    Refused(E),
    /// The save failed.
    NotSaved(String),
}

/// The live config and the folder it is saved in.
#[derive(Clone)]
pub struct ConfigState {
    pub dir: PathBuf,
    /// Held only to read or swap the config, never during a save.
    pub config: Arc<Mutex<AppConfig>>,
    /// The file was broken and set aside at start; cleared by the next save.
    reset: Arc<AtomicBool>,
    /// One change at a time, across its save, so two changes never lose one another.
    saving: Arc<Mutex<()>>,
    save: SaveFn,
    /// Told after each saved change (see [`ConfigState::on_change`]).
    changed: Arc<Mutex<Vec<ChangeListener>>>,
}

type ChangeListener = Arc<dyn Fn() + Send + Sync>;

/// Reads the live config from another thread (the poller), without a handle to the app.
#[derive(Clone)]
pub struct ConfigReader {
    config: Arc<Mutex<AppConfig>>,
    reset: Arc<AtomicBool>,
}

impl ConfigReader {
    pub fn current(&self) -> AppConfig {
        self.config
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn was_reset(&self) -> bool {
        self.reset.load(Ordering::SeqCst)
    }
}

impl ConfigState {
    pub fn load(dir: PathBuf) -> Self {
        Self::load_with(dir, Arc::new(config::save))
    }

    /// [`load`](Self::load) with another way to save.
    pub fn load_with(dir: PathBuf, save: SaveFn) -> Self {
        let loaded = config::load_checked(&dir);
        Self {
            dir,
            config: Arc::new(Mutex::new(loaded.config)),
            reset: Arc::new(AtomicBool::new(loaded.reset)),
            saving: Arc::default(),
            save,
            changed: Arc::default(),
        }
    }

    pub fn reader(&self) -> ConfigReader {
        ConfigReader {
            config: self.config.clone(),
            reset: self.reset.clone(),
        }
    }

    /// `cb` runs after each saved change, on the thread that made it, but not after one of the
    /// updater's own ([`set_last_update_check`](Self::set_last_update_check) and
    /// [`set_last_update_shown`](Self::set_last_update_shown)). No lock of the config is
    /// held then, so it may read and change the config. All handles of this config share the
    /// callbacks, and a callback stays as long as one of them: it must not hold a handle that
    /// is meant to end them, and it must not block. The callbacks of two saves may run at the same
    /// time or in another order than the saves: a callback reads the config as it is, it cannot
    /// tell which save it is for.
    pub fn on_change(&self, cb: impl Fn() + Send + Sync + 'static) {
        self.changed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::new(cb));
    }

    /// Runs the callbacks of [`on_change`](Self::on_change). Call it without a lock.
    fn tell_change(&self) {
        let listeners = self
            .changed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for listener in listeners {
            listener();
        }
    }

    /// The config was reset at start and has not been saved since.
    pub fn was_reset(&self) -> bool {
        self.reset.load(Ordering::SeqCst)
    }

    /// The user read that the config was reset (OK): the note goes away. Without a reset it does
    /// nothing. It blocks: it writes the file, so never call it on the thread that draws.
    pub fn dismiss_reset(&self) -> Result<(), String> {
        // The save clears the mark, and it replaces a broken file that could not be set aside.
        match self.try_update(|_| if self.was_reset() { Ok(()) } else { Err(()) }) {
            Ok(_) | Err(TryUpdateError::Refused(())) => Ok(()),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Keeps `dir` as the folder of the last Save Markdown or Save as PDF.
    pub fn set_last_markdown_save_dir(&self, dir: PathBuf) -> Result<(), String> {
        self.update(|c| c.last_markdown_save_dir = Some(dir))
            .map(|_| ())
    }

    /// Keeps `dir` as the folder of the last Save Image.
    pub fn set_last_image_save_dir(&self, dir: PathBuf) -> Result<(), String> {
        self.update(|c| c.last_image_save_dir = Some(dir))
            .map(|_| ())
    }

    /// Sets the OCR pause (`None`: the OCR runs).
    pub fn set_ocr_pause(&self, p: Option<OcrPause>) -> Result<AppConfig, String> {
        self.update(|c| c.ocr_pause = p)
    }

    /// Ends the OCR pause. True when there was one; else nothing is saved.
    pub fn end_ocr_pause(&self) -> Result<bool, String> {
        match self.try_update(|c| c.ocr_pause.take().map(drop).ok_or(())) {
            Ok(_) => Ok(true),
            Err(TryUpdateError::Refused(())) => Ok(false),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Clears a timed pause whose end came by `now_ms`. True when it cleared one; a pause set
    /// again meanwhile stays.
    pub fn clear_expired_pause(&self, now_ms: u64) -> Result<bool, String> {
        match self.try_update(|c| {
            if !pause::expired(c.ocr_pause.as_ref(), now_ms) {
                return Err(());
            }
            c.ocr_pause = None;
            Ok(())
        }) {
            Ok(_) => Ok(true),
            Err(TryUpdateError::Refused(())) => Ok(false),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// The config as it is now.
    pub fn current(&self) -> AppConfig {
        self.config
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Changes the config and saves it; the change stays in memory only when the save worked.
    /// The save (with its fsync) runs outside the config's lock, so a read never waits for
    /// it; the new config is swapped in under a short lock afterwards.
    fn update(&self, change: impl FnOnce(&mut AppConfig)) -> Result<AppConfig, String> {
        self.try_update(|c| {
            change(c);
            Ok::<(), ()>(())
        })
        .map(|(_, next)| next)
        .map_err(|e| match e {
            TryUpdateError::NotSaved(why) => why,
            TryUpdateError::Refused(()) => unreachable!("the change never refuses"),
        })
    }

    /// [`update`](Self::update) with a change that may refuse, made while no other change
    /// runs. Answers the config it replaced and the new one.
    pub fn try_update<E>(
        &self,
        change: impl FnOnce(&mut AppConfig) -> Result<(), E>,
    ) -> Result<(AppConfig, AppConfig), TryUpdateError<E>> {
        let saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.current();
        let mut next = before.clone();
        change(&mut next).map_err(TryUpdateError::Refused)?;
        (self.save)(&self.dir, &next)
            .map_err(|e| TryUpdateError::NotSaved(format!("the config was not saved: {e}")))?;
        *self.config.lock().unwrap_or_else(PoisonError::into_inner) = next.clone();
        self.reset.store(false, Ordering::SeqCst);
        drop(saving);
        self.tell_change();
        Ok((before, next))
    }

    /// Sets where the server runs. Remote needs an `http://` or `https://` address; a folder
    /// must be a full path (a leading `~` is the home folder). A new server forgets the account
    /// and the e-mail, which belong to the old one: another mode, another address, or in Local
    /// mode another folder (there the folder is the server).
    pub fn set_mode(
        &self,
        mode: Mode,
        data_dir: Option<PathBuf>,
        server_url: Option<String>,
    ) -> Result<AppConfig, String> {
        self.set_mode_replacing(mode, data_dir, server_url)
            .map(|(_, next)| next)
    }

    /// [`set_mode`](Self::set_mode) that also answers the config it replaced, read under the
    /// same lock as the change.
    pub fn set_mode_replacing(
        &self,
        mode: Mode,
        data_dir: Option<PathBuf>,
        server_url: Option<String>,
    ) -> Result<(AppConfig, AppConfig), String> {
        let place = Place::new(mode, data_dir.as_deref(), server_url.as_deref())?;
        let change = |c: &mut AppConfig| {
            let before = c.mode;
            if place.is_new_server(c) {
                c.account = None;
                c.email = None;
            }
            c.mode = place.mode;
            if let Some(dir) = &place.data_dir {
                c.data_dir.clone_from(dir);
            }
            c.server_url.clone_from(&place.server_url);
            // The first change to this Mac turns Start at login on, once (`place::set_place`).
            if before != Mode::Local && c.mode == Mode::Local && !c.setup.autostart_offered {
                c.setup.autostart_offered = true;
            }
        };
        // A kept account without a Markdown folder in the app gets the pipeline's, before the
        // children start again with `--markdown-dir`. Read before the lock.
        let mut there = self.current();
        change(&mut there);
        let seed = there.markdown_seed();
        self.try_update(|c| {
            change(c);
            if let Some(seed) = seed {
                c.plant(seed);
            }
            Ok::<(), std::convert::Infallible>(())
        })
        .map_err(|e| match e {
            TryUpdateError::NotSaved(why) => why,
            TryUpdateError::Refused(never) => match never {},
        })
    }

    pub fn set_start_view(&self, view: StartView) -> Result<AppConfig, String> {
        self.update(|c| c.start_view = view)
    }

    /// Saves the notification choices; answers the config they replaced and the new one.
    pub fn set_notifications(
        &self,
        choices: NotificationChoices,
    ) -> Result<(AppConfig, AppConfig), String> {
        self.try_update(|c| {
            c.notifications = choices;
            Ok::<(), std::convert::Infallible>(())
        })
        .map_err(|e| match e {
            TryUpdateError::NotSaved(why) => why,
            TryUpdateError::Refused(never) => match never {},
        })
    }

    /// Gives the logged-in account the Markdown folder of the pipeline's own config when the
    /// app has none for it yet ([`AppConfig::markdown_seed`]), and saves it. Runs before
    /// the pipeline starts with `--markdown-dir` (at the start of the app and at a login), so
    /// the flag never replaces a folder the user set up for the pipeline. Nothing is saved
    /// when there is nothing to add. It reads the data folder without a lock, so one that
    /// hangs holds nobody else.
    pub fn seed_markdown_dir(&self) -> Result<AppConfig, String> {
        let Some(seed) = self.current().markdown_seed() else {
            return Ok(self.current());
        };
        match self.try_update(|c| c.plant(seed).then_some(()).ok_or(())) {
            Ok((_, next)) => Ok(next),
            Err(TryUpdateError::Refused(())) => Ok(self.current()),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Sets the Markdown folder of the logged-in account. The folder must be a full path (a
    /// leading `~` is the home folder) outside the data folder: the pipeline refuses a folder
    /// inside it. The check is [`inside`]: as written, as the pipeline compares, and also with
    /// the links resolved. So the app is stricter than the pipeline: it also refuses a folder
    /// that reaches into the data folder through a link, which the pipeline would take.
    pub fn set_markdown_dir(&self, dir: PathBuf) -> Result<AppConfig, String> {
        let dir = without_dots(&expand_home(&dir)?);
        // It looks at the folders for links, so before the lock.
        let data = self.current().data_dir;
        let in_data = inside(&dir, &without_dots(&data));
        self.try_update(|c| {
            let slug = c.account_slug().ok_or(NEEDS_ACCOUNT)?.to_owned();
            // Again only when the data folder changed meanwhile.
            let in_data = if c.data_dir == data {
                in_data
            } else {
                inside(&dir, &without_dots(&c.data_dir))
            };
            if in_data {
                return Err(OUTSIDE_DATA);
            }
            c.markdown_dirs.insert(slug, dir);
            Ok(())
        })
        .map(|(_, next)| next)
        .map_err(|e| match e {
            TryUpdateError::Refused(text) => text.to_owned(),
            TryUpdateError::NotSaved(why) => why,
        })
    }

    /// Sets the model idle time of the pipeline, one of [`config::MODEL_IDLE_MINUTES`].
    pub fn set_model_idle(&self, minutes: u32) -> Result<AppConfig, String> {
        self.try_update(|c| {
            if !config::MODEL_IDLE_MINUTES.contains(&minutes) {
                return Err(MODEL_IDLE_CHOICES);
            }
            c.model_idle_minutes = minutes;
            Ok(())
        })
        .map(|(_, next)| next)
        .map_err(|e| match e {
            TryUpdateError::Refused(text) => text.to_owned(),
            TryUpdateError::NotSaved(why) => why,
        })
    }

    /// Saves what the settings window chose for the backup and the import, and that the user
    /// saw the deletes of the first sync. A folder or a file must be a full path (a leading `~`
    /// is the home folder).
    pub fn set_setup_record(&self, mut change: config::SetupChange) -> Result<AppConfig, String> {
        for path in [&mut change.backup_dir, &mut change.snbak] {
            if let Some(Some(p)) = path {
                *p = expand_home(p)?;
            }
        }
        self.update(|c| change.apply(&mut c.setup))
    }

    /// Saves the sync mark of a new import of the logged-in account (`mark.key` must be its
    /// token key). It replaces an older mark, also of the same account, and the check of the
    /// first sync after the old one. Answers whether it was saved.
    pub fn set_sync_mark(&self, mark: config::SyncMark) -> Result<bool, String> {
        self.save_mark(mark, true)
    }

    /// [`set_sync_mark`](Self::set_sync_mark) only when there is no mark for that account
    /// yet (the import on another machine, seen by the poller). A mark of another key is
    /// replaced; a mark is kept over a log out and used only while its key is the login's.
    pub fn take_sync_mark(&self, mark: config::SyncMark) -> Result<bool, String> {
        self.save_mark(mark, false)
    }

    fn save_mark(&self, mark: config::SyncMark, replace_own: bool) -> Result<bool, String> {
        match self.try_update(|c| {
            let same = token_key(c).as_deref() == Some(mark.key.as_str());
            let has = c
                .setup
                .sync_mark
                .as_ref()
                .is_some_and(|m| m.key == mark.key);
            if !same || (has && !replace_own) {
                return Err(());
            }
            c.setup.forget_sync();
            c.setup.sync_mark = Some(mark);
            Ok(())
        }) {
            Ok(_) => Ok(true),
            Err(TryUpdateError::Refused(())) => Ok(false),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Saves the check of the first sync after the mark with the key `key`: only while that
    /// mark is the login's and has no check yet (the check runs once). Answers whether it was
    /// saved.
    pub fn set_sync_checked(&self, key: &str, check: config::SyncCheck) -> Result<bool, String> {
        match self.try_update(|c| {
            let own = token_key(c).as_deref() == Some(key)
                && c.setup.sync_mark.as_ref().is_some_and(|m| m.key == key);
            if !own || c.setup.sync_checked.is_some() {
                return Err(());
            }
            c.setup.sync_checked = Some(check);
            c.setup.sync_acknowledged = false;
            Ok(())
        }) {
            Ok(_) => Ok(true),
            Err(TryUpdateError::Refused(())) => Ok(false),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Whether this is the first start that opens Settings at Setup: no mode yet and Setup
    /// not shown before. Answers true once; `setupShown` is saved with it. An error means it
    /// was due but the save failed. When it is not due it waits for no other change: the thread
    /// of the UI asks at every start.
    pub fn take_first_start(&self) -> Result<bool, String> {
        let due = |c: &AppConfig| c.mode == Mode::NotSet && !c.setup.setup_shown;
        if !due(&self.current()) {
            return Ok(false);
        }
        match self.try_update(|c| {
            if !due(c) {
                return Err(());
            }
            c.setup.setup_shown = true;
            Ok(())
        }) {
            Ok(_) => Ok(true),
            Err(TryUpdateError::Refused(())) => Ok(false),
            Err(TryUpdateError::NotSaved(why)) => Err(why),
        }
    }

    /// Saves when the updater last got an answer. A save the user did not make: a config that
    /// was reset at start stays reported until the next change of the user. The time stays in
    /// memory when the save fails, so the timer does not ask GitHub again every hour.
    pub fn set_last_update_check(&self, at_ms: u64) -> Result<(), String> {
        self.save_quietly(|c| c.last_update_check_ms = Some(at_ms))
    }

    /// Saves the version a found update opened About for, like
    /// [`set_last_update_check`](Self::set_last_update_check).
    pub fn set_last_update_shown(&self, version: &str) -> Result<(), String> {
        self.save_quietly(|c| c.last_update_shown = Some(version.to_owned()))
    }

    /// A change of the updater's own: in memory first, then saved; the reset note stays, and
    /// [`on_change`](Self::on_change) does not tell it, as nobody waits for it.
    fn save_quietly(&self, change: impl FnOnce(&mut AppConfig)) -> Result<(), String> {
        let _saving = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let next = {
            let mut config = self.config.lock().unwrap_or_else(PoisonError::into_inner);
            change(&mut config);
            config.clone()
        };
        (self.save)(&self.dir, &next).map_err(|e| format!("the config was not saved: {e}"))
    }

    /// Both imports are done: the backup folder and the `.snbak` are no longer needed.
    pub fn imports_done(&self) -> Result<AppConfig, String> {
        self.update(|c| {
            c.setup.backup_dir = None;
            c.setup.snbak = None;
        })
    }

    /// Forgets the account and the e-mail (Log out).
    pub fn forget_login(&self) -> Result<AppConfig, String> {
        self.update(|c| {
            c.account = None;
            c.email = None;
        })
    }
}

/// What the Markdown folder refuses without an account.
pub const NEEDS_ACCOUNT: &str = "Log in to choose the Markdown folder.";
/// What the Markdown folder refuses inside the data folder: the pipeline would refuse it too.
pub const OUTSIDE_DATA: &str = "Choose a folder outside the Notedown data folder.";

/// What the model idle time refuses: the OCR page offers only these.
pub const MODEL_IDLE_CHOICES: &str = "Choose 1, 5, 15 or 60 minutes.";

/// What Set refuses for Another machine without a web address.
pub const NEEDS_ADDRESS: &str =
    "Another machine needs its address, starting with http:// or https://.";
/// What Set refuses for a folder that is not a full path.
pub const NEEDS_FULL_PATH: &str = "The folder must be a full path, such as ~/notedown-data.";

/// Where the server runs, as [`ConfigState::set_mode`] keeps it.
struct Place {
    mode: Mode,
    /// `None` leaves the folder as it is.
    data_dir: Option<PathBuf>,
    server_url: Option<String>,
}

impl Place {
    /// The error is for the user.
    fn new(mode: Mode, data_dir: Option<&Path>, server_url: Option<&str>) -> Result<Self, String> {
        let server_url = server_url.map(str::trim).filter(|url| !url.is_empty());
        if mode == Mode::Remote && !server_url.is_some_and(is_web_address) {
            return Err(NEEDS_ADDRESS.to_owned());
        }
        Ok(Self {
            mode,
            data_dir: data_dir.map(expand_home).transpose()?,
            server_url: server_url.map(str::to_owned),
        })
    }

    fn is_new_server(&self, before: &AppConfig) -> bool {
        let other_folder = |dir: &PathBuf| *dir != before.data_dir;
        before.mode != self.mode
            || before.server_url != self.server_url
            || (self.mode == Mode::Local && self.data_dir.as_ref().is_some_and(other_folder))
    }
}

/// Whether [`ConfigState::set_mode`] with these would leave the server of `config`, and so forget its
/// login. It does not when it would refuse them.
pub fn is_new_server(
    config: &AppConfig,
    mode: Mode,
    data_dir: &str,
    server_url: Option<&str>,
) -> bool {
    Place::new(mode, Some(Path::new(data_dir)), server_url)
        .is_ok_and(|place| place.is_new_server(config))
}

/// An `http://` or `https://` address with a host and without a user or a password: a login
/// in the address would end up in the config file and in status lines.
fn is_web_address(url: &str) -> bool {
    let Some(rest) = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
    else {
        return false;
    };
    // The URL parser reads `http:///x` as the host `x`; the text must name the host itself.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = authority;
    let named = !host.is_empty() && !host.starts_with(':');
    named && reqwest::Url::parse(url).is_ok_and(|u| u.host_str().is_some_and(|h| !h.is_empty()))
}

/// `~` and `~/...` are under the home folder; the result must be absolute. A blank at the end belongs to
/// the name: who asks for a typed path cuts it there.
pub fn expand_home(dir: &Path) -> Result<PathBuf, String> {
    let text = dir.to_string_lossy();
    let text = text.trim_start();
    let expanded = if text == "~" || text.starts_with("~/") {
        let home = std::env::var_os("HOME").ok_or_else(|| NEEDS_FULL_PATH.to_owned())?;
        PathBuf::from(home).join(text.trim_start_matches('~').trim_start_matches('/'))
    } else {
        PathBuf::from(text)
    };
    if expanded.is_absolute() {
        // `home.join("")` leaves a trailing slash; components drop it.
        Ok(expanded.components().collect())
    } else {
        Err(NEEDS_FULL_PATH.to_owned())
    }
}

/// An absolute path with `.` and `..` resolved as written, without asking the disk (as the
/// pipeline's own check does).
fn without_dots(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether `dir` is `data` or lies inside it: as written (`.` and `..` resolved, as the
/// pipeline compares), or after the links are resolved (a symlinked folder, `/tmp` and
/// `/private/tmp`, the case of an APFS name). Of a path that is not there yet, its deepest
/// existing folder is resolved and the rest added as written.
fn inside(dir: &Path, data: &Path) -> bool {
    dir.starts_with(data) || resolved(dir).starts_with(resolved(data))
}

/// `path` with the links of its deepest existing part resolved; as it is when none resolves.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut part = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(part) {
            return rest.iter().rev().fold(real, |acc, name| acc.join(name));
        }
        match (part.parent(), part.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                part = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The modification time of `path` in milliseconds since 1970.
pub fn file_time_ms(path: &Path) -> Result<u64, String> {
    let modified = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
    let ms = modified
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| format!("{} has a time before 1970", path.display()))?
        .as_millis();
    Ok(u64::try_from(ms).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::tests::{NOW, pause};

    #[test]
    fn set_mode_and_start_view_are_saved() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let cfg = state
            .set_mode(Mode::Local, Some("/data/x".into()), Some("  ".into()))
            .unwrap();
        assert_eq!(cfg.mode, Mode::Local);
        assert_eq!(cfg.data_dir, PathBuf::from("/data/x"));
        assert_eq!(cfg.server_url, None);
        state.set_start_view(StartView::Columns).unwrap();
        let reloaded = config::load(dir.path());
        assert_eq!(reloaded.mode, Mode::Local);
        assert_eq!(reloaded.start_view, StartView::Columns);
    }

    /// A save that says when it starts and then waits for `release`.
    fn held_save(
        started: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> SaveFn {
        let release = Mutex::new(release);
        Arc::new(move |dir: &Path, config: &AppConfig| {
            let _ = started.send(());
            let _ = release
                .lock()
                .unwrap()
                .recv_timeout(crate::test_procs::HANG_GUARD);
            config::save(dir, config)
        })
    }

    #[test]
    fn reading_the_config_does_not_wait_for_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let state =
            ConfigState::load_with(dir.path().to_owned(), held_save(started_tx, release_rx));
        let saver = state.clone();
        let saving = std::thread::spawn(move || saver.set_start_view(StartView::Columns));
        started_rx
            .recv_timeout(crate::test_procs::HANG_GUARD)
            .expect("the save did not start");
        // While the save runs, the config reads at once, as it was.
        let (read_tx, read_rx) = std::sync::mpsc::channel();
        let reader = state.clone();
        std::thread::spawn(move || {
            let _ = read_tx.send(reader.current());
        });
        // Longer than the held save's own guard: a read that waits for the save gets its
        // new value and fails below.
        let read = read_rx.recv_timeout(crate::test_procs::HANG_GUARD * 2);
        release_tx.send(()).unwrap();
        assert_eq!(
            read.expect("the read waited for the save").start_view,
            StartView::Tree
        );
        assert_eq!(
            saving.join().unwrap().unwrap().start_view,
            StartView::Columns
        );
        assert_eq!(state.current().start_view, StartView::Columns);
    }

    #[test]
    fn changes_at_the_same_time_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let slow: SaveFn = Arc::new(|dir: &Path, config: &AppConfig| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            config::save(dir, config)
        });
        let state = ConfigState::load_with(dir.path().to_owned(), slow);
        let a = state.clone();
        let b = state.clone();
        let view = std::thread::spawn(move || a.set_start_view(StartView::Columns));
        let mode =
            std::thread::spawn(move || b.set_mode(Mode::Local, Some("/data/x".into()), None));
        view.join().unwrap().unwrap();
        mode.join().unwrap().unwrap();
        for config in [state.current(), config::load(dir.path())] {
            assert_eq!(config.start_view, StartView::Columns);
            assert_eq!(config.mode, Mode::Local);
        }
    }

    #[test]
    fn the_update_check_time_is_saved_without_hiding_a_reset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), "{ not json").unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        assert!(state.was_reset());
        // A save the user did not make keeps the note that the config was reset.
        state.set_last_update_check(1_763_400_000_000).unwrap();
        assert!(state.was_reset());
        assert_eq!(
            state.current().last_update_check_ms,
            Some(1_763_400_000_000)
        );
        assert_eq!(
            config::load(dir.path()).last_update_check_ms,
            Some(1_763_400_000_000)
        );
        state.set_start_view(StartView::Columns).unwrap();
        assert!(!state.was_reset());
        assert_eq!(
            state.current().last_update_check_ms,
            Some(1_763_400_000_000)
        );
    }

    #[test]
    fn the_updater_times_stay_in_memory_when_the_save_fails() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load_with(
            dir.path().to_owned(),
            Arc::new(|_: &Path, _: &AppConfig| Err(std::io::Error::other("disk full"))),
        );
        // Else the timer would ask GitHub every hour and open About each time.
        assert!(state.set_last_update_check(1_763_400_000_000).is_err());
        assert_eq!(
            state.current().last_update_check_ms,
            Some(1_763_400_000_000)
        );
        assert!(state.set_last_update_shown("0.2.0").is_err());
        assert_eq!(state.current().last_update_shown.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn a_broken_config_is_reported_until_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), "{ not json").unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        assert!(state.was_reset());
        assert_eq!(state.current().mode, Mode::NotSet);
        let reader = state.reader();
        assert!(reader.was_reset());
        state.set_start_view(StartView::Columns).unwrap();
        assert!(!state.was_reset());
        assert!(!reader.was_reset());
        assert_eq!(reader.current().start_view, StartView::Columns);
        assert!(!ConfigState::load(dir.path().to_owned()).was_reset());
    }

    /// Counts the saves of a config folder.
    fn counting(dir: &Path) -> (ConfigState, Arc<std::sync::atomic::AtomicUsize>) {
        let saves = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = saves.clone();
        let save: SaveFn = Arc::new(move |dir, config| {
            count.fetch_add(1, Ordering::SeqCst);
            config::save(dir, config)
        });
        (ConfigState::load_with(dir.to_owned(), save), saves)
    }

    #[test]
    fn the_reset_note_goes_away_for_good() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), "{ not json").unwrap();
        let (state, saves) = counting(dir.path());
        // Not set aside, as after a rename that failed: the next start would report it again.
        std::fs::write(dir.path().join("config.json"), "{ not json").unwrap();
        let told = Arc::new(AtomicBool::new(false));
        let tells = told.clone();
        state.on_change(move || tells.store(true, Ordering::SeqCst));
        let before = state.current();
        state.dismiss_reset().unwrap();
        assert!(!state.was_reset());
        assert!(!state.reader().was_reset());
        assert!(told.load(Ordering::SeqCst), "the status does not hear it");
        assert_eq!(state.current(), before);
        assert!(!ConfigState::load(dir.path().to_owned()).was_reset());
        // Without a note there is nothing to save.
        state.dismiss_reset().unwrap();
        assert_eq!(saves.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_reset_note_that_is_not_saved_stays() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), "{ not json").unwrap();
        let state = ConfigState::load_with(
            dir.path().to_owned(),
            Arc::new(|_, _| Err(std::io::Error::other("no space"))),
        );
        assert_eq!(
            state.dismiss_reset().unwrap_err(),
            "the config was not saved: no space"
        );
        assert!(state.was_reset());
    }

    #[test]
    fn a_resume_without_a_pause_saves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (state, saves) = counting(dir.path());
        assert_eq!(state.end_ocr_pause(), Ok(false));
        assert_eq!(saves.load(Ordering::SeqCst), 0);
        let pause = OcrPause { until_ms: None };
        state.set_ocr_pause(Some(pause)).unwrap();
        assert_eq!(state.end_ocr_pause(), Ok(true));
        assert_eq!(state.current().ocr_pause, None);
        assert_eq!(saves.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn the_model_idle_time_is_one_of_four() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        assert_eq!(state.current().model_idle_minutes, 5);
        for minutes in [1, 15, 60, 5] {
            let cfg = state.set_model_idle(minutes).unwrap();
            assert_eq!(cfg.model_idle_minutes, minutes);
            assert_eq!(config::load(dir.path()).model_idle_minutes, minutes);
        }
        state.set_model_idle(60).unwrap();
        for minutes in [0, 2, 30, 61, 1440] {
            assert_eq!(
                state.set_model_idle(minutes).unwrap_err(),
                MODEL_IDLE_CHOICES
            );
        }
        assert_eq!(MODEL_IDLE_CHOICES, "Choose 1, 5, 15 or 60 minutes.");
        assert_eq!(state.current().model_idle_minutes, 60);
        assert_eq!(config::load(dir.path()).model_idle_minutes, 60);
    }

    #[test]
    fn the_markdown_folder_is_saved_for_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/notes".into()), None)
            .unwrap();
        // It belongs to the account: none, no folder.
        assert_eq!(
            state.set_markdown_dir("/md".into()).unwrap_err(),
            NEEDS_ACCOUNT
        );
        state
            .try_update(|c| {
                c.account = Some("jordi".into());
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let cfg = state.set_markdown_dir("~/Notes/md/".into()).unwrap();
        assert_eq!(cfg.markdown_dir(), Some(home.join("Notes/md")));
        let cfg = state.set_markdown_dir("/data/notes/../md".into()).unwrap();
        assert_eq!(cfg.markdown_dirs["jordi"], PathBuf::from("/data/md"));
        assert_eq!(
            config::load(dir.path()).markdown_dir(),
            Some(PathBuf::from("/data/md"))
        );
        // A folder next to the data folder with a longer name is outside it.
        state.set_markdown_dir("/data/notes-md".into()).unwrap();
    }

    #[test]
    fn the_seeded_markdown_folder_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let state = ConfigState::load(dir.path().join("config"));
        state
            .set_mode(Mode::Local, Some(data.clone()), None)
            .unwrap();
        state
            .try_update(|c| {
                c.account = Some("jordi".into());
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        // Nothing in the pipeline's config: the default, and nothing is written for it.
        let saved = std::fs::read_to_string(dir.path().join("config/config.json")).unwrap();
        state.seed_markdown_dir().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("config/config.json")).unwrap(),
            saved
        );
        assert_eq!(
            state.current().markdown_dir(),
            Some(config::default_markdown_dir())
        );
        // The pipeline's entry is kept in the app config, so the OCR page shows it.
        std::fs::write(
            data.join("server.toml"),
            "[pipeline.markdown_dirs]\njordi = \"/notes/md\"\n",
        )
        .unwrap();
        state.seed_markdown_dir().unwrap();
        assert_eq!(
            config::load(&dir.path().join("config")).markdown_dirs["jordi"],
            PathBuf::from("/notes/md")
        );
        // The app's entry wins from then on.
        state.set_markdown_dir("/chosen/md".into()).unwrap();
        state.seed_markdown_dir().unwrap();
        assert_eq!(
            state.current().markdown_dir(),
            Some(PathBuf::from("/chosen/md"))
        );
    }

    /// `server.toml` is a pipe: who reads it waits until the test writes it.
    #[test]
    fn a_data_folder_that_hangs_holds_no_other_change() {
        type Work = fn(&ConfigState, &Path);
        let works: [(&str, Work); 2] = [
            ("the start", |state, _| {
                state.seed_markdown_dir().unwrap();
            }),
            ("a new place", |state, data| {
                let to = Some(data.to_owned());
                state.set_mode(Mode::Local, to, None).unwrap();
            }),
        ];
        for (what, work) in works {
            for same_account in [true, false] {
                let dir = tempfile::tempdir().unwrap();
                let data = dir.path().join("data");
                std::fs::create_dir_all(&data).unwrap();
                let pipe = data.join("server.toml");
                let made = std::process::Command::new("mkfifo").arg(&pipe).status();
                assert!(made.unwrap().success());
                let mut config = AppConfig {
                    mode: Mode::Local,
                    data_dir: data.clone(),
                    account: Some("jordi".to_owned()),
                    ..AppConfig::default()
                };
                config.markdown_dirs.clear();
                config::save(dir.path(), &config).unwrap();
                let state = ConfigState::load(dir.path().to_owned());

                let (worker, folder) = (state.clone(), data.clone());
                let working = std::thread::spawn(move || work(&worker, &folder));
                // It returns once somebody reads the pipe.
                let mut file = std::fs::OpenOptions::new().write(true).open(&pipe).unwrap();
                let (done, told) = std::sync::mpsc::channel();
                let other = state.clone();
                std::thread::spawn(move || {
                    if !same_account {
                        let ann = |c: &mut AppConfig| c.account = Some("ann".to_owned());
                        other.update(ann).unwrap();
                    }
                    other.set_start_view(StartView::Columns).unwrap();
                    let _ = done.send(());
                });
                let changed = told.recv_timeout(std::time::Duration::from_secs(5));
                let text = "[pipeline.markdown_dirs]\njordi = \"/notes/md\"\nann = \"/ann\"\n";
                std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
                drop(file);
                working.join().unwrap();
                assert!(changed.is_ok(), "{what} holds the other change");
                let now = state.current();
                assert_eq!(now.start_view, StartView::Columns);
                // What was read for an account that is gone is not kept.
                let kept = now.markdown_dirs.contains_key("jordi");
                assert_eq!(kept, same_account, "{what}");
                assert!(!now.markdown_dirs.contains_key("ann"), "{what}");
            }
        }
    }

    #[test]
    fn set_mode_seeds_the_markdown_folder_of_a_kept_account() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let state = ConfigState::load(dir.path().join("config"));
        state
            .set_mode(Mode::Local, Some(data.clone()), None)
            .unwrap();
        state
            .try_update(|c| {
                c.account = Some("jordi".into());
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        // The pipeline's config gets an entry; Set with the same server keeps the account.
        std::fs::write(
            data.join("server.toml"),
            "[pipeline.markdown_dirs]\njordi = \"/notes/md\"\n",
        )
        .unwrap();
        let cfg = state
            .set_mode(Mode::Local, Some(data.clone()), None)
            .unwrap();
        assert_eq!(cfg.account.as_deref(), Some("jordi"));
        assert_eq!(cfg.markdown_dir(), Some(PathBuf::from("/notes/md")));
        assert_eq!(
            config::load(&dir.path().join("config")).markdown_dirs["jordi"],
            PathBuf::from("/notes/md")
        );
    }

    #[test]
    fn a_markdown_folder_inside_the_data_folder_is_refused_through_a_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(real.join("data").join("md")).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let state = ConfigState::load(dir.path().join("config"));
        let logged_in = |data: &Path| {
            state
                .set_mode(Mode::Local, Some(data.to_owned()), None)
                .unwrap();
            state
                .try_update(|c| {
                    c.account = Some("jordi".into());
                    Ok::<(), ()>(())
                })
                .ok()
                .unwrap();
        };
        // The data folder through the link, the choice by its real path, and the other way.
        logged_in(&link.join("data"));
        for inside in [real.join("data").join("md"), real.join("data").join("new")] {
            assert_eq!(
                state.set_markdown_dir(inside.clone()).unwrap_err(),
                OUTSIDE_DATA,
                "{inside:?}"
            );
        }
        logged_in(&real.join("data"));
        for inside in [link.join("data").join("md"), link.join("data/new/deeper")] {
            assert_eq!(
                state.set_markdown_dir(inside.clone()).unwrap_err(),
                OUTSIDE_DATA,
                "{inside:?}"
            );
        }
        // Next to it is fine, through the link too.
        state.set_markdown_dir(link.join("md")).unwrap();
    }

    #[test]
    fn a_markdown_folder_inside_the_data_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/notes".into()), None)
            .unwrap();
        state
            .try_update(|c| {
                c.account = Some("jordi".into());
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        for inside in [
            "/data/notes",
            "/data/notes/",
            "/data/notes/md",
            "/data/./notes/x/../md",
        ] {
            assert_eq!(
                state.set_markdown_dir(inside.into()).unwrap_err(),
                OUTSIDE_DATA,
                "{inside}"
            );
        }
        assert_eq!(
            state.set_markdown_dir("md".into()).unwrap_err(),
            NEEDS_FULL_PATH
        );
        assert!(state.current().markdown_dirs.is_empty());
    }

    #[test]
    fn set_mode_checks_its_input() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        // Another machine needs its address.
        for url in [None, Some("  "), Some("pi.local:19072")] {
            let err = state
                .set_mode(Mode::Remote, None, url.map(str::to_owned))
                .unwrap_err();
            assert_eq!(err, NEEDS_ADDRESS);
        }
        // A folder must be a full path; a leading ~ is the home folder.
        let err = state
            .set_mode(Mode::Local, Some("notes".into()), None)
            .unwrap_err();
        assert_eq!(err, NEEDS_FULL_PATH);
        assert_eq!(state.current().mode, Mode::NotSet);
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let cfg = state
            .set_mode(Mode::Local, Some("~/notes".into()), None)
            .unwrap();
        assert_eq!(cfg.data_dir, home.join("notes"));
        let cfg = state.set_mode(Mode::Local, Some("~".into()), None).unwrap();
        assert_eq!(cfg.data_dir, home);
        let cfg = state
            .set_mode(Mode::Remote, None, Some(" https://n.example.org ".into()))
            .unwrap();
        assert_eq!(cfg.server_url.as_deref(), Some("https://n.example.org"));
    }

    #[test]
    fn a_new_server_forgets_the_account() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let login = |state: &ConfigState| {
            state
                .update(|c| {
                    c.account = Some("jordi".into());
                    c.email = Some("jordi@example.org".into());
                })
                .unwrap();
        };
        state
            .set_mode(Mode::Remote, None, Some("https://a.example.org".into()))
            .unwrap();
        login(&state);
        // The same server again keeps the account.
        let cfg = state
            .set_mode(Mode::Remote, None, Some("https://a.example.org".into()))
            .unwrap();
        assert_eq!(cfg.account.as_deref(), Some("jordi"));
        // Another folder in Remote mode is the same server.
        let cfg = state
            .set_mode(
                Mode::Remote,
                Some("/data/other".into()),
                Some("https://a.example.org".into()),
            )
            .unwrap();
        assert_eq!(cfg.account.as_deref(), Some("jordi"));
        // Another server forgets it.
        let cfg = state
            .set_mode(Mode::Remote, None, Some("https://b.example.org".into()))
            .unwrap();
        assert_eq!((cfg.account, cfg.email), (None, None));
        login(&state);
        // Another mode forgets it.
        let cfg = state
            .set_mode(Mode::Local, Some("/data/x".into()), None)
            .unwrap();
        assert_eq!((cfg.account, cfg.email), (None, None));
        login(&state);
        // In Local mode the folder is the server.
        let cfg = state
            .set_mode(Mode::Local, Some("/data/x".into()), None)
            .unwrap();
        assert_eq!(cfg.account.as_deref(), Some("jordi"));
        let cfg = state
            .set_mode(Mode::Local, Some("/data/y".into()), None)
            .unwrap();
        assert_eq!((cfg.account, cfg.email), (None, None));
    }

    /// Settings asks before a change that deletes the login, so both have to agree.
    #[test]
    fn it_says_before_whether_a_place_is_a_new_server() {
        let places = [
            (Mode::Local, "/data/x", None),
            (Mode::Local, "/data/x/", None),
            (Mode::Local, " /data/./x ", None),
            (Mode::Local, "/data/y", None),
            (Mode::Remote, "/data/x", Some("https://a.example.org")),
            (Mode::Remote, "/data/y", Some(" https://a.example.org ")),
            (Mode::Remote, "/data/x", Some("https://b.example.org")),
        ];
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        for (mode, folder, url) in places {
            for (next, next_folder, next_url) in places {
                let url = url.map(str::to_owned);
                state.set_mode(mode, Some(folder.into()), url).unwrap();
                let before = state.update(|c| c.account = Some("jordi".into())).unwrap();
                let next_url = next_url.map(str::to_owned);
                let said = is_new_server(&before, next, next_folder, next_url.as_deref());
                let after = state
                    .set_mode(next, Some(next_folder.into()), next_url)
                    .unwrap();
                assert_eq!(said, after.account.is_none(), "{before:?} to {after:?}");
            }
        }
        // What is refused deletes nothing.
        let before = state.update(|c| c.account = Some("jordi".into())).unwrap();
        assert!(!is_new_server(&before, Mode::Remote, "/data/x", None));
        assert!(!is_new_server(
            &before,
            Mode::Remote,
            "/data/x",
            Some("pi.local")
        ));
        assert!(!is_new_server(&before, Mode::Local, "notes", None));
    }

    #[test]
    fn an_address_needs_a_host() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        for url in ["http://", "https://", "http:///rest/v1", "https://:19072"] {
            assert_eq!(
                state
                    .set_mode(Mode::Remote, None, Some(url.to_owned()))
                    .unwrap_err(),
                NEEDS_ADDRESS,
                "{url}"
            );
        }
        assert!(
            state
                .set_mode(Mode::Remote, None, Some("http://pi.local:19072".into()))
                .is_ok()
        );
    }

    #[test]
    fn an_address_with_a_login_in_it_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        for url in [
            "https://user:secret@n.example.org",
            "https://user@n.example.org",
            "http://user:secret@pi.local:19072/rest/v1",
            "http://@pi.local",
        ] {
            assert_eq!(
                state
                    .set_mode(Mode::Remote, None, Some(url.to_owned()))
                    .unwrap_err(),
                NEEDS_ADDRESS,
                "{url}"
            );
        }
        assert_eq!(state.current().server_url, None);
        // An @ after the host is no login.
        assert!(
            state
                .set_mode(
                    Mode::Remote,
                    None,
                    Some("https://n.example.org/x?to=a@b".into())
                )
                .is_ok()
        );
    }

    #[test]
    fn set_mode_without_a_folder_keeps_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/x".into()), None)
            .unwrap();
        let cfg = state
            .set_mode(Mode::Remote, None, Some("https://n.example.org".into()))
            .unwrap();
        assert_eq!(cfg.data_dir, PathBuf::from("/data/x"));
        assert_eq!(cfg.server_url.as_deref(), Some("https://n.example.org"));
    }

    #[test]
    fn setup_opens_once_on_the_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        assert!(state.take_first_start().unwrap());
        assert!(state.current().setup.setup_shown);
        assert!(!state.take_first_start().unwrap());
        // Also after the next start.
        let again = ConfigState::load(dir.path().to_owned());
        assert!(!again.take_first_start().unwrap());

        // A Mac with a mode (an older config) does not get the setup at its first start.
        let set = tempfile::tempdir().unwrap();
        let state = ConfigState::load(set.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/a".into()), None)
            .unwrap();
        assert!(!state.take_first_start().unwrap());
        assert!(!state.current().setup.setup_shown);
    }

    #[test]
    fn the_mark_is_kept_with_its_key() {
        use config::{SyncCheck, SyncMark};
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/a".into()), None)
            .unwrap();
        let log_in = |slug: &str| {
            state
                .try_update(|c| {
                    c.account = Some(slug.to_owned());
                    Ok::<(), ()>(())
                })
                .ok()
                .unwrap();
        };
        let mark = |key: &str, seq| SyncMark {
            key: key.to_owned(),
            seq,
            at_ms: 5,
            sync_at_mark: None,
        };
        let checked = |state: &ConfigState| {
            state
                .try_update(|c| {
                    c.setup.sync_checked = Some(SyncCheck::default());
                    c.setup.sync_acknowledged = true;
                    Ok::<(), ()>(())
                })
                .ok()
                .unwrap();
        };
        // No login: no mark.
        assert_eq!(state.take_sync_mark(mark("local|jordi", 7)), Ok(false));
        log_in("jordi");
        // A mark of another account is not taken.
        assert_eq!(state.take_sync_mark(mark("local|other", 7)), Ok(false));
        assert_eq!(state.take_sync_mark(mark("local|jordi", 7)), Ok(true));
        checked(&state);
        // The poller takes no second one for the same account.
        assert_eq!(state.take_sync_mark(mark("local|jordi", 9)), Ok(false));
        // Log out and log in again: the mark and its check stay.
        state.forget_login().unwrap();
        assert_eq!(
            state.current().setup.sync_mark,
            Some(mark("local|jordi", 7))
        );
        log_in("jordi");
        let setup = state.current().setup;
        assert_eq!(setup.sync_mark, Some(mark("local|jordi", 7)));
        assert!(setup.sync_checked.is_some() && setup.sync_acknowledged);
        // Another server keeps it too, but it is not that account's.
        state
            .set_mode(Mode::Local, Some("/data/b".into()), None)
            .unwrap();
        assert_eq!(
            state.current().setup.sync_mark,
            Some(mark("local|jordi", 7))
        );
        // A mark of another key replaces it, and the old check goes with it.
        log_in("anna");
        assert_eq!(state.take_sync_mark(mark("local|anna", 3)), Ok(true));
        let setup = state.current().setup;
        assert_eq!(setup.sync_mark, Some(mark("local|anna", 3)));
        assert_eq!((setup.sync_checked, setup.sync_acknowledged), (None, false));
        // A new import of the same account replaces its mark.
        checked(&state);
        assert_eq!(state.set_sync_mark(mark("local|anna", 20)), Ok(true));
        let setup = config::load(dir.path()).setup;
        assert_eq!(setup.sync_mark, Some(mark("local|anna", 20)));
        assert_eq!((setup.sync_checked, setup.sync_acknowledged), (None, false));
        // Never for an account that is not logged in.
        assert_eq!(state.set_sync_mark(mark("local|jordi", 30)), Ok(false));
    }

    #[test]
    fn the_check_is_saved_once_for_its_mark() {
        use config::{SyncCheck, SyncMark};
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state
            .set_mode(Mode::Local, Some("/data/a".into()), None)
            .unwrap();
        let check = |files| SyncCheck {
            files,
            digests: Some(0),
            ..SyncCheck::default()
        };
        // No mark: nothing to save.
        assert_eq!(state.set_sync_checked("local|me", check(1)), Ok(false));
        state
            .try_update(|c| {
                c.account = Some("me".into());
                c.setup.sync_mark = Some(SyncMark {
                    key: "local|me".into(),
                    seq: 4,
                    at_ms: 5,
                    sync_at_mark: None,
                });
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        // A check of another mark is not this one's.
        assert_eq!(state.set_sync_checked("local|anna", check(1)), Ok(false));
        assert_eq!(state.set_sync_checked("local|me", check(2)), Ok(true));
        // Once: a later check does not replace the first one.
        assert_eq!(state.set_sync_checked("local|me", check(3)), Ok(false));
        assert_eq!(config::load(dir.path()).setup.sync_checked, Some(check(2)));
        // Not after a log out: the mark is not the login's then.
        state.forget_login().unwrap();
        state
            .try_update(|c| {
                c.setup.sync_checked = None;
                Ok::<(), ()>(())
            })
            .ok()
            .unwrap();
        assert_eq!(state.set_sync_checked("local|me", check(4)), Ok(false));
    }

    #[test]
    fn the_setup_record_takes_only_what_the_window_sends() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let change = |json: &str| {
            state
                .set_setup_record(serde_json::from_str(json).unwrap())
                .map(|c| c.setup)
        };
        let setup = change(
            r#"{"backupUrl":" http://192.168.1.20:8089 ","backupDir":"~/supernote-backup-2026-11-17","snbak":"/x/a.snbak"}"#,
        )
        .unwrap();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        assert_eq!(
            setup.backup_url.as_deref(),
            Some("http://192.168.1.20:8089")
        );
        assert_eq!(
            setup.backup_dir,
            Some(home.join("supernote-backup-2026-11-17"))
        );
        assert_eq!(setup.snbak, Some(PathBuf::from("/x/a.snbak")));
        // A field that is left out stays; null clears it.
        let setup = change(r#"{"snbak":null}"#).unwrap();
        assert_eq!(setup.snbak, None);
        assert!(setup.backup_dir.is_some() && setup.backup_url.is_some());
        // A folder must be a full path.
        assert_eq!(
            change(r#"{"backupDir":"backup"}"#).unwrap_err(),
            NEEDS_FULL_PATH
        );
        // The window cannot set what Rust keeps.
        assert!(serde_json::from_str::<config::SetupChange>(r#"{"syncMark":null}"#).is_err());
        assert!(serde_json::from_str::<config::SetupChange>(r#"{"setupShown":true}"#).is_err());
        assert_eq!(config::load(dir.path()).setup, state.current().setup);
    }

    #[test]
    fn the_snbak_time_is_the_file_time() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.snbak");
        std::fs::write(&file, "x").unwrap();
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_763_300_000_123);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(when)
            .unwrap();
        assert_eq!(file_time_ms(&file), Ok(1_763_300_000_123));
        assert!(file_time_ms(&dir.path().join("missing.snbak")).is_err());
    }

    #[test]
    fn an_expired_pause_is_cleared_at_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        state.set_ocr_pause(pause(Some(NOW))).unwrap();
        assert_eq!(state.clear_expired_pause(NOW - 1), Ok(false));
        assert!(state.current().ocr_pause.is_some());
        assert_eq!(state.clear_expired_pause(NOW), Ok(true));
        assert_eq!(config::load(dir.path()).ocr_pause, None);
        // A pause until resumed never expires.
        state.set_ocr_pause(pause(None)).unwrap();
        assert_eq!(state.clear_expired_pause(u64::MAX), Ok(false));
        assert_eq!(config::load(dir.path()).ocr_pause, pause(None));
    }

    #[test]
    fn a_saved_change_is_told_outside_the_locks() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let seen: Arc<Mutex<Vec<StartView>>> = Arc::default();
        // It reads and changes the config itself, once: nothing is locked while it runs.
        let (inner, into) = (state.clone(), seen.clone());
        state.on_change(move || {
            let now = inner.current();
            into.lock().unwrap().push(now.start_view);
            if now.ocr_pause.is_none() {
                inner.set_ocr_pause(pause(None)).unwrap();
            }
        });
        let second = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = second.clone();
        // Another handle of the same config: all of them share the callbacks.
        state.clone().on_change(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });

        state.set_start_view(StartView::Columns).unwrap();
        assert_eq!(*seen.lock().unwrap(), [StartView::Columns; 2]);
        assert_eq!(second.load(Ordering::SeqCst), 2);
        state.set_start_view(StartView::default()).unwrap();
        assert_eq!(second.load(Ordering::SeqCst), 3);
        // Refused: nothing was saved.
        assert!(state.set_markdown_dir("/tmp/md".into()).is_err());
        assert_eq!(second.load(Ordering::SeqCst), 3);
    }

    /// Nobody waits for them: neither the status nor the pause depends on them.
    #[test]
    fn what_the_updater_keeps_wakes_nobody() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load(dir.path().to_owned());
        let told = Arc::new(AtomicBool::new(false));
        let tell = told.clone();
        state.on_change(move || tell.store(true, Ordering::SeqCst));
        state.set_last_update_check(7).unwrap();
        state.set_last_update_shown("0.2.0").unwrap();
        assert!(!told.load(Ordering::SeqCst));
        let saved = config::load(dir.path());
        assert_eq!(saved.last_update_check_ms, Some(7));
        assert_eq!(saved.last_update_shown.as_deref(), Some("0.2.0"));
    }

    #[test]
    fn a_change_that_is_not_saved_is_not_told() {
        let dir = tempfile::tempdir().unwrap();
        let state = ConfigState::load_with(
            dir.path().to_owned(),
            Arc::new(|_: &Path, _: &AppConfig| Err(std::io::Error::other("disk full"))),
        );
        let told = Arc::new(AtomicBool::new(false));
        let tell = told.clone();
        state.on_change(move || tell.store(true, Ordering::SeqCst));
        assert!(state.set_start_view(StartView::default()).is_err());
        assert!(!told.load(Ordering::SeqCst));
    }
}
