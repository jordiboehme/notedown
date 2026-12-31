//! The text of a page, ready to be drawn: its Markdown as a flat list of [`Piece`]s, one below the
//! other.
//!
//! The text comes from the OCR, so nothing in it is trusted. The only HTML with an effect is
//! `<sup>`, `<sub>` and `<br>`, a picture is its words and its address, and only an address of the web is a link. All
//! else shows as it was written.
//!
//! A list and not a tree, so that a page which is nested without end needs no stack, and a window finds
//! what is in view without a walk. How deep a piece stands is in its [`Level`]s.
//!
//! [`Doc::text`] is the readable text of the whole page with its line ends, with tabs between the cells
//! of a table and with the numbers of a list. A part of it is what a copy gives. Each piece knows its
//! part, and which part of the Markdown it came from.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::panic::catch_unwind;
use std::sync::Arc;

use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, OffsetIter, Options, Parser, Tag, TagEnd,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::text::silent;

/// The most of a page that shows, in bytes. A page of handwriting has a few thousand.
pub const LONGEST: usize = 1 << 20;
/// A longer paragraph goes on in another piece. A piece is laid out as a whole.
const PIECE: usize = 4_000;
/// The same for a line of code, which does not wrap.
const CODE_PIECE: usize = 1_000;
/// How many parts with a look of their own a piece can have. Each one is laid out on its own.
const LOOKS: usize = 100;
/// How many lists and quotes can stand in each other. What is deeper shows as it was written.
pub const DEEPEST: usize = 8;
/// The most of an address that can be opened, and of its host with the port, in bytes.
const LONGEST_ADDRESS: usize = 2_000;
const LONGEST_HOST: usize = 260;
/// How many signs of the start and of the end of a longer address show. The host shows in any case.
const SHOWN_START: usize = 160;
const SHOWN_END: usize = 40;
/// A table with more columns shows as it was written.
pub const COLUMNS: usize = 64;
/// How many signs a `<br />` has at most.
const BREAK: usize = 8;
/// How many cells of a column are remembered as the widest ones.
const WIDEST: usize = 6;

/// See the module.
#[derive(Default)]
pub struct Doc {
    text: String,
    pieces: Vec<Piece>,
    /// In their order. What has no style is not in it.
    styles: Vec<(Range<usize>, Style)>,
    /// The levels of all pieces. Those of one stand together.
    levels: Vec<Level>,
    /// The highest number of each list.
    lists: Vec<u64>,
    marks: Vec<Mark>,
    cells: Vec<Range<usize>>,
    groups: Vec<Group>,
    links: Vec<Address>,
}

/// A part of the page that is laid out on its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: Kind,
    /// Its part of [`Doc::text`].
    pub text: Range<usize>,
    /// Its part of the Markdown.
    pub source: Range<usize>,
    /// It is the rest of the piece before it, which was too long.
    pub goes_on: bool,
    /// Which one of [`Doc::groups`] it belongs to.
    pub group: Option<usize>,
    levels: Range<usize>,
    marks: Range<usize>,
    cells: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// From 1, the biggest one, to 6.
    Heading(u8),
    /// A line of code.
    Code,
    /// A row of a table.
    Row {
        is_head: bool,
    },
    /// A line across the page.
    Rule,
    /// A line of the Markdown itself.
    Raw,
}

/// What a piece stands in, from the outside to the inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Quote,
    /// An item of this list, see [`Doc::highest`].
    List(usize),
}

/// What stands before the first piece of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Which one of the levels of the piece it belongs to.
    pub level: usize,
    pub sign: Sign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Dot,
    Number(u64),
    /// A box, with whether it is ticked.
    Box(bool),
}

/// The pieces of a table or of a block of code. They scroll sideways together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub pieces: Range<usize>,
    pub of: Of,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    Code {
        /// What stands behind the fence: "mermaid", or nothing.
        language: String,
        /// The line that is about the widest one.
        widest: Range<usize>,
    },
    Table(Vec<Column>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub align: Align,
    /// The cells that are about the widest ones, so that not all have to be laid out.
    pub widest: Vec<Range<usize>>,
    /// The word that is about the widest one.
    pub word: Range<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Middle,
    Right,
}

/// How a part of the text looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub is_bold: bool,
    pub is_italic: bool,
    pub is_struck: bool,
    pub is_code: bool,
    pub shift: Shift,
    /// Which one of [`Doc::link`].
    pub link: Option<usize>,
}

/// Small letters above or below the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    None,
    Up,
    Down,
}

/// An address of the web, `http` or `https`. There is no other way to make one than from a link that
/// may be opened.
#[derive(Clone, PartialEq, Eq)]
pub struct Address(Arc<str>);

