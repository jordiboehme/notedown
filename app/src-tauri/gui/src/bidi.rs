//! Lines of text that nobody here wrote: names, folders, first words, reasons of errors. They can be
//! in Hebrew, Arabic or another script that goes from right to left, also mixed with English and
//! numbers.
//!
//! egui draws the letters of one word in the right order and joins the letters of Arabic. But it puts
//! the words, spaces and signs one after the other from left to right, as if all were English. Here
//! they come into the order of the eye. A line that is too long ends in "..." where its reader
//! stops, which can be on the left.
//!
//! What was laid out is only for the eye. VoiceOver gets the text as it is: give that to
//! `widget_info`, or draw with [`label`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat, TextWrapping};
use egui::{
    Color32, FontId, Galley, Label, Pos2, Rect, Response, RichText, Stroke, TextStyle, Ui,
    UiBuilder, Vec2,
};
use unicode_bidi::{BidiClass, Level, ParagraphBidiInfo, bidi_class};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::metrics;

/// Where a line starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// Where its first letter wants it: for names and for text somebody wrote.
    AsWritten,
    /// On the left: for a sentence of ours with a name in it, also when the name stands first.
    Left,
}

/// Words of a text that have a line below them and a colour of their own.
#[derive(Clone)]
pub(crate) struct Marks {
    /// In their order and whole signs: no letter is without its accent.
    places: Vec<Range<usize>>,
    colour: Color32,
}

impl Marks {
    const NONE: Self = Self {
        places: Vec::new(),
        colour: Color32::PLACEHOLDER,
    };

    /// `places` are the words in `text`, in their order.
    pub fn new(text: &str, places: &[Range<usize>], colour: Color32) -> Self {
        let mut edges: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).collect();
        edges.push(text.len());
        let whole = |place: &Range<usize>| {
            let from = edges.partition_point(|edge| *edge <= place.start);
            let to = edges.partition_point(|edge| *edge < place.end);
            edges[from.saturating_sub(1)]..edges[to.min(edges.len() - 1)]
        };
        Self {
            places: places.iter().map(whole).collect(),
            colour,
        }
    }

    fn has(&self, at: usize) -> bool {
        self.places.iter().any(|place| place.contains(&at))
    }

    fn format(&self, format: &TextFormat, is_marked: bool) -> TextFormat {
        let mut format = format.clone();
        if is_marked {
            format.color = self.colour;
            format.underline = Stroke::new(metrics::LINE, self.colour);
        }
        format
    }

    /// Splits the one section of a job at the words.
    fn split(&self, job: &mut LayoutJob) {
        let [whole] = &*job.sections else { return };
        if self.places.is_empty() {
            return;
        }
        let whole = whole.format.clone();
        let mut edges = vec![0, job.text.len()];
        edges.extend(
            self.places
                .iter()
                .flat_map(|place| [place.start, place.end]),
        );
        edges.sort_unstable();
        edges.dedup();
        let sections = edges.windows(2).map(|edge| {
            let range = ByteIndex(edge[0])..ByteIndex(edge[1]);
            LayoutSection::new(range, self.format(&whole, self.has(edge[0])))
        });
        job.sections = sections.collect();
    }
}

/// How each part of a text looks: where it begins, from the start to the end.
struct Looks(Vec<(usize, TextFormat)>);

impl Looks {
    fn of(job: &LayoutJob) -> Self {
        let looks = job.sections.iter();
        Self(
            looks
                .map(|section| (section.byte_range.start.0, section.format.clone()))
                .collect(),
        )
    }

    fn at(&self, at: usize) -> TextFormat {
        let after = self.0.partition_point(|(start, _)| *start <= at);
        let look = self.0.get(after.saturating_sub(1));
        look.map(|(_, format)| format.clone()).unwrap_or_default()
    }

    /// Whether another look begins at `at`.
    fn is_edge(&self, at: usize) -> bool {
        self.0
            .binary_search_by_key(&at, |(start, _)| *start)
            .is_ok()
    }
}

const CUT: char = '\u{2026}';

/// What is laid out: a text, or the rest of one with "..." in front.
struct Piece<'a> {
    text: Cow<'a, str>,
    marks: Cow<'a, Marks>,
    goes_left: bool,
    /// The direction of the whole text, when this is the rest of it.
    base: Option<Level>,
}

impl<'a> Piece<'a> {
    fn whole(text: &'a str, marks: &'a Marks) -> Self {
        Self {
            text: text.into(),
            marks: Cow::Borrowed(marks),
            goes_left: goes_left(text),
            base: None,
        }
    }

    fn rest(text: &str, marks: &Marks, at: usize) -> Self {
        let moved = |place: &Range<usize>| {
            let to = |edge: usize| edge - at + CUT.len_utf8();
            (place.start >= at).then(|| to(place.start)..to(place.end))
        };
        Self {
            text: format!("{CUT}{}", &text[at..]).into(),
            marks: Cow::Owned(Marks {
                places: marks.places.iter().filter_map(moved).collect(),
                colour: marks.colour,
            }),
            goes_left: goes_left(text),
            base: Some(ParagraphBidiInfo::new(text, None).paragraph_level),
        }
    }

