//! Runs what [`Work`] asks of the core, for the whole app and not for a window.
//!
//! A [`FileWorker`] lives as long as the app, so jobs, questions and restores go on without a window.
//!
//! - One thread takes the commands in their order. It runs those that take a short lock itself, and
//!   gives each of the others a thread at once: a change can wait minutes for a sync, and one that
//!   waited behind it would have no row that says so.
//! - One thread takes the events of the core in their order.
//!
//! Events and answers come through one channel. Every command with an answer gets one, also when its
//! call panics or the system gives no thread.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use egui::Context;
use notedown_app_core::app::AppCore;
use notedown_app_core::library::{
    Binding, Choice, EntryKind, Job, LibraryError, RecyclePage, UploadAsk, Which,
};
use notedown_app_core::name_order::places;
use notedown_app_core::starts::Starting;
use notedown_app_model::bin::BinPage;
use notedown_app_model::file_command::{
    BinAsk, ChangeAsk, Doing, DownloadAsk, Ended, EntryAsk, FileCommand, Files, LookAsk, PdfAsk,
    PressAsk, RevealAsk, SendAsk, Sent,
};
use notedown_app_model::work::{Heard, Work};

use crate::fonts;
use crate::worker::{Events, attempt, quiet_panics, spawn};

/// Looks for something in the bin that was just deleted, and gives its key when that is sure. It can
/// block.
pub type FindInBin = Box<dyn FnOnce() -> Option<String> + Send>;

/// What the jobs and the bin need of the core. None of it is called on the thread that draws.
///
/// `of` is the binding of the library that the window showed: nothing is done in another one.
pub trait FileCore: Send + Sync + 'static {
    /// Ask it before something of this starts, and hold the answer until it runs. The error is for the user.
    fn may_start(&self) -> Result<Starting, String>;
    /// The binding now.
    fn binding(&self) -> Binding;
    fn new_folder(&self, of: u64, parent: &str, name: &str) -> Job;
    fn rename(&self, of: u64, which: &Which, name: &str) -> Job;
    fn move_to(&self, of: u64, which: &Which, folder: &str) -> Job;
    fn delete(&self, of: u64, which: &Which) -> (Job, Option<FindInBin>);
    fn restore(&self, of: u64, key: &str, to: Option<&str>) -> Job;
    fn empty_bin(&self, of: u64) -> Job;
    fn recycle(&self, of: u64, cursor: Option<&str>) -> Result<RecyclePage, LibraryError>;
    /// The id of what is at `path`, or none when nothing of this kind is there.
    fn look_up(&self, of: u64, path: &str, kind: EntryKind) -> Result<Option<u64>, String>;
    /// Gives the number of the job.
    fn download(&self, of: u64, which: &Which) -> Result<u64, String>;
    /// Gives the number of the drop.
    fn add_files(&self, of: u64, paths: Vec<PathBuf>) -> Result<u64, String>;
    fn upload(
        &self,
        of: u64,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String>;
    /// Makes the PDF and puts it at `target`.
    fn save_pdf(&self, of: u64, which: &Which, target: &Path) -> Result<(), String>;
    fn reveal(&self, path: &str) -> Result<(), String>;
    // These take a short lock.
    fn answer(&self, job: u64, choice: Choice) -> Result<(), String>;
    fn retry(&self, job: u64) -> Result<(), String>;
    fn cancel(&self, job: u64);
    fn cancel_drop(&self, drop: u64);
}

impl FileCore for AppCore {
    fn may_start(&self) -> Result<Starting, String> {
        self.may_start()
    }

    fn binding(&self) -> Binding {
        self.library.binding()
    }

    fn new_folder(&self, of: u64, parent: &str, name: &str) -> Job {
        self.library.within(of).new_folder(parent, name)
    }

    fn rename(&self, of: u64, which: &Which, name: &str) -> Job {
        self.library.within(of).rename(which, name)
    }

    fn move_to(&self, of: u64, which: &Which, folder: &str) -> Job {
        self.library.within(of).move_to(which, folder)
    }

