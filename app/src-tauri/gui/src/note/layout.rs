//! Where each piece of the text stands, and how its words look.
//!
//! A page can have a megabyte of text, so only what is in view is laid out in each frame. The height
//! of the rest is guessed at first and then found out, a little in each frame.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat, TextWrapping};
use egui::{Align, Color32, CornerRadius, FontId, Margin, Stroke, Ui};
use notedown_app_model::markdown::{self as md, Doc, Kind, Level, Of, Piece, Shift, Sign, Style};
use notedown_app_model::note::{NoteRead, PageText};
use notedown_app_model::note_scroll::Sheets;

use super::diagrams::{Diagrams, State};
use crate::bidi::{Rich, RichTexts};
use crate::metrics;
use crate::theme::Palette;

/// How many letters are laid out in a frame for what is not in view.
const LETTERS: usize = 6_000;
/// What a piece costs beside its letters, each part of it with an own look, and one that is known without a layout, in letters.
const PIECE: usize = 40;
const LOOK: usize = 20;
const SHORT: usize = 4;

/// What the heights are for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct For {
    /// See [`notedown_app_model::note::Note::layout`].
    pub layout: u64,
    /// The width of the lines, and the pixels of a point.
    pub width: f32,
    pub pixels: f32,
    /// Whether it is the Markdown.
    pub raw: bool,
}

/// A place in the text that can be found again when the heights are other ones.
#[derive(Clone, Copy, Debug)]
pub(super) struct Anchor {
    page: usize,
    /// The part of the Markdown whose piece is there. `None` above the first one.
    source: Option<usize>,
    inside: f32,
    /// How far it stands below the top of the view.
    above: f32,
}

/// The room around the words of a piece.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Room {
    /// Between it and the piece before.
    pub gap: f32,
    /// Above and below its words, on the same ground.
    pub above: f32,
    pub below: f32,
}

/// How wide a table or a block of code is.
#[derive(Clone, Debug, Default)]
pub(super) struct Wide {
    /// The widths of the words in the columns of a table.
    pub columns: Vec<f32>,
    pub all: f32,
}

/// The words above the source of a diagram without a picture.
pub(super) const NOT_DRAWN: &str = "This diagram cannot be drawn.";

/// The heights of a page.
struct Page {
    /// Each with the gap above it, and whether it is known.
    heights: Vec<(f32, bool)>,
    /// Where each piece begins, and where the last one ends.
    tops: Vec<f32>,
    /// All before this one are known.
    known: usize,
    groups: HashMap<usize, Wide>,
    /// What stands in the place of each diagram, by its group.
    diagrams: BTreeMap<usize, State>,
    /// The height of the name above, and of the line below with the gap before it.
    name: f32,
    line_gap: f32,
    line: Option<f32>,
}

impl Page {
    fn height(&self) -> f32 {
        let line = self.line.map_or(0.0, |line| self.line_gap + line);
        self.name + self.pieces() + line + metrics::SPACE_12
    }

    fn pieces(&self) -> f32 {
        self.tops.last().copied().unwrap_or_default()
    }

    fn add_up(&mut self) {
        let mut end = 0.0;
        self.tops.clear();
        self.tops.push(end);
        self.tops.extend(self.heights.iter().map(|(height, _)| {
            end += height;
            end
        }));
    }

    fn set(&mut self, piece: usize, height: f32) -> bool {
        let new = (height, true);
        std::mem::replace(&mut self.heights[piece], new).0 != height
    }
}

/// How high the text of each page is.
#[derive(Default)]
pub(super) struct Heights {
    of: Option<For>,
    pages: Vec<Page>,
    /// The width of a digit, for the numbers of a list.
    digit: f32,
    /// All pages before this one are known.
    known: usize,
    pub texts: RichTexts,
}

impl Heights {
    /// Begins anew when they are for something else. Gives whether they did.
    pub fn are_of(&mut self, ui: &Ui, of: For, read: &NoteRead, diagrams: &mut Diagrams) -> bool {
        if self.of.replace(of) == Some(of) {
            return false;
        }
        self.digit = ui.fonts_mut(|fonts| fonts.glyph_width(&metrics::reading(), '0'));
        self.known = 0;
        self.pages = read
            .pages()
            .iter()
            .map(|page| self.guess(ui, page, of))
            .collect();
        // The Markdown has none, and those of the text wait for it to come back.
        if !of.raw {
            let pages = || read.pages().iter().map(|page| page.doc(false)).enumerate();
            diagrams.begin();
            for (_, doc) in pages() {
                self.add_diagrams(doc, of.width, diagrams);
            }
            diagrams.end(ui.input(|input| input.time));
            // The same one can stand in two places, so all have to be known.
            for (page, doc) in pages() {
                self.put_diagrams(doc, page, diagrams);
            }
        }
        true
    }