    /// In at most `most` lines of `width`. Gives also how many bytes of the text are in view.
    fn lay_out(
        &self,
        ui: &Ui,
        start: Start,
        font: FontId,
        colour: Color32,
        wrap: TextWrapping,
    ) -> (Arc<Galley>, usize) {
        let mut job = LayoutJob::simple(self.text.clone().into_owned(), font, colour, 0.0);
        self.marks.split(&mut job);
        if self.goes_left {
            let lines = Lines {
                ui,
                looks: Looks::of(&job),
                width: wrap.max_width,
                base: self.base,
            };
            let (job, seen, cut) = lines.lay_out(&self.text, start, wrap.max_rows);
            let mut lines = lay_out(ui, job.job);
            if cut {
                Arc::make_mut(&mut lines).elided = true;
            }
            return (lines, seen);
        }
        job.break_on_newline = !wrap.break_anywhere;
        job.wrap = wrap;
        let lines = lay_out(ui, job);
        // One glyph for each character. The last one is "..." when the text was cut.
        let seen: usize = lines.rows.iter().map(|row| row.glyphs.len()).sum();
        let seen = seen - usize::from(lines.elided);
        let end = self.text.char_indices().nth(seen).map(|(at, _)| at);
        (lines, end.unwrap_or(self.text.len()))
    }
}

/// Lays out `text` in one line, with "..." where it ends when it is wider than `width`.
pub(crate) fn one_line(
    ui: &Ui,
    text: &str,
    font: FontId,
    colour: Color32,
    width: f32,
) -> Arc<Galley> {
    one_line_with(ui, text, &Marks::NONE, font, colour, width)
}

/// The same with some words marked.
pub(crate) fn one_line_with(
    ui: &Ui,
    text: &str,
    marks: &Marks,
    font: FontId,
    colour: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut piece = Piece::whole(text, marks);
    if piece.goes_left {
        piece.text = text.replace('\n', " ").into();
    }
    let wrap = TextWrapping::truncate_at_width(width.max(0.0));
    piece.lay_out(ui, Start::AsWritten, font, colour, wrap).0
}

/// Lays out `text` in at most `most` lines of `width`.
pub(crate) fn some_lines(
    ui: &Ui,
    text: &str,
    start: Start,
    font: FontId,
    colour: Color32,
    width: f32,
    most: usize,
) -> Arc<Galley> {
    let wrap = TextWrapping {
        max_rows: most,
        ..TextWrapping::wrap_at_width(width)
    };
    let none = Marks::NONE;
    let piece = Piece::whole(text, &none);
    piece.lay_out(ui, start, font, colour, wrap).0
}

/// How many words stand before the first found one, when the start of its line is left out.
const WORDS_BEFORE: usize = 3;

/// Lays out a line that was found in at most `most` lines of `width`. When its first found word would
/// be cut away, it begins a few words before that one, with "..." in front.
pub(crate) fn found_lines(
    ui: &Ui,
    text: &str,
    marks: &Marks,
    font: FontId,
    colour: Color32,
    width: f32,
    most: usize,
) -> Arc<Galley> {
    let wrap = if most == 1 {
        TextWrapping::truncate_at_width(width.max(0.0))
    } else {
        TextWrapping {
            max_rows: most,
            ..TextWrapping::wrap_at_width(width)
        }
    };
    let lay_out = |piece: &Piece<'_>| {
        let start = Start::AsWritten;
        piece.lay_out(ui, start, font.clone(), colour, wrap)
    };
    let (whole, end) = lay_out(&Piece::whole(text, marks));
    let first = marks.places.first().filter(|first| first.end > end);
    let Some(first) = first.filter(|first| first.start > 0) else {
        return whole;
    };
    let before = &text[..first.start];
    let spaces = before.char_indices().filter(|(_, c)| c.is_whitespace());
    let words = spaces.map(|(at, c)| at + c.len_utf8());
    let words =
        words.filter(|at| *at < first.start && !text[*at..].starts_with(char::is_whitespace));
    let words: Vec<_> = words.collect();
    let near = &words[words.len().saturating_sub(WORDS_BEFORE)..];
    let mut lines = whole;
    for at in near.iter().copied().chain([first.start]) {
        let piece = Piece::rest(text, marks, at);
        let (rest, end) = lay_out(&piece);
        lines = rest;
        if piece
            .marks
            .places
            .first()
            .is_some_and(|first| first.end <= end)
        {
            break;
        }
    }
    Arc::make_mut(&mut lines).elided = true;
    lines
}

/// A text with more than one look, laid out.
#[derive(Clone)]
pub(crate) struct Rich {
    pub lines: Arc<Galley>,
    turned: Option<Arc<Turned>>,
}

impl Rich {
    /// Whether the lines are in the order of the eye and not as they were written, so that only the
    /// whole text can be marked.
    pub fn is_turned(&self) -> bool {
        self.turned.is_some()
    }

