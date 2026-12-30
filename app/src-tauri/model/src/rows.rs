//! The rows of the shown list: where each stands, which are in view and what they say.
//!
//! A list can have 10,000 rows. All work that grows with it is done when the list, its sort or its
//! form changes. A frame only asks for the rows in view.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use notedown_app_core::library::{EntryKind, RecycleItem};

use crate::NameOrder;
use crate::format::{moment, size};
use crate::listings::FolderRead;
use crate::notes_lists::{NoteRow, NotesRead};
use crate::paths::{folder_label, is_note, name_of, note_title, short_folder_label};
use crate::place::Block;
use crate::search::{Found, Line, Step};
use crate::sort::{Sort, order_bin, order_folder, order_notes};
use crate::text::{Handwriting, NAME, count, grouped, one_line};
use crate::time::{LocalTime, ago, alone, day};

/// How many rows are built above and below the view.
const EXTRA: usize = 8;

/// The next page is asked when so many rows or less are left below the built ones.
const PAGE_AHEAD: usize = 50;

/// The recycle bin as far as it is loaded, with the places of the names. Make it on a worker.
#[derive(Clone, Debug)]
pub struct BinRead {
    items: Vec<RecycleItem>,
    folders: Vec<String>,
    complete: bool,
    names: Vec<u32>,
    folder_places: Vec<u32>,
}

impl BinRead {
    /// `complete` when the last page is there.
    pub fn new(items: Vec<RecycleItem>, complete: bool, order: NameOrder<'_>) -> Self {
        let folders: Vec<_> = items.iter().map(|item| folder_label(&item.path)).collect();
        let (names, folder_places) = if complete {
            let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
            let folders: Vec<_> = folders.iter().map(String::as_str).collect();
            (order(&names), order(&folders))
        } else {
            (Vec::new(), Vec::new())
        };
        Self {
            items,
            folders,
            complete,
            names,
            folder_places,
        }
    }

    pub fn items(&self) -> &[RecycleItem] {
        &self.items
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// All texts that can show, for the fonts.
    pub fn texts(&self) -> impl Iterator<Item = &str> {
        let names = self.items.iter().map(|item| item.name.as_str());
        names.chain(self.folders.iter().map(String::as_str))
    }

    pub(crate) fn name_place(&self, index: usize) -> u32 {
        self.names.get(index).copied().unwrap_or(0)
    }

    pub(crate) fn folder_place(&self, index: usize) -> u32 {
        self.folder_places.get(index).copied().unwrap_or(0)
    }
}

/// What the rows are made of.
#[derive(Clone, Debug, Default)]
pub enum Source {
    #[default]
    Nothing,
    Folder(Arc<FolderRead>),
    /// `which` are the notes of the list by their index, in rising order, each with whether it is
    /// new.
    Notes {
        read: Arc<NotesRead>,
        which: Vec<(u32, bool)>,
    },
    Bin(Arc<BinRead>),
    /// The results of a search.
    Found(Found),
}

/// One row, whatever its place in the list is. Actions take this and not an index, because the rows
/// can change between the frame and the click.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum RowId {
    /// The key of a note in New or All notes.
    Note(String),
    /// The id of a file or a folder.
    Entry(u64),
    /// The key of an item of the recycle bin.
    Bin(String),
    /// A result of a search by its name: the key of a note or a path.
    Name(String),
    /// A result of a search by its text: the key of the note.
    Text(String),
}

/// Without what is in it: a result of a search can have its path there.
impl std::fmt::Debug for RowId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Note(_) => "Note(..)",
            Self::Entry(_) => "Entry(..)",
            Self::Bin(_) => "Bin(..)",
            Self::Name(_) => "Name(..)",
            Self::Text(_) => "Text(..)",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Folder,
    /// A file that is not a note.
    File,
    Note,
}

/// How the list looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// The wide table: one line per row.
    #[default]
    Table,
    /// Beside a note: a card for each note and a line for the rest.
    Cards,
}