    fn add_diagrams(&self, doc: &Doc, width: f32, diagrams: &mut Diagrams) {
        for (number, group) in doc.groups().iter().enumerate() {
            if let Some(source) = doc.diagram(number) {
                let first = &doc.pieces()[group.pieces.start];
                diagrams.add(source, width - self.inset(doc, first, width));
            }
        }
    }

    fn put_diagrams(&mut self, doc: &Doc, page: usize, diagrams: &Diagrams) {
        let mut has_one = false;
        for number in 0..doc.groups().len() {
            if let Some(source) = doc.diagram(number) {
                self.put_diagram(doc, page, number, diagrams.state(source));
                has_one = true;
            }
        }
        if has_one {
            self.pages[page].add_up();
        }
    }

    /// Gives a diagram its height. Its first piece has all of it, or each line of the source its own.
    fn put_diagram(&mut self, doc: &Doc, page: usize, group: usize, state: State) {
        self.pages[page].diagrams.insert(group, state);
        let pieces = doc.groups()[group].pieces.clone();
        let width = self.of.map_or(0.0, |of| of.width);
        let there = width - self.inset(doc, &doc.pieces()[pieces.start], width);
        let lines = pieces.clone().map(|at| {
            let room = self.room(doc, page, at);
            room.gap + room.above + line_height(Kind::Code) + room.below
        });
        let mut heights: Vec<_> = lines.collect();
        if state != State::Fails {
            let all = match state {
                State::Drawn(size) if is_too_wide(size.x, there) => {
                    self.room(doc, page, pieces.start).gap + size.y.ceil() + metrics::DIAGRAM_BAR
                }
                State::Drawn(size) => self.room(doc, page, pieces.start).gap + size.y.ceil(),
                _ => heights.iter().sum(),
            };
            heights.fill(0.0);
            heights[0] = all;
        }
        for (at, height) in pieces.zip(heights) {
            self.pages[page].set(at, height);
        }
    }

    /// What stands in the place of a diagram. `None` for each other group, and in the Markdown.
    pub fn diagram(&self, page: usize, group: usize) -> Option<State> {
        self.pages.get(page)?.diagrams.get(&group).copied()
    }