    /// Where the letter that is drawn at this place of the lines stands in the text. In a word from right
    /// to left the last letter is drawn first.
    pub fn place(&self, at: usize) -> usize {
        let Some(turned) = &self.turned else {
            return at;
        };
        let sections = &turned.job.sections;
        let after = sections.partition_point(|section| section.byte_range.start.0 <= at);
        let Some(number) = after.checked_sub(1) else {
            return 0;
        };
        let range = &sections[number].byte_range;
        let word = &turned.job.text[range.start.0..range.end.0];
        let first = word.chars().next().map(bidi_class);
        let is_from_right = matches!(first, Some(BidiClass::R | BidiClass::AL));
        let before = if is_from_right {
            let drawn = word[..at - range.start.0].chars().count();
            let letter = word.char_indices().rev().nth(drawn);
            letter.map_or(0, |(at, _)| at)
        } else {
            at - range.start.0
        };
        turned.places[number] + before
    }
}

/// Lays out texts with more than one look. What goes from right to left has to be put in order first,
/// which takes a while, so that is kept as long as it is asked for in each frame.
#[derive(Default)]
pub(crate) struct RichTexts {
    /// By the number of the job, with whether it was asked for in this pass.
    kept: HashMap<u64, (Arc<Turned>, bool)>,
    pass: u64,
}

impl RichTexts {
    /// `job` has its width and its sections. A job for text from left to right can have a side of its
    /// own to begin at.
    pub fn lay_out(&mut self, ui: &Ui, job: LayoutJob) -> Rich {
        if !goes_left(&job.text) {
            return Rich {
                lines: lay_out(ui, job),
                turned: None,
            };
        }
        // What the last pass did not ask for is not in view any more.
        let pass = ui.ctx().cumulative_pass_nr();
        if std::mem::replace(&mut self.pass, pass) != pass {
            self.kept.retain(|_, (_, is_used)| std::mem::take(is_used));
        }
        let key = egui::util::hash(&job);
        let known = self.kept.get_mut(&key).map(|(turned, is_used)| {
            *is_used = true;
            turned.clone()
        });
        let turned = known.unwrap_or_else(|| {
            let lines = Lines {
                ui,
                looks: Looks::of(&job),
                width: job.wrap.max_width,
                base: None,
            };
            let (mut turned, ..) = lines.lay_out(&job.text, Start::AsWritten, usize::MAX);
            turned.job.halign = job.halign;
            let turned = Arc::new(turned);
            self.kept.insert(key, (turned.clone(), true));
            turned
        });
        Rich {
            lines: lay_out(ui, turned.job.clone()),
            turned: Some(turned),
        }
    }
}

/// Draws a text that was laid out here. `text` is the whole text as it is, for VoiceOver.
pub(crate) fn label(ui: &mut Ui, lines: Arc<Galley>, text: &str) -> Response {
    let as_it_is = lines.text() == text;
    let response = ui.add(Label::new(lines).selectable(false));
    if !as_it_is {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(text));
    }
    response
}

/// Draws a text that was laid out here at `at`, and it can be marked and copied. `name` is not the one of
/// another text in `ui`.
///
/// Lines from right to left are laid out in the order that they are seen in, so a part of them would be
/// copied in the wrong order. They cannot be marked, and neither can a text that was cut.
pub(crate) fn to_mark(
    ui: &mut Ui,
    name: impl egui::AsIdSalt,
    at: Pos2,
    lines: Arc<Galley>,
    text: &str,
) -> Response {
    let as_it_is = lines.text() == text;
    let at = Rect::from_min_size(at, lines.size());
    // A line can be a little longer than it says.
    let builder = UiBuilder::new()
        .id_salt(name)
        .max_rect(at.expand2(Vec2::X * metrics::LINE));
    let mut one = ui.new_child(builder);
    one.set_clip_rect(ui.clip_rect());
    let label = Label::new(lines).selectable(as_it_is);
    // The caller has the tooltip for a text that was cut, in the right order.
    let response = one.put(at, label.show_tooltip_when_elided(false));
    if !as_it_is {
        one.ctx()
            .accesskit_node_builder(response.id, |node| node.set_value(text));
    }
    response
}

/// Draws a sentence of ours in as many lines as it needs. It can have a name in it.
pub(crate) fn sentence(ui: &mut Ui, text: &str, font: FontId, colour: Color32) -> Response {
    if !goes_left(text) {
        let words = RichText::new(text).font(font).color(colour);
        return ui.add(Label::new(words).wrap().selectable(false));
    }
    let width = ui.available_width();
    let lines = some_lines(ui, text, Start::Left, font, colour, width, usize::MAX);
    label(ui, lines, text)
}

/// The whole `text` as a tooltip.
pub(crate) fn tooltip(response: Response, text: &str, start: Start) -> Response {
    if !goes_left(text) {
        return response.on_hover_text(text);
    }
    response.ctx.accesskit_node_builder(response.id, |node| {
        if node.description().is_none() {
            node.set_description(text);
        }
    });
    response.on_hover_ui(|ui| {
        let width = ui.spacing().tooltip_width;
        ui.set_max_width(width);
        let font = TextStyle::Body.resolve(ui.style());
        let colour = ui.visuals().text_color();
        let lines = some_lines(ui, text, start, font, colour, width, usize::MAX);
        label(ui, lines, text);
    })
}

