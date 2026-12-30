//! The open note: its text page by page, and what stands above it.
//!
//! One [`Note`] is one opening. Another opening, also of the same note, is another `Note`, so an answer
//! for the one before never gets into it. Where the note is comes in with each call, because it can be
//! renamed while it is open.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;
use std::sync::Arc;

use notedown_app_core::notes::NOTE_GONE;
use notedown_app_core::review::{NOT_READ, NoteView, PageState, PageView, REVIEW_CLOSED};

use crate::command::{Command, OpenAsk, Run};
use crate::markdown::{self, Doc, LONGEST};
use crate::marks;
use crate::note_scroll::{self, Step};
use crate::page_images::{Of, PageImages, Sight};
use crate::place::{Block, Opening};
use crate::text::{ERROR, NAME, one_line, silent};

/// Width by height of a page of a Supernote, for a page that had no picture yet.
const PORTRAIT: f32 = 1404.0 / 1872.0;

/// Below a page that is longer than [`LONGEST`].
const LONG: &str = "This page is very long. Only its start is shown here.";
/// In how much of a block the found words are looked for, in bytes. This runs where the window is
/// drawn.
const LOOKED_AT: usize = 1 << 16;

/// The name of the page `index`, from 0: "Page 2 of 5".
pub fn page_name(index: usize, count: usize) -> String {
    format!("Page {} of {count}", index + 1)
}

/// The text of a page.
pub struct PageText {
    id: String,
    state: PageState,
    /// Its Markdown, line by line, and its parts by their ids.
    raw: Doc,
    blocks: Vec<(String, Range<usize>)>,
    /// The same to read.
    doc: Doc,
    is_cut: bool,
    landscape: bool,
}

impl PageText {
    /// Reads the Markdown of the page, which takes a while.
    fn new(page: PageView) -> Self {
        let mut source = String::new();
        let mut blocks = Vec::new();
        let with_text = page.blocks.into_iter();
        for block in with_text.filter(|block| !block.text.trim().is_empty()) {
            if !source.is_empty() {
                source.push_str("\n\n");
            }
            let start = source.len();
            source.push_str(&block.text);
            blocks.push((block.id, start..source.len()));
        }
        let is_cut = source.len() > LONGEST;
        source.truncate(source.floor_char_boundary(LONGEST));
        blocks.retain_mut(|(_, at)| {
            at.end = at.end.min(source.len());
            at.start < at.end
        });
        Self {
            id: page.page_id,
            state: page.state,
            doc: markdown::parse(&source),
            raw: markdown::raw(&source),
            blocks,
            is_cut,
            landscape: page.landscape,
        }
    }

    /// Without the blank ones.
    pub fn blocks(&self) -> impl Iterator<Item = (&str, &str)> {
        let blocks = self.blocks.iter();
        blocks.map(|(id, at)| (id.as_str(), &self.raw.text()[at.clone()]))
    }

    /// The text to read, or its Markdown.
    pub fn doc(&self, raw: bool) -> &Doc {
        if raw { &self.raw } else { &self.doc }
    }

    /// Why there is no text, or not all of it.
    pub fn line(&self) -> Option<&'static str> {
        match self.state {
            PageState::Done if self.blocks.is_empty() => Some("No text on this page."),
            PageState::Done => self.is_cut.then_some(LONG),
            PageState::Pending => Some("Waiting for the OCR."),
            PageState::Failed => Some("Notedown could not read this page."),
            PageState::Truncated => Some("The text of this page was cut short."),
        }
    }
}

/// A note as the core read it, ready for the window. Make it on the worker.
pub struct NoteRead {
    key: Option<String>,
    md5: Option<String>,
    title: String,
    catching_up: bool,
    pages: Vec<PageText>,
}

silent!(PageText, NoteRead, Note);

impl NoteRead {
    pub fn new(view: NoteView) -> Self {
        Self {
            pages: view.pages.into_iter().map(PageText::new).collect(),
            key: view.key,
            md5: view.md5,
            title: one_line(&view.title, NAME),
            catching_up: view.catching_up,
        }
    }

    pub fn pages(&self) -> &[PageText] {
        &self.pages
    }

    pub(crate) fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The text of all pages.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let pages = self.pages.iter();
        pages.flat_map(|page| page.blocks().map(|(_, text)| text))
    }

    pub(crate) fn has_text(&self) -> bool {
        self.texts().next().is_some()
    }

    fn is_same_text(&self, other: &Self) -> bool {
        let of = |read: &Self| read.pages.len();
        let mut pages = self.pages.iter().zip(&other.pages);
        of(self) == of(other)
            && pages
                .all(|(a, b)| a.id == b.id && a.blocks == b.blocks && a.raw.text() == b.raw.text())
    }

    fn has_same_lines(&self, other: &Self) -> bool {
        let lines = |read: &'_ Self| read.pages.iter().map(PageText::line).collect::<Vec<_>>();
        lines(self) == lines(other)
    }
}