    /// The diagrams of a page: the group, and between which places below the top of the page it stands.
    pub fn diagrams<'a>(
        &'a self,
        doc: &'a Doc,
        page: usize,
    ) -> impl Iterator<Item = (usize, f32, f32)> + 'a {
        let all = self.pages.get(page).map(|page| &page.diagrams);
        all.into_iter().flatten().map(move |(group, _)| {
            let pieces = &doc.groups()[*group].pieces;
            let (top, _) = self.place(page, pieces.start);
            let (last, height) = self.place(page, pieces.end - 1);
            (*group, top, last + height)
        })
    }

    /// The first piece of the diagram that a piece belongs to when it shows as one block, else the piece.
    pub fn block(&self, doc: &Doc, page: usize, piece: usize) -> usize {
        let group = doc.pieces().get(piece).and_then(|piece| piece.group);
        let state = group.and_then(|group| Some((group, self.diagram(page, group)?)));
        match state {
            Some((group, State::Waits | State::Drawn(_))) => doc.groups()[group].pieces.start,
            _ => piece,
        }
    }

    /// Where a diagram with this source is: its page and its group.
    pub fn places_of(&self, read: &NoteRead, source: &str) -> Vec<(usize, usize)> {
        let pages = self.pages.iter().zip(read.pages()).enumerate();
        let places = pages.flat_map(|(number, (page, read))| {
            let doc = read.doc(false);
            let groups = page.diagrams.keys().copied();
            let same = groups.filter(move |group| doc.diagram(*group) == Some(source));
            same.map(move |group| (number, group))
        });
        places.collect()
    }

    /// Something else stands in the place of a diagram. Gives what has to stay where it is: what is below
    /// a diagram that begins above the view, else what is at the top.
    pub fn change_diagram(
        &mut self,
        sheets: &Sheets,
        read: &NoteRead,
        (page, group): (usize, usize),
        state: State,
        (at, view): (f32, f32),
    ) -> Option<Anchor> {
        let doc = self.doc(read, page)?;
        let pieces = doc.groups().get(group)?.pieces.clone();
        let top = sheets.top(page) + self.place(page, pieces.start).0;
        let (last, height) = self.place(page, pieces.end - 1);
        let bottom = sheets.top(page) + last + height;
        let is_cut = top < at && bottom > at;
        if is_cut {
            for piece in pieces {
                self.pages[page].heights[piece].1 = false;
            }
        }
        let stays = if is_cut {
            self.still(sheets, read, at, view)
        } else {
            let anchor = self.anchor(sheets, read, at);
            anchor.or_else(|| self.still(sheets, read, at, view))
        };
        self.put_diagram(doc, page, group, state);
        self.pages[page].add_up();
        stays
    }

    /// The room around a piece, with that for the words above a diagram without a picture.
    pub fn room(&self, doc: &Doc, page: usize, at: usize) -> Room {
        let mut room = room(doc, at);
        let group = doc.pieces().get(at).and_then(|piece| piece.group);
        let fails = group.filter(|group| self.diagram(page, *group) == Some(State::Fails));
        if fails.is_some_and(|group| doc.groups()[group].pieces.start == at) {
            room.gap += metrics::CODE_LINE;
        }
        room
    }

    fn guess(&self, ui: &Ui, page: &PageText, of: For) -> Page {
        let doc = page.doc(of.raw);
        let pieces = doc.pieces();
        let mut heights = Vec::with_capacity(pieces.len());
        for (at, piece) in pieces.iter().enumerate() {
            let line = line_height(piece.kind);
            let width = of.width - self.inset(doc, piece, of.width);
            let words = &doc.text()[piece.text.clone()];
            // Not for a row: the widths of its columns are not known yet.
            let is_row = matches!(piece.kind, Kind::Row { .. });
            let is_one = !is_row && is_one_line(piece.kind, words, width);
            let lines = if is_one || is_row {
                1
            } else {
                let letters = words.chars().count() as f32 * metrics::READING_LETTER.x;
                let breaks = words.bytes().filter(|byte| *byte == b'\n').count();
                (letters / width).ceil() as usize + breaks
            };
            let room = room(doc, at);
            let words = if piece.kind == Kind::Rule {
                metrics::LINE
            } else {
                lines as f32 * line
            };
            heights.push((room.gap + room.above + words + room.below, is_one));
        }
        let small = ui.fonts_mut(|fonts| fonts.row_height(&metrics::small_medium()));
        let mut page = Page {
            heights,
            tops: Vec::new(),
            known: 0,
            groups: HashMap::new(),
            diagrams: BTreeMap::new(),
            name: small + metrics::SPACE_8,
            line_gap: if pieces.is_empty() {
                0.0
            } else {
                metrics::SPACE_12
            },
            line: page.line().map(|line| {
                let lines = below(ui, line, of.width, Color32::PLACEHOLDER);
                lines.size().y
            }),
        };
        page.add_up();
        page
    }

    pub fn sheets(&self) -> Sheets {
        let heights = self.pages.iter().map(Page::height);
        Sheets::new(metrics::SPACE_16, heights, metrics::SPACE_16)
    }

    pub fn are_known(&self) -> bool {
        self.known >= self.pages.len()
    }

    /// Where the line below the pieces of a page stands.
    pub fn line(&self, page: usize) -> f32 {
        let line = |page: &Page| page.name + page.pieces() + page.line_gap;
        self.pages.get(page).map_or(0.0, line)
    }

    /// Where a piece begins, with the gap above it, and how high it is.
    pub fn place(&self, page: usize, piece: usize) -> (f32, f32) {
        let Some(page) = self.pages.get(page) else {
            return (0.0, 0.0);
        };
        let top = page.tops.get(piece).copied().unwrap_or_default();
        let height = page.heights.get(piece).map_or(0.0, |(height, _)| *height);
        (page.name + top, height)
    }

    /// The pieces of a page between two places below its top.
    pub fn between(&self, page: usize, top: f32, bottom: f32) -> Range<usize> {
        let Some(page) = self.pages.get(page) else {
            return 0..0;
        };
        let (top, bottom) = (top - page.name, bottom - page.name);
        let count = page.heights.len();
        let first = page.tops.partition_point(|at| *at <= top).saturating_sub(1);
        let end = page.tops.partition_point(|at| *at < bottom).min(count);
        first.min(end)..end
    }

    /// The place in the text that is at `at` now.
    pub fn anchor(&self, sheets: &Sheets, read: &NoteRead, at: f32) -> Option<Anchor> {
        let raw = self.of?.raw;
        let page = *sheets.in_view(at, metrics::LINE)?.start();
        let inside = at - sheets.top(page);
        let pieces = self.between(page, inside, inside + metrics::LINE);
        let doc = read.pages().get(page)?.doc(raw);
        let piece = doc.pieces().get(pieces.start).filter(|_| {
            let (top, _) = self.place(page, pieces.start);
            !pieces.is_empty() && inside >= top
        });
        Some(match piece {
            Some(piece) => Anchor {
                page,
                source: Some(piece.source.start),
                inside: inside - self.place(page, pieces.start).0,
                above: 0.0,
            },
            None => Anchor {
                page,
                source: None,
                inside,
                above: 0.0,
            },
        })
    }

    /// The first place from `at` on that was laid out already, so that it stays where it is while what is
    /// new above it gets its height.
    pub fn still(&self, sheets: &Sheets, read: &NoteRead, at: f32, view: f32) -> Option<Anchor> {
        let raw = self.of?.raw;
        for page in sheets.in_view(at, view)? {
            let top = sheets.top(page);
            let heights = &self.pages.get(page)?.heights;
            let mut pieces = self.between(page, at - top, at + view - top);
            let Some(piece) = pieces.find(|piece| heights[*piece].1) else {
                continue;
            };
            let above = top + self.place(page, piece).0 - at;
            if above <= 0.0 {
                break;
            }
            let source = read.pages().get(page)?.doc(raw).pieces()[piece]
                .source
                .start;
            return Some(Anchor {
                page,
                source: Some(source),
                inside: 0.0,
                above,
            });
        }
        self.anchor(sheets, read, at)
    }

    /// Where the top of the view is now for that place.
    pub fn find(&self, sheets: &Sheets, read: &NoteRead, anchor: Anchor) -> f32 {
        let top = sheets.top(anchor.page);
        let raw = self.of.is_some_and(|of| of.raw);
        let doc = read.pages().get(anchor.page).map(|page| page.doc(raw));
        let Some((doc, source)) = doc.zip(anchor.source) else {
            return top + anchor.inside - anchor.above;
        };
        let piece = self.block(doc, anchor.page, doc.piece_of(source));
        let (piece, height) = self.place(anchor.page, piece);
        top + piece + anchor.inside.min(height) - anchor.above
    }

    /// Lays out these pieces of a page. Gives whether a height was another one than it was.
    pub fn measure(&mut self, ui: &Ui, read: &NoteRead, page: usize, pieces: Range<usize>) -> bool {
        let Some(doc) = self.doc(read, page) else {
            return false;
        };
        let mut is_new = false;
        for piece in pieces {
            let is_known = |page: &Page| page.heights.get(piece).is_none_or(|(_, known)| *known);
            if self.pages.get(page).is_none_or(is_known) {
                continue;
            }
            let height = self.height(ui, doc, page, piece);
            is_new |= self.pages[page].set(piece, height);
        }
        if is_new {
            self.pages[page].add_up();
        }
        is_new
    }

    /// Lays out the next pieces that are not known, for a part of a frame.
    pub fn measure_some(&mut self, ui: &Ui, read: &NoteRead) -> bool {
        let mut left = LETTERS;
        let mut is_new = false;
        while left > 0 && !self.are_known() {
            let page = self.known;
            let Some(doc) = self.doc(read, page) else {
                self.known += 1;
                continue;
            };
            let first = self.pages[page].known;
            let mut end = first;
            for (at, piece) in doc.pieces().iter().enumerate().skip(first) {
                if left == 0 {
                    break;
                }
                end = at + 1;
                if !self.pages[page].heights[at].1 {
                    let is_short = self.is_short_row(ui, doc, page, piece);
                    let cost = if is_short {
                        SHORT
                    } else {
                        piece.text.len() + PIECE + doc.styles(&piece.text).count() * LOOK
                    };
                    left = left.saturating_sub(cost);
                }
            }
            is_new |= self.measure(ui, read, page, first..end);
            self.pages[page].known = end;
            if end >= doc.pieces().len() {
                self.known += 1;
            }
        }
        is_new
    }

    fn doc<'a>(&self, read: &'a NoteRead, page: usize) -> Option<&'a Doc> {
        let raw = self.of?.raw;
        self.pages.get(page)?;
        Some(read.pages().get(page)?.doc(raw))
    }

    fn height(&mut self, ui: &Ui, doc: &Doc, page: usize, at: usize) -> f32 {
        let piece = &doc.pieces()[at];
        let room = self.room(doc, page, at);
        let line = line_height(piece.kind);
        let words = match piece.kind {
            Kind::Rule => metrics::LINE,
            Kind::Code => line,
            Kind::Row { .. } if self.is_short_row(ui, doc, page, piece) => line,
            Kind::Row { .. } => {
                let wide = self.wide(ui, doc, page, piece).clone();
                let look = Look::measure(doc);
                let cells = doc.cells(piece).iter().zip(&wide.columns);
                let heights = cells.map(|(cell, width)| {
                    let job = look.job(piece.kind, cell, *width);
                    self.texts.lay_out(ui, job).lines.size().y
                });
                heights.fold(line, f32::max)
            }
            _ => {
                let width = self.of.map_or(0.0, |of| of.width);
                let width = width - self.inset(doc, piece, width);
                let job = Look::measure(doc).job(piece.kind, &piece.text, width);
                self.texts.lay_out(ui, job).lines.size().y.max(line)
            }
        };
        room.gap + room.above + words + room.below + self.bar(doc, page, at)
    }

    /// The room for the bar below a table that scrolls sideways, in the height of its last row. The
    /// width of the table is known.
    pub fn bar(&self, doc: &Doc, page: usize, at: usize) -> f32 {
        let piece = &doc.pieces()[at];
        let group = piece.group.filter(|group| {
            let is_row = matches!(piece.kind, Kind::Row { .. });
            is_row && doc.groups()[*group].pieces.end == at + 1
        });
        let known = group.and_then(|group| self.pages.get(page)?.groups.get(&group));
        let width = self.of.map_or(0.0, |of| of.width);
        let room = width - self.inset(doc, piece, width);
        let is_wide = known.is_some_and(|wide| is_too_wide(wide.all, room));
        if is_wide { metrics::SPACE_8 } else { 0.0 }
    }

    /// Whether each cell of a row has one line for sure.
    fn is_short_row(&mut self, ui: &Ui, doc: &Doc, page: usize, piece: &Piece) -> bool {
        if !matches!(piece.kind, Kind::Row { .. }) {
            return false;
        }
        let wide = self.wide(ui, doc, page, piece);
        let mut cells = doc.cells(piece).iter().zip(&wide.columns);
        cells.all(|(cell, width)| is_one_line(piece.kind, &doc.text()[cell.clone()], *width))
    }

    /// The same as [`Self::wide`], or nothing for a piece that is in neither.
    pub fn wide_of(&mut self, ui: &Ui, doc: &Doc, page: usize, piece: &Piece) -> Wide {
        if piece.group.is_some() {
            self.wide(ui, doc, page, piece).clone()
        } else {
            Wide::default()
        }
    }

    /// How wide the table or the code is that a piece belongs to.
    pub fn wide(&mut self, ui: &Ui, doc: &Doc, page: usize, piece: &Piece) -> &Wide {
        let group = piece.group.unwrap_or_default();
        let is_known = |page: &Page| page.groups.contains_key(&group);
        if !self.pages.get(page).is_some_and(is_known) {
            let width = self.of.map_or(0.0, |of| of.width);
            let room = width - self.inset(doc, piece, width);
            let wide = self.widths(ui, doc, group, room);
            if let Some(page) = self.pages.get_mut(page) {
                page.groups.insert(group, wide);
            }
        }
        const NONE: &Wide = &Wide {
            columns: Vec::new(),
            all: 0.0,
        };
        let page = self.pages.get(page);
        page.and_then(|page| page.groups.get(&group))
            .unwrap_or(NONE)
    }

    fn widths(&mut self, ui: &Ui, doc: &Doc, group: usize, room: f32) -> Wide {
        let look = Look::measure(doc);
        let mut width = |kind, part: &Range<usize>| {
            let job = look.job(kind, part, f32::INFINITY);
            self.texts.lay_out(ui, job).lines.size().x.ceil()
        };
        match doc.groups().get(group).map(|group| &group.of) {
            Some(Of::Code { widest, .. }) => Wide {
                columns: Vec::new(),
                all: width(Kind::Code, widest) + metrics::SPACE_12 + metrics::SPACE_12,
            },
            Some(Of::Table(columns)) => {
                // As wide as in the head, whose words are strong.
                let head = Kind::Row { is_head: true };
                let row = Kind::Row { is_head: false };
                let first = &doc.pieces()[doc.groups()[group].pieces.start];
                let heads = doc.cells(first);
                let columns = columns.iter().enumerate().map(|(at, column)| {
                    let cells = column.widest.iter().map(|cell| width(row, cell));
                    let whole = cells.fold(0.0, f32::max);
                    let whole = heads
                        .get(at)
                        .map_or(0.0, |cell| width(head, cell))
                        .max(whole);
                    let word = width(head, &column.word);
                    (whole, word)
                });
                let columns: Vec<_> = columns.collect();
                let pads = columns.len() as f32 * (metrics::CELL_PAD.x + metrics::CELL_PAD.x);
                let columns = shared(&columns, room - pads);
                Wide {
                    all: columns.iter().sum::<f32>() + pads,
                    columns,
                }
            }
            None => Wide::default(),
        }
    }

    /// A line of code can be a little wider than the one that looked like the widest.
    pub fn is_at_least(&mut self, page: usize, group: usize, wide: f32) {
        let page = self.pages.get_mut(page);
        if let Some(known) = page.and_then(|page| page.groups.get_mut(&group)) {
            known.all = known.all.max(wide);
        }
    }

    /// How far a piece stands to the right, for the lists and quotes that it is in.
    pub fn inset(&self, doc: &Doc, piece: &Piece, width: f32) -> f32 {
        let levels = doc.levels(piece);
        self.inset_of(doc, levels, levels.len(), width)
    }

    /// The same for the first `count` of its levels.
    pub fn inset_of(&self, doc: &Doc, levels: &[Level], count: usize, width: f32) -> f32 {
        let of = |level: &Level| match level {
            Level::Quote => metrics::SPACE_16,
            Level::List(list) => {
                let digits = doc.highest(*list).checked_ilog10().unwrap_or_default() + 1;
                let number = self.digit * (digits + 1) as f32 + metrics::SPACE_8;
                number.max(metrics::LIST_INDENT)
            }
        };
        // In a narrow window the words keep half of it, and each level gets its share of the rest.
        let all: f32 = levels.iter().map(of).sum();
        let some: f32 = levels[..count].iter().map(of).sum();
        let most = width * 0.5;
        if all > most { some * most / all } else { some }
    }
}