fn lay_out(ui: &Ui, job: LayoutJob) -> Arc<Galley> {
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

/// Whether egui alone would draw `text` in a wrong order: a part of it goes from right to left, or
/// egui thinks so.
fn goes_left(text: &str) -> bool {
    use BidiClass::{R, RLE, RLI, RLO};
    !text.is_ascii()
        && text
            .chars()
            .any(|c| is_of_left_script(c) || matches!(bidi_class(c), R | RLE | RLI | RLO))
}

/// The blocks of the scripts that are written from right to left. Not all in them is: the digits of
/// Arabic and Persian go from left to right. egui looks only at the script and turns them around.
fn is_of_left_script(c: char) -> bool {
    matches!(
        c,
        '\u{590}'..='\u{8ff}'
            | '\u{fb1d}'..='\u{fdff}'
            | '\u{fe70}'..='\u{fefe}'
            | '\u{10800}'..='\u{10fff}'
            | '\u{1e800}'..='\u{1efff}'
    )
}

/// Characters that only steer the direction. They did their work once the line is in order.
fn steers(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A piece of a line, and where it stands in the text.
type Part = (usize, String);

/// The parts of a line from left to right. egui has to lay out each one on its own: it draws the
/// letters inside a part in the right order. The line begins at `at` in the text of the looks.
fn in_order(line: &str, at: usize, looks: &Looks, base: Level) -> Vec<Part> {
    if line.is_empty() {
        return Vec::new();
    }
    let info = ParagraphBidiInfo::new(line, Some(base));
    let (levels, runs) = info.visual_runs(0..line.len());
    let mut all = Vec::new();
    for run in runs {
        let from = at + run.start;
        let parts = if levels[run.start].is_rtl() {
            from_right(&line[run], from)
        } else {
            from_left(&line[run], from, looks)
        };
        all.extend(parts);
    }
    all
}

/// A text from left to right in the middle of others. What egui would turn around, like the digits
/// of Arabic, is a part for each character, and so is what has another look. An accent stays on its letter.
fn from_left(run: &str, from: usize, looks: &Looks) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut alone = true;
    for (at, c) in run.char_indices().filter(|(_, c)| !steers(*c)) {
        let at = from + at;
        let is_mark = bidi_class(c) == BidiClass::NSM;
        let is_turned = is_of_left_script(c) && !is_mark;
        match parts.last_mut() {
            Some((_, part)) if is_mark || !alone && !is_turned && !looks.is_edge(at) => {
                part.push(c);
            }
            _ => parts.push((at, c.into())),
        }
        alone = is_turned || is_mark && alone;
    }
    parts
}

/// A text from right to left: each word is a part, and so is each sign between the words.
fn from_right(run: &str, from: usize) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut last = None;
    for (at, sign) in run.grapheme_indices(true) {
        let Some(first) = sign.chars().next().filter(|c| !steers(*c)) else {
            continue;
        };
        let script = Some(bidi_class(first)).filter(|c| matches!(c, BidiClass::R | BidiClass::AL));
        match parts.last_mut() {
            Some((_, word)) if script.is_some() && script == last => word.push_str(sign),
            _ if sign.len() == first.len_utf8() => parts.push((from + at, mirrored(first).into())),
            _ => parts.push((from + at, sign.to_owned())),
        }
        last = script;
    }
    parts.reverse();
    parts
}

/// The sign that looks the same from the other side.
fn mirrored(c: char) -> char {
    const PAIRS: [(char, char); 16] = [
        ('(', ')'),
        ('[', ']'),
        ('{', '}'),
        ('<', '>'),
        ('\u{ab}', '\u{bb}'),
        ('\u{2039}', '\u{203a}'),
        ('\u{2264}', '\u{2265}'),
        ('\u{3008}', '\u{3009}'),
        ('\u{300a}', '\u{300b}'),
        ('\u{300c}', '\u{300d}'),
        ('\u{300e}', '\u{300f}'),
        ('\u{3010}', '\u{3011}'),
        ('\u{ff08}', '\u{ff09}'),
        ('\u{ff1c}', '\u{ff1e}'),
        ('\u{ff3b}', '\u{ff3d}'),
        ('\u{ff5b}', '\u{ff5d}'),
    ];
    let other = PAIRS.iter().find_map(|(open, close)| match c {
        c if c == *open => Some(*close),
        c if c == *close => Some(*open),
        _ => None,
    });
    other.unwrap_or(c)
}

/// Lines in the order of the eye.
#[derive(Clone, Default)]
struct Turned {
    job: LayoutJob,
    /// Where each section of the job stands in the text.
    places: Vec<usize>,
}

struct Lines<'a> {
    ui: &'a Ui,
    looks: Looks,
    width: f32,
    /// The direction, when it does not come from the text.
    base: Option<Level>,
}