/// The heights of the rows in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heights {
    /// A row of the table.
    pub row: f32,
    pub card: f32,
    /// A folder or another file between the cards.
    pub line: f32,
    /// A name with its folder below, among the cards.
    pub double: f32,
    /// A note found by its text in the table.
    pub hit: f32,
    /// Among the cards: why a search failed, with its button.
    pub problem: f32,
}

/// The rows to build in this frame, with the space above and below them. All three together are as
/// high as the whole list. Between the results of a search stand other lines, see [`Rows::lines`].
#[derive(Clone, Debug, PartialEq)]
pub struct Visible {
    pub rows: Range<usize>,
    pub above: f32,
    pub below: f32,
}

/// What a key does with the picked row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

/// One row in words. Each text is one line. What the row does not have is empty.
#[derive(Clone, PartialEq)]
pub struct RowView {
    pub id: RowId,
    pub kind: RowKind,
    /// The path as it is, for the core and never to show.
    pub path: String,
    pub name: String,
    /// The folder of a note and where something in the bin was. On a card without the folder of all
    /// notes.
    pub folder: String,
    pub pages: String,
    /// The size of a file, or the number of files of a folder in the bin.
    pub size: String,
    /// When it changed or was deleted.
    pub when: String,
    /// The whole path in words, for the tooltip.
    pub place: String,
    /// The first lines of the note, on a card. The found line of a note that was found by its text.
    pub text: Option<Handwriting>,
    /// Whether a card without a text has none, and not only none yet.
    pub text_is_known: bool,
    /// A note that was not seen yet. Its dot needs a word for VoiceOver.
    pub new: bool,
    /// The found words in `text`, for a note that was found by its text. Its page is in `pages`.
    pub marks: Option<Vec<Range<usize>>>,
    /// The found part of `name`, for a result by its name.
    pub name_marks: Vec<Range<usize>>,
    /// Where the row begins in the list.
    pub top: f32,
    pub height: f32,
}

/// Without the names and the text.
impl std::fmt::Debug for RowView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowView")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("top", &self.top)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

/// The rows of one list.
#[derive(Clone, Debug)]
pub struct Rows {
    source: Source,
    sort: Option<Sort>,
    /// The rows as indices into the source.
    order: Vec<u32>,
    form: Form,
    heights: Heights,
    /// How many cards stand above each row. Empty for the table.
    cards: Vec<u32>,
    /// Where the results of a search stand. Empty for all other lists.
    stand: Stand,
    top: f32,
    /// The height of the view. `None` until the first frame said it.
    view: Option<f32>,
    /// Where to scroll to, until the window took it.
    jump: Option<f32>,
    picked: Option<usize>,
    /// The picked row must come into view.
    reveal: bool,
    /// The rows in words from the row `built_from` on, and until when each holds.
    built: Vec<RowView>,
    built_until: Vec<Option<u64>>,
    built_from: usize,
    built_at_ms: u64,
}

/// The places of results, with the lines between them.
#[derive(Clone, Debug, Default)]
struct Stand {
    /// Where each row begins and ends.
    rows: Vec<(f32, f32)>,
    lines: Vec<(f32, Line)>,
    height: f32,
}

impl Stand {
    fn new(found: &Found, form: Form, heights: &Heights) -> Self {
        let (name, note) = match form {
            Form::Table => (heights.row, heights.hit),
            Form::Cards => (heights.double, heights.card),
        };
        let mut stand = Self::default();
        for step in found.steps() {
            let from = stand.height;
            let is_row = matches!(step, Step::Name | Step::Note);
            stand.height += match step {
                Step::Line(line) => {
                    let is_problem = matches!(line, Line::Error(_)) && form == Form::Cards;
                    stand.lines.push((from, line));
                    if is_problem {
                        heights.problem
                    } else {
                        heights.line
                    }
                }
                Step::Name => name,
                Step::Note => note,
            };
            if is_row {
                stand.rows.push((from, stand.height));
            }
        }
        stand
    }