/// Gives each column of a table its width. `columns` has the widths of the widest cell and of the
/// widest word. When all have no room the wide ones wrap, and when that is not enough the table is
/// wider than `room`.
fn shared(columns: &[(f32, f32)], room: f32) -> Vec<f32> {
    let least = |(whole, word): &(f32, f32)| word.min(metrics::CELL_MAX).min(*whole);
    let all = |most: f32| {
        let widths = columns.iter().map(move |column| {
            let (whole, least) = (column.0, least(column));
            whole.min(most).max(least)
        });
        widths.collect::<Vec<_>>()
    };
    let sum = |widths: &[f32]| widths.iter().sum::<f32>();
    let widest = columns.iter().map(|(whole, _)| *whole).fold(0.0, f32::max);
    if sum(&all(widest)) <= room {
        return all(widest);
    }
    if sum(&all(0.0)) > room {
        // It scrolls, so the words have the room to be read.
        return all(metrics::CELL_MAX);
    }
    let (mut low, mut high) = (0.0, widest);
    while high - low > metrics::LINE * 0.5 {
        let middle = (low + high) * 0.5;
        if sum(&all(middle)) <= room {
            low = middle;
        } else {
            high = middle;
        }
    }
    all(low)
}

/// Half a point is nothing to scroll for.
pub(super) fn is_too_wide(wide: f32, room: f32) -> bool {
    wide > room + metrics::LINE * 0.5
}