/// Where the open note is now.
#[derive(Clone, Copy)]
pub(crate) struct Where<'a> {
    pub path: &'a str,
    /// Where the store has its text.
    pub stored: Option<&'a str>,
}

/// What a search found in the text.
#[derive(Clone)]
pub struct Found {
    pub page: usize,
    text: Marked,
    raw: Marked,
}

/// What has a mark in a [`Doc`].
#[derive(Clone, Default)]
pub struct Marked {
    /// The pieces, in their order.
    pub pieces: Vec<usize>,
    /// The words, as parts of the text, in their order.
    pub words: Vec<Range<usize>>,
}

impl Found {
    /// What is marked in the text to read, or in its Markdown.
    pub fn marked(&self, raw: bool) -> &Marked {
        if raw { &self.raw } else { &self.text }
    }
}

/// The block that a search found, with the words of the search as [`marks::words`] gives them.
#[derive(Clone)]
struct Hit {
    block: Block,
    words: HashSet<String>,
}

/// The place in the text that a search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub page: usize,
    /// Which one of [`PageText::blocks`]. `None` when it is gone.
    pub block: Option<usize>,
}

/// The one read that runs.
#[derive(Clone, Copy)]
struct Reading {
    run: Run,
    /// The number of [`Note::refresh`] when it began.
    since: u64,
}

/// See the module.
#[derive(Clone)]
pub struct Note {
    pub(crate) opening: Opening,
    read: Option<Arc<NoteRead>>,
    /// The path that `read` is of.
    read_at: String,
    /// Where the store had its text at the first read.
    stored_at: Option<String>,
    /// Another number for each other text.
    revision: u64,
    /// The same, also for each other line below a text.
    layout: u64,
    reading: Option<Reading>,
    /// Something changed while a read ran.
    again: bool,
    /// The core ended the last read, because the window was hidden.
    ended: bool,
    /// Why there is no text.
    error: Option<String>,
    /// Why the text is not the one of now.
    stale: Option<String>,
    /// The server had no note at this path.
    gone_at: Option<String>,
    /// The paths that the core has a review for.
    asked_at: BTreeSet<String>,
    /// The path for which the core knows how many pages there are now.
    counted_at: String,
    /// The pages that are tried again once the text is the one of now.
    again_pages: BTreeSet<usize>,
    images: PageImages,
    alone: Option<usize>,
    /// Where it was opened, until the user clicks in the text.
    hit: Option<Hit>,
    found: Option<Found>,
    target: Option<Target>,
    refreshes: u64,
}

impl Note {
    /// `query` is what stands in the search field.
    pub(crate) fn new(opening: Opening, hit: Option<Block>, query: &str) -> Self {
        let hit = hit.map(|block| Hit {
            block,
            words: marks::words(query)
                .into_iter()
                .map(|(_, word)| word)
                .collect(),
        });
        Self {
            opening,
            read: None,
            read_at: String::new(),
            stored_at: None,
            revision: 0,
            layout: 0,
            reading: None,
            again: false,
            ended: false,
            error: None,
            stale: None,
            gone_at: None,
            asked_at: BTreeSet::new(),
            counted_at: String::new(),
            again_pages: BTreeSet::new(),
            images: PageImages::default(),
            alone: None,
            hit,
            found: None,
            target: None,
            refreshes: 0,
        }
    }

    // What shows.

    pub fn text(&self) -> Option<&Arc<NoteRead>> {
        self.read.as_ref()
    }

    /// How many pages are known.
    pub fn count(&self) -> usize {
        self.read.as_ref().map_or(0, |read| read.pages.len())
    }

    /// It is another number when the text is another one.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// It is another number when a text of a page or the line below it is another one, so that they
    /// need another room.
    pub fn layout(&self) -> u64 {
        self.layout
    }

    /// Neither a text nor an error is there.
    pub fn is_opening(&self) -> bool {
        self.read.is_none() && self.error.is_none()
    }

    /// Why the note could not be opened.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The line above the pages: the text is not the one of now, or not all of it is read. `pause`
    /// says that the OCR is paused, in the words of the status.
    pub fn line(&self, pause: Option<&str>) -> Option<String> {
        let is_read = self.read.as_ref().is_some_and(|read| read.catching_up);
        let reads = || {
            pause
                .unwrap_or("Notedown is still reading this note.")
                .to_owned()
        };
        self.stale.clone().or_else(|| is_read.then(reads))
    }

    /// Why the text is not the one of now.
    pub fn stale(&self) -> Option<&str> {
        self.stale.as_deref()
    }

    /// What the search found that the note was opened with. It stays until [`Self::forget_found`].
    pub fn found(&self) -> Option<&Found> {
        self.found.as_ref()
    }