    /// The top of the row, or of the heading directly above it. The first one comes with all that
    /// stands above it.
    fn from(&self, index: usize) -> Option<f32> {
        let (top, _) = *self.rows.get(index)?;
        let Some(above) = index.checked_sub(1).map(|above| self.rows[above].1) else {
            return Some(0.0);
        };
        let headings = self.lines.iter().rev();
        let mut headings = headings.filter(|(_, line)| matches!(line, Line::Heading(_)));
        let heading = headings.find(|(from, _)| (above..top).contains(from));
        Some(heading.map_or(top, |(from, _)| *from))
    }
}

impl Default for Rows {
    fn default() -> Self {
        Self {
            source: Source::Nothing,
            sort: None,
            order: Vec::new(),
            form: Form::Table,
            // Until the window says how high they are. A row without height would put all in view.
            heights: Heights {
                row: 24.0,
                card: 96.0,
                line: 36.0,
                double: 44.0,
                hit: 56.0,
                problem: 76.0,
            },
            cards: Vec::new(),
            stand: Stand::default(),
            top: 0.0,
            view: None,
            jump: None,
            picked: None,
            reveal: false,
            built: Vec::new(),
            built_until: Vec::new(),
            built_from: 0,
            built_at_ms: 0,
        }
    }
}

impl Rows {
    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn form(&self) -> Form {
        self.form
    }

    pub fn id(&self, index: usize) -> Option<RowId> {
        id_in(&self.source, *self.order.get(index)?)
    }

    pub fn index_of(&self, id: &RowId) -> Option<usize> {
        let at = |index: &u32| is_id(&self.source, *index, id);
        self.order.iter().position(at)
    }

    pub fn path(&self, index: usize) -> Option<&str> {
        path_in(&self.source, *self.order.get(index)?)
    }

    pub fn index_of_path(&self, path: &str) -> Option<usize> {
        let at = |index: &u32| path_in(&self.source, *index) == Some(path);
        self.order.iter().position(at)
    }

    pub fn kind(&self, index: usize) -> Option<RowKind> {
        kind_in(&self.source, *self.order.get(index)?)
    }

    /// The entry of a folder's row. `None` in the other lists.
    pub fn entry(&self, index: usize) -> Option<&notedown_app_core::library::Entry> {
        match &self.source {
            Source::Folder(read) => read.entry(*self.order.get(index)?),
            _ => None,
        }
    }

    /// The id that the server has for this row. `None` when the row is of the lists on this Mac.
    pub(crate) fn server_id(&self, index: usize) -> Option<u64> {
        match &self.source {
            Source::Found(found) => found.name(index)?.entry,
            _ => self.entry(index).map(|entry| entry.id),
        }
    }

    pub(crate) fn index_of_server_id(&self, id: u64) -> Option<usize> {
        (0..self.len()).find(|index| self.server_id(*index) == Some(id))
    }

    /// The binding of the library that listed these rows. `None` for rows that are not of a folder.
    pub(crate) fn generation(&self) -> Option<u64> {
        match &self.source {
            Source::Folder(read) => Some(read.folder().generation),
            _ => None,
        }
    }

    /// The place in the text of a note that was found by its text.
    pub fn block(&self, index: usize) -> Option<&Block> {
        match &self.source {
            Source::Found(found) => Some(&found.note(index)?.block),
            _ => None,
        }
    }

    /// Whether the path of the row is the one of the server, and not the one of the lists.
    pub fn is_from_server(&self, index: usize) -> bool {
        self.server_id(index).is_some()
    }

    pub fn picked(&self) -> Option<usize> {
        self.picked
    }

    /// Picks a row. With `reveal` it comes into view once.
    pub fn pick(&mut self, index: Option<usize>, reveal: bool) {
        self.picked = index.filter(|index| *index < self.len());
        self.reveal = reveal && self.picked.is_some();
        self.settle_reveal();
    }

    pub fn set_heights(&mut self, heights: Heights) {
        // A row without height would put the whole list in view.
        let real = |height: f32| {
            if height.is_finite() {
                height.max(1.0)
            } else {
                1.0
            }
        };
        let heights = Heights {
            row: real(heights.row),
            card: real(heights.card),
            line: real(heights.line),
            double: real(heights.double),
            hit: real(heights.hit),
            problem: real(heights.problem),
        };
        if heights != self.heights {
            let place = self.place();
            self.heights = heights;
            self.count_cards();
            self.back_to(place);
        }
    }