/// Whether a text has one line for sure, so that it does not have to be laid out. No letter is much
/// wider than it is high.
fn is_one_line(kind: Kind, words: &str, width: f32) -> bool {
    let letter = font(kind).size + metrics::SPACE_4;
    // A tab is wider than a letter.
    !words.contains(['\n', '\t']) && words.len() as f32 * letter <= width
}

/// The room around a piece.
pub(super) fn room(doc: &Doc, at: usize) -> Room {
    let pieces = doc.pieces();
    let Some(piece) = pieces.get(at) else {
        return Room::default();
    };
    let before = at.checked_sub(1).map(|at| &pieces[at]);
    let is_new = |other: Option<&Piece>| other.is_none_or(|other| other.group != piece.group);
    let pad = match piece.kind {
        Kind::Code => (
            if is_new(before) {
                metrics::SPACE_8
            } else {
                0.0
            },
            if is_new(pieces.get(at + 1)) {
                metrics::SPACE_8
            } else {
                0.0
            },
        ),
        Kind::Row { .. } => (metrics::CELL_PAD.y, metrics::CELL_PAD.y),
        _ => (0.0, 0.0),
    };
    Room {
        gap: before.map_or(0.0, |before| gap(doc, before, piece)),
        above: pad.0,
        below: pad.1,
    }
}