impl Lines<'_> {
    /// Gives also how many bytes of `text` are in view, and whether it was cut.
    fn lay_out(&self, text: &str, start: Start, most: usize) -> (Turned, usize, bool) {
        let mut job = Turned::default();
        let mut seen = text.len();
        let mut count = 0;
        let mut cut = false;
        'all: for (i, part) in text.split('\n').enumerate() {
            let base = match start {
                Start::AsWritten => {
                    let own = || ParagraphBidiInfo::new(part, None).paragraph_level;
                    self.base.unwrap_or_else(own)
                }
                Start::Left => Level::ltr(),
            };
            let mut rest = part;
            loop {
                // A part of the text knows where it stands in it.
                let at = rest.as_ptr() as usize - text.as_ptr() as usize;
                if count == most {
                    seen = at;
                    cut = true;
                    break 'all;
                }
                let more = text.split('\n').nth(i + 1).is_some();
                let fits = self.fits(rest, at, base, None);
                if count + 1 == most && (more || fits < rest.len()) {
                    let end = self.fits(rest, at, base, Some(CUT));
                    seen = at + end;
                    let line = format!("{}{CUT}", rest[..end].trim_end());
                    self.append(&mut job, &line, at, base, count > 0);
                    cut = true;
                    break 'all;
                }
                let end = word_end(rest, fits);
                self.append(&mut job, rest[..end].trim_end(), at, base, count > 0);
                count += 1;
                rest = &rest[end..];
                if rest.is_empty() {
                    break;
                }
            }
        }
        (job, seen, cut)
    }

    fn append(&self, lines: &mut Turned, line: &str, at: usize, base: Level, below: bool) {
        let job = &mut lines.job;
        // The end of a line looks like the line before it.
        let below = below.then(|| (at.saturating_sub(1), "\n".to_owned()));
        let parts = in_order(line, at, &self.looks, base);
        for (at, part) in below.into_iter().chain(parts) {
            // Not with `append`, which makes one part of all that look the same.
            let start = ByteIndex(job.text.len());
            job.text += &part;
            let range = start..ByteIndex(job.text.len());
            job.sections
                .push(LayoutSection::new(range, self.looks.at(at)));
            lines.places.push(at);
        }
    }

    /// How many bytes of `text` have room in one line, with `end` behind them. At least one sign,
    /// unless there is an `end`.
    fn fits(&self, text: &str, at: usize, base: Level, end: Option<char>) -> usize {
        // No sign is narrower than a point, so the rest does not have to be tried.
        let most = (self.width.max(0.0) as usize).saturating_add(1);
        let mut ends = vec![0];
        ends.extend(
            text.grapheme_indices(true)
                .map(|(at, sign)| at + sign.len())
                .take(most),
        );
        let wide = |bytes: usize| {
            let mut line = text[..bytes].to_owned();
            line.extend(end);
            let mut one = Turned::default();
            self.append(&mut one, &line, at, base, false);
            lay_out(self.ui, one.job).size().x > self.width
        };
        let last = ends.len() - 1;
        if !wide(ends[last]) {
            return ends[last];
        }
        let count = ends.partition_point(|bytes| !wide(*bytes));
        let least = usize::from(end.is_none());
        ends[count.saturating_sub(1).max(least).min(last)]
    }
}

/// Where the line ends that has room for `fits` bytes of `text`: behind a word, when it has one.
fn word_end(text: &str, fits: usize) -> usize {
    let rest = &text[fits..];
    let spaces = rest.len() - rest.trim_start().len();
    if rest.is_empty() || spaces > 0 {
        return fits + spaces;
    }
    let space = text[..fits].char_indices().rev();
    space
        .filter(|(_, c)| c.is_whitespace())
        .map(|(at, c)| at + c.len_utf8())
        .next()
        .unwrap_or(fits)
}

#[cfg(test)]
mod tests {
    use egui::Context;
    use unicode_bidi::BidiInfo;

    use super::*;

    /// Only the texts of the parts.
    fn in_order(line: &str, base: Level) -> Vec<String> {
        let parts = super::in_order(line, 0, &Looks(Vec::new()), base);
        parts.into_iter().map(|(_, text)| text).collect()
    }

    const LIST: &str = "רשימת קניות";
    const MEETING: &str = "محضر اجتماع";

    /// Draws one frame and gives what `add` made in it.
    fn drawn<R>(mut add: impl FnMut(&mut Ui) -> R) -> R {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        let mut made = None;
        for _ in 0..2 {
            ctx.run_ui(Default::default(), |ui| made = Some(add(ui)))
                .textures_delta
                .clear();
        }
        made.expect("a frame was drawn")
    }

    fn one(text: &str, width: f32) -> Arc<Galley> {
        drawn(|ui| one_line(ui, text, metrics::body(), Color32::PLACEHOLDER, width))
    }

    fn some(text: &str, start: Start, width: f32, most: usize) -> Arc<Galley> {
        drawn(|ui| {
            let font = metrics::body();
            some_lines(ui, text, start, font, Color32::PLACEHOLDER, width, most)
        })
    }

    /// The letters of each line in the order in which they stand on the screen.
    fn seen(lines: &Galley) -> Vec<String> {
        let line = |row: &egui::epaint::text::PlacedRow| {
            // egui adds glyphs without a width, so that there are as many as letters.
            let mut glyphs: Vec<_> = row
                .glyphs
                .iter()
                .filter(|g| g.advance_width > 0.0)
                .collect();
            glyphs.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
            glyphs.iter().map(|glyph| glyph.chr).collect()
        };
        lines.rows.iter().map(line).collect()
    }