    /// Another place: its list starts at the top, with nothing picked and no rows until
    /// [`Rows::set`].
    pub fn open(&mut self) {
        *self = Self {
            form: self.form,
            heights: self.heights,
            view: self.view,
            jump: Some(0.0),
            ..Self::default()
        };
    }

    /// The rows for another list in the same place of the window. They start at the top.
    pub fn beside(&self) -> Self {
        let mut other = Self {
            form: self.form,
            heights: self.heights,
            view: self.view,
            ..Self::default()
        };
        other.open();
        other
    }

    /// The list is shown again, after another one stood in its place.
    pub fn come_back(&mut self) {
        self.jump = Some(self.top());
        self.words_changed();
    }

    /// Another content of the same list. The picked row stays picked, and what is in view stays
    /// where it is. After a click on a head the list starts at the top, unless the picked row was in
    /// view.
    pub fn set(&mut self, source: Source, sort: Sort) {
        let is_anew = match (&source, &self.source) {
            (Source::Found(found), Source::Found(before)) => found.has_other_names(before),
            _ => false,
        };
        let place = self.place_for(is_anew);
        if self.sort.is_some_and(|before| before != sort) && !place.is_picked {
            self.scroll_to(0.0);
        }
        let picked = self.picked.and_then(|index| self.id_for(index, is_anew));
        self.order = match &source {
            Source::Nothing => Vec::new(),
            Source::Folder(read) => order_folder(read, sort),
            Source::Notes { read, which } => {
                let which: Vec<u32> = which.iter().map(|(index, _)| *index).collect();
                order_notes(read, &which, sort)
            }
            Source::Bin(read) => order_bin(read, sort),
            // They have their own order.
            Source::Found(found) => (0..).take(found.len()).collect(),
        };
        self.source = source;
        self.sort = Some(sort);
        self.picked = picked.and_then(|id| self.index_of(&id));
        self.count_cards();
        self.back_to(place);
    }

    pub fn set_form(&mut self, form: Form) {
        if form != self.form {
            let place = self.place();
            self.form = form;
            self.count_cards();
            self.back_to(place);
        }
    }

    fn count_cards(&mut self) {
        self.words_changed();
        self.cards.clear();
        self.stand = match &self.source {
            Source::Found(found) => Stand::new(found, self.form, &self.heights),
            _ => Stand::default(),
        };
        if self.form == Form::Table || matches!(self.source, Source::Found(_)) {
            return;
        }
        let mut cards = 0;
        for index in &self.order {
            self.cards.push(cards);
            cards += u32::from(kind_in(&self.source, *index) == Some(RowKind::Note));
        }
        self.cards.push(cards);
    }

    /// Where row `index` begins. The end of the list for one behind the last.
    pub fn offset(&self, index: usize) -> f32 {
        let index = index.min(self.len());
        if matches!(self.source, Source::Found(_)) {
            let row = self.stand.rows.get(index);
            return row.map_or(self.stand.height, |(top, _)| *top);
        }
        match self.form {
            Form::Table => index as f32 * self.heights.row,
            Form::Cards => {
                let cards = self.cards.get(index).copied().unwrap_or(0);
                let lines = index as f32 - cards as f32;
                cards as f32 * self.heights.card + lines * self.heights.line
            }
        }
    }

    /// Where row `index` ends. A line can stand between it and the next one.
    fn end(&self, index: usize) -> f32 {
        let row = self.stand.rows.get(index);
        row.map_or_else(|| self.offset(index + 1), |(_, end)| *end)
    }

    /// The lines between the results of a search, each with its top.
    pub fn lines(&self) -> &[(f32, Line)] {
        &self.stand.lines
    }

    /// The height of the whole list.
    pub fn height(&self) -> f32 {
        self.offset(self.len())
    }