    pub(crate) fn forget_found(&mut self) {
        self.hit = None;
        self.found = None;
    }

    pub fn images(&self) -> &PageImages {
        &self.images
    }

    /// Width by height of a page.
    pub fn shape(&self, page: usize) -> f32 {
        let known = self.images.shape(page);
        let pages = self.read.iter().flat_map(|read| &read.pages);
        let is_wide = || pages.skip(page).map(|page| page.landscape).next() == Some(true);
        known.unwrap_or_else(|| if is_wide() { 1.0 / PORTRAIT } else { PORTRAIT })
    }

    /// The page that is shown alone in the large view.
    pub fn alone(&self) -> Option<usize> {
        self.alone
    }

    /// The title of the store. `None` when the note has another name since it was read.
    pub(crate) fn title(&self, path: &str) -> Option<&str> {
        let read = self.read.as_ref().filter(|_| self.read_at == path)?;
        Some(read.title.as_str()).filter(|title| !title.is_empty())
    }

    // Reading.

    /// Where the store has the text of a note that was renamed before the lists were there.
    pub(crate) fn stored_at(&self) -> Option<&str> {
        self.stored_at.as_deref()
    }

    /// Reads the note, now or after the read that runs.
    pub(crate) fn read(&mut self, at: Where<'_>) -> Option<Command> {
        if self.reading.is_some() {
            self.again = true;
            return None;
        }
        let run = Run::next();
        self.again = false;
        self.ended = false;
        self.reading = Some(Reading {
            run,
            since: self.refreshes,
        });
        self.asked_at.insert(at.path.to_owned());
        if self.stored_at.is_none() {
            self.stored_at = at.stored.map(str::to_owned);
        }
        Some(Command::OpenNote(OpenAsk {
            run,
            path: at.path.to_owned(),
            stored: at.stored.map(str::to_owned),
        }))
    }

    /// The button beside an error.
    pub(crate) fn try_again(&mut self, at: Where<'_>) -> Option<Command> {
        self.error = None;
        self.read(at)
    }

    /// Whether the text is of the file that the server has, as far as it is known.
    fn is_current(&self) -> bool {
        self.read.is_some() && self.stale.is_none()
    }

    /// Whether the read that is known is not the one of now.
    fn failed(&self) -> bool {
        self.error.is_some() || self.stale.is_some() || self.ended
    }

    /// The window is back or in front. The read that runs is the next try already. When the core ended
    /// it, its answer says so.
    pub(crate) fn window_is_back(&mut self, at: Where<'_>) -> Option<Command> {
        let again = self.again;
        let next = self.refresh(at);
        self.again = again;
        next
    }

    /// The library is there again: what failed or was ended is tried again.
    pub(crate) fn refresh(&mut self, at: Where<'_>) -> Option<Command> {
        self.refreshes += 1;
        self.images.refresh();
        self.failed().then(|| self.read(at)).flatten()
    }

    /// The note is somewhere else than where it was not found.
    pub(crate) fn follow(&mut self, at: Where<'_>) -> Option<Command> {
        let gone_at = self.gone_at.take_if(|gone_at| gone_at != at.path);
        gone_at.and_then(|_| self.read(at))
    }

    /// The answer to [`Command::OpenNote`]. The flag says that the server has no note at `at`.
    pub(crate) fn answered(
        &mut self,
        ask: OpenAsk,
        answer: Result<NoteRead, String>,
        at: Where<'_>,
    ) -> (Option<Command>, bool) {
        let Some(reading) = self.reading.take_if(|reading| reading.run == ask.run) else {
            return (None, false);
        };
        let mut is_gone = false;
        match answer {
            Ok(read) => self.take(read, ask.path),
            Err(why) if why == REVIEW_CLOSED => {
                self.ended = true;
                self.again |= reading.since < self.refreshes;
            }
            // It was renamed since then.
            Err(why) if why == NOTE_GONE && ask.path != at.path => self.again = true,
            Err(why) => {
                is_gone = why == NOTE_GONE;
                self.gone_at = is_gone.then_some(ask.path);
                self.fails(&why);
            }
        }
        let next = if self.again { self.read(at) } else { None };
        (next, is_gone)
    }

    fn fails(&mut self, why: &str) {
        let mut why = one_line(why, ERROR);
        if why.is_empty() {
            NOT_READ.clone_into(&mut why);
        }
        if self.read.is_some() {
            self.stale = Some(format!("This view is not up to date. {why}"));
        } else {
            self.error = Some(why);
        }
    }

