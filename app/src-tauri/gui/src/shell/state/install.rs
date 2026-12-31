//! The install of a new version, and the new start after it.

use std::cell::Cell;
use std::time::{Duration, Instant};

use notedown_app_core::update::install::InstallError;

use super::super::inbox::Message;
use super::{Effect, State};

const LOST: &str = "the update ended early";
const NOT_STARTED: &str = "Notedown did not start again";
/// How often a download says how far it is.
const TELLS: Duration = Duration::from_millis(100);

impl State {
    /// Loads the version that was found. When only its name is known, from an earlier run, a search comes
    /// first.
    pub(super) fn install_update(&mut self) {
        if self.search.updates.is_installing() {
            return;
        }
        // A search that runs can still find another one.
        let is_searching = self.search.is_running;
        let found = (!is_searching).then(|| self.search.updates.start_install());
        let Some((info, download)) = found.flatten() else {
            self.search.then_installs = true;
            return self.search(true);
        };
        self.asked += 1;
        let updates = self.search.updates.clone();
        self.worker.run(
            || Message::Prepared(None),
            move |engine| {
                let tell = some_times(|done, total| updates.downloading(done, total));
                Message::Prepared(Some(engine.prepare_update(&info.version, &download, &tell)))
            },
        );
    }

    /// All but the swap is done. The restart after it would cut off what runs, so that asks first.
    pub(super) fn prepared(&mut self, answer: Option<Result<(), InstallError>>) {
        self.asked -= 1;
        match answer {
            Some(Ok(())) if self.is_busy() => self.search.updates.ask(),
            Some(Ok(())) => self.swap(),
            Some(Err(why)) => self.not_installed(why),
            None => self.not_installed(InstallError::Failed(LOST.to_owned())),
        }
    }

    pub(super) fn answer_update(&mut self, yes: bool) {
        if !yes {
            self.search.updates.not_now();
        } else if self.search.updates.go_on().is_some() {
            self.swap();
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

    fn not_installed(&self, why: InstallError) {
        let updates = &self.search.updates;
        match why {
            InstallError::NotWritable(why) => updates.not_writable(&why.to_string()),
            InstallError::Stopped => updates.install_failed(LOST),
            InstallError::Failed(why) => updates.install_failed(&why),
        }
    }

    /// As Quit, and then the new app starts.
    fn start_again(&mut self, out: &mut Vec<Effect>) {
        let stop = self.stops(out);
        let (engine, inbox) = (self.engine.clone(), self.inbox.clone());
        self.flow.restart_with(stop, move || {
            inbox.send(Message::StartedAgain(engine.start_again()));
        });
    }

    pub(super) fn started_again(&mut self, answer: Result<(), String>, out: &mut Vec<Effect>) {
        self.has_ended = true;
        out.push(match answer {
            Ok(()) => Effect::End,
            Err(why) => Effect::EndAfter {
                title: NOT_STARTED,
                text: format!(
                    "The update is installed, but the new Notedown did not start: {why}. Open \
                     Notedown again in the Finder."
                ),
            },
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