    /// The first row that begins at `y` or below it.
    fn first_from(&self, y: f32) -> usize {
        let (mut from, mut to) = (0, self.len());
        while from < to {
            let middle = usize::midpoint(from, to);
            if self.offset(middle) < y {
                from = middle + 1;
            } else {
                to = middle;
            }
        }
        from
    }

    fn top(&self) -> f32 {
        self.jump.unwrap_or(self.top)
    }

    /// The rows that can be seen, also in part.
    fn in_view(&self) -> Range<usize> {
        let Some(view) = self.view else {
            return 0..0;
        };
        let top = self.top();
        let end = self.first_from(top + view);
        // The row above the first that begins in view reaches into it.
        let first = self.first_from(top);
        let first = if self.offset(first) > top {
            first.saturating_sub(1)
        } else {
            first
        };
        first.min(end)..end
    }

    /// The rows to build in this frame.
    pub fn visible(&self) -> Visible {
        let seen = self.in_view();
        let rows = if self.view.is_none() {
            0..0
        } else {
            seen.start.saturating_sub(EXTRA)..(seen.end + EXTRA).min(self.len())
        };
        Visible {
            above: self.offset(rows.start),
            below: self.height() - self.offset(rows.end),
            rows,
        }
    }

    /// Where the window is scrolled to and how high its view is. Say it in each frame, after
    /// [`Rows::take_jump`] was obeyed. True when it moved.
    pub fn scrolled(&mut self, top: f32, height: f32) -> bool {
        let real = |value: f32| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        let (top, height) = (real(top), Some(real(height)));
        let moved = self.view != height || (self.jump.is_none() && self.top != top);
        self.view = height;
        if self.jump.is_none() {
            self.top = top;
        }
        self.settle_reveal();
        moved
    }

    /// Where the window must scroll to, once.
    pub fn take_jump(&mut self) -> Option<f32> {
        // Before the first frame nobody knows how much fits.
        self.view?;
        let jump = self.jump.take()?;
        self.top = jump;
        Some(jump)
    }

    fn scroll_to(&mut self, top: f32) {
        let most = self.height() - self.view.unwrap_or(0.0);
        let top = top.min(most).max(0.0);
        if top != self.top() {
            self.jump = Some(top);
        }
    }

    /// Scrolls just as far as needed to show the picked row, when that was asked.
    fn settle_reveal(&mut self) {
        let (Some(view), Some(picked), true) = (self.view, self.picked, self.reveal) else {
            return;
        };
        self.reveal = false;
        self.show(picked, view);
    }

    fn show(&mut self, index: usize, view: f32) {
        // The first result comes with its heading.
        let from = self.stand.from(index);
        let from = from.unwrap_or_else(|| self.offset(index));
        // The last one comes with what stands below it.
        let is_last = index + 1 == self.len();
        let to = if is_last {
            self.height()
        } else {
            self.end(index)
        };
        let top = self.top();
        // The top of a row that is higher than the view.
        if from < top || to - from > view {
            self.scroll_to(from);
        } else if to > top + view {
            self.scroll_to(to - view);
        }
    }

    /// The id of the row in the next rows. With `is_anew` they are of another run: a file that was
    /// renamed since it was found has the id of its new path there, and another file can have the old
    /// one.
    fn id_for(&self, row: usize, is_anew: bool) -> Option<RowId> {
        let id = self.id(row)?;
        if is_anew && matches!(id, RowId::Name(_)) && self.is_from_server(row) {
            return self.path(row).map(|path| RowId::Name(path.to_owned()));
        }
        Some(id)
    }

    /// The rows by which to find back to what is in view.
    fn place(&self) -> Kept {
        self.place_for(false)
    }

    fn place_for(&self, is_anew: bool) -> Kept {
        let seen = self.in_view();
        let top = self.top();
        let is_seen = |index: &usize| seen.contains(index);
        let picked = self.picked.filter(is_seen);
        let rows = picked.into_iter().chain(seen.clone()).filter_map(|index| {
            let id = self.id_for(index, is_anew)?;
            Some((id, self.offset(index) - top))
        });
        Kept {
            rows: rows.collect(),
            is_picked: picked.is_some(),
        }
    }