    fn take(&mut self, read: NoteRead, path: String) {
        self.error = None;
        self.stale = None;
        self.gone_at = None;
        self.counted_at.clone_from(&path);
        self.read_at = path;
        if let Some(old) = &self.read {
            let id = |read: &NoteRead, page: usize| Some(read.pages.get(page)?.id.clone());
            self.images
                .changed(|page| id(old, page) == id(&read, page) && page < read.pages.len());
            if old.md5 != read.md5 {
                self.images.all_changed();
            }
        }
        for page in std::mem::take(&mut self.again_pages) {
            self.images.retry(page);
        }
        let old = self.read.as_deref();
        let is_same_text = old.is_some_and(|old| old.is_same_text(&read));
        let is_same_layout = is_same_text && old.is_some_and(|old| old.has_same_lines(&read));
        self.revision += u64::from(!is_same_text);
        self.layout += u64::from(!is_same_layout);
        if let Some(hit) = &self.hit {
            // It scrolls there once.
            if self.read.is_none() {
                self.target = hit.target(&read);
            }
            if !is_same_text {
                self.found = hit.find(&read);
            }
        }
        self.alone = self.alone.and_then(|page| within(page, read.pages.len()));
        self.read = Some(Arc::new(read));
    }

    /// Ends all calls of the core.
    pub(crate) fn close(self) -> impl Iterator<Item = Command> {
        let paths = self.asked_at.into_iter();
        paths.map(|path| Command::CloseNote { path })
    }

    // Its pages.

    pub(crate) fn images_mut(&mut self) -> &mut PageImages {
        &mut self.images
    }

    /// What of the pages can be seen now. Gives what the core must do.
    pub(crate) fn pages_in_view(
        &mut self,
        path: &str,
        sight: Option<Sight>,
        now_ms: u64,
    ) -> Vec<Command> {
        let of = Of {
            path,
            count: self.count(),
            is_current: self.is_current(),
        };
        let mut commands = self.images.visible(of, sight, now_ms);
        let asks = |command: &Command| matches!(command, Command::PageFile(_));
        // Its text is not read again for a rename.
        if commands.iter().any(asks) && self.counted_at != path {
            let to = path.to_owned();
            self.asked_at.insert(to.clone());
            let renamed = Command::NoteRenamed {
                from: std::mem::replace(&mut self.counted_at, to.clone()),
                to,
            };
            commands.insert(0, renamed);
        }
        commands
    }

    /// The button on a page that failed. No page is asked for beside a text of before, so the note is
    /// read first. The page says why it failed until then.
    pub(crate) fn try_page_again(&mut self, page: usize, at: Where<'_>) -> Option<Command> {
        if self.is_current() {
            self.images.retry(page);
            return None;
        }
        self.again_pages.insert(page);
        self.read(at)
    }

    pub(crate) fn show_alone(&mut self, page: Option<usize>) {
        self.alone = page.and_then(|page| within(page, self.count()));
    }

    pub(crate) fn step_alone(&mut self, by: Step) {
        let count = self.count();
        self.alone = self.alone.map(|page| note_scroll::step(page, count, by));
    }

    pub(crate) fn take_target(&mut self) -> Option<Target> {
        self.target.take()
    }
}

/// The page, or the last one of a note that has fewer.
fn within(page: usize, count: usize) -> Option<usize> {
    Some(page.min(count.checked_sub(1)?))
}

impl Hit {
    fn target(&self, read: &NoteRead) -> Option<Target> {
        let page = read
            .pages
            .iter()
            .position(|page| page.id == self.block.page)?;
        let mut blocks = read.pages[page].blocks();
        Some(Target {
            page,
            block: blocks.position(|(id, _)| id == self.block.block),
        })
    }

    fn find(&self, read: &NoteRead) -> Option<Found> {
        let target = self.target(read)?;
        let page = &read.pages[target.page];
        let (_, block) = &page.blocks[target.block?];
        Some(Found {
            page: target.page,
            text: self.mark(&page.doc, block),
            raw: self.mark(&page.raw, block),
        })
    }

    /// What of `block` gets a mark. Of a list, a table and code that is what has one of the words, or
    /// all when none has one.
    fn mark(&self, doc: &Doc, block: &Range<usize>) -> Marked {
        let mut marked = Marked::default();
        let all = doc.pieces_from(block);
        let mut left = LOOKED_AT;
        for at in all.clone() {
            let piece = &doc.pieces()[at];
            let mut has_word = false;
            if let Some(rest) = left.checked_sub(piece.text.len() + 1) {
                left = rest;
                let words = marks::words(&doc.text()[piece.text.clone()]).into_iter();
                let words = words.filter(|(_, word)| self.words.contains(word));
                let start = piece.text.start;
                let before = marked.words.len();
                let places = words.map(|(at, _)| start + at.start..start + at.end);
                marked.words.extend(places);
                has_word = marked.words.len() > before;
            } else {
                left = 0;
            }
            if has_word || !doc.is_line(piece) {
                marked.pieces.push(at);
            }
        }
        if marked.words.is_empty() {
            marked.pieces = all.collect();
        }
        marked
    }
}