fn gap(doc: &Doc, before: &Piece, piece: &Piece) -> f32 {
    let is_list = |level: &Level| matches!(level, Level::List(_));
    let is_same_list = || {
        let levels = doc.levels(before);
        doc.levels(piece)
            .iter()
            .any(|level| is_list(level) && levels.contains(level))
    };
    let is_diagram = piece
        .group
        .is_some_and(|group| doc.diagram(group).is_some());
    match (before.kind, piece.kind) {
        _ if piece.goes_on || piece.group.is_some() && piece.group == before.group => 0.0,
        (_, Kind::Raw) => 0.0,
        (_, Kind::Heading(1)) => metrics::SPACE_24,
        (_, Kind::Heading(2)) => metrics::SPACE_20,
        (_, Kind::Heading(_) | Kind::Rule) | (Kind::Rule, _) => metrics::SPACE_16,
        // The frame of a hit needs some room.
        (Kind::Heading(_), Kind::Code) if is_diagram => metrics::SPACE_12,
        (Kind::Heading(1 | 2), _) => metrics::SPACE_8,
        (Kind::Heading(_), Kind::Code | Kind::Row { .. }) => metrics::SPACE_8,
        (Kind::Heading(_), _) => metrics::SPACE_4,
        _ if is_same_list() => metrics::SPACE_4,
        _ => metrics::SPACE_12,
    }
}

