//! The self-updater. Rust checks GitHub's `latest.json` at start and then once a day. The About page
//! shows the version and the notes of a found update and asks. The Tauri app opens its settings there
//! once per version, the new app only says it in the small window. The new app installs the update itself
//! ([`install`]), the Tauri app through a plugin. Then the restart stops the server and the pipeline before
//! the new version starts ([`crate::quit::QuitFlow::restart_with`]). The tray item "Check for
//! Updates..." and the About page check at once.

mod archive;
mod codesign;
mod download;
pub mod install;
pub mod latest;
pub mod place;
mod verify;

#[cfg(test)]
mod made_up;
#[cfg(test)]
mod test_key;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;

/// The event that carries a new [`UpdateState`] to the settings window.
pub const UPDATE_STATE_EVENT: &str = "update-state";

/// The time between two automatic checks.
pub const CHECK_EVERY_MS: u64 = 24 * 60 * 60 * 1000;

/// How often the automatic check looks whether a check is due. A Mac that sleeps does not
/// count the time asleep, so the check runs within this time after the 24 hours.
pub const WAKE_EVERY: Duration = Duration::from_secs(60 * 60);

/// What a check found: the new version and its release notes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
}

/// What the About page shows of the updater.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateState {
    /// Nothing checked yet in this run, or nothing to tell.
    Idle,
    Checking,
    /// A newer version is ready to install.
    Found {
        version: String,
        notes: Option<String>,
    },
    UpToDate,
    /// The check did not get an answer.
    Failed {
        reason: String,
    },
    /// The file of the update comes. `total` is not known when the server does not say it.
    Downloading {
        version: String,
        done: u64,
        total: Option<u64>,
    },
    /// The update is ready, and a job runs that the restart would cut off.
    Asks {
        version: String,
    },
    Installing {
        version: String,
    },
    /// The app is where it cannot be replaced. The user can download the new version and put it there.
    NotWritable {
        version: String,
        reason: String,
    },
    /// The download or the install failed; the running version stays.
    InstallFailed {
        version: String,
        reason: String,
    },
}

impl UpdateState {
    /// The update loads or is installed. No search begins then.
    pub fn is_installing(&self) -> bool {
        matches!(self, Self::Downloading { .. } | Self::Installing { .. })
    }

    /// From the press on Install until the restart or the end of the try, also while the question waits for
    /// its answer. A second press does nothing then.
    pub fn is_under_way(&self) -> bool {
        self.is_installing() || matches!(self, Self::Asks { .. })
    }
}

impl UpdateInfo {
    fn found(&self) -> UpdateState {
        UpdateState::Found {
            version: self.version.clone(),
            notes: self.notes.clone(),
        }
    }
}

/// Whether the automatic check is due: never checked, 24 hours since the last check, or a
/// clock that went back (else it would wait until the clock catches up).
pub fn should_check(last_check_ms: Option<u64>, now_ms: u64) -> bool {
    match last_check_ms {
        None => true,
        Some(last) => last > now_ms || now_ms - last >= CHECK_EVERY_MS,
    }
}

/// Whether a found update opens Settings on About: once per new version, so a user who does
/// not install it is not asked again each day. Only a newer version than the one shown last
/// opens it again; a version that is not semver opens it when it is another one.
pub fn should_show(found: &str, last_shown: Option<&str>) -> bool {
    let Some(shown) = last_shown else {
        return true;
    };
    match (semver::Version::parse(found), semver::Version::parse(shown)) {
        (Ok(found), Ok(shown)) => found > shown,
        _ => found != shown,
    }
}

/// What one check answers: the update found with its handle for the install, none, or why it
/// failed.
pub type Checked<P> = Result<Option<(UpdateInfo, P)>, String>;

/// Hears every new [`UpdateState`].
pub type Listener = Arc<dyn Fn(&UpdateState) + Send + Sync>;

/// The updater's state and the update found last. `P` is what the install needs: a
/// [`latest::Download`], or the update handle of the plugin. One per app.
pub struct Updates<P> {
    inner: Mutex<Inner<P>>,
    listener: Listener,
}

