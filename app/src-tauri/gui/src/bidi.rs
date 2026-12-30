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

use std::ops::Range;
use std::sync::Arc;

use egui::text::{ByteIndex, LayoutJob, LayoutSection, TextFormat, TextWrapping};
use egui::{Color32, FontId, Galley, Label, Response, RichText, Stroke, TextStyle, Ui};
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

    /// Whether a word begins or ends at `at`.
    fn is_edge(&self, at: usize) -> bool {
        let mut places = self.places.iter();
        places.any(|place| place.start == at || place.end == at)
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

const CUT: char = '\u{2026}';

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
    let width = width.max(0.0);
    if !goes_left(text) {
        let mut job = LayoutJob::simple_singleline(text.to_owned(), font, colour);
        marks.split(&mut job);
        job.wrap = TextWrapping::truncate_at_width(width);
        return lay_out(ui, job);
    }
    let text = text.replace('\n', " ");
    let lines = Lines {
        ui,
        format: TextFormat::simple(font, colour),
        marks,
        width,
    };
    lines.lay_out(&text, Start::AsWritten, 1)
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
    let marks = &Marks::NONE;
    some_lines_with(ui, text, marks, start, font, colour, width, most)
}

/// The same with some words marked.
#[expect(clippy::too_many_arguments, reason = "all of them say how it looks")]
pub(crate) fn some_lines_with(
    ui: &Ui,
    text: &str,
    marks: &Marks,
    start: Start,
    font: FontId,
    colour: Color32,
    width: f32,
    most: usize,
) -> Arc<Galley> {
    if !goes_left(text) {
        let mut job = LayoutJob::simple(text.to_owned(), font, colour, width);
        marks.split(&mut job);
        job.wrap.max_rows = most;
        return lay_out(ui, job);
    }
    let lines = Lines {
        ui,
        format: TextFormat::simple(font, colour),
        marks,
        width,
    };
    lines.lay_out(text, start, most)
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
/// letters inside a part in the right order. The line begins at `at` in the text of the marks.
fn in_order(line: &str, at: usize, marks: &Marks, base: Level) -> Vec<Part> {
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
            from_left(&line[run], from, marks)
        };
        all.extend(parts);
    }
    all
}

/// A text from left to right in the middle of others. What egui would turn around, like the digits
/// of Arabic, is a part for each character, and so is each marked word. An accent stays on its letter.
fn from_left(run: &str, from: usize, marks: &Marks) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let mut alone = true;
    for (at, c) in run.char_indices().filter(|(_, c)| !steers(*c)) {
        let at = from + at;
        let is_mark = bidi_class(c) == BidiClass::NSM;
        let is_turned = is_of_left_script(c) && !is_mark;
        match parts.last_mut() {
            Some((_, part)) if is_mark || !alone && !is_turned && !marks.is_edge(at) => {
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

struct Lines<'a> {
    ui: &'a Ui,
    format: TextFormat,
    marks: &'a Marks,
    width: f32,
}

impl Lines<'_> {
    fn lay_out(&self, text: &str, start: Start, most: usize) -> Arc<Galley> {
        let mut job = LayoutJob::default();
        let mut count = 0;
        let mut cut = false;
        'all: for (i, part) in text.split('\n').enumerate() {
            let base = match start {
                Start::AsWritten => ParagraphBidiInfo::new(part, None).paragraph_level,
                Start::Left => Level::ltr(),
            };
            let mut rest = part;
            loop {
                // A part of the text knows where it stands in it.
                let at = rest.as_ptr() as usize - text.as_ptr() as usize;
                if count == most {
                    cut = true;
                    break 'all;
                }
                let more = text.split('\n').nth(i + 1).is_some();
                let fits = self.fits(rest, at, base, None);
                if count + 1 == most && (more || fits < rest.len()) {
                    let end = self.fits(rest, at, base, Some(CUT));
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
        let mut lines = lay_out(self.ui, job);
        if cut {
            Arc::make_mut(&mut lines).elided = true;
        }
        lines
    }

    fn append(&self, job: &mut LayoutJob, line: &str, at: usize, base: Level, below: bool) {
        let below = below.then(|| (usize::MAX, "\n".to_owned()));
        let parts = in_order(line, at, self.marks, base);
        for (at, part) in below.into_iter().chain(parts) {
            // Not with `append`, which makes one part of all that look the same.
            let start = ByteIndex(job.text.len());
            job.text += &part;
            let range = start..ByteIndex(job.text.len());
            let format = self.marks.format(&self.format, self.marks.has(at));
            let section = LayoutSection::new(range, format);
            job.sections.push(section);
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
            let mut job = LayoutJob::default();
            self.append(&mut job, &line, at, base, false);
            lay_out(self.ui, job).size().x > self.width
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
        let parts = super::in_order(line, 0, &Marks::NONE, base);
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
                let start = Start::AsWritten;
                let some = some_lines_with(ui, text, &marks, start, font, colour, 900.0, 2);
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
            let start = Start::AsWritten;
            some_lines_with(ui, text, &marks, start, font, colour, 70.0, 9)
        });
        assert!(lines.rows.len() > 1);
        assert_eq!(marked(&lines), ["חלב"]);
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
