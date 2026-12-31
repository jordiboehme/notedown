//! The open note in the library: its reading, its pages and what can be done with it.
//!
//! In a frame the window takes [`Library::take_picture`] for the graphics card, says
//! [`Library::pages_in_view`] and [`Library::note_on_screen`], and draws [`Library::note`].

use notedown_app_core::page_image::SAVE_OPEN;
use notedown_app_core::review::pdf::NO_PAGES;
use notedown_app_core::save_markdown::NO_TEXT;

use super::Library;
use crate::actions::{IdLook, Item};
use crate::command::{Command, DrawAsk, OpenAsk, PageAsk};
use crate::note::{Note, NoteRead, Target, Where};
use crate::note_scroll::Step;
use crate::page_images::{Picture, PictureId, Png, Sight};
use crate::paths;
use crate::pdfs::{NOT_READY, SAVES};
use crate::rows::RowKind;

/// Why the text of the open note cannot be saved: it is not there yet, or it never came.
const NOT_OPEN: &str = "The note is not open yet.";
const NOT_OPENED: &str = "This note could not be opened.";

impl Library {
    /// The open note as far as it is read.
    pub fn note(&self) -> Option<&Note> {
        self.note.as_ref()
    }

    /// The name of the open note, in one line.
    pub fn note_title(&self) -> Option<String> {
        let path = &self.place.note()?.path;
        let known = self.note.as_ref().and_then(|note| note.title(path));
        Some(known.map_or_else(|| paths::note_title(path), str::to_owned))
    }

    /// Does something with the open note and where it is now.
    fn with_note<R>(&mut self, act: impl FnOnce(&mut Note, Where<'_>) -> R) -> Option<R> {
        let (note, open) = (self.note.as_mut()?, self.place.note()?);
        // Only the lists know of a rename where the text is.
        let early = note.stored_at().map(str::to_owned);
        let early = early.filter(|_| self.lists.notes().is_none());
        let at = Where {
            path: &open.path,
            stored: early
                .as_deref()
                .or_else(|| self.lists.stored_path(&open.path)),
        };
        Some(act(note, at))
    }

    /// Brings the note in line with its place: it opens, closes, or is somewhere else.
    pub(super) fn follow_note(&mut self) -> Vec<Command> {
        let open = self.place.note();
        let mut commands = Vec::new();
        if self.note.as_ref().map(|note| note.opening) == open.map(|note| note.opening) {
            commands.extend(self.with_note(Note::follow).flatten());
            return commands;
        }
        let query = self.search.text();
        let next = open.map(|note| Note::new(note.opening, note.block.clone(), query));
        // The core ends what was opened before a close, so that comes first.
        commands.extend(self.close_read());
        self.note = next;
        commands.extend(self.with_note(Note::read).flatten());
        commands
    }

    /// Forgets the text and the pictures.
    pub(super) fn close_read(&mut self) -> Vec<Command> {
        self.note.take().into_iter().flat_map(Note::close).collect()
    }

    /// The window can be seen or is in front, and what failed is tried again.
    pub(super) fn window_is_back(&mut self) -> Option<Command> {
        self.with_note(Note::window_is_back).flatten()
    }

    /// The core ended its calls, or what failed can work now.
    pub(super) fn refresh_note(&mut self) -> Option<Command> {
        self.with_note(Note::refresh).flatten()
    }

    /// The core has the library in another binding, so what is there is read again.
    pub(super) fn relist_note(&mut self) -> Option<Command> {
        let next = self.refresh_note();
        next.or_else(|| self.with_note(Note::read).flatten())
    }

    /// The files of these notes in the store changed.
    pub(super) fn note_changed(&mut self, changed: &[String]) -> Option<Command> {
        let is_in = |path: &str| changed.iter().any(|one| one == path);
        self.with_note(|note, at| {
            let is_this = is_in(at.path) || at.stored.is_some_and(is_in);
            is_this.then(|| note.read(at)).flatten()
        })
        .flatten()
    }

    /// The answer to [`Command::OpenNote`].
    pub fn note_read(&mut self, ask: OpenAsk, answer: Result<NoteRead, String>) -> Vec<Command> {
        let answered = self.with_note(|note, at| note.answered(ask, answer, at));
        let (next, is_gone) = answered.unwrap_or_default();
        let mut commands: Vec<_> = next.into_iter().collect();
        if let Some(note) = self.note.as_ref().filter(|_| is_gone) {
            commands.extend(self.note_is_gone(note.opening));
        }
        // Its title came with it.
        self.info_follows_note();
        commands
    }

    /// The button "Try Again" in place of the note.
    pub fn read_note_again(&mut self) -> Vec<Command> {
        let next = self.with_note(Note::try_again).flatten();
        next.into_iter().collect()
    }

    // Its pages.

    /// What of the pages can be seen, in each frame. `None` when that is nothing.
    pub fn pages_in_view(&mut self, sight: Option<Sight>, now_ms: u64) -> Vec<Command> {
        let commands = self.with_note(|note, at| note.pages_in_view(at.path, sight, now_ms));
        commands.unwrap_or_default()
    }

    /// The answer to [`Command::PageFile`].
    pub fn page_file(&mut self, ask: PageAsk, answer: Result<Png, String>) -> Vec<Command> {
        self.with_note(|note, at| note.images_mut().file(ask, answer, at.path));
        Vec::new()
    }

    /// The answer to [`Command::DrawPage`].
    pub fn page_drawn(&mut self, ask: DrawAsk, answer: Result<Picture, String>) -> Vec<Command> {
        self.with_note(|note, _| note.images_mut().drawn(ask, answer));
        Vec::new()
    }

    /// The button "Try Again" in place of a page.
    pub fn try_page_again(&mut self, page: usize) -> Vec<Command> {
        let next = self.with_note(|note, at| note.try_page_again(page, at));
        next.flatten().into_iter().collect()
    }

    /// The picture for the graphics card, at most one in a frame.
    pub fn take_picture(&mut self) -> Option<(usize, PictureId, Picture)> {
        self.note.as_mut()?.images_mut().take_picture()
    }

    /// Where the text scrolls to, once: the place that a search found.
    pub fn take_target(&mut self) -> Option<Target> {
        self.note.as_mut()?.take_target()
    }

    /// The user clicked in the text, so what a search found there needs no mark any more.
    pub fn forget_found(&mut self) {
        self.with_note(|note, _| note.forget_found());
    }

    /// Shows a page alone, in the large view.
    pub fn show_alone(&mut self, page: usize) {
        self.with_note(|note, _| note.show_alone(Some(page)));
    }

    pub fn step_alone(&mut self, by: Step) {
        self.with_note(|note, _| note.step_alone(by));
    }

    pub fn end_alone(&mut self) {
        self.with_note(|note, _| note.show_alone(None));
    }

    /// Whether something of the note can be seen, in each frame: its text or the picture of a page.
    /// After a second the note counts as seen.
    pub fn note_on_screen(&mut self, is_there: bool, now_ms: u64) -> Vec<Command> {
        self.note_is_hidden = !is_there;
        self.seen.visible(self.visible && is_there, now_ms);
        let Some(note) = self.note.as_ref().filter(|_| is_there) else {
            return Vec::new();
        };
        let (opening, revision) = (note.opening, note.revision());
        let key = note.text().and_then(|read| read.key()).map(str::to_owned);
        key.map(|key| self.note_text_shown(opening, &key, revision, now_ms))
            .unwrap_or_default()
    }

    // Saving.

    /// The note that "Save Markdown..." is for, or `None` when that is off. The button at the note and
    /// the File menu both ask here.
    pub fn note_to_save(&self) -> Option<Item> {
        let has_text = |note: &&Note| note.text().is_some_and(|read| read.has_text());
        self.note.as_ref().filter(has_text)?;
        self.open_item().filter(|_| self.why_no_save().is_none())
    }

    /// The note that "Save as PDF..." is for, or `None` when that is off. More and the File menu both
    /// ask here.
    pub fn note_for_pdf(&self) -> Option<Item> {
        self.open_item().filter(|_| self.why_no_pdf().is_none())
    }

    /// Why "Save Markdown..." is off for the open note.
    pub fn why_not_saved(&self) -> Option<&'static str> {
        let note = self.note.as_ref()?;
        match note.text() {
            Some(read) if read.has_text() => self.why_no_save(),
            Some(_) => Some(NO_TEXT),
            None if note.is_opening() => Some(NOT_OPEN),
            None => Some(NOT_OPENED),
        }
    }