    /// What the Unicode rules say, from the crate and not from this module.
    fn by_the_rules(text: &str) -> String {
        let info = BidiInfo::new(text, None);
        let line = &info.paragraphs[0];
        info.reorder_line(line, line.range.clone()).into_owned()
    }

    /// The marked words from left to right, as they stand in the job.
    fn marked(lines: &Galley) -> Vec<String> {
        let sections = lines.job.sections.iter();
        let sections = sections.filter(|section| section.format.underline.width > 0.0);
        let text = |section: &LayoutSection| {
            let range = &section.byte_range;
            lines.job.text[range.start.0..range.end.0].to_owned()
        };
        sections.map(text).collect()
    }

    #[test]
    fn the_marked_words_are_the_right_ones() {
        for (text, words, seen_marks) in [
            ("a plan, a plan", vec!["plan"], vec!["plan"]),
            (
                "Plan של היום 2026",
                vec!["Plan", "היום"],
                vec!["Plan", "היום"],
            ),
            (LIST, vec!["קניות"], vec!["קניות"]),
            // Among others from left to right in a line that goes from right to left.
            (
                "חלב, two plan words לשבת",
                vec!["plan", "לשבת"],
                vec!["לשבת", "plan"],
            ),
            // The digits of Arabic are parts of their own.
            ("خبز ٢٠٢٦", vec!["٢٠٢٦"], vec!["٢", "٠", "٢", "٦"]),
            // The accent comes along.
            ("Gemu\u{308}se", vec!["Gemu"], vec!["Gemu\u{308}"]),
        ] {
            let places: Vec<_> = words
                .iter()
                .map(|word| {
                    let at = text.find(word).unwrap();
                    at..at + word.len()
                })
                .collect();
            let lines = drawn(|ui| {
                let marks = Marks::new(text, &places, Color32::RED);
                let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
                let one = one_line_with(ui, text, &marks, font.clone(), colour, f32::INFINITY);
                let some = found_lines(ui, text, &marks, font, colour, 900.0, 2);
                [one, some]
            });
            for lines in lines {
                assert_eq!(marked(&lines), seen_marks, "{text}");
                // They stand where they stand without marks.
                assert_eq!(seen(&lines), seen(&one(text, f32::INFINITY)), "{text}");
            }
        }
        // In the second line too.
        let text = "קניות לשבת וגם חלב ולחם וביצים";
        let at = text.find("חלב").unwrap();
        let lines = drawn(|ui| {
            let found = at..at + "חלב".len();
            let marks = Marks::new(text, std::slice::from_ref(&found), Color32::RED);
            let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
            found_lines(ui, text, &marks, font, colour, 70.0, 9)
        });
        assert!(lines.rows.len() > 1);
        assert_eq!(marked(&lines), ["חלב"]);
    }

    /// A text is kept as long as each pass asks for it, so that they do not get more and more.
    #[test]
    fn a_text_that_nobody_asks_for_is_forgotten() {
        let mut texts = RichTexts::default();
        let ctx = Context::default();
        crate::theme::install(&ctx);
        for (asked, kept) in [("אחת", 1), ("אחת", 1), ("שתיים", 2), ("שתיים", 1)] {
            let draw = |ui: &mut Ui| {
                let font = metrics::body();
                let job = LayoutJob::simple(asked.to_owned(), font, Color32::PLACEHOLDER, 90.0);
                let first = texts.lay_out(ui, job.clone());
                let again = texts.lay_out(ui, job);
                assert_eq!(first.lines.text(), again.lines.text());
            };
            ctx.run_ui(Default::default(), draw).textures_delta.clear();
            assert_eq!(texts.kept.len(), kept, "{asked}");
        }
    }

    /// Each part keeps its look and says where it stands in the text.
    #[test]
    fn parts_with_their_own_look_know_their_place() {
        let text = "קניות plan לשבת וגם חלב ולחם וביצים";
        let strong = text.find("חלב").unwrap();
        let rich = drawn(|ui| {
            let plain = TextFormat::simple(metrics::body(), Color32::PLACEHOLDER);
            let bold = TextFormat::simple(metrics::body_strong(), Color32::PLACEHOLDER);
            let mut job = LayoutJob::default();
            job.wrap.max_width = 90.0;
            job.append(&text[..strong], 0.0, plain.clone());
            job.append("חלב", 0.0, bold);
            job.append(&text[strong + "חלב".len()..], 0.0, plain);
            RichTexts::default().lay_out(ui, job)
        });
        assert!(rich.is_turned());
        assert!(rich.lines.rows.len() > 1);
        let job = &rich.lines.job;
        for section in &job.sections {
            let range = &section.byte_range;
            let part = &job.text[range.start.0..range.end.0];
            let places = part.char_indices().map(|(at, _)| range.start.0 + at);
            let places: Vec<_> = places.map(|at| rich.place(at)).collect();
            let at = *places.iter().min().unwrap();
            if part != "\n" {
                assert!(text[at..].starts_with(part), "{part} {at}");
                // Letter by letter, and from right to left the last one is drawn first.
                let mut there: Vec<_> = part.char_indices().map(|(i, _)| at + i).collect();
                if goes_left(part) {
                    there.reverse();
                }
                assert_eq!(places, there, "{part}");
            }
            let is_strong = section.format.font_id == metrics::body_strong();
            let is_there = (strong..strong + "חלב".len()).contains(&at);
            assert!(part == "\n" || is_strong == is_there, "{part}");
        }
    }

