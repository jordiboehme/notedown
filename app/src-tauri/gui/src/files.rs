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

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use egui::{Context, ViewportId};
use notedown_app_core::app::AppCore;
use notedown_app_core::library::{
    Choice, Entry, Job, JobState, LibraryError, LibraryEvent, RecyclePage, UploadAsk,
};
use notedown_app_core::name_order::places;
use notedown_app_core::token::token_key;
use notedown_app_model::actions::Item;
use notedown_app_model::bin::{BinPage, found_in_bin};
use notedown_app_model::file_command::{
    BinAsk, ChangeAsk, Doing, DownloadAsk, Ended, FileCommand, Files, PressAsk, RevealAsk, SendAsk,
    Sent,
};
use notedown_app_model::work::{Heard, Work};

use crate::fonts;
use crate::worker::{Events, attempt, quiet_panics, spawn};

/// What the jobs and the bin need of the core. None of it is called on the thread that draws.
pub trait FileCore: Send + Sync + 'static {
    /// The key of the account now, as `token_key` makes it.
    fn account(&self) -> Option<String>;
    fn entry_at(&self, path: &str) -> Result<Entry, String>;
    fn new_folder(&self, parent: &str, name: &str) -> Job;
    fn rename(&self, id: u64, name: &str) -> Job;
    fn move_to(&self, id: u64, folder: &str) -> Job;
    fn delete(&self, id: u64) -> Job;
    fn restore(&self, key: &str, to: Option<&str>) -> Job;
    fn empty_bin(&self) -> Job;
    fn recycle(&self, cursor: Option<&str>) -> Result<RecyclePage, LibraryError>;
    fn download(&self, id: u64) -> Result<(), String>;
    fn add_files(&self, paths: Vec<PathBuf>) -> Option<u64>;
    fn upload(
        &self,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String>;
    fn reveal(&self, path: &str) -> Result<(), String>;
    // These take a short lock.
    fn answer(&self, job: u64, choice: Choice) -> Result<(), String>;
    fn retry(&self, job: u64) -> Result<(), String>;
    fn cancel(&self, job: u64);
    fn cancel_drop(&self, drop: u64);
}

impl FileCore for AppCore {
    fn account(&self) -> Option<String> {
        token_key(&self.config.current())
    }

    fn entry_at(&self, path: &str) -> Result<Entry, String> {
        AppCore::entry_at(self, path)
    }

    fn new_folder(&self, parent: &str, name: &str) -> Job {
        self.library.new_folder(parent, name)
    }

    fn rename(&self, id: u64, name: &str) -> Job {
        self.library.rename(id, name)
    }

    fn move_to(&self, id: u64, folder: &str) -> Job {
        self.library.move_to(id, folder)
    }

    fn delete(&self, id: u64) -> Job {
        self.library.delete(id)
    }

    fn restore(&self, key: &str, to: Option<&str>) -> Job {
        self.library.restore(key, to)
    }

    fn empty_bin(&self) -> Job {
        self.library.empty_bin()
    }

    fn recycle(&self, cursor: Option<&str>) -> Result<RecyclePage, LibraryError> {
        self.library.recycle(cursor)
    }

    fn download(&self, id: u64) -> Result<(), String> {
        self.library.download(id).map(|_| ())
    }

    fn add_files(&self, paths: Vec<PathBuf>) -> Option<u64> {
        self.library.add_files(paths)
    }

    fn upload(
        &self,
        drop: u64,
        folder: &str,
        many: bool,
        packages: Option<bool>,
    ) -> Result<Option<UploadAsk>, String> {
        self.library.upload(drop, folder, many, packages)
    }

