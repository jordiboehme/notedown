//! The jobs and the bin together with an open window.

use notedown_app_core::library::{Job, LibraryError, RecycleItem, RecyclePage};
use notedown_app_model::bin::{BinPage, Question};
use notedown_app_model::file_command::{BinAsk, FileCommand};
use notedown_app_model::jobs::AskChoice;
use notedown_app_model::library::Library;
use notedown_app_model::names::End;
use notedown_app_model::place::At;
use notedown_app_model::work::{Heard, Work};

use super::office::{Office, said};
use super::places;
use super::window::{ACCOUNT, Window};

pub struct Both {
    pub o: Office,
    pub w: Window,
    /// What the core was asked for since the last look.
    pub log: Vec<String>,
}

impl Both {
    pub fn new() -> Self {
        let mut both = Self {
            o: Office::new(),
            w: Window::ready(),
            log: Vec::new(),
        };
        both.tell();
        both
    }

    /// With the bin shown, whose first page is asked for.
    pub fn in_bin() -> Self {
        let mut both = Self::new();
        both.w.act(|l| l.show(At::Bin));
        both.tell();
        assert_eq!(both.asked(), ["bin first"]);
        both
    }

    /// With these items in the bin and no more.
    pub fn with(items: &[RecycleItem]) -> Self {
        let mut both = Self::in_bin();
        both.page(items, None);
        both
    }

    /// As the window does in each frame.
    pub fn tell(&mut self) {
        let told = self.o.work.tell(Some(&mut self.w.library));
        self.w.run(told.library);
        self.log.extend(told.files.iter().map(said));
        self.o.held.extend(told.files);
    }

    pub fn act(&mut self, act: impl FnOnce(&mut Work) -> Vec<FileCommand>) {
        let asked = self.o.act(act);
        self.log.extend(asked);
        self.tell();
    }

    pub fn asked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    pub fn recycle(&mut self) {
        let now = self.o.now;
        self.act(|w| w.heard(Heard::Recycle, now));
    }

    pub fn hear(&mut self, job: Job) {
        let asked = self.o.hear(job);
        self.log.extend(asked);
        self.tell();
    }

    /// The library binds again, for the window and for the app.
    pub fn relist(&mut self, leave: bool) {
        self.binds(leave, ACCOUNT);
    }

    pub fn binds(&mut self, leave: bool, account: &str) {
        let generation = self.o.generation.max(self.w.generation) + 1;
        self.w.generation = generation;
        self.w.hears(generation, leave, account);
        self.tell();
        self.o.generation = generation;
        let asked = self.o.binds(generation, leave, account);
        self.log.extend(asked);
        self.tell();
    }

    /// Types this name for a new folder in the shown one.
    pub fn makes(&mut self, name: &str) {
        self.w.act(Library::begin_new_folder);
        self.w.types(name);
        self.w.library.end_name(End::Return);
        self.tell();
    }

    /// The question before Empty.
    pub fn question(&self) -> Option<Question> {
        self.o.work.bin.question().cloned()
    }

    /// Empty, and this answer to its question.
    pub fn empties(&mut self, choice: AskChoice) {
        self.o.work.ask_empty();
        let question = self.question().expect("a question");
        self.act(|w| w.answer_empty(&question, choice));
    }

    /// The change that waits longest ends: its event, and then its answer.
    pub fn ends(&mut self, job: Job, in_bin: Option<&str>) {
        self.hear(job.clone());
        self.answer(job, in_bin);
    }

    pub fn answer(&mut self, job: Job, in_bin: Option<&str>) {
        let asked = self.o.answer(job, in_bin);
        self.log.extend(asked);
        self.tell();
    }

    /// The call of the bin that waits longest.
    pub fn bin_ask(&mut self) -> BinAsk {
        let is_bin = |command: &FileCommand| matches!(command, FileCommand::ListBin(_));
        let at = self.o.held.iter().position(is_bin).expect("a page");
        match self.o.held.remove(at) {
            FileCommand::ListBin(ask) => ask,
            _ => unreachable!(),
        }
    }

    pub fn page(&mut self, items: &[RecycleItem], next: Option<&str>) {
        let ask = self.bin_ask();
        self.page_for(ask, items, next);
    }

    pub fn page_for(&mut self, ask: BinAsk, items: &[RecycleItem], next: Option<&str>) {
        let page = RecyclePage {
            items: items.to_vec(),
            next: next.map(str::to_owned),
        };
        let page = BinPage::new(&ask, page, &places);
        self.act(|w| w.bin_listed(ask, Ok(page)));
    }

    pub fn page_fails(&mut self, why: LibraryError) {
        let ask = self.bin_ask();
        self.act(|w| w.bin_listed(ask, Err(why)));
    }
}
