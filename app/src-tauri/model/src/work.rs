//! What is done with files: the jobs, the questions about them and the recycle bin.
//!
//! There is one [`Work`] for the app. It lives longer than a window of the library, so a question waits
//! and an upload goes on when the window closes.
//!
//! - What the user does and what the core answers come in here, and [`FileCommand`]s come out.
//! - What the core tells comes in with [`Work::heard`], also while no window is open.
//! - After each of these, and in each frame, [`Work::tell`] brings the open window in line: the list
//!   follows a rename, the bin has its rows. It costs nothing when nothing changed.
//!
//! Another account ends all of it. What was asked for the old one is still answered, and that answer
//! says nothing: names are private.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use notedown_app_core::library::{Ask, Job, JobKind, JobState, LibraryError, LibraryEvent};

use crate::actions::Item;
use crate::bin::{Bin, BinPage};
use crate::command::{Binding, Command, Run};
use crate::drag::file_target;
use crate::file_command::{
    BinAsk, ChangeAsk, Doing, DownloadAsk, Ended, FileCommand, Files, Of, PressAsk, RevealAsk,
    SendAsk, Sent,
};
use crate::jobs::{AskChoice, InBin, JobAction, Jobs, Press, Waiting};
use crate::library::{Library, Named};
use crate::place::Change;
use crate::text::{ERROR, one_line, silent};

/// An event of the core about files.
#[derive(Clone, PartialEq, Eq)]
pub enum Heard {
    Job(Job),
    /// The bin changed.
    Recycle,
    Relist {
        /// The account changed.
        leave: bool,
        /// Whose library it is now, as for [`Work::new`].
        account: Option<String>,
    },
}

/// Without names.
impl std::fmt::Debug for Heard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Job(_) => "Job(..)",
            Self::Recycle => "Recycle",
            Self::Relist { .. } => "Relist(..)",
        })
    }
}

impl Heard {
    /// `None` for what is not about files. `account` is the one of the config now.
    pub fn of(event: LibraryEvent, account: Option<&str>) -> Option<Self> {
        Some(match event {
            LibraryEvent::Job { job } => Self::Job(job),
            LibraryEvent::Recycle => Self::Recycle,
            LibraryEvent::Relist { leave, .. } => Self::Relist {
                leave,
                account: account.map(str::to_owned),
            },
            // The window has the paths of a drop itself.
            LibraryEvent::Drop { .. } | LibraryEvent::State(_) | LibraryEvent::Folder { .. } => {
                return None;
            }
        })
    }
}

/// What is to do after [`Work::tell`].
#[derive(Debug, Default)]
#[must_use = "both need to run"]
pub struct Told {
    /// For the worker of the window.
    pub library: Vec<Command>,
    /// For the worker of the app.
    pub files: Vec<FileCommand>,
}

/// The jobs and the recycle bin of the app.
pub struct Work {
    /// Whose library it is.
    account: Option<String>,
    of: Of,
    pub jobs: Jobs,
    pub bin: Bin,
    /// The changes that run, so that no key or click starts one twice.
    running: HashMap<Run, Doing>,
    /// The changes of the account of before that still run.
    left: HashSet<Run>,
    notice: Option<String>,
    /// What the window does not know yet.
    news: Vec<News>,
    /// The bin that the window has.
    told_bin: Option<(Binding, u64)>,
}

/// What a change means for the window.
enum News {
    Follow(Change),
    Restored {
        from: String,
        to: String,
    },
    /// A new folder.
    Made(String),
}

silent!(Work);

impl Work {
    /// `account` as for `Library::new`.
    pub fn new(account: Option<&str>) -> Self {
        Self {
            account: account.map(str::to_owned),
            of: Of::new(),
            jobs: Jobs::default(),
            bin: Bin::default(),
            running: HashMap::new(),
            left: HashSet::new(),
            notice: None,
            news: Vec::new(),
            told_bin: None,
        }
    }

    // The core tells something.

    pub fn heard(&mut self, heard: Heard, now_ms: u64) -> Vec<FileCommand> {
        match heard {
            Heard::Job(job) => self.heard_job(job, now_ms),
            Heard::Recycle => {
                self.bin.is_old();
                Vec::new()
            }
            Heard::Relist { leave, account } => {
                self.account = account;
                self.of.binding = Run::next();
                if leave {
                    self.leave();
                } else {
                    self.jobs.relist();
                    self.bin.relist();
                }
                Vec::new()
            }
        }
    }

    fn leave(&mut self) {
        self.of = Of::new();
        self.left.extend(self.running.drain().map(|(run, _)| run));
        self.jobs.leave();
        self.bin.leave();
        self.news.clear();
        self.notice = None;
    }