    /// Puts the first of the kept rows that is still there where it was. At the top the list stays
    /// at the top, so that a new row is seen.
    fn back_to(&mut self, place: Kept) {
        let Some(view) = self.view else {
            return;
        };
        if self.top() > 0.0 {
            // The first rank of a row counts: the picked one is in here twice.
            let ranks = place.rows.iter().enumerate().rev();
            let ranks: HashMap<&RowId, usize> = ranks.map(|(rank, (id, _))| (id, rank)).collect();
            let mut found: Option<(usize, usize)> = None;
            for (row, index) in self.order.iter().enumerate() {
                let id = id_in(&self.source, *index);
                if let Some(rank) = id.and_then(|id| ranks.get(&id).copied())
                    && found.is_none_or(|(best, _)| rank < best)
                {
                    found = Some((rank, row));
                }
            }
            let to = found.map_or(self.top(), |(rank, row)| {
                self.offset(row) - place.rows[rank].1
            });
            self.scroll_to(to);
        }
        if let Some(picked) = self.picked.filter(|_| place.is_picked) {
            self.show(picked, view);
        }
        self.settle_reveal();
    }

    /// Whether the next page should be asked for.
    pub fn near_end(&self) -> bool {
        self.visible().rows.end + PAGE_AHEAD >= self.len()
    }

    /// The row that a key moves to.
    pub fn step(&self, by: Move) -> Option<usize> {
        let last = self.len().checked_sub(1)?;
        let view = self.view.unwrap_or(0.0);
        let Some(picked) = self.picked else {
            return Some(match by {
                Move::Up | Move::End => last,
                _ => 0,
            });
        };
        Some(match by {
            Move::Up => picked.saturating_sub(1),
            Move::Down => (picked + 1).min(last),
            Move::Home => 0,
            Move::End => last,
            // This row and the next one picked are both in view.
            Move::PageDown => {
                let end = self.offset(picked) + view;
                let rows = (picked + 1..=last).take_while(|row| self.end(*row) <= end);
                rows.last().unwrap_or(picked + 1).min(last)
            }
            Move::PageUp => {
                let from = self.end(picked) - view;
                let rows = (0..picked)
                    .rev()
                    .take_while(|row| self.offset(*row) >= from);
                rows.last().unwrap_or(picked.saturating_sub(1))
            }
        })
    }

    /// The rows of [`Rows::visible`] in words. They are kept, so a frame in which nothing changed
    /// costs nothing. `lines` gives the first lines of the note at a path, `Some(None)` when it
    /// has none and `None` when nobody knows yet. It must not read a file.
    pub fn views(
        &mut self,
        now_ms: u64,
        local: &dyn LocalTime,
        lines: &dyn Fn(&str) -> Option<Option<Handwriting>>,
    ) -> &[RowView] {
        let words_hold = self.next_change_ms().is_none_or(|until| now_ms < until);
        // A clock that was set back changes the words too.
        if !words_hold || now_ms < self.built_at_ms {
            self.words_changed();
        }
        self.built_at_ms = now_ms;
        let wanted = self.visible().rows;
        let old = self.built.drain(..).zip(self.built_until.drain(..));
        let mut old: Vec<_> = old.map(Some).collect();
        let from = std::mem::replace(&mut self.built_from, wanted.start);
        for row in wanted {
            let kept = row.checked_sub(from).and_then(|at| old.get_mut(at)?.take());
            let Some((view, until)) = kept.or_else(|| self.build(row, now_ms, local, lines)) else {
                break;
            };
            self.built.push(view);
            self.built_until.push(until);
        }
        &self.built
    }

    /// The picked row in words, with its index, when it is not one of
    /// [`Rows::visible`].
    pub fn picked_out_of_view(
        &self,
        now_ms: u64,
        local: &dyn LocalTime,
        lines: &dyn Fn(&str) -> Option<Option<Handwriting>>,
    ) -> Option<(usize, RowView)> {
        let index = self.picked?;
        if self.view.is_none() || self.visible().rows.contains(&index) {
            return None;
        }
        let (view, _) = self.build(index, now_ms, local, lines)?;
        Some((index, view))
    }