    fn reveal(&self, path: &str) -> Result<(), String> {
        let mut command = self.library.reveal_command(path)?;
        let status = command.status().map_err(|why| why.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("The Finder did not open.".to_owned())
        }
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

/// Something for [`Work`]: an event of the core or the answer to a command.
#[must_use = "a command waits for it"]
pub struct FileAnswer(Finding);

enum Finding {
    Heard(Heard),
    Changed(ChangeAsk, Result<Ended, String>),
    Downloaded(DownloadAsk, Result<(), String>),
    Uploaded(SendAsk, Result<Sent, String>),
    Pressed(PressAsk, Result<(), String>),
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
            Finding::Downloaded(ask, answer) => work.downloaded(ask, answer),
            Finding::Uploaded(ask, answer) => work.uploaded(ask, answer),
            Finding::Pressed(ask, answer) => work.pressed(ask, answer),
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
    /// Each answer and each event wakes `viewport` of `ctx`: the one that is there as long as the app.
    /// The first thing that comes is the account. The error is a thread that the system did not give.
    pub fn start(
        core: Arc<dyn FileCore>,
        events: &Events,
        ctx: Context,
        viewport: ViewportId,
    ) -> Result<Self, String> {
        quiet_panics();
        let (answer, answers) = mpsc::channel();
        let desk = Desk {
            core,
            answer,
            ctx,
            viewport,
        };
        let (commands, asked) = mpsc::channel();
        let order = desk.clone();
        spawn("files", move || {
            for command in asked {
                order.hand_on(command);
            }
        })?;
        let (told, news) = mpsc::channel();
        // Before the first look at the account, so that no other one is missed.
        events.listen(told);
        spawn("jobs", move || {
            desk.hear(LibraryEvent::Relist { leave: false });
            for event in news {
                desk.hear(event);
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

    /// What came since the last call. Take it at the start of each frame, also without a window.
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
    viewport: ViewportId,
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
                let answer = attempt(|| core.retry(ask.job()));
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
                let answer = attempt(|| desk.change(ask.what()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Changed(ask, answer)
            }),
            FileCommand::Download(ask) => self.alone(ask, |desk, ask| {
                let answer = attempt(|| desk.core.download(desk.id(ask.item())?));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Downloaded(ask, answer)
            }),
            FileCommand::Upload(ask) => self.alone(ask, |desk, ask| {
                let answer = desk.upload(&ask);
                Finding::Uploaded(ask, answer)
            }),
            FileCommand::Reveal(ask) => self.alone(ask, |desk, ask| {
                let answer = attempt(|| desk.core.reveal(ask.path()));
                let answer = answer.unwrap_or_else(|| Err(ask.failed()));
                Finding::Revealed(ask, answer)
            }),
            FileCommand::ListBin(ask) => self.alone(ask, |desk, ask| {
                let answer = attempt(|| {
                    let page = desk.core.recycle(ask.cursor())?;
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

    fn id(&self, item: &Item) -> Result<u64, String> {
        match item.id {
            Some(id) => Ok(id),
            None => self.core.entry_at(&item.path).map(|entry| entry.id),
        }
    }

    fn change(&self, what: &Doing) -> Result<Ended, String> {
        let core = &self.core;
        let job = match what {
            Doing::NewFolder { parent, name } => core.new_folder(parent, name),
            Doing::Rename { item, name } => core.rename(self.id(item)?, name),
            Doing::Move { item, to } => core.move_to(self.id(item)?, to),
            Doing::Delete { item } => return self.delete(item),
            Doing::Restore { key, to, .. } => core.restore(key, to.as_deref()),
            Doing::EmptyBin => core.empty_bin(),
        };
        Ok(Ended { job, in_bin: None })
    }

    /// Looks into the bin before and after, as the answer of the server does not say where it went.
    /// Without both looks there is no Undo, and it is deleted all the same.
    fn delete(&self, item: &Item) -> Result<Ended, String> {
        let first_page = || attempt(|| self.core.recycle(None))?.ok();
        let id = self.id(item)?;
        let before = first_page();
        let job = self.core.delete(id);
        let before = before.filter(|_| job.state == JobState::Done);
        let in_bin = before.and_then(|before| {
            let after = first_page()?;
            found_in_bin(&before.items, &after.items, &item.path)
        });
        Ok(Ended { job, in_bin })
    }

    /// The core forgets the files when it does not take them.
    fn upload(&self, ask: &SendAsk) -> Result<Sent, String> {
        let core = &self.core;
        let drop = match ask.files() {
            Files::Paths(paths) => attempt(|| core.add_files(paths.clone())).flatten(),
            Files::Drop(drop) => Some(*drop),
        };
        let drop = drop.ok_or_else(|| ask.failed())?;
        let upload = || core.upload(drop, ask.folder(), ask.many(), ask.packages());
        let answer = attempt(upload).unwrap_or_else(|| Err(ask.failed()));
        if answer.is_err() {
            attempt(|| core.cancel_drop(drop));
        }
        answer.map(|ask| Sent { drop, ask })
    }

    /// The account goes also when the core cannot say which one is next: then there is none.
    fn hear(&self, event: LibraryEvent) {
        let account = match &event {
            LibraryEvent::Relist { .. } => attempt(|| self.core.account()).flatten(),
            LibraryEvent::Job { job } => {
                self.fonts([job.label.as_str()].into_iter());
                None
            }
            _ => None,
        };
        if let Some(heard) = Heard::of(event, account.as_deref()) {
            self.say(Finding::Heard(heard));
        }
    }

    fn say(&self, found: Finding) {
        if self.answer.send(FileAnswer(found)).is_ok() {
            self.ctx.request_repaint_of(self.viewport);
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