    /// A found word that would be cut away brings the words before it along.
    #[test]
    fn the_first_found_word_is_in_view() {
        let long = "one two three four more six seven eight nine ten plan eleven twelve thirteen";
        let hebrew = "אחת שתיים שלוש ארבע חמש שש שבע שמונה תשע עשר plan אחת עשרה שתים עשרה";
        for (text, begins) in [
            (long, "eight nine ten plan"),
            (hebrew, "שמונה תשע עשר plan"),
        ] {
            let at = text.find("plan").unwrap();
            let found = at..at + "plan".len();
            for most in [1, 2] {
                let width = 260.0 / most as f32;
                let lines = drawn(|ui| {
                    let marks = Marks::new(text, std::slice::from_ref(&found), Color32::RED);
                    let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
                    found_lines(ui, text, &marks, font, colour, width, most)
                });
                assert_eq!(marked(&lines), ["plan"], "{text}");
                assert!(lines.elided && lines.rows.len() <= most);
                assert!(lines.rows.iter().all(|row| row.size.x <= width + 1.0));
                let line = seen(&lines).concat();
                assert!(line.contains("plan"), "{line}");
                if most == 1 {
                    // From right to left it begins at the right end.
                    let wanted = by_the_rules(&format!("{CUT}{begins}"));
                    let is_there = if goes_left(text) {
                        line.ends_with(&wanted.replace("plan ", ""))
                    } else {
                        line.starts_with(&wanted)
                    };
                    assert!(is_there, "{line} has no {wanted}");
                }
            }
            // With enough room nothing is left out, and neither with the word in view.
            for (width, found) in [(2_000.0, found), (150.0, 0..text.find(' ').unwrap())] {
                let [with, without] = drawn(|ui| {
                    let marks = Marks::new(text, std::slice::from_ref(&found), Color32::RED);
                    let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
                    let with = found_lines(ui, text, &marks, font.clone(), colour, width, 1);
                    [with, one_line(ui, text, font, colour, width)]
                });
                assert_eq!(seen(&with), seen(&without));
                assert_eq!(with.elided, without.elided);
            }
        }
    }

    /// The rest of a line keeps the direction of the line, whatever its first word is.
    #[test]
    fn the_rest_of_a_line_keeps_its_direction() {
        let text = format!(
            "{} one two three plan לשבת",
            "קניות לשבת וגם חלב ".repeat(4)
        );
        let at = text.find("plan").unwrap();
        let line = drawn(|ui| {
            let found = at..at + "plan".len();
            let marks = Marks::new(&text, std::slice::from_ref(&found), Color32::RED);
            let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
            found_lines(ui, &text, &marks, font, colour, 260.0, 1)
        });
        assert_eq!(seen(&line), ["תבשל one two three plan\u{2026}"]);
    }

    /// A text that is narrower than its words still shows the found one, from its start.
    #[test]
    fn a_found_word_that_is_too_long_begins_the_line() {
        let text = "antidisestablishmentarianism honorificabilitudinitatibus";
        let found = text.find(' ').unwrap() + 1..text.len();
        let line = drawn(|ui| {
            let marks = Marks::new(text, std::slice::from_ref(&found), Color32::RED);
            found_lines(
                ui,
                text,
                &marks,
                metrics::body(),
                Color32::PLACEHOLDER,
                60.0,
                1,
            )
        });
        assert!(
            seen(&line)[0].starts_with("\u{2026}hono"),
            "{:?}",
            seen(&line)
        );
    }

    #[test]
    fn a_line_stands_in_the_order_of_the_eye() {
        for text in [
            "Plan",
            "会議のメモ",
            LIST,
            "רשימת קניות לשבת",
            MEETING,
            "Plan של היום 2026",
            "קניות 2026",
            "קניות 12.50",
            "Notes 2026 קניות, חלב",
            "اجتماع ٢٠٢٦ مهم",
            "جلسه ۱۴۰۵ تهران",
            "קניות ومحضر",
            "Work / קניות / 2026",
            "٢٠٢٦",
            "Plan ٢٠٢٦",
            "۱۴۰۵",
            "Plan ۱۴۰۵, page 2",
            "Plan ߂߀߂߆",
            "٪٦؉",
            "12٫50 ٬؆؇",
        ] {
            assert_eq!(
                seen(&one(text, f32::INFINITY)),
                [by_the_rules(text)],
                "{text}"
            );
        }
    }

    /// The blocks have each character that the rules take for one from right to left.
    #[test]
    fn no_letter_from_right_to_left_is_forgotten() {
        let is_left = |c: &char| matches!(bidi_class(*c), BidiClass::R | BidiClass::AL);
        let forgotten: Vec<_> = ('\0'..=char::MAX)
            .filter(|c| (is_left(c) || bidi_class(*c) == BidiClass::AN) && !is_of_left_script(*c))
            .collect();
        // It only steers.
        assert_eq!(forgotten, ['\u{200f}']);
        assert!(!goes_left("Plan 2026, 会議"));
    }

