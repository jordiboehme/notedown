//! The install of a new version, and the new start after it.

use std::cell::Cell;
use std::time::{Duration, Instant};

use notedown_app_core::update::install::InstallError;
use notedown_app_core::update::latest::Download;
use notedown_app_core::update::{UpdateInfo, UpdateState};

use super::super::inbox::Message;
use super::{Effect, State};

const LOST: &str = "the update ended early";
const NOT_STARTED: &str = "Notedown has not started yet";
/// How often a download says how far it is.
const TELLS: Duration = Duration::from_millis(100);

impl State {
    /// Loads the version that was found. When only its name is known, from an earlier run, a search comes
    /// first.
    pub(super) fn install_update(&mut self) {
        if self.search.updates.state().is_under_way() {
            return;
        }
        // A search that runs can still find another one.
        let is_searching = self.search.is_running;
        let found = (!is_searching).then(|| self.search.updates.start_install());
        let Some((info, download)) = found.flatten() else {
            self.search.then_installs = true;
            return self.search(true);
        };
        self.prepare(info, download);
    }

    fn prepare(&mut self, info: UpdateInfo, download: Download) {
        self.asked += 1;
        let updates = self.search.updates.clone();
        self.worker.run(
            || Message::Prepared(None),
            move |engine| {
                let tell = some_times(|done, total| {
                    // A download can take a while, so jobs may start, also after a yes. A file that is there
                    // already tells nothing.
                    engine.refuse_jobs(false);
                    updates.downloading(done, total);
                });
                Message::Prepared(Some(engine.prepare_update(&info.version, &download, &tell)))
            },
        );
    }

    /// All but the swap is done. The restart after it would cut off what runs, so that asks first.
    pub(super) fn prepared(&mut self, answer: Option<Result<(), InstallError>>) {
        self.asked -= 1;
        match answer {
            Some(Ok(())) => {
                // First the door and then the look: what started between the two would be cut off, and nobody
                // was asked.
                self.engine.refuse_jobs(true);
                let agreed = self.search.agreed.take();
                if agreed == Some(self.engine.jobs_let_in()) || !self.is_busy() {
                    return self.swap();
                }
                self.engine.refuse_jobs(false);
                self.search.updates.ask();
            }
            Some(Err(why)) => self.not_installed(why),
            None => self.not_installed(InstallError::Failed(LOST.to_owned())),
        }
    }

    pub(super) fn answer_update(&mut self, yes: bool) {
        if !yes {
            return self.search.updates.not_now();
        }
        if let Some((info, download)) = self.search.updates.go_on() {
            self.engine.refuse_jobs(true);
            self.search.agreed = Some(self.engine.jobs_let_in());
            // The question can have waited for days, and macOS removes old files.
            self.prepare(info, download);
        }
    }

    fn swap(&mut self) {
        self.asked += 1;
        self.worker.run(
            || Message::Installed(None),
            |engine| Message::Installed(Some(engine.install_update())),
        );
    }

    /// With the new app in place, this one ends whatever runs now: its own files are gone.
    pub(super) fn installed(
        &mut self,
        answer: Option<Result<(), InstallError>>,
        out: &mut Vec<Effect>,
    ) {
        self.asked -= 1;
        match answer {
            Some(Ok(())) => self.start_again(out),
            Some(Err(why)) => self.not_installed(why),
            None => self.not_installed(InstallError::Failed(LOST.to_owned())),
        }
    }

    fn not_installed(&mut self, why: InstallError) {
        self.search.agreed = None;
        self.engine.refuse_jobs(false);
        let updates = &self.search.updates;
        match why {
            InstallError::NotWritable(why) => updates.not_writable(&why.to_string()),
            InstallError::Stopped => updates.install_failed(LOST),
            InstallError::Failed(why) => updates.install_failed(&why),
        }
    }

    /// As Quit, and then the new app starts.
    fn start_again(&mut self, out: &mut Vec<Effect>) {
        self.search.restarts = true;
        let stop = self.stops(out);
        let inbox = self.inbox.clone();
        self.flow
            .restart_with(stop, move || inbox.send(Message::Stopped));
    }

    /// All of this app has stopped. The new one waits for the place, so it is free before the start.
    pub(super) fn has_stopped(&mut self, out: &mut Vec<Effect>) {
        if self.search.restarts {
            out.push(Effect::GivePlace);
            // It is read after the effects of this turn.
            self.inbox.send(Message::StartAgain);
        } else {
            self.has_ended = true;
            out.push(Effect::End);
        }
    }

    /// Starts the new app and waits until it has the place.
    pub(super) fn starts_again(&self) {
        self.worker.run(
            || Message::StartedAgain(Err("the start ended early".to_owned())),
            |engine| Message::StartedAgain(engine.start_again()),
        );
    }

    pub(super) fn started_again(&mut self, answer: Result<(), String>, out: &mut Vec<Effect>) {
        self.has_ended = true;
        out.push(match answer {
            Ok(()) => Effect::End,
            // It can also only be slow, so the words fit to both.
            Err(why) => {
                eprintln!("notedown: the new version is not up: {why}");
                let name = match self.search.updates.state() {
                    UpdateState::Installing { version } => format!("Notedown {version}"),
                    _ => "The new Notedown".to_owned(),
                };
                Effect::EndAfter {
                    title: NOT_STARTED,
                    text: format!(
                        "{name} is installed but has not started yet. If it does not come up, open \
                         Notedown in the Finder."
                    ),
                }
            }
        });
    }
}

/// Tells the first and the last word of a download, and between them some each second.
pub(super) fn some_times(tell: impl Fn(u64, Option<u64>)) -> impl Fn(u64, Option<u64>) {
    let last: Cell<Option<Instant>> = Cell::default();
    move |done, total| {
        let is_early = last.get().is_some_and(|last| last.elapsed() < TELLS);
        if !is_early || total == Some(done) {
            last.set(Some(Instant::now()));
            tell(done, total);
        }
    }
}