    /// Why "Save as PDF..." is off for the open note.
    pub fn why_no_pdf(&self) -> Option<&'static str> {
        let is_empty = |note: &Note| note.text().is_some() && note.count() == 0;
        if self.note.as_ref().is_some_and(is_empty) {
            return Some(NO_PAGES);
        }
        self.why_no_pdf_of(&self.place.note()?.path)
    }

    /// Why nothing can be saved: the dialog of another save is open.
    pub(super) fn why_no_save(&self) -> Option<&'static str> {
        (self.is_saving || self.asks_pdf).then_some(SAVE_OPEN)
    }

    /// The same for the note at `path`. Its pages are on the server, and it needs no text.
    pub(super) fn why_no_pdf_of(&self, path: &str) -> Option<&'static str> {
        if self.pdfs.iter().any(|one| one == path) {
            return Some(SAVES);
        }
        if !self.is_ready() {
            let state = self.state.as_ref().and_then(|view| view.state.text());
            return Some(state.unwrap_or(NOT_READY));
        }
        self.why_no_save()
    }

    /// Whether the dialog for the place of a PDF is open, see `Work::tell`.
    pub(crate) fn asks_pdf(&mut self, asks: bool) {
        self.asks_pdf = asks;
    }

    /// The notes that are saved as a PDF now, see `Work::tell`.
    pub(crate) fn saves_pdfs<'a>(&mut self, paths: impl Iterator<Item = &'a str> + Clone) {
        if !paths.clone().eq(self.pdfs.iter().map(String::as_str)) {
            self.pdfs = paths.map(str::to_owned).collect();
        }
    }

    /// The open note as something that can be done something with.
    pub(super) fn open_item(&self) -> Option<Item> {
        let note = self.place.note()?;
        Some(Item {
            id: None,
            path: note.path.clone(),
            kind: RowKind::Note,
            writable: false,
            generation: self.generation,
            look: IdLook::default(),
        })
    }

    /// The dialog for the text of a note opened or closed. The app says it. For a PDF
    /// `Work::ask_pdf` does it.
    pub fn saves(&mut self, is_on: bool) {
        self.is_saving = is_on;
    }
}