impl Address {
    pub fn new(address: &str) -> Option<Self> {
        let (scheme, rest) = address.split_once("://")?;
        let is_web = ["http", "https"]
            .iter()
            .any(|one| one.eq_ignore_ascii_case(scheme));
        let host = host(rest);
        // What stands before an @ only looks like the host.
        let has_host = !host.is_empty() && host.len() <= LONGEST_HOST && !host.contains('@');
        // A sign that cannot be seen, or that turns the others round, hides where it leads to.
        let is_seen = |sign: char| {
            !sign.is_whitespace()
                && !sign.is_control()
                && !"\"<>".contains(sign)
                && !is_hidden(sign)
        };
        let is_short = address.len() <= LONGEST_ADDRESS;
        let is_good = is_web && has_host && is_short && address.chars().all(is_seen);
        is_good.then(|| Self(address.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The address for the user to read. In a long one "..." stands for a part behind the host.
    pub fn short(&self) -> Cow<'_, str> {
        let count = self.0.chars().count();
        let rest = self.0.find("://").map_or(0, |at| at + "://".len());
        // With the sign that ends it, so that nothing else looks like the host.
        let host = rest + host(&self.0[rest..]).len();
        let first = (self.0[..host].chars().count() + 1).max(SHOWN_START);
        if count <= first + SHOWN_END {
            return Cow::Borrowed(&self.0);
        }
        let start = self.0.chars().take(first);
        let end = self.0.chars().skip(count - SHOWN_END);
        Cow::Owned(start.chain("...".chars()).chain(end).collect())
    }
}

silent!(Doc, Address);

/// The host of an address without its scheme, with what stands before it. A browser takes a \ for a /.
fn host(rest: &str) -> &str {
    &rest[..rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len())]
}

/// Signs without a shape, and those that change the direction of the text.
fn is_hidden(sign: char) -> bool {
    matches!(
        sign,
        '\u{ad}' | '\u{34f}' | '\u{61c}'
            | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}'
    )
}

/// The Markdown of a page. Do it on a worker: a page can be long. A page that the parser cannot read
/// shows as it was written.
pub fn parse(source: &str) -> Doc {
    catch_unwind(|| Reader::new(source).read()).unwrap_or_else(|_| raw(source))
}

/// The Markdown itself, line by line.
pub fn raw(source: &str) -> Doc {
    let mut doc = Doc {
        text: source.to_owned(),
        ..Doc::default()
    };
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let end = at + line.trim_end_matches(['\n', '\r']).len();
        doc.add(Piece::new(Kind::Raw, at..end, at..end), |part| part);
        at += line.len();
    }
    doc
}

impl Piece {
    fn new(kind: Kind, text: Range<usize>, source: Range<usize>) -> Self {
        Self {
            kind,
            text,
            source,
            goes_on: false,
            group: None,
            levels: 0..0,
            marks: 0..0,
            cells: 0..0,
        }
    }
}

impl Doc {
    /// The readable text of the page.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// From the top to the bottom. The parts that they have in the text and in the Markdown are in
    /// their order too.
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn levels(&self, piece: &Piece) -> &[Level] {
        &self.levels[piece.levels.clone()]
    }

    /// The source of a group that is a diagram, whether it can be drawn or not.
    pub fn diagram(&self, group: usize) -> Option<&str> {
        let group = self.groups.get(group)?;
        let is_one = matches!(&group.of, Of::Code { language, .. } if language == "mermaid");
        let pieces = &self.pieces[group.pieces.clone()];
        let (first, last) = pieces.first().zip(pieces.last())?;
        is_one.then(|| &self.text[first.text.start..last.text.end])
    }

    /// The highest number of a list, for the room that its numbers need. 0 when it has none.
    pub fn highest(&self, list: usize) -> u64 {
        self.lists.get(list).copied().unwrap_or_default()
    }

    pub fn marks(&self, piece: &Piece) -> &[Mark] {
        &self.marks[piece.marks.clone()]
    }

    /// The cells of a row, as parts of the text. Empty ones at its end are left out.
    pub fn cells(&self, piece: &Piece) -> &[Range<usize>] {
        &self.cells[piece.cells.clone()]
    }

    /// Whether a piece is one of many like it: an item, a row or a line.
    pub fn is_line(&self, piece: &Piece) -> bool {
        let is_list = |level: &Level| matches!(level, Level::List(_));
        matches!(piece.kind, Kind::Code | Kind::Row { .. } | Kind::Raw)
            || self.levels(piece).iter().any(is_list)
    }

    pub fn link(&self, link: usize) -> Option<&Address> {
        self.links.get(link)
    }