fn font(kind: Kind) -> FontId {
    match kind {
        Kind::Heading(1) => metrics::display(),
        Kind::Heading(2) => metrics::heading(),
        Kind::Heading(_) | Kind::Row { is_head: true } => metrics::reading_strong(),
        Kind::Code | Kind::Raw => metrics::mono(),
        Kind::Paragraph | Kind::Row { .. } | Kind::Rule => metrics::reading(),
    }
}

pub(super) fn line_height(kind: Kind) -> f32 {
    match kind {
        Kind::Heading(1) => metrics::DISPLAY_LINE,
        Kind::Code | Kind::Raw => metrics::CODE_LINE,
        _ => metrics::READING_LINE,
    }
}

/// How the words of a piece look without a style.
pub(super) fn plain(kind: Kind, colour: Color32) -> TextFormat {
    TextFormat {
        line_height: Some(line_height(kind)),
        ..TextFormat::simple(font(kind), colour)
    }
}

/// The line below the text of a page.
pub(super) fn below(
    ui: &Ui,
    line: &str,
    width: f32,
    colour: Color32,
) -> std::sync::Arc<egui::Galley> {
    let start = crate::bidi::Start::Left;
    crate::bidi::some_lines(ui, line, start, metrics::body(), colour, width, usize::MAX)
}

/// How the words look, with the ones that a search found.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    pub doc: &'a Doc,
    pub palette: &'a Palette,
    /// In their order.
    pub found: &'a [Range<usize>],
}

impl<'a> Look<'a> {
    /// To find out a size, for which the colours make no difference.
    fn measure(doc: &'a Doc) -> Self {
        Self {
            doc,
            palette: &crate::theme::LIGHT,
            found: &[],
        }
    }

    /// A part of the text in lines of `width`.
    pub fn job(&self, kind: Kind, part: &Range<usize>, width: f32) -> LayoutJob {
        let mut job = LayoutJob {
            text: self.doc.text()[part.clone()].to_owned(),
            wrap: TextWrapping::wrap_at_width(width),
            ..LayoutJob::default()
        };
        let mut at = part.start;
        let mut add = |to: usize, style: Style| {
            self.add(&mut job, part.start, at..to, self.format(kind, style));
            at = at.max(to);
        };
        for (styled, style) in self.doc.styles(part) {
            add(styled.start, Style::default());
            add(styled.end, style);
        }
        add(part.end, Style::default());
        if job.sections.is_empty() {
            // A line without a letter is as high as the others.
            let nothing = ByteIndex(0)..ByteIndex(0);
            let format = self.format(kind, Style::default());
            job.sections.push(LayoutSection::new(nothing, format));
        }
        job
    }

