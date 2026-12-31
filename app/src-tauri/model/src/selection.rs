//! What the user marked in the text of a note, over all its pages, and what a copy of it gives.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use crate::markdown::{Doc, Kind, Piece};
use crate::note::NoteRead;

/// A place in the text: a page, and a place in the text of its [`Doc`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub page: usize,
    pub at: usize,
}

/// See the module. Both ends are parts of a page: a click has an empty one, a double click a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Where the user began.
    first: Range<Spot>,
    /// Where they are now. It can be before the first one.
    last: Range<Spot>,
}

fn spots(page: usize, part: Range<usize>) -> Range<Spot> {
    let spot = |at| Spot { page, at };
    spot(part.start)..spot(part.end)
}

impl Selection {
    /// A part of a page.
    pub fn new(page: usize, part: Range<usize>) -> Self {
        let part = spots(page, part);
        Self {
            first: part.clone(),
            last: part,
        }
    }

    /// The whole note, or `None` when it has no text.
    pub fn all(read: &NoteRead, raw: bool) -> Option<Self> {
        let texts = read.pages().iter().map(|page| page.doc(raw).text());
        let mut texts = texts.enumerate().filter(|(_, text)| !text.is_empty());
        let (page, text) = texts.next()?;
        let first = spots(page, 0..text.len());
        let last = texts
            .next_back()
            .map(|(page, text)| spots(page, 0..text.len()));
        Some(Self {
            last: last.unwrap_or_else(|| first.clone()),
            first,
        })
    }

    /// The user goes on to another part.
    pub fn extend(&mut self, page: usize, part: Range<usize>) {
        self.last = spots(page, part);
    }

    pub fn is_empty(&self) -> bool {
        self.range().is_empty()
    }

    /// From the start to the end, wherever the user began.
    pub fn range(&self) -> Range<Spot> {
        self.first.start.min(self.last.start)..self.first.end.max(self.last.end)
    }

    /// What of this part of a page is marked.
    pub fn part(&self, page: usize, of: &Range<usize>) -> Option<Range<usize>> {
        let all = self.range();
        let of = spots(page, of.clone());
        let (start, end) = (all.start.max(of.start), all.end.min(of.end));
        // An empty line has nothing to mark, but it is between others.
        let is_there = start < end || (of.is_empty() && start == end && !all.is_empty());
        is_there.then_some(start.at..end.at)
    }

    /// What a copy gives.
    pub fn text(&self, read: &NoteRead, raw: bool) -> String {
        let Range { start, end } = self.range();
        let mut text = String::new();
        for (number, page) in read.pages().iter().enumerate() {
            if number < start.page || number > end.page {
                continue;
            }
            let doc = page.doc(raw);
            let all = doc.text();
            let from = if number == start.page { start.at } else { 0 };
            let to = if number == end.page {
                end.at
            } else {
                all.len()
            };
            let part = whole(doc, from..to);
            if !text.is_empty() && !part.is_empty() {
                text.push_str("\n\n");
            }
            copy(doc, part, &mut text);
        }
        text
    }
}

/// Adds a part of a page to a copy. A line break in a cell is a space there: a line of the copy is a row.
fn copy(doc: &Doc, part: Range<usize>, to: &mut String) {
    let pieces = doc.pieces();
    let first = pieces.partition_point(|piece| piece.text.end <= part.start);
    let mut at = part.start;
    let there = pieces[first..].iter();
    let there = there.take_while(|piece| piece.text.start < part.end);
    for row in there.filter(|piece| matches!(piece.kind, Kind::Row { .. })) {
        let cells = row.text.start.max(at)..row.text.end.min(part.end);
        to.push_str(&doc.text()[at..cells.start]);
        to.push_str(&doc.text()[cells.clone()].replace('\n', " "));
        at = cells.end;
    }
    to.push_str(&doc.text()[at..part.end]);
}

/// The part with the mark of its first item, when it is more than words of that item, and without the
/// one of an item that it does not reach.
fn whole(doc: &Doc, part: Range<usize>) -> Range<usize> {
    let text = doc.text();
    let mut start = text.floor_char_boundary(part.start);
    let mut end = text.floor_char_boundary(part.end).max(start);
    let pieces = doc.pieces();
    let touched = pieces.partition_point(|piece| piece.text.end < start)
        ..pieces.partition_point(|piece| piece.text.start < end);
    let Some(last) = touched.end.checked_sub(1) else {
        return start..start;
    };
    end = end.min(pieces[last].text.end).max(start);
    // Two pieces can meet at a place.
    let first = pieces.partition_point(|piece| piece.text.start < start);
    if first < last && pieces[first].text.start == start && !pieces[first].goes_on {
        let before = first
            .checked_sub(1)
            .map_or(0, |before| pieces[before].text.end);
        let ends = text[before..start].trim_start_matches(['\r', '\n']);
        start -= ends.len();
    }
    start..end
}

/// The word of a piece at this place, or what stands between two words.
pub fn word_at(doc: &Doc, piece: &Piece, at: usize) -> Range<usize> {
    let words = doc.text()[piece.text.clone()].split_word_bound_indices();
    let words = words.map(|(start, word)| {
        let start = piece.text.start + start;
        start..start + word.len()
    });
    let mut last = at..at;
    for word in words {
        last = word;
        if last.end > at {
            break;
        }
    }
    last
}

/// The piece with all that belongs to it when it was too long for one.
pub fn paragraph_at(doc: &Doc, piece: usize) -> Range<usize> {
    let pieces = doc.pieces();
    let mut first = piece;
    while pieces[first].goes_on && first > 0 {
        first -= 1;
    }
    let rest = pieces[piece + 1..].iter();
    let last = piece + rest.take_while(|piece| piece.goes_on).count();
    pieces[first].text.start..pieces[last].text.end
}