    fn delete(&self, of: u64, which: &Which) -> (Job, Option<FindInBin>) {
        let (job, look) = self.library.within(of).delete(which);
        (
            job,
            look.map(|look| Box::new(move || look.key()) as FindInBin),
        )
    }

    fn restore(&self, of: u64, key: &str, to: Option<&str>) -> Job {
        self.library.within(of).restore(key, to)
    }

    fn empty_bin(&self, of: u64) -> Job {
        self.library.within(of).empty_bin()
    }

    fn recycle(&self, of: u64, cursor: Option<&str>) -> Result<RecyclePage, LibraryError> {
        self.library.within(of).recycle(cursor)
    }

    fn look_up(&self, of: u64, path: &str, kind: EntryKind) -> Result<Option<u64>, String> {
        self.library.within(of).look_up(path, kind)
    }

    fn download(&self, of: u64, which: &Which) -> Result<u64, String> {
        self.library.within(of).download(which).map(|job| job.id)
    }

    fn add_files(&self, of: u64, paths: Vec<PathBuf>) -> Result<u64, String> {
        self.library.within(of).add_files(paths)
    }

    fn upload(
        &self,
        of: u64,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        self.library.within(of).upload(drop, folder, many, packages)
    }

    fn save_pdf(&self, of: u64, which: &Which, target: &Path) -> Result<(), String> {
        AppCore::save_pdf(self, of, which, target)
    }

    fn reveal(&self, path: &str) -> Result<(), String> {
        run(self.library.reveal_command(path)?)
    }

    fn answer(&self, job: u64, choice: Choice) -> Result<(), String> {
        self.library.answer(job, choice)
    }

    fn retry(&self, job: u64) -> Result<(), String> {
        self.library.retry(job)
    }

    fn cancel(&self, job: u64) {
        self.library.cancel(job);
    }

    fn cancel_drop(&self, drop: u64) {
        self.library.cancel_drop(drop);
    }
}

fn run(mut command: Command) -> Result<(), String> {
    let status = command.status().map_err(|why| why.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("The Finder did not open.".to_owned())
    }
}

/// Something for [`Work`]: an event of the core or the answer to a command.
#[must_use = "a command waits for it"]
pub struct FileAnswer(Finding);

enum Finding {
    Heard(Heard),
    Changed(ChangeAsk, Result<Ended, String>),
    Looked(LookAsk, Option<String>),
    LookedUp(EntryAsk, Result<Option<u64>, String>),
    Downloaded(DownloadAsk, Result<u64, String>),
    Uploaded(SendAsk, Result<Sent, String>),
    Pressed(PressAsk, Result<(), String>),
    PdfSaved(PdfAsk, Result<(), String>),
    Revealed(RevealAsk, Result<(), String>),
    Listed(BinAsk, Result<BinPage, LibraryError>),
}

/// Without names.
impl std::fmt::Debug for FileAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FileAnswer")
    }
}

impl FileAnswer {
    /// Gives it to the jobs and the bin. Run what comes back.
    pub fn tell(self, work: &mut Work, now_ms: u64) -> Vec<FileCommand> {
        match self.0 {
            Finding::Heard(heard) => work.heard(heard, now_ms),
            Finding::Changed(ask, answer) => work.changed(ask, answer, now_ms),
            Finding::Looked(ask, key) => work.looked(ask, key, now_ms),
            Finding::LookedUp(ask, answer) => work.looked_up(ask, answer),
            Finding::Downloaded(ask, answer) => work.downloaded(ask, answer),
            Finding::Uploaded(ask, answer) => work.uploaded(ask, answer),
            Finding::Pressed(ask, answer) => work.pressed(ask, answer),
            Finding::PdfSaved(ask, answer) => work.pdf_saved(ask, answer),
            Finding::Revealed(ask, answer) => work.revealed(ask, answer),
            Finding::Listed(ask, answer) => work.bin_listed(ask, answer),
        }
    }
}

/// The threads for the jobs and the bin. Make one for the app, right after the core started.
pub struct FileWorker {
    commands: Sender<FileCommand>,
    answers: Receiver<FileAnswer>,
}