    /// Adds a part with one look, which the found words split.
    fn add(&self, job: &mut LayoutJob, start: usize, part: Range<usize>, format: TextFormat) {
        let first = self.found.partition_point(|word| word.end <= part.start);
        let mut at = part.start;
        let mut push = |to: usize, format: &TextFormat| {
            if at < to {
                let range = ByteIndex(at - start)..ByteIndex(to - start);
                match job.sections.last_mut() {
                    // Each section takes time.
                    Some(last) if last.format == *format => last.byte_range.end = range.end,
                    _ => job.sections.push(LayoutSection::new(range, format.clone())),
                }
                at = to;
            }
        };
        for word in &self.found[first..] {
            if word.start >= part.end {
                break;
            }
            push(word.start.max(part.start), &format);
            let mut found = format.clone();
            found.background = self.palette.tint_pressed();
            found.background_corner_radius = CornerRadius::ZERO;
            found.underline = Stroke::new(metrics::FOUND_LINE, self.palette.ink);
            push(word.end.min(part.end), &found);
        }
        push(part.end, &format);
    }

    fn format(&self, kind: Kind, style: Style) -> TextFormat {
        let ink = self.palette.ink;
        let mut format = plain(kind, ink);
        format.italics = style.is_italic;
        let line = Stroke::new(metrics::LINE, ink);
        if style.is_struck {
            format.strikethrough = line;
        }
        if style.link.is_some() {
            format.underline = line;
        }
        if style.is_code {
            format.font_id = metrics::mono();
            format.background = self.palette.side;
            format.background_margin = Margin::symmetric(metrics::SPACE_2 as i8, 0);
            format.background_corner_radius = CornerRadius::same(metrics::RADIUS_PAGE);
        } else if style.is_bold && matches!(kind, Kind::Paragraph | Kind::Row { is_head: false }) {
            format.font_id = metrics::reading_strong();
        }
        if style.shift != Shift::None {
            format.font_id = metrics::raised();
            // With a height of its own egui would put it into the middle.
            format.line_height = None;
            format.valign = if style.shift == Shift::Up {
                Align::TOP
            } else {
                Align::BOTTOM
            };
        }
        format
    }
}

/// How VoiceOver says a piece.
pub(super) fn spoken(doc: &Doc, piece: &Piece) -> String {
    if matches!(piece.kind, Kind::Row { .. }) {
        let cells = doc
            .cells(piece)
            .iter()
            .map(|cell| &doc.text()[cell.clone()]);
        let cells: Vec<_> = cells.filter(|cell| !cell.is_empty()).collect();
        return cells.join(", ").replace('\n', " ");
    }
    let mut text = String::new();
    for mark in doc.marks(piece) {
        match mark.sign {
            Sign::Dot => {}
            Sign::Number(number) => text.push_str(&format!("{number}. ")),
            Sign::Box(true) => text.push_str("Done: "),
            Sign::Box(false) => text.push_str("Not done: "),
        }
    }
    text.push_str(&doc.text()[piece.text.clone()]);
    text
}

/// The side of its column at which a cell begins.
pub(super) fn side(align: md::Align) -> Align {
    match align {
        md::Align::Left => Align::Min,
        md::Align::Middle => Align::Center,
        md::Align::Right => Align::Max,
    }
}

/// A text that was laid out, with where it stands.
pub(super) struct Shown {
    pub page: usize,
    /// The part of the text of its page.
    pub part: Range<usize>,
    pub piece: usize,
    pub at: egui::Pos2,
    /// Not for a diagram, which is marked as a whole.
    pub text: Option<Rich>,
    /// What of it can be seen.
    pub seen: egui::Rect,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_has_the_width_that_it_needs_or_that_there_is() {
        // All have their room.
        assert_eq!(shared(&[(50.0, 20.0), (80.0, 40.0)], 200.0), [50.0, 80.0]);
        // The wide one wraps, the narrow ones do not.
        let widths = shared(&[(50.0, 20.0), (900.0, 40.0), (30.0, 30.0)], 300.0);
        assert_eq!([widths[0], widths[2]], [50.0, 30.0]);
        assert!(widths[1] <= 220.0 && widths[1] > 218.0, "{widths:?}");
        // Two wide ones share.
        let widths = shared(&[(900.0, 40.0), (600.0, 40.0)], 300.0);
        assert!((widths[0] - widths[1]).abs() < 1.0);
        // A long word keeps its width beside others.
        let widths = shared(&[(900.0, 100.0), (900.0, 20.0)], 150.0);
        assert_eq!(widths[0], 100.0);
        // Not even the words have room, so it scrolls and nothing is narrow.
        let widths = shared(&[(900.0, 100.0), (60.0, 50.0)], 120.0);
        assert_eq!(widths, [metrics::CELL_MAX, 60.0]);
        // One word without an end does not take all.
        let widths = shared(&[(9_000.0, 9_000.0), (90.0, 90.0)], 300.0);
        assert!(widths[0] <= 210.0 && widths[1] == 90.0, "{widths:?}");
    }
}
