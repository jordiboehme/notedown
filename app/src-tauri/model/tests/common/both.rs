//! The jobs and the bin together with an open window.

use notedown_app_core::library::{Job, LibraryError, RecycleItem, RecyclePage};
use notedown_app_model::bin::BinPage;
use notedown_app_model::file_command::{BinAsk, FileCommand};
use notedown_app_model::place::At;
use notedown_app_model::work::{Heard, Work};

use super::office::{Office, said};
use super::places;
use super::window::{ACCOUNT, Window, relist};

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
        let now = self.o.now;
        self.act(|w| w.heard(Heard::Job(job), now));
    }

    /// The library binds again, for the window and for the app.
    pub fn relist(&mut self, leave: bool) {
        self.w.act(|l| l.news(relist(leave)));
        self.tell();
        let (now, account) = (self.o.now, Some(ACCOUNT.to_owned()));
        self.act(|w| w.heard(Heard::Relist { leave, account }, now));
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