    /// How a part of the text looks: the parts of it that have a style.
    pub fn styles<'a>(
        &'a self,
        part: &Range<usize>,
    ) -> impl Iterator<Item = (Range<usize>, Style)> + use<'a> {
        let first = self.styles.partition_point(|(at, _)| at.end <= part.start);
        let (start, end) = (part.start, part.end);
        let there = self.styles[first..].iter();
        let there = there.take_while(move |(at, _)| at.start < end);
        there.map(move |(at, style)| (at.start.max(start)..at.end.min(end), *style))
    }

    /// The pieces of which something came from this part of the Markdown.
    pub fn pieces_from(&self, source: &Range<usize>) -> Range<usize> {
        let pieces = &self.pieces;
        let first = pieces.partition_point(|piece| piece.source.end <= source.start);
        let end = pieces.partition_point(|piece| piece.source.start < source.end);
        first..end.max(first)
    }

    /// Where the text has the piece that this place in the Markdown belongs to.
    pub fn piece_of(&self, source: usize) -> usize {
        let after = self
            .pieces
            .partition_point(|piece| piece.source.start <= source);
        after.saturating_sub(1)
    }

    /// How long a piece can be that begins like this one, in bytes.
    fn most(&self, rest: &Piece) -> usize {
        let most = match rest.kind {
            Kind::Code => CODE_PIECE,
            _ => PIECE,
        };
        let end = rest.text.end.min(rest.text.start + most);
        let mut last: Option<(usize, Style)> = None;
        let mut looks = 0;
        for (at, style) in self.styles(&(rest.text.start..end)) {
            // Two links that touch look like one.
            let look = Style {
                link: style.link.map(|_| 0),
                ..style
            };
            if last != Some((at.start, look)) {
                looks += 1;
            }
            if looks > LOOKS {
                return at.start - rest.text.start;
            }
            last = Some((at.end, look));
        }
        most
    }

    /// Adds a piece, as more than one when it is long. `source` says where a place in the text came
    /// from.
    fn add(&mut self, piece: Piece, source: impl Fn(usize) -> usize) {
        let mut rest = piece;
        loop {
            let end = rest.text.start + piece_end(&self.text[rest.text.clone()], self.most(&rest));
            if end == rest.text.end {
                self.pieces.push(rest);
                return;
            }
            let from = source(end).clamp(rest.source.start, rest.source.end);
            let mut part = rest.clone();
            part.text.end = end;
            part.source.end = from;
            self.pieces.push(part);
            rest.text.start = end;
            rest.source.start = from;
            rest.goes_on = true;
            rest.marks = 0..0;
        }
    }
}

/// Where a piece of a long text ends: behind a word if there is one, and never inside a sign.
fn piece_end(text: &str, most: usize) -> usize {
    if text.len() <= most {
        return text.len();
    }
    let least = text.floor_char_boundary(most / 2);
    let most = text.floor_char_boundary(most);
    let near = &text[least..most];
    if let Some(at) = near.rfind('\n').or_else(|| near.rfind(char::is_whitespace)) {
        let sign = near[at..].chars().next().map_or(0, char::len_utf8);
        return least + at + sign;
    }
    // Only a part is looked at, so that a sign without an end cannot take all.
    let from = text.floor_char_boundary(most.saturating_sub(100));
    let to = text.floor_char_boundary(most + 100);
    let edges = text[from..to].grapheme_indices(true);
    let edges = edges.map(|(at, _)| from + at).skip(1);
    edges.take_while(|at| *at <= most).last().unwrap_or(most)
}

/// About how much room a text needs in its line, to find the widest one.
fn room(text: &str) -> usize {
    let of = |sign: char| match sign {
        '\t' => 4,
        '\u{1100}'.. => 2,
        _ => 1,
    };
    let lines = text.split('\n');
    lines
        .map(|line| line.chars().map(of).sum())
        .max()
        .unwrap_or_default()
}

/// Whether a tag is `<br>`, `<br/>` or `<br />`.
fn is_break(tag: &str) -> bool {
    let name = tag
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'));
    let name = name.map(|name| name.strip_suffix('/').unwrap_or(name).trim_end());
    name.is_some_and(|name| name.eq_ignore_ascii_case("br"))
}

/// Takes the first `<br>` of a text: what stands before it, and how long both are.
fn next_break(text: &str) -> Option<(&str, usize)> {
    text.match_indices('<').find_map(|(at, _)| {
        let end = at
            + text[at..]
                .char_indices()
                .take(BREAK)
                .find(|(_, sign)| *sign == '>')?
                .0
            + 1;
        is_break(&text[at..end]).then_some((&text[..at], end))
    })
}

/// The `<sup>` or `<sub>` that a tag is, and whether it is the closing one.
fn shift_of(tag: &str) -> Option<(Shift, bool)> {
    let is = |name: &str| tag.eq_ignore_ascii_case(name);
    let all = [
        ("<sup>", Shift::Up, false),
        ("</sup>", Shift::Up, true),
        ("<sub>", Shift::Down, false),
        ("</sub>", Shift::Down, true),
    ];
    let found = all.into_iter().find(|(name, ..)| is(name))?;
    Some((found.1, found.2))
}