impl FileWorker {
    /// `wake` is called after each answer and each event: somebody has to take them soon with
    /// [`answers`](Self::answers), also without a window. The first thing that comes is the binding of the
    /// library with its account. The error is a thread that the system did not give.
    pub fn start(
        core: Arc<dyn FileCore>,
        events: &Events,
        ctx: Context,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        quiet_panics();
        let (answer, answers) = mpsc::channel();
        let desk = Desk {
            core,
            answer,
            ctx,
            wake: Arc::new(wake),
        };
        let (commands, asked) = mpsc::channel();
        let order = desk.clone();
        spawn("files", move || {
            for command in asked {
                order.hand_on(command);
            }
        })?;
        let (told, news) = mpsc::channel();
        // Before the first look at the binding, so that no later one is missed.
        events.listen(told);
        spawn("jobs", move || {
            // When the core cannot say it, there is no account until the next one comes.
            let binding = attempt(|| desk.core.binding()).unwrap_or_default();
            desk.hear(Heard::Relist {
                leave: false,
                binding,
            });
            for heard in news {
                desk.hear(heard);
            }
        })?;
        Ok(Self { commands, answers })
    }

    /// Runs the commands. It waits for nothing.
    pub fn run(&self, commands: impl IntoIterator<Item = FileCommand>) {
        for command in commands {
            let _ = self.commands.send(command);
        }
    }

    /// What came since the last call.
    pub fn answers(&self) -> impl Iterator<Item = FileAnswer> {
        self.answers.try_iter()
    }
}