    /// When the words of a row in view change.
    pub fn next_change_ms(&self) -> Option<u64> {
        self.built_until.iter().flatten().copied().min()
    }

    /// The first lines of a note came. The words of the other rows stay as they are.
    pub fn text_changed(&mut self, path: &str, text: Option<&Handwriting>) {
        if self.form == Form::Cards {
            let views = self.built.iter_mut();
            for view in views.filter(|view| view.kind == RowKind::Note && view.path == path) {
                view.text = text.cloned();
                view.text_is_known = true;
            }
        }
    }

    /// The words ran out, or the time zone or the region of the Mac changed.
    pub fn words_changed(&mut self) {
        self.built.clear();
        self.built_until.clear();
    }

    /// The notes with a card in view, each with the time it changed.
    pub fn cards_in_view(&self) -> impl Iterator<Item = (&str, i64)> {
        let rows = match self.form {
            Form::Table => 0..0,
            Form::Cards => self.visible().rows,
        };
        self.order[rows]
            .iter()
            .filter_map(|index| match &self.source {
                Source::Folder(read) => {
                    let entry = read.entry(*index)?;
                    let note = entry.kind == EntryKind::File && is_note(&entry.name);
                    note.then_some((entry.path.as_str(), entry.mtime_ms))
                }
                Source::Notes { read, .. } => {
                    let note = read.notes().get(*index as usize)?.summary();
                    Some((note.path.as_str(), note.changed_ms))
                }
                Source::Nothing | Source::Bin(_) | Source::Found(_) => None,
            })
    }