/// Reads the events of the parser into a [`Doc`].
struct Reader<'a> {
    source: &'a str,
    events: OffsetIter<'a>,
    doc: Doc,
    /// What the reader stands in.
    levels: Vec<Level>,
    /// The next number of each list that the reader stands in.
    numbers: Vec<Option<u64>>,
    /// The marks of items that have no piece yet.
    marks: Vec<Mark>,
    /// Where these items begin.
    from: Option<usize>,
    /// The words of the paragraph that is read, and where all of it stands.
    words: Vec<(Event<'a>, Range<usize>)>,
    place: Option<Range<usize>>,
    /// Which part of the text came from where, for the piece that is read.
    origins: Vec<(Range<usize>, Range<usize>)>,
}

impl<'a> Reader<'a> {
    fn new(source: &'a str) -> Self {
        let options =
            Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
        Self {
            source,
            events: Parser::new_ext(source, options).into_offset_iter(),
            doc: Doc::default(),
            levels: Vec::new(),
            numbers: Vec::new(),
            marks: Vec::new(),
            from: None,
            words: Vec::new(),
            place: None,
            origins: Vec::new(),
        }
    }

    fn read(mut self) -> Doc {
        while let Some((event, at)) = self.events.next() {
            match event {
                Event::Start(tag) => self.start(tag, at),
                Event::End(tag) => self.end(tag, at),
                Event::Rule => {
                    self.end_words(Kind::Paragraph);
                    self.begin(true, true);
                    let text = self.doc.text.len();
                    self.piece(Kind::Rule, text..text, at, None);
                }
                Event::TaskListMarker(is_ticked) => match self.marks.last_mut() {
                    Some(mark) if mark.sign == Sign::Dot => mark.sign = Sign::Box(is_ticked),
                    _ => {
                        let sign = if is_ticked { "[x] " } else { "[ ] " };
                        self.word(Event::Text(sign.into()), at);
                    }
                },
                other => self.word(other, at),
            }
        }
        self.end_words(Kind::Paragraph);
        // Only addresses for links that are not there.
        if self.doc.pieces.is_empty() && !self.source.trim().is_empty() {
            self.plain(0..self.source.len());
        }
        self.doc
    }