struct Inner<P> {
    state: UpdateState,
    found: Option<(UpdateInfo, P)>,
    /// A check runs: a second one does not start.
    checking: bool,
}

impl<P: Clone> Updates<P> {
    pub fn new(listener: Listener) -> Self {
        Self {
            inner: Mutex::new(Inner {
                state: UpdateState::Idle,
                found: None,
                checking: false,
            }),
            listener,
        }
    }

    pub fn state(&self) -> UpdateState {
        self.lock().state.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner<P>> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sets the state and tells it, outside the lock.
    fn tell(&self, change: impl FnOnce(&mut Inner<P>) -> Option<UpdateState>) {
        let told = change(&mut self.lock());
        if let Some(state) = told {
            (self.listener)(&state);
        }
    }

    /// A check the user asked for: Checking, then the answer. Not while an install or another
    /// check runs. While the question of [`ask`](Self::ask) waits, it is a quiet one, and the question
    /// goes only when its update is not the newest any more.
    pub fn check_now(
        &self,
        check: impl FnOnce() -> Checked<P>,
    ) -> Result<Option<UpdateInfo>, String> {
        self.check(check, false)
    }

    /// The automatic check: it shows only a found update, and a failure stays silent.
    pub fn check_quietly(
        &self,
        check: impl FnOnce() -> Checked<P>,
    ) -> Result<Option<UpdateInfo>, String> {
        self.check(check, true)
    }

    fn check(
        &self,
        check: impl FnOnce() -> Checked<P>,
        mut quiet: bool,
    ) -> Result<Option<UpdateInfo>, String> {
        let mut busy = None;
        let mut started = None;
        self.tell(|inner| {
            if inner.state.is_installing() {
                busy = Some("Notedown is installing an update");
                return None;
            }
            if inner.checking {
                busy = Some("an update check runs already");
                return None;
            }
            inner.checking = true;
            quiet |= matches!(inner.state, UpdateState::Asks { .. });
            if !quiet {
                inner.state = UpdateState::Checking;
            }
            started = Some(inner.state.clone());
            (!quiet).then(|| inner.state.clone())
        });
        if let Some(why) = busy {
            return Err(why.to_owned());
        }
        // Done even when the check panics, so later checks still run.
        let _done = CheckDone(self);
        let answer = check();
        let result = answer
            .as_ref()
            .map(|found| found.as_ref().map(|(info, _)| info.clone()))
            .map_err(Clone::clone);
        self.tell(|inner| {
            // The state changed while the check ran (an install started or failed): it is
            // newer than the answer, so the answer changes neither the state nor the update
            // kept for the install.
            if started.as_ref() != Some(&inner.state) {
                return None;
            }
            let next = match answer {
                Ok(Some((info, handle))) => {
                    let asks = matches!(&inner.state, UpdateState::Asks { version }
                        if *version == info.version);
                    let state = info.found();
                    inner.found = Some((info, handle));
                    if asks {
                        return None;
                    }
                    state
                }
                Ok(None) => {
                    inner.found = None;
                    match (&inner.state, quiet) {
                        (_, false) => UpdateState::UpToDate,
                        // An update shown before is gone (a release taken back): no
                        // Install button for it, also after a failed install.
                        (
                            UpdateState::Found { .. }
                            | UpdateState::InstallFailed { .. }
                            | UpdateState::NotWritable { .. }
                            | UpdateState::Asks { .. },
                            true,
                        ) => UpdateState::Idle,
                        (_, true) => return None,
                    }
                }
                Err(reason) if !quiet => UpdateState::Failed { reason },
                Err(_) => return None,
            };
            inner.state = next.clone();
            Some(next)
        });
        result
    }

    /// An install runs, see [`UpdateState::is_installing`].
    pub fn is_installing(&self) -> bool {
        self.lock().state.is_installing()
    }

    /// The found update for the install, now Installing. `None` when nothing was found, and
    /// while an install runs: a second click never downloads over the same bundle.
    pub fn start_install(&self) -> Option<(UpdateInfo, P)> {
        let mut taken = None;
        self.tell(|inner| {
            if inner.state.is_under_way() {
                return None;
            }
            let (info, handle) = inner.found.clone()?;
            inner.state = UpdateState::Installing {
                version: info.version.clone(),
            };
            taken = Some((info, handle));
            Some(inner.state.clone())
        });
        taken
    }

    /// How far the download of a running install is. The end of it is no download any more.
    pub fn downloading(&self, done: u64, total: Option<u64>) {
        self.tell(|inner| {
            let version = match &inner.state {
                UpdateState::Installing { version } | UpdateState::Downloading { version, .. } => {
                    version.clone()
                }
                _ => return None,
            };
            inner.state = match total == Some(done) {
                true => UpdateState::Installing { version },
                false => UpdateState::Downloading {
                    version,
                    done,
                    total,
                },
            };
            Some(inner.state.clone())
        });
    }

    /// The update is ready, and the user has to say whether the restart may cut off what runs.
    pub fn ask(&self) {
        self.tell(|inner| {
            if !inner.state.is_installing() {
                return None;
            }
            let version = inner.found.as_ref()?.0.version.clone();
            inner.state = UpdateState::Asks { version };
            Some(inner.state.clone())
        });
    }

    /// The question of [`ask`](Self::ask) was answered with yes. Gives the update, as the last search found
    /// it. `None` when there is no question.
    pub fn go_on(&self) -> Option<(UpdateInfo, P)> {
        self.answer(|info| UpdateState::Installing {
            version: info.version.clone(),
        })
    }

    /// It was answered with no: the update stays found.
    pub fn not_now(&self) {
        self.answer(UpdateInfo::found);
    }

    fn answer(&self, next: impl FnOnce(&UpdateInfo) -> UpdateState) -> Option<(UpdateInfo, P)> {
        let mut asked = None;
        self.tell(|inner| {
            if !matches!(inner.state, UpdateState::Asks { .. }) {
                return None;
            }
            asked = inner.found.clone();
            inner.state = next(&inner.found.as_ref()?.0);
            Some(inner.state.clone())
        });
        asked
    }

    /// The app is where it cannot be replaced. The update stays found.
    pub fn not_writable(&self, reason: &str) {
        self.ends(|version| UpdateState::NotWritable {
            version,
            reason: reason.to_owned(),
        });
    }

    /// The install failed: the update stays found for another try.
    pub fn install_failed(&self, reason: &str) {
        self.ends(|version| UpdateState::InstallFailed {
            version,
            reason: reason.to_owned(),
        });
    }

    fn ends(&self, how: impl FnOnce(String) -> UpdateState) {
        self.tell(|inner| {
            inner.state = how(inner.found.as_ref()?.0.version.clone());
            Some(inner.state.clone())
        });
    }
}

/// Ends the running check of [`Updates::check`] on drop.
struct CheckDone<'a, P: Clone>(&'a Updates<P>);

impl<P: Clone> Drop for CheckDone<'_, P> {
    fn drop(&mut self) {
        self.0.lock().checking = false;
    }
}

/// What a round of the automatic check did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Round {
    NotDue,
    Checked(Result<Option<UpdateInfo>, String>),
}

/// One round of the automatic check (at start, then every [`WAKE_EVERY`]): it checks only when
/// [`should_check`] says so, and saves the time of a check that got an answer, so a failed one
/// is tried again at the next round.
pub fn auto_round<P: Clone>(
    updates: &Updates<P>,
    last_check_ms: Option<u64>,
    now_ms: u64,
    save: impl FnOnce(u64),
    check: impl FnOnce() -> Checked<P>,
) -> Round {
    if !should_check(last_check_ms, now_ms) {
        return Round::NotDue;
    }
    let answer = updates.check_quietly(check);
    if answer.is_ok() {
        save(now_ms);
    }
    Round::Checked(answer)
}

#[cfg(test)]
mod tests;