    fn heard_job(&mut self, job: Job, now_ms: u64) -> Vec<FileCommand> {
        // The first word of a change can come after the word about the new account.
        let is_unsure = !self.left.is_empty() && job.kind == JobKind::Change;
        let (id, state) = (job.id, job.state);
        let answer = self.jobs.heard(job, is_unsure, now_ms);
        if (state == JobState::Failed || self.jobs.is_over(id))
            && let Some(key) = self.bin.asked_by(id).map(str::to_owned)
        {
            self.bin.end(&key);
        }
        self.pressed_all(answer)
    }

    // The window.

    /// Takes the rows away that are over, at [`Work::next_change_ms`].
    pub fn tick(&mut self, now_ms: u64) {
        self.jobs.tick(now_ms);
    }

    pub fn next_change_ms(&mut self) -> Option<u64> {
        self.jobs.next_change_ms()
    }

    /// What went wrong and has no row, until a window takes it.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    fn say(&mut self, why: &str) {
        self.notice = Some(one_line(why, ERROR)).filter(|text| !text.is_empty());
    }

    /// Brings the open window in line, `None` without one. Say it after everything that this was told
    /// and in each frame.
    ///
    /// The library and this hear of another account one after the other. In between nothing goes from
    /// one to the other.
    pub fn tell(&mut self, library: Option<&mut Library>) -> Told {
        let mut told = Told::default();
        let Some(library) = library else {
            // The next window reads all anew.
            self.news.clear();
            self.bin.is_old();
            return told;
        };
        if library.account() != self.account.as_deref() {
            return told;
        }
        if let Some(why) = self.notice.take() {
            library.say(why);
        }
        for news in std::mem::take(&mut self.news) {
            told.library.extend(match news {
                News::Follow(change) => library.follow(&change),
                News::Restored { from, to } => library.restored(&from, &to),
                News::Made(path) => library.made_folder(&path),
            });
        }
        let is_shown = library.shows_bin();
        if !is_shown || library.take_bin_again() {
            self.bin.is_old();
        }
        if is_shown {
            told.files
                .extend(self.bin.first().map(FileCommand::ListBin));
        }
        let now = (library.binding(), self.bin.version());
        if self.told_bin != Some(now) {
            self.told_bin = Some(now);
            told.library
                .extend(library.bin_changed(now.0, self.bin.now()));
        }
        if is_shown && library.wants_more_of_bin() {
            told.files.extend(self.bin.more().map(FileCommand::ListBin));
        }
        told
    }

    // Changes.

    fn change(&mut self, what: Doing) -> Vec<FileCommand> {
        if self.running.values().any(|running| *running == what) {
            return Vec::new();
        }
        let run = Run::next();
        self.running.insert(run, what.clone());
        let of = self.of;
        vec![FileCommand::Change(ChangeAsk { of, run, what })]
    }

    /// What `Library::end_name` gave.
    pub fn name(&mut self, named: Named) -> Vec<FileCommand> {
        match named {
            Named::Rename { item, name } => self.rename(&item, &name),
            Named::NewFolder { parent, name } => self.new_folder(&parent, &name),
        }
    }

    pub fn new_folder(&mut self, parent: &str, name: &str) -> Vec<FileCommand> {
        self.change(Doing::NewFolder {
            parent: parent.to_owned(),
            name: name.to_owned(),
        })
    }

    pub fn rename(&mut self, item: &Item, name: &str) -> Vec<FileCommand> {
        self.change(Doing::Rename {
            item: item.clone(),
            name: name.to_owned(),
        })
    }

    pub fn move_to(&mut self, item: &Item, to: &str) -> Vec<FileCommand> {
        self.change(Doing::Move {
            item: item.clone(),
            to: to.to_owned(),
        })
    }

    /// Moves something to the bin. No question: its row has an "Undo" when the bin can say which item
    /// it is.
    pub fn delete(&mut self, item: &Item) -> Vec<FileCommand> {
        self.change(Doing::Delete { item: item.clone() })
    }

    /// The answer to [`FileCommand::Change`].
    pub fn changed(
        &mut self,
        ask: ChangeAsk,
        answer: Result<Ended, String>,
        now_ms: u64,
    ) -> Vec<FileCommand> {
        if self.left.remove(&ask.run) {
            if let Ok(ended) = &answer {
                self.jobs.forget(ended.job.id);
            }
            if self.left.is_empty() {
                self.jobs.is_sure(|_| true);
            }
            return Vec::new();
        }
        self.running.remove(&ask.run);
        let (job, in_bin) = match answer {
            Ok(Ended { job, in_bin }) => (job, in_bin),
            Err(why) => {
                self.say(&why);
                self.did_not_work(&ask.what);
                return Vec::new();
            }
        };
        self.jobs.heard(job.clone(), false, now_ms);
        self.jobs.is_sure(|other| other == job.id);
        match job.state {
            JobState::Done => self.did(ask.what, job, in_bin),
            // It can be over already: its end can come before this.
            JobState::Asking if !self.jobs.is_over(job.id) => {
                if let Doing::Restore { key, .. } = &ask.what {
                    self.bin.asks(key, &job);
                }
            }
            JobState::Failed => self.did_not_work(&ask.what),
            _ => match &ask.what {
                Doing::Restore { key, .. } => {
                    self.bin.end(key);
                }
                Doing::EmptyBin => self.did_not_work(&ask.what),
                _ => {}
            },
        }
        Vec::new()
    }

    /// A change is made: the window follows it.
    fn did(&mut self, what: Doing, job: Job, in_bin: Option<String>) {
        let news = match (what, job.result) {
            (Doing::NewFolder { .. }, Some(path)) => News::Made(path),
            (Doing::Rename { item, .. } | Doing::Move { item, .. }, Some(to)) => {
                News::Follow(Change {
                    from: item.path,
                    to: Some(to),
                })
            }
            (Doing::Delete { item }, _) => {
                if let Some(key) = in_bin {
                    let path = item.path.clone();
                    self.jobs.can_undo(job.id, InBin { key, path });
                }
                News::Follow(Change {
                    from: item.path,
                    to: None,
                })
            }
            (Doing::Restore { key, from, .. }, to) => {
                self.bin.end(&key);
                let to = to.unwrap_or_else(|| from.clone());
                News::Restored { from, to }
            }
            (Doing::EmptyBin, _) => return self.bin.emptied(),
            // Without the new path nobody can follow it. The events of the core bring it.
            _ => return,
        };
        self.news.push(news);
    }

    /// The bin can be another one than it seems.
    fn did_not_work(&mut self, what: &Doing) {
        match what {
            Doing::Restore { key, .. } => {
                self.bin.end(key);
            }
            Doing::EmptyBin => self.bin.emptied(),
            _ => return,
        }
        self.bin.is_old();
    }

    // Uploads and downloads.

    pub fn download(&mut self, item: &Item) -> Vec<FileCommand> {
        let (of, item) = (self.of, item.clone());
        vec![FileCommand::Download(DownloadAsk { of, item })]
    }

    /// The answer to [`FileCommand::Download`]. The job itself comes as an event.
    pub fn downloaded(&mut self, ask: DownloadAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        self.failed(ask.of, answer)
    }

    /// Files from a drop or from the dialog for the folder `over`. `None` when none is below them.
    pub fn add_files(&mut self, paths: Vec<PathBuf>, over: Option<&str>) -> Vec<FileCommand> {
        if paths.is_empty() {
            return Vec::new();
        }
        match file_target(over) {
            Ok(folder) => {
                let folder = folder.to_owned();
                self.send(Files::Paths(paths), folder, false, None)
            }
            Err(why) => {
                self.say(why);
                Vec::new()
            }
        }
    }

    fn send(
        &self,
        files: Files,
        folder: String,
        many: bool,
        packages: Option<bool>,
    ) -> Vec<FileCommand> {
        vec![FileCommand::Upload(SendAsk {
            of: self.of,
            files,
            folder,
            many,
            packages,
        })]
    }

    /// The answer to [`FileCommand::Upload`].
    pub fn uploaded(&mut self, ask: SendAsk, answer: Result<Sent, String>) -> Vec<FileCommand> {
        match answer {
            // A new binding forgot the drop, so nobody can answer its question.
            Ok(sent) if ask.of == self.of => {
                if let Some(question) = sent.ask {
                    self.jobs.asks(Waiting {
                        drop: sent.drop,
                        folder: ask.folder,
                        many: ask.many,
                        packages: ask.packages,
                        ask: question,
                    });
                }
                Vec::new()
            }
            Ok(_) => Vec::new(),
            Err(why) => self.failed(ask.of, Err(why)),
        }
    }

    /// The answer to [`Jobs::question`].
    pub fn answer_upload(&mut self, drop: u64, choice: AskChoice) -> Vec<FileCommand> {
        let Some(asked) = self.jobs.answer_drop(drop) else {
            return Vec::new();
        };
        let (many, packages) = match (choice, asked.ask.ask) {
            (AskChoice::Cancel, _) => return vec![FileCommand::CancelDrop { drop }],
            (choice, Ask::Packages) => (asked.many, Some(choice == AskChoice::Yes)),
            (AskChoice::Yes, Ask::Many) => (true, asked.packages),
            // No button says this.
            (AskChoice::No, Ask::Many) => return vec![FileCommand::CancelDrop { drop }],
        };
        self.send(Files::Drop(drop), asked.folder, many, packages)
    }

    // The buttons of the jobs.

    /// A button of a job. `for_all` is the box [`crate::jobs::FOR_ALL`].
    pub fn press(&mut self, job: u64, action: JobAction, for_all: bool) -> Vec<FileCommand> {
        let pressed = self.jobs.press(job, action, for_all);
        self.pressed_all(pressed)
    }

    /// "Retry all" of a drop.
    pub fn retry_all(&mut self, drop: u64) -> Vec<FileCommand> {
        let pressed = self.jobs.retry_all(drop);
        self.pressed_all(pressed)
    }

    /// "Cancel all" of a drop.
    pub fn cancel_all(&mut self, drop: u64) -> Vec<FileCommand> {
        let has = self.jobs.has_drop(drop);
        has.then_some(FileCommand::CancelDrop { drop })
            .into_iter()
            .collect()
    }

    fn pressed_all(&mut self, pressed: impl IntoIterator<Item = Press>) -> Vec<FileCommand> {
        let of = self.of;
        let mut commands = Vec::new();
        for press in pressed {
            commands.push(match press {
                Press::Answer(job, choice) => FileCommand::Answer(PressAsk { of, job }, choice),
                Press::Retry(job) => FileCommand::Retry(PressAsk { of, job }),
                Press::Cancel(job) => FileCommand::Cancel { job },
                Press::Reveal(path) => FileCommand::Reveal(RevealAsk { of, path }),
                Press::Restore(in_bin) => {
                    commands.extend(self.restore_from(in_bin.key, in_bin.path));
                    continue;
                }
            });
        }
        commands
    }

    /// The answer to [`FileCommand::Answer`] and [`FileCommand::Retry`].
    pub fn pressed(&mut self, ask: PressAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        if let Err(why) = &answer
            && ask.of.account == self.of.account
        {
            self.jobs.refused(ask.job, why);
        }
        self.failed(ask.of, answer)
    }

    /// The answer to [`FileCommand::Reveal`].
    pub fn revealed(&mut self, ask: RevealAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        self.failed(ask.of, answer)
    }

    /// Tells why something failed, unless it was for the account of before.
    fn failed(&mut self, of: Of, answer: Result<(), String>) -> Vec<FileCommand> {
        if let Err(why) = answer
            && of.account == self.of.account
        {
            self.say(&why);
        }
        Vec::new()
    }

    // The recycle bin.

    /// "Restore" of an item of the bin.
    pub fn restore(&mut self, key: &str) -> Vec<FileCommand> {
        let path = self.bin.path_of(key).map(str::to_owned);
        match path.filter(|_| !self.bin.is_emptying()) {
            Some(path) => self.restore_from(key.to_owned(), path),
            None => Vec::new(),
        }
    }

    fn restore_from(&mut self, key: String, from: String) -> Vec<FileCommand> {
        if !self.bin.begin(&key, &from) {
            return Vec::new();
        }
        let to = None;
        self.change(Doing::Restore { key, from, to })
    }

    /// "Restore" or Return in the field of a restore that asks for another name.
    pub fn name_restored(&mut self, key: &str) -> Vec<FileCommand> {
        match self.bin.named(key) {
            Some((from, to)) => self.change(Doing::Restore {
                key: key.to_owned(),
                from,
                to: Some(to),
            }),
            None => Vec::new(),
        }
    }

    /// "Cancel" or Escape there.
    pub fn cancel_restore(&mut self, key: &str) -> Vec<FileCommand> {
        if self.bin.restoring(key).is_none_or(|one| one.is_busy()) {
            return Vec::new();
        }
        match self.bin.end(key) {
            Some(job) => self.press(job, JobAction::Cancel, false),
            None => Vec::new(),
        }
    }

    /// "Empty Recycle Bin": asks first, see [`Bin::question`].
    pub fn ask_empty(&mut self) {
        self.bin.ask_empty();
    }

    /// The answer to the question. It counts once.
    pub fn answer_empty(&mut self, yes: bool) -> Vec<FileCommand> {
        if self.bin.answer_empty(yes) {
            self.change(Doing::EmptyBin)
        } else {
            Vec::new()
        }
    }

    /// The answer to [`FileCommand::ListBin`].
    pub fn bin_listed(
        &mut self,
        ask: BinAsk,
        answer: Result<BinPage, LibraryError>,
    ) -> Vec<FileCommand> {
        self.bin.listed(&ask, answer);
        Vec::new()
    }
}
