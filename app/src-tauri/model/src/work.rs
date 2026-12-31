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
//!
//! Everything belongs to a binding of the library, by its number: what is done is done in the binding
//! that the user saw, and the core does nothing in another one. The numbers only grow, so what has a
//! lower one than the first of this account is of another account, in whatever order things come.
//!
//! Of the changes of one thing, or of a folder above it, one runs at a time. The next ones wait here,
//! with a row.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

use notedown_app_core::library::{self as core, Ask, Job, JobState, LibraryError, LibraryEvent};
use notedown_app_core::page_image::SAVE_OPEN;
use notedown_app_core::review::{pdf::file_name, title_of};

use crate::actions::{FolderAt, Item};
use crate::bin::{Bin, BinPage, Question};
use crate::command::{Binding, Command, Run};
use crate::drag::file_target;
use crate::file_command::{
    BinAsk, CHANGED, ChangeAsk, Doing, DownloadAsk, Ended, EntryAsk, FileCommand, Files, GONE,
    LookAsk, PdfAsk, PressAsk, RevealAsk, SendAsk, Sent,
};
use crate::jobs::{AskChoice, InBin, JobAction, Jobs, Press, Waiting};
use crate::library::{Library, Named};
use crate::paths::note_title;
use crate::pdfs::{Pdf, PdfPlace, SAVES};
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
        binding: core::Binding,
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
    /// `None` for what is not about files. It copies nothing else: a folder can have thousands of
    /// entries.
    pub fn of(event: &LibraryEvent) -> Option<Self> {
        Some(match event {
            LibraryEvent::Job { job } => Self::Job(job.clone()),
            LibraryEvent::Recycle => Self::Recycle,
            LibraryEvent::Relist { leave, binding } => Self::Relist {
                leave: *leave,
                binding: binding.clone(),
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
    /// The binding of the library, and the first one of this account.
    generation: u64,
    since: u64,
    pub jobs: Jobs,
    pub bin: Bin,
    /// The changes that run, so that no key or click starts one twice.
    running: HashMap<Run, Asked>,
    /// Those that wait for one that runs or that waits longer.
    waiting: Vec<Queued>,
    downloads: Vec<Loading>,
    /// How many uploads the core got and did not answer.
    sending: usize,
    /// The notes that are saved as a PDF now, and the one whose dialog is open.
    pdfs: Vec<Pdf>,
    notice: Option<String>,
    /// The notes that were not saved as a PDF. A window says one after the other, because each has to be
    /// tried again.
    unsaved: VecDeque<String>,
    /// What the window was told last while `unsaved` was in use.
    said: Option<String>,
    /// What the window does not know yet.
    news: Vec<News>,
    /// The bin that the window has.
    told_bin: Option<(Binding, u64)>,
}

/// A change, with the binding that it is for.
struct Asked {
    generation: u64,
    what: Doing,
}

struct Queued {
    /// The number of its row.
    row: u64,
    asked: Asked,
}

struct Loading {
    item: Item,
    /// `None` until the core gave it a number.
    job: Option<u64>,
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
            generation: 0,
            since: 0,
            jobs: Jobs::default(),
            bin: Bin::default(),
            running: HashMap::new(),
            waiting: Vec::new(),
            downloads: Vec::new(),
            sending: 0,
            pdfs: Vec::new(),
            notice: None,
            unsaved: VecDeque::new(),
            said: None,
            news: Vec::new(),
            told_bin: None,
        }
    }

    // The core tells something.

    #[must_use = "run them"]
    pub fn heard(&mut self, heard: Heard, now_ms: u64) -> Vec<FileCommand> {
        match heard {
            Heard::Job(job) => self.heard_job(job, now_ms),
            Heard::Recycle => {
                self.bin.is_old();
                Vec::new()
            }
            Heard::Relist { leave, binding } => self.relist(leave, binding),
        }
    }

    fn relist(&mut self, leave: bool, binding: core::Binding) -> Vec<FileCommand> {
        if binding.generation < self.generation {
            return Vec::new();
        }
        // After a binding that failed the core does not know that the account is another one.
        let leave = leave || binding.account != self.account;
        self.generation = binding.generation;
        self.account = binding.account;
        if leave {
            self.leave();
            return Vec::new();
        }
        // A note whose dialog is open is saved in the new binding. The core says what comes of the others.
        for one in self.pdfs.iter_mut().filter(|one| one.dialog.is_some()) {
            one.item.goes_on_in(self.generation);
        }
        self.jobs.relist(self.generation);
        self.bin.relist(self.generation);
        let is_late = |one: &mut Queued| one.asked.generation < binding.generation;
        for one in self.waiting.extract_if(.., is_late).collect::<Vec<_>>() {
            self.give_up(one, JobState::Cancelled, Some(CHANGED));
        }
        self.start_waiting()
    }

    fn leave(&mut self) {
        let since = self.generation;
        self.since = since;
        self.running.retain(|_, one| one.generation >= since);
        self.waiting.retain(|one| one.asked.generation >= since);
        self.downloads.retain(|one| one.item.generation >= since);
        self.pdfs.retain(|one| one.item.generation >= since);
        self.jobs.leave(since);
        self.bin.leave(since);
        self.news.clear();
        self.notice = None;
        self.unsaved.clear();
        self.said = None;
        self.bin_moves();
    }

    /// Whether something of this binding may be done. Says it when not.
    fn is_in_time(&mut self, generation: u64) -> bool {
        let is_it = generation >= self.generation;
        if !is_it {
            self.say(CHANGED);
        }
        is_it
    }

    fn heard_job(&mut self, job: Job, now_ms: u64) -> Vec<FileCommand> {
        if job.generation < self.since {
            return Vec::new();
        }
        let (id, state) = (job.id, job.state);
        let answer = self.jobs.heard(job, now_ms);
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

    /// Say it in each frame. While the rows of the bin show, they ask for the names of their restores, and
    /// the jobs say nothing of these.
    pub fn shows_bin(&mut self, shows: bool) {
        let mut in_rows = Vec::new();
        if shows {
            let bin = &self.bin;
            // Until the bin knows of the question its row says that it is busy.
            let has_row = |key| bin.path_of(key).is_some();
            let asks = |job: &u64| bin.asked_by(*job).is_none_or(has_row);
            in_rows.extend(self.jobs.name_asked().filter(asks));
        }
        self.jobs.asked_elsewhere(&in_rows);
    }

    /// Whether something would be cut off when the app ends now: an upload, a download, a change or a
    /// note on its way into a PDF. A dialog or a question before its beginning is none of them.
    pub fn is_busy(&self) -> bool {
        let is_loading = |one: &Loading| one.job.is_none();
        let is_saved = |one: &Pdf| one.dialog.is_none();
        self.sending > 0
            || self.jobs.is_busy()
            || !self.running.is_empty()
            || !self.waiting.is_empty()
            || self.downloads.iter().any(is_loading)
            || self.pdfs.iter().any(is_saved)
    }

    /// What went wrong and has no row, until a window takes it.
    pub fn notice(&self) -> Option<&str> {
        let first = || self.unsaved.front().map(String::as_str);
        self.notice.as_deref().or_else(first)
    }

    fn say(&mut self, why: &str) {
        self.notice = Some(one_line(why, ERROR)).filter(|text| !text.is_empty());
    }

    /// Brings the open window in line, `None` without one. Say it after everything that this was told
    /// and in each frame.
    ///
    /// The library and this hear of another account one after the other. In between nothing goes from
    /// one to the other. The names that were typed in the window come in here.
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
        for news in std::mem::take(&mut self.news) {
            told.library.extend(match news {
                News::Follow(change) => library.follow(&change),
                News::Restored { from, to } => library.restored(&from, &to),
                News::Made(path) => library.made_folder(&path),
            });
        }
        if library.generation() >= self.generation {
            for named in library.take_named() {
                told.files.extend(self.name(named));
            }
            if let Some(item) = library.named_item() {
                told.files.extend(self.look_up(item));
            }
        }
        // After the names: there can be no other frame soon.
        self.says(library);
        self.pdfs.retain(|one| !one.is_cancelled());
        let (asks, runs): (Vec<_>, Vec<_>) = self.pdfs.iter().partition(|one| one.dialog.is_some());
        library.asks_pdf(!asks.is_empty());
        library.saves_pdfs(runs.iter().map(|one| one.item.path.as_str()));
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

    /// What went wrong. One more note that was not saved waits until the user closed the one before.
    fn says(&mut self, library: &mut Library) {
        if let Some(why) = self.notice.take() {
            self.said = (!self.unsaved.is_empty()).then(|| why.clone());
            library.say(why);
            return;
        }
        if self.said.is_some() && library.notice() == self.said.as_deref() {
            return;
        }
        self.said = self.unsaved.pop_front();
        if let Some(why) = &self.said {
            library.say(why.clone());
        }
    }

    // Changes.

    fn change(&mut self, generation: u64, what: Doing) -> Vec<FileCommand> {
        if !self.is_in_time(generation) || self.changes().any(|one| *one == what) {
            return Vec::new();
        }
        let asked = Asked { generation, what };
        // First, because a look can have seen what the change before it did to the path.
        if self.changes().any(|one| one.meets(&asked.what)) {
            let row = self.jobs.waits(asked.what.label(), generation);
            self.waiting.push(Queued { row, asked });
            self.bin_moves();
            return Vec::new();
        }
        if let Some(gone) = asked.what.gone() {
            self.say(gone);
            return Vec::new();
        }
        vec![self.start(asked)]
    }

    /// The changes that run and those that wait.
    fn changes(&self) -> impl Iterator<Item = &Doing> {
        let running = self.running.values();
        let waiting = self.waiting.iter().map(|one| &one.asked);
        running.chain(waiting).map(|one| &one.what)
    }

    fn start(&mut self, Asked { generation, what }: Asked) -> FileCommand {
        let run = Run::next();
        let asked = Asked {
            generation,
            what: what.clone(),
        };
        self.running.insert(run, asked);
        self.bin_moves();
        FileCommand::Change(ChangeAsk {
            generation,
            run,
            what,
        })
    }

    /// Starts what has nothing to wait for any more.
    fn start_waiting(&mut self) -> Vec<FileCommand> {
        let mut commands = Vec::new();
        for one in std::mem::take(&mut self.waiting) {
            if self.changes().any(|before| before.meets(&one.asked.what)) {
                self.waiting.push(one);
            } else if let Some(gone) = one.asked.what.gone() {
                self.give_up(one, JobState::Failed, Some(gone));
            } else {
                // The core gives it a row of its own.
                self.jobs.forget(one.row);
                commands.push(self.start(one.asked));
            }
        }
        self.bin_moves();
        commands
    }

    /// A change that waited and is not made. It is not in the row of those that wait any more.
    fn give_up(&mut self, one: Queued, state: JobState, why: Option<&str>) {
        self.jobs.gave_up(one.row, state, why);
        self.frees_bin(&one.asked.what);
    }

    /// What waits follows a change that is made.
    fn waiting_follows(&mut self, change: &Change) {
        for mut one in std::mem::take(&mut self.waiting) {
            if one.asked.what.follow(change) {
                self.waiting.push(one);
            } else {
                self.give_up(one, JobState::Failed, Some(GONE));
            }
        }
    }

    fn bin_moves(&mut self) {
        let moves = self.changes().any(Doing::uses_bin);
        self.bin.moves(moves);
    }

    /// A name that was typed in the window.
    fn name(&mut self, named: Named) -> Vec<FileCommand> {
        match named {
            Named::Rename { item, name } => self.rename(&item, &name),
            Named::NewFolder { parent, name } => self.new_folder(&parent, &name),
        }
    }

    #[must_use = "run them"]
    pub fn new_folder(&mut self, parent: &FolderAt, name: &str) -> Vec<FileCommand> {
        let what = Doing::NewFolder {
            parent: parent.path.clone(),
            name: name.to_owned(),
        };
        self.change(parent.generation, what)
    }

    #[must_use = "run them"]
    pub fn rename(&mut self, item: &Item, name: &str) -> Vec<FileCommand> {
        let what = Doing::Rename {
            item: item.clone(),
            name: name.to_owned(),
        };
        self.change(item.generation, what)
    }

    #[must_use = "run them"]
    pub fn move_to(&mut self, item: &Item, to: &str) -> Vec<FileCommand> {
        let what = Doing::Move {
            item: item.clone(),
            to: to.to_owned(),
        };
        self.change(item.generation, what)
    }

    /// Moves something to the bin. No question: its row has an "Undo" when the bin can say which item
    /// it is.
    #[must_use = "run them"]
    pub fn delete(&mut self, item: &Item) -> Vec<FileCommand> {
        self.change(item.generation, Doing::Delete { item: item.clone() })
    }

    /// The answer to [`FileCommand::Change`].
    #[must_use = "run them"]
    pub fn changed(
        &mut self,
        ask: ChangeAsk,
        answer: Result<Ended, String>,
        now_ms: u64,
    ) -> Vec<FileCommand> {
        let Some(Asked { what, .. }) = self.running.remove(&ask.run) else {
            return Vec::new();
        };
        match answer {
            Ok(ended) => self.ended(what, ended, now_ms),
            Err(why) => {
                self.say(&why);
                self.did_not_work(&what);
            }
        }
        self.start_waiting()
    }

    fn ended(&mut self, what: Doing, Ended { job, looks }: Ended, now_ms: u64) {
        self.jobs.heard(job.clone(), now_ms);
        match job.state {
            JobState::Done => {
                if looks {
                    self.jobs.looks(job.id);
                }
                self.did(what, job);
            }
            // It can be over already: its end can come before this.
            JobState::Asking if !self.jobs.is_over(job.id) => {
                if let Doing::Restore { key, .. } = &what {
                    self.bin.asks(key, &job);
                }
            }
            _ => self.did_not_work(&what),
        }
    }

    /// The answer to a [`LookAsk`]: the key of what was deleted, when it is sure.
    #[must_use = "run them"]
    pub fn looked(&mut self, ask: LookAsk, key: Option<String>, now_ms: u64) -> Vec<FileCommand> {
        let in_bin = key.zip(ask.path).map(|(key, path)| InBin { key, path });
        if ask.generation >= self.since {
            self.jobs.looked(ask.job, in_bin, now_ms);
        }
        Vec::new()
    }

    /// A change is made: the window follows it.
    fn did(&mut self, what: Doing, job: Job) {
        let news = match (what, job.result) {
            (Doing::NewFolder { .. }, Some(path)) => News::Made(path),
            (Doing::Rename { item, .. } | Doing::Move { item, .. }, Some(to)) => {
                News::Follow(Change {
                    from: item.path,
                    to: Some(to),
                })
            }
            (Doing::Delete { item }, _) => {
                // The core tells it too, but maybe later than this.
                self.bin.is_old();
                News::Follow(Change {
                    from: item.path,
                    to: None,
                })
            }
            (Doing::Restore { key, from, .. }, to) => {
                self.bin.end(&key);
                self.bin.is_old();
                let to = to.unwrap_or_else(|| from.clone());
                News::Restored { from, to }
            }
            (Doing::EmptyBin, _) => return self.bin.emptied(),
            // Without the new path nobody can follow it. The events of the core bring it.
            _ => return,
        };
        if let News::Follow(change) = &news {
            self.waiting_follows(change);
            for save in &mut self.pdfs {
                // One that is deleted here goes on: the core has its pages, or says why not.
                save.item.follow(change);
            }
        }
        self.news.push(news);
    }

    /// Nobody knows how far it came, so the bin can be another one than it seems.
    fn did_not_work(&mut self, what: &Doing) {
        self.frees_bin(what);
        if what.uses_bin() {
            self.bin.is_old();
        }
    }

    /// What the change holds in the bin can be used again.
    fn frees_bin(&mut self, what: &Doing) {
        match what {
            Doing::Restore { key, .. } => {
                self.bin.end(key);
            }
            Doing::EmptyBin => self.bin.emptied(),
            _ => {}
        }
    }

    // The look for an id.

    /// Looks for the id of an item that a list shows without one. Say it when a menu or a dialog
    /// opens, with the item that is kept there; a field for a name does it by itself. An item with
    /// an id, or one that is looked for already, needs nothing.
    ///
    /// Its actions wait for nothing: until the answer is there they go by the path.
    #[must_use = "run them"]
    pub fn look_up(&mut self, item: &mut Item) -> Vec<FileCommand> {
        if item.id.is_some() || item.generation < self.generation || !item.look.begin() {
            return Vec::new();
        }
        let item = item.clone();
        vec![FileCommand::LookUp(EntryAsk { item })]
    }

    /// The answer to [`FileCommand::LookUp`]: the id, or none when there is no such file or folder.
    /// A look that failed says nothing.
    #[must_use = "run them"]
    pub fn looked_up(
        &mut self,
        ask: EntryAsk,
        answer: Result<Option<u64>, String>,
    ) -> Vec<FileCommand> {
        if let Ok(id) = answer
            && ask.item.generation >= self.generation
        {
            ask.item.look.answer(id);
        }
        Vec::new()
    }

    // Uploads and downloads.

    /// Loads a file. It is loaded once at a time, also after a double click.
    #[must_use = "run them"]
    pub fn download(&mut self, item: &Item) -> Vec<FileCommand> {
        if !self.is_in_time(item.generation) {
            return Vec::new();
        }
        if item.is_gone() {
            self.say(item.gone());
            return Vec::new();
        }
        let jobs = &self.jobs;
        self.downloads
            .retain(|one| one.job.is_none_or(|job| jobs.is_loading(job)));
        if self.downloads.iter().any(|one| one.item == *item) {
            return Vec::new();
        }
        let item = item.clone();
        self.downloads.push(Loading {
            item: item.clone(),
            job: None,
        });
        vec![FileCommand::Download(DownloadAsk { item })]
    }

    /// The answer to [`FileCommand::Download`]: the number of its job. The job itself comes as an
    /// event.
    #[must_use = "run them"]
    pub fn downloaded(
        &mut self,
        ask: DownloadAsk,
        answer: Result<u64, String>,
    ) -> Vec<FileCommand> {
        let mut downloads = self.downloads.iter_mut();
        if let Some(one) = downloads.find(|one| one.job.is_none() && one.item == ask.item) {
            one.job = answer.as_ref().ok().copied();
        }
        if answer.is_err() {
            self.downloads.retain(|one| one.item != ask.item);
        }
        self.failed(ask.item.generation, answer.map(|_| ()))
    }

    /// A note goes into a PDF: the question for the place. `None` when it is not to be saved now, and the
    /// window says why. Run the `files` before the dialog opens.
    pub fn ask_pdf(&mut self, mut item: Item, files: &mut Vec<FileCommand>) -> Option<PdfPlace> {
        if !self.is_in_time(item.generation) {
            return None;
        }
        self.pdfs.retain(|one| !one.is_cancelled());
        let is_same = |one: &Pdf| one.item.path == item.path;
        let why = if item.is_gone() {
            Some(item.gone())
        } else if self.pdfs.iter().any(|one| one.dialog.is_some()) {
            Some(SAVE_OPEN)
        } else {
            self.pdfs.iter().any(is_same).then_some(SAVES)
        };
        if let Some(why) = why {
            self.say(why);
            return None;
        }
        // The dialog can take long, and another note can come to this path.
        files.extend(self.look_up(&mut item));
        let run = Run::next();
        let (place, open) = PdfPlace::new(run, file_name(&title_of(&item.path)));
        self.pdfs.push(Pdf {
            run,
            item,
            dialog: Some(open),
        });
        Some(place)
    }

    /// The user picked the file `target` for it.
    #[must_use = "run them"]
    pub fn save_pdf(&mut self, place: PdfPlace, target: PathBuf) -> Vec<FileCommand> {
        let Some(at) = self.pdfs.iter().position(|one| one.run == place.run) else {
            // Another account came.
            self.say(CHANGED);
            return Vec::new();
        };
        let one = &mut self.pdfs[at];
        if one.item.is_gone() {
            let gone = one.item.gone();
            self.pdfs.remove(at);
            self.say(gone);
            return Vec::new();
        }
        one.dialog = None;
        vec![FileCommand::SavePdf(PdfAsk {
            run: one.run,
            item: one.item.clone(),
            target,
        })]
    }

    /// The answer to [`FileCommand::SavePdf`].
    #[must_use = "run them"]
    pub fn pdf_saved(&mut self, ask: PdfAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        // One of another account is not there any more, and its end says nothing.
        if let Some(at) = self.pdfs.iter().position(|one| one.run == ask.run) {
            let item = self.pdfs.remove(at).item;
            if let Err(why) = answer {
                let title = note_title(&item.path);
                let said = format!("\"{title}\" was not saved as a PDF. {why}");
                self.unsaved.push_back(one_line(&said, ERROR));
            }
        }
        Vec::new()
    }

    /// Files from a drop or from the dialog for the folder `over`. `None` when none is below them.
    #[must_use = "run them"]
    pub fn add_files(&mut self, paths: Vec<PathBuf>, over: Option<&FolderAt>) -> Vec<FileCommand> {
        if paths.is_empty() {
            return Vec::new();
        }
        let path = over.map(|folder| folder.path.as_str());
        match (file_target(path), over) {
            (Ok(_), Some(folder)) if self.is_in_time(folder.generation) => {
                self.send(Files::Paths(paths), folder.clone(), false, None)
            }
            (Err(why), _) => {
                self.say(why);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn send(
        &mut self,
        files: Files,
        folder: FolderAt,
        many: bool,
        packages: Option<bool>,
    ) -> Vec<FileCommand> {
        self.sending += 1;
        vec![FileCommand::Upload(SendAsk {
            files,
            folder,
            many,
            packages,
        })]
    }

    /// The answer to [`FileCommand::Upload`].
    #[must_use = "run them"]
    pub fn uploaded(&mut self, ask: SendAsk, answer: Result<Sent, String>) -> Vec<FileCommand> {
        self.sending = self.sending.saturating_sub(1);
        match answer {
            // A new binding forgot the drop, so nobody can answer its question.
            Ok(sent) if ask.folder.generation >= self.generation => {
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
            Err(why) => self.failed(ask.folder.generation, Err(why)),
        }
    }

    /// The answer to [`Jobs::question`].
    #[must_use = "run them"]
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
    #[must_use = "run them"]
    pub fn press(&mut self, job: u64, action: JobAction, for_all: bool) -> Vec<FileCommand> {
        let pressed = self.jobs.press(job, action, for_all);
        self.pressed_all(pressed)
    }

    /// "Retry all" of a drop.
    #[must_use = "run them"]
    pub fn retry_all(&mut self, drop: u64) -> Vec<FileCommand> {
        let pressed = self.jobs.retry_all(drop);
        self.pressed_all(pressed)
    }

    /// "Cancel all" of a drop.
    #[must_use = "run them"]
    pub fn cancel_all(&mut self, drop: u64) -> Vec<FileCommand> {
        let has = self.jobs.has_drop(drop);
        has.then_some(FileCommand::CancelDrop { drop })
            .into_iter()
            .collect()
    }

    fn pressed_all(&mut self, pressed: impl IntoIterator<Item = Press>) -> Vec<FileCommand> {
        let generation = self.generation;
        let mut commands = Vec::new();
        for press in pressed {
            commands.push(match press {
                Press::Answer(job, choice) => {
                    FileCommand::Answer(PressAsk { generation, job }, choice)
                }
                Press::Retry(job) => FileCommand::Retry(PressAsk { generation, job }),
                Press::Cancel(job) => {
                    let Some(at) = self.waiting.iter().position(|one| one.row == job) else {
                        commands.push(FileCommand::Cancel { job });
                        continue;
                    };
                    let one = self.waiting.remove(at);
                    self.give_up(one, JobState::Cancelled, None);
                    // Something else can have waited for it.
                    commands.extend(self.start_waiting());
                    continue;
                }
                Press::Reveal(path) => FileCommand::Reveal(RevealAsk { generation, path }),
                Press::Restore(in_bin) => {
                    commands.extend(self.restore_from(in_bin.key, in_bin.path));
                    continue;
                }
            });
        }
        commands
    }

    /// The answer to [`FileCommand::Answer`] and [`FileCommand::Retry`].
    #[must_use = "run them"]
    pub fn pressed(&mut self, ask: PressAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        if let Err(why) = &answer
            && ask.generation >= self.since
            && self.jobs.refused(ask.job, why)
        {
            return Vec::new();
        }
        self.failed(ask.generation, answer)
    }

    /// The answer to [`FileCommand::Reveal`].
    #[must_use = "run them"]
    pub fn revealed(&mut self, ask: RevealAsk, answer: Result<(), String>) -> Vec<FileCommand> {
        self.failed(ask.generation, answer)
    }

    /// Tells why something failed, unless it was for the account of before.
    fn failed(&mut self, generation: u64, answer: Result<(), String>) -> Vec<FileCommand> {
        if let Err(why) = answer
            && generation >= self.since
        {
            self.say(&why);
        }
        Vec::new()
    }

    // The recycle bin.

    /// "Restore" of an item of the bin.
    #[must_use = "run them"]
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
        self.change(self.generation, Doing::Restore { key, from, to })
    }

    /// "Restore" or Return in the field of a restore that asks for another name.
    #[must_use = "run them"]
    pub fn name_restored(&mut self, key: &str) -> Vec<FileCommand> {
        match self.bin.named(key) {
            Some((from, to)) => {
                let what = Doing::Restore {
                    key: key.to_owned(),
                    from,
                    to: Some(to),
                };
                self.change(self.generation, what)
            }
            None => Vec::new(),
        }
    }

    /// "Cancel" or Escape there.
    #[must_use = "run them"]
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

    /// The answer to this question, once. A question that ended has none any more.
    #[must_use = "run them"]
    pub fn answer_empty(&mut self, question: &Question, choice: AskChoice) -> Vec<FileCommand> {
        if self.bin.answer_empty(question, choice) {
            self.change(self.generation, Doing::EmptyBin)
        } else {
            Vec::new()
        }
    }

    /// The answer to [`FileCommand::ListBin`].
    #[must_use = "run them"]
    pub fn bin_listed(
        &mut self,
        ask: BinAsk,
        answer: Result<BinPage, LibraryError>,
    ) -> Vec<FileCommand> {
        self.bin.listed(&ask, answer);
        Vec::new()
    }
}