/// What every thread has.
#[derive(Clone)]
struct Desk {
    core: Arc<dyn FileCore>,
    answer: Sender<FileAnswer>,
    ctx: Context,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Desk {
    /// Runs what takes only a lock, and gives the others a thread of their own.
    fn hand_on(&self, command: FileCommand) {
        let core = &self.core;
        match command {
            FileCommand::Answer(ask, choice) => {
                let answer = attempt(|| core.answer(ask.job(), choice));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Pressed(ask, answer));
            }
            FileCommand::Retry(ask) => {
                let answer = self.starts(|| core.retry(ask.job()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                self.say(Finding::Pressed(ask, answer));
            }
            FileCommand::Cancel { job } => {
                attempt(|| core.cancel(job));
            }
            FileCommand::CancelDrop { drop } => {
                attempt(|| core.cancel_drop(drop));
            }
            FileCommand::Change(ask) => self.alone(ask, |desk, ask| {
                let changed = desk.starts(|| Ok(desk.change(&ask)));
                let (job, find) = match changed.unwrap_or_else(|| Err(ask.failed())) {
                    Ok(changed) => changed,
                    Err(why) => return Finding::Changed(ask, Err(why)),
                };
                let looks = find.is_some();
                let look = ask.look(&job);
                let ended = Finding::Changed(ask, Ok(Ended { job, looks }));
                let Some(find) = find else {
                    return ended;
                };
                // The window goes on while the bin is read.
                desk.say(ended);
                Finding::Looked(look, attempt(find).flatten())
            }),
            FileCommand::LookUp(ask) => self.alone(ask, |desk, ask| {
                let look = || desk.core.look_up(ask.generation(), ask.path(), ask.kind());
                let answer = attempt(look).unwrap_or_else(|| Err(ask.failed()));
                Finding::LookedUp(ask, answer)
            }),
            FileCommand::Download(ask) => self.alone(ask, |desk, ask| {
                let answer =
                    desk.starts(|| desk.core.download(ask.generation(), &ask.item().which()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Downloaded(ask, answer)
            }),
            FileCommand::Upload(ask) => self.alone(ask, |desk, ask| {
                let answer = desk.upload(&ask);
                Finding::Uploaded(ask, answer)
            }),
            FileCommand::SavePdf(ask) => self.alone(ask, |desk, ask| {
                let (of, which) = (ask.generation(), ask.item().which());
                let answer = desk.starts(|| desk.core.save_pdf(of, &which, ask.target()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::PdfSaved(ask, answer)
            }),
            FileCommand::Reveal(ask) => self.alone(ask, |desk, ask| {
                let answer = attempt(|| desk.core.reveal(ask.path()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Revealed(ask, answer)
            }),
            FileCommand::ListBin(ask) => self.alone(ask, |desk, ask| {
                let answer = attempt(|| {
                    let page = desk.core.recycle(ask.generation(), ask.cursor())?;
                    Ok(BinPage::new(&ask, page, &places))
                });
                if let Some(Ok(page)) = &answer {
                    desk.fonts(page.texts());
                }
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Listed(ask, answer)
            }),
        }
    }

    /// Calls something that starts a job, when one may start. `None` after a panic.
    fn starts<T>(&self, call: impl FnOnce() -> Result<T, String>) -> Option<Result<T, String>> {
        attempt(|| {
            let _start = self.core.may_start()?;
            call()
        })
    }

    /// Runs `call` on a thread of its own. When the system gives none it runs here: then the next
    /// commands wait, but none is lost.
    fn alone<T: Send + 'static>(&self, ask: T, call: fn(&Self, T) -> Finding) {
        let ask = Arc::new(Mutex::new(Some(ask)));
        let (desk, row) = (self.clone(), ask.clone());
        let started = spawn("file", move || desk.answer(&row, call));
        if started.is_err() {
            self.answer(&ask, call);
        }
    }

    fn answer<T>(&self, ask: &Mutex<Option<T>>, call: fn(&Self, T) -> Finding) {
        let ask = ask.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(ask) = ask {
            self.say(call(self, ask));
        }
    }

    fn change(&self, ask: &ChangeAsk) -> (Job, Option<FindInBin>) {
        let (core, of) = (&self.core, ask.generation());
        let job = match ask.what() {
            Doing::NewFolder { parent, name } => core.new_folder(of, parent, name),
            Doing::Rename { item, name } => core.rename(of, &item.which(), name),
            Doing::Move { item, to } => core.move_to(of, &item.which(), to),
            Doing::Delete { item } => return core.delete(of, &item.which()),
            Doing::Restore { key, to, .. } => core.restore(of, key, to.as_deref()),
            Doing::EmptyBin => core.empty_bin(of),
        };
        (job, None)
    }

    /// The core forgets the files when it does not take them.
    fn upload(&self, ask: &SendAsk) -> Result<Sent, String> {
        let (core, of) = (&self.core, ask.generation());
        let drop = match ask.files() {
            Files::Paths(paths) => attempt(|| core.add_files(of, paths.clone())),
            Files::Drop(drop) => Some(Ok(*drop)),
        };
        let drop = drop.unwrap_or_else(|| Err(ask.failed()))?;
        let upload = || core.upload(of, drop, ask.folder(), ask.many(), ask.packages());
        let answer = self.starts(upload).unwrap_or_else(|| Err(ask.failed()));
        if answer.is_err() {
            attempt(|| core.cancel_drop(drop));
        }
        answer.map(|ask| Sent { drop, ask })
    }

    fn hear(&self, heard: Heard) {
        if let Heard::Job(job) = &heard {
            self.fonts([job.label.as_str()].into_iter());
        }
        self.say(Finding::Heard(heard));
    }

    fn say(&self, found: Finding) {
        if self.answer.send(FileAnswer(found)).is_ok() {
            (self.wake)();
        }
    }

    /// Without its fonts a text still shows: egui looks for them when it draws.
    fn fonts<'a>(&self, texts: impl Iterator<Item = &'a str>) {
        attempt(|| {
            for text in texts {
                fonts::ensure(&self.ctx, text);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finder_that_does_not_open_is_told() {
        let failed = Err("The Finder did not open.".to_owned());
        assert_eq!(run(Command::new("/usr/bin/true")), Ok(()));
        assert_eq!(run(Command::new("/usr/bin/false")), failed);
        assert!(run(Command::new("/no/such/program")).is_err());
    }
}