    #[test]
    fn a_bracket_looks_the_other_way() {
        let text = "קניות (שבת) «חלב»";
        assert_eq!(in_order(text, Level::rtl()).concat(), "«חלב» (שבת) קניות");
        assert_eq!(seen(&one("Plan (שבת)", 500.0)), ["Plan (תבש)"]);
    }

    #[test]
    fn a_sign_of_many_characters_stays_whole() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let line = in_order(&format!("קניות {family} 🇩🇪"), Level::rtl());
        assert_eq!(line, ["🇩🇪", " ", family, " ", "קניות"]);
        // Points on a letter, and the sign that keeps two letters of Persian apart.
        for word in ["שָׁלוֹם", "می\u{200c}خواهم"] {
            assert_eq!(in_order(word, Level::rtl()), [word]);
        }
        // A mark on a digit, which is a part for itself.
        assert_eq!(in_order("٢\u{65f}٠", Level::ltr()), ["٢\u{65f}", "٠"]);
    }

    #[test]
    fn what_steers_the_direction_is_not_drawn() {
        let text = "\u{202e}\u{200f}abc\u{202c} \u{2067}קניות\u{2069}";
        let line = in_order(text, Level::ltr()).concat();
        assert!(!line.chars().any(steers), "{line:?}");
        assert!(line.contains("קניות"));
    }

    #[test]
    fn the_letters_of_arabic_are_joined() {
        let size = |text: &str| {
            let line = one(text, f32::INFINITY);
            let letter = line.rows[0].glyphs.iter().find(|glyph| glyph.chr == 'ع');
            letter.expect("the letter is drawn").uv_rect.size
        };
        let (alone, middle, end) = (size("ع"), size("تعم"), size("مع"));
        assert!(alone != middle && alone != end && middle != end);
    }

    #[test]
    fn a_long_line_is_cut_where_its_reader_stops() {
        let hebrew = "רשימת קניות לשבת ולחג";
        let whole = one(hebrew, f32::INFINITY).size().x;
        let line = one(hebrew, whole * 0.6);
        let text = seen(&line).concat();
        assert!(line.elided);
        assert!(line.size().x <= whole * 0.6, "{:?}", line.size());
        assert!(text.starts_with('…') && text.ends_with("תמישר"), "{text}");

        let line = one("Plan של היום והמחר", whole * 0.6);
        let text = seen(&line).concat();
        assert!(line.elided);
        assert!(text.starts_with("Plan ") && text.ends_with('…'), "{text}");

        assert!(!one(hebrew, whole + 1.0).elided);
        assert_eq!(seen(&one(hebrew, 0.0)).concat(), "…");
    }

    #[test]
    fn lines_break_between_words_from_the_first_to_the_last() {
        let hebrew = "רשימת קניות לשבת ולחג";
        let whole = one(hebrew, f32::INFINITY).size().x;
        let lines = some(hebrew, Start::AsWritten, whole * 0.6, 4);
        assert!(!lines.elided);
        let text = seen(&lines);
        assert_eq!(text.len(), 2, "{text:?}");
        assert!(text[0].ends_with("תמישר"), "{text:?}");
        assert!(text[1].starts_with("גחלו"), "{text:?}");
        assert!(lines.size().x <= whole * 0.6);

        let two = some("חלב\nלחם\nביצים", Start::AsWritten, 200.0, 2);
        assert!(two.elided);
        assert_eq!(seen(&two), ["בלח", "…םחל"]);

        let word = some("קניותקניותקניות", Start::AsWritten, 30.0, 9);
        assert!(word.rows.len() > 1 && word.size().x <= 30.0);
    }

    #[test]
    fn a_sentence_of_ours_starts_on_the_left() {
        let text = "קניות was moved.";
        let ours = some(text, Start::Left, 500.0, 1);
        assert_eq!(seen(&ours), ["תוינק was moved."]);
        let theirs = some(text, Start::AsWritten, 500.0, 1);
        assert_eq!(seen(&theirs), [".was moved תוינק"]);
    }

    #[test]
    fn a_text_without_such_letters_is_laid_out_by_egui_alone() {
        let text = "One line that is longer than its room, 会議";
        let ours = drawn(|ui| {
            let (font, colour) = (metrics::body(), Color32::PLACEHOLDER);
            let ours = some_lines(
                ui,
                text,
                Start::Left,
                font.clone(),
                colour,
                90.0,
                usize::MAX,
            );
            let theirs = ui.fonts_mut(|fonts| fonts.layout(text.to_owned(), font, colour, 90.0));
            Arc::ptr_eq(&ours, &theirs)
        });
        assert!(ours);
    }

    #[test]
    fn voiceover_gets_the_text_as_it_is() {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            for text in [LIST, "Plan"] {
                let line = one_line(ui, text, metrics::body(), Color32::PLACEHOLDER, 500.0);
                label(ui, line, text);
            }
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.unwrap();
        let mut texts: Vec<_> = update
            .nodes
            .iter()
            .filter_map(|(_, node)| node.value())
            .collect();
        texts.sort_unstable();
        assert_eq!(texts, ["Plan", LIST]);
    }
}