    fn start(&mut self, tag: Tag<'a>, at: Range<usize>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } => {
                self.end_words(Kind::Paragraph);
                self.place = Some(at);
            }
            Tag::BlockQuote(_) | Tag::List(_) if self.levels.len() == DEEPEST => {
                self.end_words(Kind::Paragraph);
                self.skip();
                self.plain(at);
            }
            Tag::BlockQuote(_) => {
                self.end_words(Kind::Paragraph);
                self.from.get_or_insert(at.start);
                self.levels.push(Level::Quote);
            }
            Tag::List(first) => {
                self.end_words(Kind::Paragraph);
                self.levels.push(Level::List(self.doc.lists.len()));
                self.numbers.push(first);
                self.doc.lists.push(0);
            }
            Tag::Item => {
                self.end_words(Kind::Paragraph);
                self.item(at.start);
            }
            Tag::CodeBlock(kind) => {
                self.end_words(Kind::Paragraph);
                self.code(kind, at);
            }
            Tag::Table(aligns) => {
                self.end_words(Kind::Paragraph);
                self.table(&aligns, at);
            }
            Tag::HtmlBlock => {
                self.end_words(Kind::Paragraph);
                self.place = Some(at);
            }
            other => self.word(Event::Start(other), at),
        }
    }

    fn end(&mut self, tag: TagEnd, at: Range<usize>) {
        match tag {
            TagEnd::Paragraph | TagEnd::HtmlBlock => self.end_words(Kind::Paragraph),
            TagEnd::Heading(level) => self.end_words(Kind::Heading(match level {
                HeadingLevel::H1 => 1,
                HeadingLevel::H2 => 2,
                HeadingLevel::H3 => 3,
                HeadingLevel::H4 => 4,
                HeadingLevel::H5 => 5,
                HeadingLevel::H6 => 6,
            })),
            TagEnd::Item => {
                self.end_words(Kind::Paragraph);
                // An item without a word has its place too.
                if !self.marks.is_empty() {
                    self.begin(true, true);
                    let text = self.doc.text.len();
                    self.piece(Kind::Paragraph, text..text, at, None);
                }
            }
            TagEnd::BlockQuote(_) => {
                self.end_words(Kind::Paragraph);
                self.levels.pop();
            }
            TagEnd::List(_) => {
                self.levels.pop();
                self.numbers.pop();
            }
            other => self.word(Event::End(other), at),
        }
    }

    fn item(&mut self, start: usize) {
        self.from.get_or_insert(start);
        let Some((Level::List(list), number)) = self.levels.last().zip(self.numbers.last_mut())
        else {
            return;
        };
        let sign = number.map_or(Sign::Dot, |number| {
            self.doc.lists[*list] = number;
            Sign::Number(number)
        });
        *number = number.map(|number| number.saturating_add(1));
        self.marks.push(Mark {
            level: self.levels.len() - 1,
            sign,
        });
    }

    fn word(&mut self, event: Event<'a>, at: Range<usize>) {
        let place = self.place.get_or_insert(at.clone());
        place.end = place.end.max(at.end);
        self.words.push((event, at));
    }

    /// The paragraph that is read is over, if there is one.
    fn end_words(&mut self, kind: Kind) {
        let Some(place) = self.place.take() else {
            return;
        };
        let words = std::mem::take(&mut self.words);
        let before = self.doc.text.len();
        self.begin(true, true);
        let start = self.doc.text.len();
        self.write(&words);
        // The same room again: a page can have a paragraph for each letter.
        self.words = words;
        self.words.clear();
        let end = start + self.doc.text[start..].trim_end().len();
        self.cut(end);
        if start == end && self.marks.is_empty() {
            self.doc.text.truncate(before);
            return;
        }
        self.piece(kind, start..end, place, None);
    }

    /// Reads over the rest of an element.
    fn skip(&mut self) {
        let mut open = 1;
        for (event, _) in self.events.by_ref() {
            match event {
                Event::Start(_) => open += 1,
                Event::End(_) => open -= 1,
                _ => {}
            }
            if open == 0 {
                return;
            }
        }
    }

    /// A part of the Markdown as it was written.
    fn plain(&mut self, at: Range<usize>) {
        self.begin(true, true);
        let source = self.source;
        let shown = source[at.clone()].trim_end();
        let start = self.doc.text.len();
        self.put(shown, &(at.start..at.start + shown.len()), true);
        let text = start..self.doc.text.len();
        self.piece(Kind::Paragraph, text, at, None);
    }

    fn code(&mut self, kind: CodeBlockKind<'a>, at: Range<usize>) {
        let language = match kind {
            CodeBlockKind::Fenced(info) => {
                info.split_whitespace().next().unwrap_or("").to_lowercase()
            }
            CodeBlockKind::Indented => String::new(),
        };
        let mut lines: Vec<(String, usize)> = vec![(String::new(), at.start)];
        for (event, at) in self.events.by_ref() {
            match event {
                Event::Text(text) => {
                    let mut from = at.start;
                    for part in text.split_inclusive('\n') {
                        if let Some(line) = lines.last_mut() {
                            line.0.push_str(part.trim_end_matches(['\n', '\r']));
                        }
                        from = (from + part.len()).min(at.end);
                        if part.ends_with('\n') {
                            lines.push((String::new(), from));
                        }
                    }
                }
                Event::End(_) => break,
                _ => {}
            }
        }
        // The line end of the last line begins no other.
        if lines.len() > 1 && lines.last().is_some_and(|(line, _)| line.is_empty()) {
            lines.pop();
        }
        let (group, first) = (self.doc.groups.len(), self.doc.pieces.len());
        let mut widest = (0, 0..0);
        let ends: Vec<_> = lines.iter().skip(1).map(|(_, from)| *from).collect();
        for (number, (line, from)) in lines.iter().enumerate() {
            // The spaces before a line of code mean something, so only a mark stands there.
            self.begin(number == 0, !self.marks.is_empty());
            let end = ends.get(number).copied().unwrap_or(at.end).max(*from);
            let start = self.doc.text.len();
            self.put(line, &(*from..end), true);
            let text = start..self.doc.text.len();
            // A line that is cut is as wide as its first part.
            let text_end = start + piece_end(&self.doc.text[text.clone()], CODE_PIECE);
            let room = room(&self.doc.text[start..text_end]);
            if number == 0 || room > widest.0 {
                widest = (room, start..text_end);
            }
            self.piece(Kind::Code, text, *from..end, Some(group));
        }
        self.doc.groups.push(Group {
            pieces: first..self.doc.pieces.len(),
            of: Of::Code {
                language,
                widest: widest.1,
            },
        });
    }

    fn table(&mut self, aligns: &[Alignment], at: Range<usize>) {
        if aligns.len() > COLUMNS {
            self.skip();
            self.plain(at);
            return;
        }
        let mut columns: Vec<_> = aligns.iter().map(Widest::new).collect();
        let group = self.doc.groups.len();
        let first = self.doc.pieces.len();
        let before = self.mark_state();
        let mut is_long = false;
        let mut words = Vec::new();
        let (mut row, mut cells) = (0, 0);
        while let Some((event, place)) = self.events.next() {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => {
                    self.begin(self.doc.pieces.len() == first, true);
                    row = self.doc.text.len();
                    cells = self.doc.cells.len();
                }
                Event::Start(Tag::TableCell) => words.clear(),
                Event::End(TagEnd::TableCell) => {
                    let column = self.doc.cells.len() - cells;
                    if column > 0 {
                        self.doc.text.push('\t');
                    }
                    let start = self.doc.text.len();
                    self.write(&words);
                    let end = self.doc.text[start..].trim_end_matches('\n').len();
                    self.cut(start + end);
                    let cell = start..self.doc.text.len();
                    is_long |= cell.len() > PIECE;
                    if let Some(column) = columns.get_mut(column) {
                        column.look_at(&self.doc.text, &cell);
                    }
                    self.doc.cells.push(cell);
                }
                Event::End(end @ (TagEnd::TableHead | TagEnd::TableRow)) => {
                    // Empty cells at the end. A hostile table is full of them.
                    while self.doc.cells.len() > cells
                        && self.doc.cells.last().is_some_and(Range::is_empty)
                    {
                        self.doc.cells.pop();
                    }
                    let last = self.doc.cells[cells..].last();
                    let end_of_text = last.map_or(row, |cell| cell.end);
                    self.doc.text.truncate(end_of_text);
                    let kind = Kind::Row {
                        is_head: end == TagEnd::TableHead,
                    };
                    let mut piece = self.start_piece(kind, row..end_of_text, place, Some(group));
                    piece.cells = cells..self.doc.cells.len();
                    self.doc.pieces.push(piece);
                }
                Event::End(TagEnd::Table) => break,
                other => words.push((other, place)),
            }
        }
        if is_long {
            self.restore(before);
            self.plain(at);
            return;
        }
        self.doc.groups.push(Group {
            pieces: first..self.doc.pieces.len(),
            of: Of::Table(columns.into_iter().map(Widest::column).collect()),
        });
    }

    /// Where all stands, for [`Self::restore`].
    fn mark_state(&self) -> Before {
        Before {
            text: self.doc.text.len(),
            pieces: self.doc.pieces.len(),
            styles: self.doc.styles.len(),
            levels: self.doc.levels.len(),
            cells: self.doc.cells.len(),
            links: self.doc.links.len(),
            doc_marks: self.doc.marks.len(),
            marks: self.marks.clone(),
            from: self.from,
        }
    }

    /// Takes back what was read since then.
    fn restore(&mut self, before: Before) {
        self.doc.text.truncate(before.text);
        self.doc.pieces.truncate(before.pieces);
        self.doc.styles.truncate(before.styles);
        self.doc.levels.truncate(before.levels);
        self.doc.cells.truncate(before.cells);
        self.doc.links.truncate(before.links);
        self.doc.marks.truncate(before.doc_marks);
        self.marks = before.marks;
        self.from = before.from;
    }

    // Writing.

    /// What stands before a piece in the text: the line end, and the marks of its items. `is_new`
    /// is not set for another line of the same table or code, and `indents` when it stands below the
    /// words of its item.
    fn begin(&mut self, is_new: bool, indents: bool) {
        self.origins.clear();
        let before = self.doc.pieces.last();
        let lists = |levels: &[Level]| {
            let is_list = |level: &&Level| matches!(level, Level::List(_));
            levels.iter().filter(is_list).count()
        };
        if let Some(before) = before {
            let is_one_list = self.doc.levels[before.levels.clone()]
                .iter()
                .any(|level| *level != Level::Quote && self.levels.contains(level));
            let is_near = !is_new || is_one_list;
            self.doc.text.push_str(if is_near { "\n" } else { "\n\n" });
        }
        let inside = self
            .marks
            .first()
            .map_or(self.levels.len(), |mark| mark.level);
        let inside = if indents { inside } else { 0 };
        for _ in 0..lists(&self.levels[..inside]) {
            self.doc.text.push_str("  ");
        }
        for mark in &self.marks {
            match mark.sign {
                Sign::Dot => self.doc.text.push_str("- "),
                Sign::Number(number) => self.doc.text.push_str(&format!("{number}. ")),
                Sign::Box(true) => self.doc.text.push_str("[x] "),
                Sign::Box(false) => self.doc.text.push_str("[ ] "),
            }
        }
    }

    /// A piece that stands where the reader is, with the marks that wait.
    fn start_piece(
        &mut self,
        kind: Kind,
        text: Range<usize>,
        source: Range<usize>,
        group: Option<usize>,
    ) -> Piece {
        let before = self.doc.pieces.last();
        let start = self
            .from
            .take()
            .map_or(source.start, |from| from.min(source.start));
        let start = start.max(before.map_or(0, |before| before.source.end));
        let mut piece = Piece::new(kind, text, start..source.end.max(start));
        piece.group = group;
        piece.levels = match before {
            Some(before) if self.doc.levels[before.levels.clone()] == self.levels => {
                before.levels.clone()
            }
            _ => {
                let first = self.doc.levels.len();
                self.doc.levels.extend(&self.levels);
                first..self.doc.levels.len()
            }
        };
        let first = self.doc.marks.len();
        self.doc.marks.append(&mut self.marks);
        piece.marks = first..self.doc.marks.len();
        piece
    }

    fn piece(
        &mut self,
        kind: Kind,
        text: Range<usize>,
        source: Range<usize>,
        group: Option<usize>,
    ) {
        let piece = self.start_piece(kind, text, source, group);
        let (origins, markdown) = (&self.origins, self.source);
        self.doc.add(piece, |place| {
            let after = origins.partition_point(|(text, _)| text.start <= place);
            let Some((text, source)) = after.checked_sub(1).map(|at| &origins[at]) else {
                return 0;
            };
            let near = (source.start + (place - text.start)).min(source.end);
            markdown.floor_char_boundary(near)
        });
    }

    /// Adds words to the text, without the signs that steer a terminal.
    fn put(&mut self, words: &str, from: &Range<usize>, keeps_tabs: bool) {
        let text = &mut self.doc.text;
        let start = text.len();
        for sign in words.chars() {
            match sign {
                '\0' => text.push(char::REPLACEMENT_CHARACTER),
                '\t' if !keeps_tabs => text.push(' '),
                '\n' | '\t' => text.push(sign),
                _ if sign.is_control() => {}
                _ => text.push(sign),
            }
        }
        if text.len() > start {
            self.origins.push((start..text.len(), from.clone()));
        }
    }

    /// Writes words with their styles.
    fn write(&mut self, words: &[(Event<'a>, Range<usize>)]) {
        let shifts = shifts(words);
        let (mut bold, mut italic, mut struck) = (0, 0, 0);
        let (mut up, mut down) = (false, false);
        let mut link = None;
        // The links and pictures that are open: where their words begin and where they lead to.
        let mut open: Vec<(usize, String)> = Vec::new();
        let first = self.doc.text.len();
        // Right behind a `<br>` a line end and spaces are only how the Markdown was written.
        let mut is_after_break = false;
        for (number, (event, at)) in words.iter().enumerate() {
            let start = self.doc.text.len();
            let mut is_code = false;
            let mut ends_in_break = false;
            match event {
                Event::Start(Tag::Strong) => bold += 1,
                Event::End(TagEnd::Strong) => bold -= 1,
                Event::Start(Tag::Emphasis) => italic += 1,
                Event::End(TagEnd::Emphasis) => italic -= 1,
                Event::Start(Tag::Strikethrough) => struck += 1,
                Event::End(TagEnd::Strikethrough) => struck -= 1,
                Event::Start(Tag::Link { dest_url, .. }) => {
                    link = Address::new(dest_url).map(|address| {
                        self.doc.links.push(address);
                        self.doc.links.len() - 1
                    });
                    open.push((start, dest_url.to_string()));
                }
                Event::Start(Tag::Image { dest_url, .. }) => {
                    open.push((start, dest_url.to_string()));
                }
                Event::End(end @ (TagEnd::Link | TagEnd::Image)) => {
                    let (from, address) = open.pop().unwrap_or_default();
                    let words = &self.doc.text[from..];
                    let is_link = *end == TagEnd::Link && link.is_some();
                    let is_same = address.is_empty() || words == address;
                    if words.is_empty() {
                        self.put(&address, at, false);
                    } else if !is_link && !is_same {
                        self.put(&format!(" ({address})"), at, false);
                    }
                }
                Event::InlineHtml(tag) if is_break(tag) => {
                    self.line_break(first, at);
                    ends_in_break = true;
                }
                Event::InlineHtml(tag) => match shifts.get(&number) {
                    Some((Shift::Up, is_end)) => up = !is_end,
                    Some((_, is_end)) => down = !is_end,
                    None => self.put(tag, at, false),
                },
                Event::Code(code) => {
                    is_code = true;
                    self.put(code, at, false);
                }
                Event::Text(text) if is_after_break => {
                    let words = text.trim_start_matches(' ');
                    let from = (at.start + text.len() - words.len()).min(at.end);
                    self.put(words, &(from..at.end), false);
                }
                Event::Text(text) => self.put(text, at, false),
                Event::Html(text) => ends_in_break = self.html(text, at, first, is_after_break),
                Event::SoftBreak if is_after_break => {}
                Event::SoftBreak => self.put(" ", at, false),
                Event::HardBreak => self.put("\n", at, false),
                _ => {}
            }
            let style = Style {
                is_bold: bold > 0,
                is_italic: italic > 0,
                is_struck: struck > 0,
                is_code,
                shift: match (up, down) {
                    (_, true) => Shift::Down,
                    (true, _) => Shift::Up,
                    _ => Shift::None,
                },
                link,
            };
            self.style(start..self.doc.text.len(), style);
            is_after_break = ends_in_break || is_after_break && self.doc.text.len() == start;
            if matches!(event, Event::End(TagEnd::Link)) {
                link = None;
            }
        }
    }

    /// A line of a block of HTML, which is plain text but for its `<br>`. Gives whether one was the last
    /// of it.
    fn html(&mut self, text: &str, at: &Range<usize>, first: usize, after_break: bool) -> bool {
        let mut rest = text;
        let mut is_after_break = after_break;
        loop {
            if is_after_break {
                let words = rest.trim_start_matches(' ');
                let words = words.strip_prefix('\r').unwrap_or(words);
                rest = words.strip_prefix('\n').unwrap_or(words);
            }
            let from = (at.start + text.len() - rest.len()).min(at.end);
            let Some((before, end)) = next_break(rest) else {
                self.put(rest, &(from..at.end), false);
                return is_after_break && rest.is_empty();
            };
            self.put(before, &(from..at.end), false);
            self.line_break(first, &(from..at.end));
            is_after_break = true;
            rest = &rest[end..];
        }
    }

    /// Begins another line, but not above the first word of what begins at `first`.
    fn line_break(&mut self, first: usize, at: &Range<usize>) {
        if self.doc.text.len() > first {
            self.put("\n", at, false);
        }
    }

    /// Takes away the end of the text, with its styles.
    fn cut(&mut self, end: usize) {
        self.doc.text.truncate(end);
        while let Some((at, _)) = self.doc.styles.last_mut() {
            if at.start < end {
                at.end = at.end.min(end);
                break;
            }
            self.doc.styles.pop();
        }
    }

    fn style(&mut self, at: Range<usize>, style: Style) {
        if at.is_empty() || style == Style::default() {
            return;
        }
        match self.doc.styles.last_mut() {
            Some((before, same)) if *same == style && before.end == at.start => before.end = at.end,
            _ => self.doc.styles.push((at, style)),
        }
    }
}

/// The tags of these words that move letters up or down, with whether they end it. One without the
/// other has no effect.
fn shifts(words: &[(Event<'_>, Range<usize>)]) -> HashMap<usize, (Shift, bool)> {
    let mut shifts = HashMap::new();
    let (mut up, mut down) = (None, None);
    for (number, (event, _)) in words.iter().enumerate() {
        let Event::InlineHtml(tag) = event else {
            continue;
        };
        let Some((shift, is_end)) = shift_of(tag) else {
            continue;
        };
        let open = if shift == Shift::Up {
            &mut up
        } else {
            &mut down
        };
        if !is_end {
            open.get_or_insert(number);
        } else if let Some(start) = open.take() {
            shifts.insert(start, (shift, false));
            shifts.insert(number, (shift, true));
        }
    }
    shifts
}

/// See [`Reader::restore`].
struct Before {
    text: usize,
    pieces: usize,
    styles: usize,
    levels: usize,
    cells: usize,
    links: usize,
    doc_marks: usize,
    marks: Vec<Mark>,
    from: Option<usize>,
}

/// Looks for the widest cells of a column.
struct Widest {
    align: Align,
    cells: Vec<(usize, Range<usize>)>,
    word: (usize, Range<usize>),
}

impl Widest {
    fn new(align: &Alignment) -> Self {
        Self {
            align: match align {
                Alignment::None | Alignment::Left => Align::Left,
                Alignment::Center => Align::Middle,
                Alignment::Right => Align::Right,
            },
            cells: Vec::new(),
            word: (0, 0..0),
        }
    }

    fn look_at(&mut self, text: &str, cell: &Range<usize>) {
        let words = &text[cell.clone()];
        let needs = room(words);
        let at = self.cells.partition_point(|(room, _)| *room >= needs);
        if needs > 0 && at < WIDEST {
            self.cells.insert(at, (needs, cell.clone()));
            self.cells.truncate(WIDEST);
        }
        for word in words.split_whitespace() {
            let needs = room(word);
            if needs > self.word.0 {
                let start = cell.start + (word.as_ptr() as usize - words.as_ptr() as usize);
                self.word = (needs, start..start + word.len());
            }
        }
    }

    fn column(self) -> Column {
        Column {
            align: self.align,
            widest: self.cells.into_iter().map(|(_, cell)| cell).collect(),
            word: self.word.1,
        }
    }
}