    fn build(
        &self,
        row: usize,
        now_ms: u64,
        local: &dyn LocalTime,
        lines: &dyn Fn(&str) -> Option<Option<Handwriting>>,
    ) -> Option<(RowView, Option<u64>)> {
        let index = *self.order.get(row)?;
        let at = |ms: i64| u64::try_from(ms).unwrap_or(0);
        let cards = self.form == Form::Cards;
        let changed = |ms: i64| {
            let say = if cards { day } else { moment };
            say(at(ms), now_ms, local)
        };
        let path = path_in(&self.source, index)?;
        let kind = kind_in(&self.source, index)?;
        let folder = |long: &str| {
            if cards {
                short_folder_label(path)
            } else {
                long.to_owned()
            }
        };
        let mut view = RowView {
            id: id_in(&self.source, index)?,
            kind,
            path: path.to_owned(),
            name: String::new(),
            folder: String::new(),
            pages: String::new(),
            size: String::new(),
            when: String::new(),
            place: String::new(),
            text: None,
            text_is_known: false,
            new: false,
            marks: None,
            name_marks: Vec::new(),
            top: self.offset(row),
            height: self.end(row) - self.offset(row),
        };
        let until_ms = match &self.source {
            Source::Nothing => return None,
            Source::Folder(read) => {
                let entry = read.entry(index)?;
                view.name = if cards && kind == RowKind::Note {
                    note_title(&entry.name)
                } else {
                    one_line(&entry.name, NAME)
                };
                view.folder = folder(&folder_label(path));
                view.size = entry
                    .size
                    .filter(|_| kind != RowKind::Folder)
                    .map_or_else(String::new, size);
                let said = changed(entry.mtime_ms);
                view.when = said.text;
                said.until_ms
            }
            Source::Notes { read, which } => {
                let note = read.notes().get(index as usize)?;
                view.name = one_line(&note.summary().title, NAME);
                view.folder = folder(note.folder());
                view.pages = grouped(note.summary().pages as u64);
                let at = which.binary_search_by_key(&index, |(index, _)| *index);
                view.new = at.is_ok_and(|at| which[at].1);
                let said = changed(note.summary().changed_ms);
                view.when = said.text;
                said.until_ms
            }
            Source::Found(found) => {
                let index = index as usize;
                if let Some(name) = found.name(index) {
                    view.name = one_line(name_of(name.path), NAME);
                    view.name_marks = found.marks_in(&view.name);
                    name.folder.clone_into(&mut view.folder);
                } else {
                    let note = found.note(index)?;
                    view.name.clone_from(&note.title);
                    view.folder.clone_from(&note.folder);
                    view.pages = format!("Page {}", grouped(note.page as u64));
                    view.text = Some(note.line.clone());
                    view.text_is_known = true;
                    view.marks = Some(note.marks.clone());
                }
                None
            }
            Source::Bin(read) => {
                let item = read.items.get(index as usize)?;
                view.name = one_line(&item.name, NAME);
                view.folder.clone_from(read.folders.get(index as usize)?);
                view.size = match (item.kind, item.files) {
                    (EntryKind::File, _) => size(item.size),
                    (EntryKind::Folder, Some(files)) => count(files, "file", "files"),
                    (EntryKind::Folder, None) => String::new(),
                };
                let said = ago(at(item.deleted_at), now_ms, local);
                view.when = alone(&said.text);
                said.until_ms
            }
        };
        view.place = [folder_label(path), view.name.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
        view.place = one_line(&view.place, NAME);
        let has_first_lines = !matches!(self.source, Source::Found(_));
        if cards && kind == RowKind::Note && has_first_lines {
            let text = lines(path);
            view.text_is_known = text.is_some();
            view.text = text.flatten();
        }
        Some((view, until_ms))
    }
}

/// What was in view before a change.
struct Kept {
    /// The picked row first, then from the top. Each with its distance from the top of the view.
    rows: Vec<(RowId, f32)>,
    /// The picked row was in view.
    is_picked: bool,
}

fn note_in(read: &NotesRead, index: u32) -> Option<&NoteRow> {
    read.notes().get(index as usize)
}

fn id_in(source: &Source, index: u32) -> Option<RowId> {
    Some(match source {
        Source::Nothing => return None,
        Source::Folder(read) => RowId::Entry(read.entry(index)?.id),
        Source::Notes { read, .. } => RowId::Note(note_in(read, index)?.summary().key.clone()),
        Source::Bin(read) => RowId::Bin(read.items.get(index as usize)?.key.clone()),
        Source::Found(found) => match found.name(index as usize) {
            Some(name) => RowId::Name(name.id.to_owned()),
            None => RowId::Text(found.note(index as usize)?.key.clone()),
        },
    })
}

/// As [`id_in`], for many rows: it copies nothing.
fn is_id(source: &Source, index: u32, id: &RowId) -> bool {
    match (source, id) {
        (Source::Found(found), RowId::Name(id)) => {
            found.name(index as usize).is_some_and(|name| name.id == id)
        }
        (Source::Found(found), RowId::Text(id)) => {
            let note = found.note(index as usize);
            note.is_some_and(|note| note.key == *id)
        }
        (Source::Found(_), _) => false,
        _ => id_in(source, index).as_ref() == Some(id),
    }
}

fn path_in(source: &Source, index: u32) -> Option<&str> {
    Some(match source {
        Source::Nothing => return None,
        Source::Folder(read) => &read.entry(index)?.path,
        Source::Notes { read, .. } => &note_in(read, index)?.summary().path,
        Source::Bin(read) => &read.items.get(index as usize)?.path,
        Source::Found(found) => match found.name(index as usize) {
            Some(name) => name.path,
            None => &found.note(index as usize)?.path,
        },
    })
}

fn kind_in(source: &Source, index: u32) -> Option<RowKind> {
    let kind = |kind, name: &str| match kind {
        EntryKind::Folder => RowKind::Folder,
        EntryKind::File if is_note(name) => RowKind::Note,
        EntryKind::File => RowKind::File,
    };
    Some(match source {
        Source::Nothing => return None,
        Source::Folder(read) => {
            let entry = read.entry(index)?;
            kind(entry.kind, &entry.name)
        }
        Source::Notes { .. } => RowKind::Note,
        Source::Bin(read) => {
            let item = read.items.get(index as usize)?;
            kind(item.kind, &item.name)
        }
        Source::Found(found) => match found.name(index as usize) {
            Some(name) => kind(EntryKind::File, name.path),
            None => RowKind::Note,
        },
    })
}
