//! The source of a Mermaid diagram, made ready for the renderer.
//!
//! What a source says about colours, links and settings is dropped: a diagram has the look of the app, and
//! nothing in it can lead out of it. More is not changed as long as the renderer takes it. Whoever reads a
//! page writes diagrams as people do, `B[OCR model (qwen)]`, and a strict reader of Mermaid refuses that.
//! Only then each label gets its quotes. What cannot be put right stays wrong, and the renderer refuses it
//! again.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use crate::text::silent;

/// A longer source is not drawn, in bytes.
pub const LONGEST: usize = 20 * 1024;

/// Lines of a flowchart that are only about its look or that open something.
const LOOKS: [&str; 5] = ["style", "classDef", "class", "linkStyle", "click"];
/// What a closed bracket ends when one of these follows, so that a bracket in a label does not.
const AFTER_A_BOX: [&str; 15] = [
    "--", "==", "-.", "~~", "&", ";", "<-", "<=", "o--", "x--", "o==", "x==", "o-.", "x-.", ":::",
];
/// How the shapes of a box begin. A longer one stands before its own beginning.
const SHAPES: [(&str, &str); 10] = [
    ("(((", ")))"),
    ("((", "))"),
    ("([", "])"),
    ("[[", "]]"),
    ("[(", ")]"),
    ("{{", "}}"),
    ("[", "]"),
    ("(", ")"),
    ("{", "}"),
    (">", "]"),
];
/// The first words of the lines of a sequence that are no message.
const LINES: [&str; 24] = [
    "participant",
    "actor",
    "create",
    "destroy",
    "activate",
    "deactivate",
    "autonumber",
    "note",
    "loop",
    "alt",
    "else",
    "opt",
    "par",
    "and",
    "critical",
    "option",
    "break",
    "rect",
    "box",
    "end",
    "title",
    "link",
    "links",
    "properties",
];
/// The arrows of a message, a longer one before its own beginning.
const ARROWS: [&str; 10] = [
    "<<-->>", "<<->>", "-->>", "->>", "-->", "->", "--x", "--)", "-x", "-)",
];

/// See the module.
pub struct Diagram {
    kind: Kind,
    source: String,
    parts: Option<Parts>,
}

silent!(Diagram);

/// What a source has that was put right, as it was read here. When the renderer finds something else in it,
/// it was not put right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// The boxes without the groups, or those who take part.
    pub boxes: usize,
    pub groups: usize,
    /// The arrows, or the messages.
    pub arrows: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flowchart,
    Sequence,
}

impl Kind {
    fn of(source: &str) -> Option<Self> {
        let mut lines = source.lines().map(str::trim_start);
        let first = lines.find(|line| !line.is_empty() && !line.starts_with("%%"))?;
        let end = first.find(|sign: char| sign.is_whitespace() || sign == ';');
        match &first[..end.unwrap_or(first.len())] {
            "graph" | "flowchart" => Some(Self::Flowchart),
            "sequenceDiagram" => Some(Self::Sequence),
            _ => None,
        }
    }
}

/// Whether it is worth a try: the source is short enough and of a kind that the app draws.
pub fn can_be_drawn(source: &str) -> bool {
    source.len() <= LONGEST && Kind::of(&without(source, &settings(source))).is_some()
}

impl Diagram {
    /// The source without its settings, and else as it was written. `None` when [`can_be_drawn`] says no.
    pub fn written(source: &str) -> Option<Self> {
        if source.len() > LONGEST {
            return None;
        }
        let source = without(source, &settings(source));
        Some(Self {
            kind: Kind::of(&source)?,
            source: source.into_owned(),
            parts: None,
        })
    }

    /// The same without its colours and links too.
    pub fn read(source: &str) -> Option<Self> {
        let mut one = Self::written(source)?;
        one.source = match one.kind {
            Kind::Flowchart => plain_flowchart(&one.source),
            Kind::Sequence => plain_sequence(&one.source),
        };
        Some(one)
    }

    /// With its labels in quotes, for a source that the renderer refuses. `None` also when a name that is
    /// needed for that is taken.
    pub fn put_right(source: &str) -> Option<Self> {
        let mut one = Self::written(source)?;
        // One without an end stays here, because it can also be a part of a label. When others follow in its
        // line, what stands behind them would become a part of it.
        let mut settings = settings(source);
        let is_cut = |two: &[Settings]| !two[0].has_end && two[0].range.end == two[1].range.start;
        let (mut quotes, mut counted) = (0, 0);
        for at in 1..settings.len() {
            if is_cut(&settings[at - 1..=at]) {
                let before = &source[..settings[at - 1].range.start];
                quotes += before[counted..].matches('"').count();
                counted = before.len();
                // In a label in quotes no line begins.
                if quotes % 2 == 1 || !begins_line(before) {
                    return None;
                }
                settings[at - 1].has_end = true;
            }
        }
        settings.retain(|one| one.has_end);
        one.source = without(source, &settings).into_owned();
        let mut writer = Writer {
            names_end: has_box_named_end(&one.source),
            ..Writer::default()
        };
        match one.kind {
            Kind::Flowchart => {
                for line in lines_with_labels(&without_description(&one.source)?) {
                    writer.flowchart(without_comment(line.trim())?);
                }
            }
            Kind::Sequence => {
                let plain = plain_sequence(&one.source);
                let plain = without_description(&plain)?;
                let lines = plain.lines().map(str::trim);
                for line in lines.filter(|line| !line.starts_with("%%")) {
                    writer.sequence(line);
                }
            }
        }
        // The renderer would cut a label there.
        let is_cut = writer.out.contains("%%{");
        if is_cut || writer.new_names.iter().any(|name| writer.has(name)) {
            return None;
        }
        one.source = writer.out;
        one.parts = Some(Parts {
            boxes: {
                let others = |name: &&String| {
                    writer.group_names.contains(*name) || writer.arrow_names.contains(*name)
                };
                writer.boxes.iter().filter(|name| !others(name)).count()
            },
            groups: writer.groups,
            arrows: writer.arrows,
        });
        Some(one)
    }

    /// As the renderer takes it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// What has to be in one that was put right.
    pub fn parts(&self) -> Option<Parts> {
        self.parts
    }

    /// Whether it can be laid out for less room. A sequence is always as wide as those who take part.
    pub fn can_be_narrower(&self) -> bool {
        self.kind == Kind::Flowchart
    }
}

/// Without the lines about colours and links. A label can have several lines, and nothing in it is one of
/// these.
fn plain_flowchart(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let (mut in_quotes, mut open) = (false, 0_usize);
    let mut rest = source;
    // Whether a statement begins here.
    let mut is_start = true;
    while let Some(sign) = rest.chars().next() {
        if is_start && !in_quotes && open == 0 {
            let len = look(rest);
            if len > 0 {
                rest = &rest[len..];
                continue;
            }
        }
        match sign {
            '"' => in_quotes = !in_quotes,
            _ if in_quotes => {}
            '[' | '(' | '{' => open += 1,
            ']' | ')' | '}' => open = open.saturating_sub(1),
            _ => {}
        }
        let ends = sign == '\n' || sign == ';' && !ends_sign(&out);
        is_start = ends || is_start && sign.is_whitespace();
        out.push(sign);
        rest = &rest[sign.len_utf8()..];
    }
    out
}

/// How long the statement about a look or a link is that a text begins with, or 0.
fn look(text: &str) -> usize {
    let word = name_of(text);
    // First, because it is asked at each of many spaces.
    if !LOOKS.contains(&word) {
        return 0;
    }
    let after = &text[word.len()..];
    let names_something = after.starts_with([' ', '\t']) && after.trim_start().starts_with(is_name);
    if !names_something {
        return 0;
    }
    if word == "click" {
        return click_end(text.split('\n').next().unwrap_or_default());
    }
    // In `fill:#f9f;` it ends no sign.
    let end = text.find([';', '\n']).unwrap_or(text.len());
    // `A -- wait; style me --> B` are words on an arrow.
    let has_arrow = ["-->", "---", "==>", "===", ".->"];
    let has_arrow = has_arrow.iter().any(|arrow| text[..end].contains(arrow));
    if has_arrow { 0 } else { end }
}

/// Where a link ends, or 0 when it is not sure. An address can have a `;` in it.
fn click_end(line: &str) -> usize {
    let end = statement_end(line);
    let (link, behind) = line.split_at(end);
    let is_address = link
        .split_whitespace()
        .next_back()
        .is_some_and(|last| !last.starts_with('"') && last.contains("://"));
    let goes_on = behind[behind.len().min(1)..].starts_with(|sign: char| !sign.is_whitespace());
    match is_address && goes_on {
        false => end,
        true if behind.contains(char::is_whitespace) => 0,
        true => line.len(),
    }
}

/// The same for a sequence, whose labels have only one line.
fn plain_sequence(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let mut rest = line;
        while !rest.is_empty() {
            let end = part_end(rest);
            let (part, after) = rest.split_at(end);
            let spaces = part.len() - part.trim_start().len();
            out.push_str(&part[..spaces]);
            out.push_str(&plain_part(&part[spaces..]));
            let len = after.chars().next().map_or(0, char::len_utf8);
            out.push_str(&after[..len]);
            rest = &after[len..];
        }
    }
    out
}

/// Where the part of a line of a sequence ends, at a `;` or at the end of the line.
fn part_end(text: &str) -> usize {
    let ends = text.match_indices([';', '\n']);
    let mut ends = ends.filter(|(at, sign)| *sign == "\n" || !ends_sign(&text[..*at]));
    ends.next().map_or(text.len(), |(at, _)| at)
}

fn plain_part(part: &str) -> Cow<'_, str> {
    let word = name_of(part);
    let after = &part[word.len()..];
    let is_line = after.trim().is_empty() || after.starts_with(char::is_whitespace);
    // These can also be names.
    if !is_line || ends_of(part).is_some() {
        return Cow::Borrowed(part);
    }
    let after = after.trim();
    match word {
        "link" | "links" | "properties" | "details" if after.contains(':') => Cow::Borrowed(""),
        "rect" => Cow::Borrowed("rect transparent"),
        "box" if !after.is_empty() => {
            Cow::Owned(format!("box transparent {}", without_colour(after)))
        }
        _ => Cow::Borrowed(part),
    }
}

/// Without each `accDescr { ... }`, which is only for VoiceOver on a web page. `None` when one has no end.
fn without_description(source: &str) -> Option<Cow<'_, str>> {
    let mut out = String::new();
    let (mut from, mut quotes) = (0, 0);
    let mut seen = 0;
    for (at, word) in source.match_indices("accDescr") {
        // What stands in one is none.
        if at < from {
            continue;
        }
        quotes += source[seen..at].matches('"').count();
        seen = at;
        let is_line = source[from..at].trim_end_matches([' ', '\t']);
        let is_line = is_line.ends_with('\n') || is_line.is_empty() && from > 0;
        let is_one = source[at + word.len()..].trim_start().starts_with('{');
        // A label can have several lines.
        if is_line && is_one && quotes % 2 == 0 {
            out.push_str(&source[from..at]);
            from = at + source[at..].find('}')? + 1;
            seen = from;
        }
    }
    if from == 0 {
        return Some(Cow::Borrowed(source));
    }
    out.push_str(&source[from..]);
    Some(Cow::Owned(out))
}

/// The lines of a flowchart. One in which a label in quotes begins and does not end goes on until it ends.
fn lines_with_labels(source: &str) -> Vec<&str> {
    let mut all = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        let mut end = rest.find('\n').unwrap_or(rest.len());
        // Only in this line: many empty ones can follow.
        let is_comment = rest[..end].trim_start().starts_with("%%");
        // Each quote is looked at once, also when many lines come together.
        let (mut is_open, mut seen) = (false, 0);
        loop {
            for (at, _) in rest[seen..end].match_indices('"') {
                is_open = !is_open && opens_label(&rest[..seen + at]);
            }
            seen = end;
            if is_comment || !is_open {
                break;
            }
            let Some(closes) = rest[end..].find('"') else {
                break;
            };
            let from = end + closes;
            end = rest[from..].find('\n').map_or(rest.len(), |at| from + at);
        }
        all.push(&rest[..end]);
        rest = rest[end..].strip_prefix('\n').unwrap_or(&rest[end..]);
    }
    all
}

/// Whether a `"` behind this text begins a label. Another one alone is a letter.
fn opens_label(before: &str) -> bool {
    let signs = ['[', '(', '{', '|', '>', '/', '\\', '-', '=', '.'];
    before.trim_end().ends_with(signs)
}

/// Without a comment, which is a whole line or stands behind a finished statement. `None` when `%%` can
/// also be a part of a label or of an arrow, because then something else would go with it.
fn without_comment(line: &str) -> Option<&str> {
    if line.starts_with("%%") {
        return Some("");
    }
    let mut quotes = 0;
    for (at, sign) in line.char_indices() {
        quotes += usize::from(sign == '"');
        let is_own = line[..at].ends_with(char::is_whitespace);
        if is_own && quotes % 2 == 0 && line[at..].starts_with("%%") {
            let (before, comment) = line.split_at(at);
            let before = before.trim_end();
            let ends_nothing =
                !comment.contains([']', ')', '}', '"', '|', '\n']) && !has_arrow(comment);
            return (ends_nothing && is_finished(before)).then_some(before);
        }
    }
    Some(line)
}

/// Whether an arrow or its end can be in a text.
fn has_arrow(text: &str) -> bool {
    ["--", "==", ".-", "-.", "~~~", "->"]
        .iter()
        .any(|arrow| text.contains(arrow))
}

/// Whether nothing is open at the end of a statement: no bracket, no words on an arrow, and no arrow
/// without the box behind it.
fn is_finished(statement: &str) -> bool {
    let (mut brackets, mut pipes) = (0_usize, 0);
    let mut in_words = false;
    let mut before = ' ';
    let mut rest = statement;
    while let Some(sign) = rest.chars().next() {
        let mut len = sign.len_utf8();
        match sign {
            '"' => len = rest[1..].find('"').map_or(rest.len(), |end| end + 2),
            '[' | '(' | '{' => brackets += 1,
            // `A>text]`
            '>' if is_name(before) => brackets += 1,
            ']' | ')' | '}' => {
                let Some(less) = brackets.checked_sub(1) else {
                    return false;
                };
                brackets = less;
            }
            '|' if brackets == 0 => pipes += 1,
            '-' | '=' | '.' if brackets == 0 && pipes % 2 == 0 => {
                let end = rest.find(|sign| !"-=.".contains(sign));
                len = end.unwrap_or(rest.len());
                let has_head = rest[len..].starts_with(['>', 'x', 'o']);
                let is_open = matches!(&rest[..len], "--" | "==" | "-.") && !has_head;
                // One line alone is a letter: `back-end`.
                if len > 1 {
                    in_words = is_open;
                }
                len += usize::from(has_head && len > 1);
            }
            _ => {}
        }
        before = rest[..len].chars().next_back().unwrap_or(sign);
        rest = &rest[len..];
    }
    let is_arrow = [
        "-", "=", ".", "~", ">", "&", "|", "--x", "--o", "==x", "==o",
    ];
    let ends_open = is_arrow.iter().any(|end| statement.ends_with(end));
    brackets == 0 && pipes % 2 == 0 && !in_words && !ends_open
}

/// `%%{init: ...}%%`, which can stand anywhere, or a comment that only begins like that.
struct Settings {
    range: Range<usize>,
    has_end: bool,
}

/// All settings of a source, as the renderer finds them. Those without an end before the next ones go up to
/// these or to the end of the line.
fn settings(source: &str) -> Vec<Settings> {
    let mut all = Vec::new();
    let mut from = 0;
    while let Some(at) = source[from..].find("%%{") {
        let start = from + at;
        let inside = start + 3;
        let next = source[inside..].find("%%{").map(|at| inside + at);
        // The end can have its `%%` in common with the next ones.
        let until = next.map_or(source.len(), |next| next + 2);
        let end = source[inside..until].find("}%%").map(|at| inside + at + 3);
        from = end.unwrap_or_else(|| {
            let until = next.unwrap_or(source.len());
            let line = source[inside..until].find(['\n', '\r']);
            line.map_or(until, |at| inside + at)
        });
        all.push(Settings {
            range: start..from,
            has_end: end.is_some(),
        });
    }
    all
}

/// Whether a line begins behind this text.
fn begins_line(before: &str) -> bool {
    let line = before.trim_end_matches([' ', '\t']);
    line.is_empty() || line.ends_with('\n')
}

/// A source without some of its settings.
fn without<'a>(source: &'a str, settings: &[Settings]) -> Cow<'a, str> {
    if settings.is_empty() {
        return Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len());
    let mut from = 0;
    for one in settings {
        out.push_str(&source[from..one.range.start]);
        // So that what stands around it does not become another one.
        out.push(' ');
        from = one.range.end;
    }
    out.push_str(&source[from..]);
    Cow::Owned(out)
}

/// Whether a box with the name `end` has a label somewhere.
fn has_box_named_end(source: &str) -> bool {
    source.match_indices("end").any(|(at, end)| {
        let is_whole = !source[..at].ends_with(|sign| is_name(sign) || sign == '-');
        is_whole && source[at + end.len()..].starts_with(['[', '(', '{', '>'])
    })
}

fn is_name(sign: char) -> bool {
    sign.is_alphanumeric() || sign == '_' || sign == '.'
}

/// The name at the start of a text. It can be empty. A `-` between two letters belongs to it: `back-end`.
fn name_of(text: &str) -> &str {
    let mut before = '-';
    for (at, sign) in text.char_indices() {
        let is_inside = || {
            let next = text[at + 1..].chars().next();
            is_name(before) && next.is_some_and(|next| next.is_alphanumeric() || next == '_')
        };
        if !is_name(sign) && !(sign == '-' && is_inside()) {
            return &text[..at];
        }
        before = sign;
    }
    text
}

/// Where the statement at the start of a text ends: at a `;` that belongs to no `&lt;` and to nothing in
/// quotes.
fn statement_end(text: &str) -> usize {
    let mut at = 0;
    while let Some(next) = text[at..].find([';', '"']) {
        at += next;
        if text[at..].starts_with('"') {
            // One alone is a letter.
            at += text[at + 1..].find('"').map_or(1, |end| end + 2);
        } else if ends_sign(&text[..at]) {
            at += 1;
        } else {
            return at;
        }
    }
    text.len()
}

/// Whether a `;` behind this text ends a sign that is written with its name or number: `&lt;`, `#59;`.
fn ends_sign(before: &str) -> bool {
    let name = before.trim_end_matches(|sign: char| sign.is_ascii_alphanumeric());
    name.len() < before.len() && name.ends_with(['&', '#'])
}

/// A label in quotes.
fn quoted(label: &str) -> String {
    let label = label.trim();
    let inner = label
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    let inner = inner.filter(|inner| !inner.contains('"'));
    // Between two of these the renderer reads Markdown, but only in quotes.
    if inner.is_none() && label.len() > 1 && label.starts_with('`') && label.ends_with('`') {
        let label = &label[1..label.len() - 1];
        return format!("\"#96;{}#96;\"", label.replace('"', "#quot;"));
    }
    let label = inner.unwrap_or(label);
    if label.trim().is_empty() {
        return "\" \"".to_owned();
    }
    format!("\"{}\"", label.replace('"', "#quot;"))
}

/// No such place in the line.
const NOWHERE: usize = usize::MAX;

/// Where the labels of a line end that one kind of bracket closes, for each place where one can begin. Read
/// once from the end to the start: looked for from each box, a long line would take very long.
struct Ends {
    close: &'static str,
    /// The next `"` with the bracket behind it.
    quoted: Vec<usize>,
    /// The next end outside of the pairs of brackets in the label.
    paired: Vec<usize>,
    /// The next end at all.
    any: Vec<usize>,
    /// The next bracket that closes and has none that opens it.
    alone: Vec<usize>,
}

impl Ends {
    fn new(line: &str, close: &'static str) -> Self {
        let signs = line.as_bytes();
        let nowhere = vec![NOWHERE; signs.len() + 1];
        let mut ends = Self {
            close,
            quoted: nowhere.clone(),
            paired: nowhere.clone(),
            any: nowhere.clone(),
            alone: nowhere,
        };
        let (first, last) = (close.as_bytes()[0], close.as_bytes()[close.len() - 1]);
        // The closing brackets that nothing opened yet, for the first sign of `close` and the last.
        let (mut firsts, mut lasts) = (Vec::new(), Vec::new());
        for at in (0..signs.len()).rev() {
            let sign = signs[at];
            let is_end = signs[at..].starts_with(close.as_bytes())
                && ends_a_label(&line[at + close.len()..]);
            let is_quoted = sign == b'"' && line[at + 1..].trim_start().starts_with(close);
            ends.quoted[at] = if is_quoted { at } else { ends.quoted[at + 1] };
            ends.any[at] = if is_end { at } else { ends.any[at + 1] };
            let behind = behind_pair(sign, at, last, &mut lasts);
            ends.paired[at] = match behind {
                _ if is_end => at,
                Some(behind) => ends.paired[behind],
                None => NOWHERE,
            };
            let behind = behind_pair(sign, at, first, &mut firsts);
            ends.alone[at] = match behind {
                _ if sign == first => at,
                Some(behind) => ends.alone[behind],
                None => NOWHERE,
            };
        }
        ends
    }

    /// Where a text begins that is the rest of the line. Its length says it.
    fn from(&self, text: &str) -> usize {
        self.alone.len() - 1 - text.len()
    }

    /// Where the label ends that begins with this rest of the line, counted from there.
    fn of(&self, text: &str) -> Option<usize> {
        let from = self.from(text);
        let first = text.len() - text.trim_start().len();
        if text[first..].starts_with('"') {
            let at = self.quoted[from + first + 1];
            if at != NOWHERE {
                let behind = &text[at + 1 - from..];
                return Some(text.len() - behind.trim_start().len());
            }
        }
        // Brackets in a label come in pairs, or else they do not.
        let ends = [self.paired[from], self.any[from]];
        let end = ends.into_iter().find(|at| *at != NOWHERE)?;
        Some(end - from)
    }

    /// Whether the first sign and the last of a label with two brackets on each side are a pair. In
    /// `[(a) and (b)]` they are not.
    fn belong_together(&self, text: &str, end: usize) -> bool {
        let from = self.from(text);
        text.trim_start().starts_with('"') || self.alone[from] >= from + end
    }
}

/// Where to go on behind the sign `at`, or behind the pair of brackets that it opens. `None`: nothing closes
/// it. `closed` are the closing ones behind it, for a line that is read from its end.
fn behind_pair(sign: u8, at: usize, closing: u8, closed: &mut Vec<usize>) -> Option<usize> {
    let opening = match closing {
        b']' => b'[',
        b')' => b'(',
        _ => b'{',
    };
    if sign == opening {
        return closed.pop().map(|end| end + 1);
    }
    if sign == closing {
        closed.push(at);
    }
    Some(at + 1)
}

/// Whether a bracket closes a label when this stands behind it.
fn ends_a_label(rest: &str) -> bool {
    let next = rest.trim_start();
    next.is_empty()
        || rest.starts_with('@')
        || AFTER_A_BOX.iter().any(|after| next.starts_with(after))
}

/// The box that a text begins with behind its name: how it opens, its label, and how it closes. The text is
/// the rest of a line, and `known` are the ends in this line that were already looked for.
fn shape<'a>(
    text: &'a str,
    known: &mut Vec<Ends>,
) -> Option<(&'static str, &'a str, &'static str)> {
    let mut fitting = SHAPES.iter().filter(|(open, _)| text.starts_with(open));
    fitting.find_map(|(open, close)| {
        let at = known.iter().position(|ends| ends.close == *close);
        let at = at.unwrap_or_else(|| {
            known.push(Ends::new(text, close));
            known.len() - 1
        });
        let (ends, inside) = (&known[at], &text[open.len()..]);
        let end = ends.of(inside)?;
        let is_one = open.len() == 1 || ends.belong_together(inside, end);
        is_one.then_some((*open, &inside[..end], *close))
    })
}

/// Where the words on an arrow end, and how long the arrow behind them is. `unclosed`: in so many bytes at
/// the end of the text no such arrow is, which the next statement does not look for again.
fn words_end(text: &str, line: &str, unclosed: &mut usize) -> Option<(usize, usize)> {
    let words = text.trim_start();
    let mut from = text.len() - words.len();
    if let Some(inside) = words.strip_prefix('"') {
        from += inside.find('"').map_or(0, |end| end + 2);
    }
    let closes = |at: usize| {
        let rest = &text[at..];
        let is_line = match line {
            "--" => rest.starts_with("--"),
            "==" => rest.starts_with("=="),
            _ => rest.starts_with(".-"),
        };
        if !is_line {
            return None;
        }
        let end = rest.find(|sign| !"-=.".contains(sign));
        let end = end.unwrap_or(rest.len());
        let head = rest[end..].chars().next();
        let is_head = head == Some('>')
            || matches!(head, Some('x' | 'o')) && !rest[end + 1..].starts_with(is_name);
        if is_head {
            Some((at, end + 1))
        } else {
            (end > line.len() || line == "-.").then_some((at, end))
        }
    };
    let until = text.len().saturating_sub(*unclosed);
    let ends = text[from..].match_indices(['-', '=', '.']);
    let mut ends = ends.map(|(at, _)| from + at).take_while(|at| *at < until);
    let found = ends.find_map(closes);
    if found.is_none() {
        *unclosed = (*unclosed).max(text.len() - from);
    }
    found
}

/// The words on an arrow in quotes. A `;` in them does not end the statement.
fn words(text: &str) -> String {
    let text = text.trim();
    let mut out = String::with_capacity(text.len());
    for (at, sign) in text.char_indices() {
        if sign == ';' && !ends_sign(&text[..at]) {
            out.push_str("#59;");
        } else {
            out.push(sign);
        }
    }
    quoted(&out)
}

/// Writes a source again.
#[derive(Default)]
struct Writer {
    out: String,
    boxes: HashSet<String>,
    /// The groups with a name.
    group_names: HashSet<String>,
    /// How many groups there are, and how many of them got a name here.
    groups: usize,
    named: usize,
    arrows: usize,
    /// `e1` in `A e1@--> B`.
    arrow_names: HashSet<String>,
    /// Names that are not in the source.
    new_names: Vec<String>,
    names_end: bool,
    /// For each kind of an arrow with words: see [`words_end`]. For the line that is written now.
    unclosed: [usize; 3],
    /// The ends of labels in this line, see [`Ends`].
    ends: Vec<Ends>,
}

impl Writer {
    fn has(&self, name: &str) -> bool {
        self.boxes.contains(name) || self.group_names.contains(name)
    }

    fn add_box(&mut self, name: &str) {
        if !self.boxes.contains(name) {
            self.boxes.insert(name.to_owned());
        }
    }

    fn end_line(&mut self) {
        let end = self.out.trim_end().len();
        self.out.truncate(end);
        if end > 0 {
            self.out.push('\n');
        }
    }

    // A flowchart.

    fn flowchart(&mut self, line: &str) {
        self.unclosed = [0; 3];
        self.ends.clear();
        let mut rest = line;
        loop {
            rest = rest.trim_start_matches(|sign: char| sign == ';' || sign.is_whitespace());
            if rest.is_empty() {
                return;
            }
            let word = name_of(rest);
            let after = &rest[word.len()..];
            let look = look(rest);
            // Only where the whole statement goes with it: else the next one would look for its end again.
            let end = || statement_end(rest);
            let is_alone = after.trim_start().is_empty() || after.trim_start().starts_with(';');
            rest = match word {
                _ if look > 0 => &rest[look..],
                // Only for VoiceOver on a web page.
                "accTitle" | "accDescr" if after.trim_start().starts_with(':') => "",
                "subgraph" if is_alone || after.starts_with(char::is_whitespace) => {
                    let (one, after) = rest.split_at(end());
                    self.group(one[word.len()..].trim());
                    after
                }
                "graph" | "flowchart" | "direction" => {
                    let (one, after) = rest.split_at(end());
                    self.out.push_str(one.trim_end());
                    after
                }
                "end" if is_alone => {
                    self.out.push_str(word);
                    after
                }
                _ => self.boxes_and_arrows(rest),
            };
            self.end_line();
        }
    }

    fn group(&mut self, title: &str) {
        self.out.push_str("subgraph ");
        self.groups += 1;
        let name = name_of(title);
        let after = title[name.len()..].trim_start();
        if after.is_empty() {
            self.out.push_str(title);
            self.group_names.insert(name.to_owned());
            return;
        }
        let label = shape(after, &mut Vec::new()).filter(|(open, label, close)| {
            let len = open.len() + label.len() + close.len();
            !name.is_empty() && *open == "[" && len == after.len()
        });
        if let Some((_, label, _)) = label {
            self.out.push_str(&format!("{name}[{}]", quoted(label)));
            self.group_names.insert(name.to_owned());
        } else {
            self.named += 1;
            let name = format!("group_{}", self.named);
            self.out.push_str(&format!("{name}[{}]", quoted(title)));
            self.new_names.push(name);
        }
    }

    /// Writes a statement. Gives what stands behind it.
    fn boxes_and_arrows<'a>(&mut self, statement: &'a str) -> &'a str {
        let mut rest = statement;
        // Whether a box is the last that was written, and whether an arrow can still have words.
        let mut is_box = false;
        let mut has_words = true;
        // `A & B --> C & D` are four arrows.
        let (mut from, mut to) = (0, 0);
        while let Some(sign) = rest.chars().next() {
            let before = std::mem::replace(&mut is_box, false);
            if sign.is_whitespace() {
                is_box = before;
                self.out.push(sign);
                rest = &rest[sign.len_utf8()..];
            } else if is_name(sign) {
                let name = name_of(rest);
                let after = &rest[name.len()..];
                let is_head = before
                    && matches!(name, "o" | "x")
                    && ["--", "==", "-."]
                        .iter()
                        .any(|line| after.starts_with(line));
                if is_head {
                    self.out.push_str(name);
                    rest = after;
                    continue;
                }
                if after.starts_with('@') && !after.starts_with("@{") {
                    self.arrow_names.insert(name.to_owned());
                    self.out.push_str(name);
                    rest = after;
                    continue;
                }
                let Some(after) = self.one_box(name, after) else {
                    self.out.push_str(rest);
                    return "";
                };
                is_box = true;
                to += 1;
                rest = after;
            } else if let Some(class) = rest.strip_prefix(":::") {
                rest = &class[name_of(class).len()..];
                is_box = before;
            } else if sign == '|' {
                let words = &rest[1..];
                let start = words.trim_start().strip_prefix('"');
                let start =
                    start.and_then(|inside| Some(words.len() - inside.len() + inside.find('"')?));
                let start = start.unwrap_or_default();
                let Some(end) = words[start..].find('|') else {
                    self.out.push_str(rest);
                    return "";
                };
                let end = start + end;
                self.out.push_str(&format!("|{}|", quoted(&words[..end])));
                rest = &words[end + 1..];
            } else if matches!(sign, '-' | '=' | '<') || rest.starts_with("~~~") {
                self.arrows += from * to;
                (from, to) = (to, 0);
                rest = self.arrow(rest, &mut has_words);
            } else if sign == '"' {
                let end = rest[1..].find('"').map_or(1, |end| end + 2);
                self.out.push_str(&rest[..end]);
                rest = &rest[end..];
            } else if sign == ';' && !ends_sign(&statement[..statement.len() - rest.len()]) {
                break;
            } else {
                self.out.push(sign);
                rest = &rest[sign.len_utf8()..];
            }
        }
        self.arrows += from * to;
        rest
    }

    /// Writes a box. Gives what stands behind it, or `None` when it has no end.
    fn one_box<'a>(&mut self, name: &str, after: &'a str) -> Option<&'a str> {
        // `end` ends a group.
        let written = if name == "end" { "end_" } else { name };
        self.add_box(name);
        if name == "end" {
            self.new_names.push(written.to_owned());
        }
        if !after.starts_with(['[', '(', '{', '>']) {
            self.out.push_str(written);
            if name == "end" && !self.names_end {
                self.out.push_str("[\"end\"]");
            }
            if let Some(more) = after.strip_prefix("@{") {
                let end = after.len() - more.len() + more.find('}')? + 1;
                self.out.push_str(&after[..end]);
                return Some(&after[end..]);
            }
            return Some(after);
        }
        let (open, label, close) = shape(after, &mut self.ends)?;
        self.out.push_str(written);
        let len = open.len() + label.len() + close.len();
        let mut label = label;
        let (mut left, mut right) = ("", "");
        let is_slash = |sign: char| sign == '/' || sign == '\\';
        // `[/a/]` is a shape and `[/home]` is a path.
        if open == "["
            && label.len() > 2
            && label.starts_with(is_slash)
            && label.ends_with(is_slash)
        {
            (left, label) = label.split_at(1);
            (label, right) = label.split_at(label.len() - 1);
        }
        let label = quoted(label);
        self.out
            .push_str(&format!("{open}{left}{label}{right}{close}"));
        Some(&after[len..])
    }

    /// Writes an arrow with its words. Gives what stands behind it.
    fn arrow<'a>(&mut self, text: &'a str, has_words: &mut bool) -> &'a str {
        let line = text.strip_prefix('<').unwrap_or(text);
        let end = line.find(|sign| !"-=.~".contains(sign));
        let (line, rest) = line.split_at(end.unwrap_or(line.len()));
        self.out.push_str(&text[..text.len() - rest.len()]);
        let mut signs = rest.chars();
        let (first, second) = (signs.next(), signs.next());
        let is_head = matches!(first, Some('x' | 'o')) && !second.is_some_and(is_name);
        // Also without a space: `A --yes--> B`.
        let begins = first.is_some_and(|sign| sign.is_whitespace() || is_name(sign)) && !is_head;
        let can_have_words = matches!(line, "--" | "==" | "-.") && begins;
        if *has_words && can_have_words {
            let kind = ["--", "==", "-."].iter().position(|one| *one == line);
            let unclosed = &mut self.unclosed[kind.unwrap_or_default()];
            if let Some((end, len)) = words_end(rest, line, unclosed) {
                let words = words(&rest[..end]);
                self.out.push_str(&format!(" {words} "));
                self.out.push_str(&rest[end..end + len]);
                return &rest[end + len..];
            }
            // The next one of this statement would look through the same rest.
            *has_words = false;
        }
        let head = rest.chars().next();
        let is_head =
            head == Some('>') || matches!(head, Some('x' | 'o')) && !rest[1..].starts_with(is_name);
        let (head, rest) = rest.split_at(usize::from(is_head));
        self.out.push_str(head);
        rest
    }

    // A sequence.

    fn sequence(&mut self, line: &str) {
        let mut rest = line;
        let mut one = String::new();
        while !rest.is_empty() {
            let mut end = 0;
            loop {
                let next = rest[end..].find(';').map(|at| end + at);
                end = next.unwrap_or(rest.len());
                if end == rest.len() || !ends_sign(&rest[..end]) {
                    break;
                }
                end += 1;
            }
            let (part, after) = rest.split_at(end);
            rest = after.strip_prefix(';').unwrap_or(after);
            // A `;` in the words of a message is one of its letters.
            if !one.is_empty() && !part.trim().is_empty() && !is_statement(part.trim()) {
                one.push_str("#59;");
                one.push_str(part);
                continue;
            }
            self.message(std::mem::replace(&mut one, part.to_owned()).trim());
        }
        self.message(one.trim());
    }

    fn message(&mut self, one: &str) {
        if one.is_empty() {
            return;
        }
        let word = name_of(one);
        if matches!(word, "accTitle" | "accDescr") && ends_of(one).is_none() {
            return;
        }
        let new = one.strip_prefix("create").map(str::trim_start);
        self.takes_part(new.filter(|_| word == "create").unwrap_or(one));
        self.out.push_str(one);
        self.end_line();
    }

    /// Finds those who take part.
    fn takes_part(&mut self, one: &str) {
        let word = name_of(one);
        if let "participant" | "actor" = word
            && one[word.len()..].starts_with(char::is_whitespace)
        {
            let who = one[word.len()..].trim();
            let name = who.split_once(" as ").map_or(who, |(name, _)| name.trim());
            self.add_box(name.split("@{").next().unwrap_or(name).trim());
        } else if let Some((from, to)) = ends_of(one) {
            self.arrows += 1;
            self.add_box(from);
            self.add_box(to);
        } else if word.eq_ignore_ascii_case("note") {
            // It can be beside somebody that nothing else names.
            let (place, _) = one[word.len()..].split_once(':').unwrap_or_default();
            let place = place.trim_start();
            let names = ["over ", "left of ", "right of "].iter().find_map(|at| {
                let is_there = place.get(..at.len())?.eq_ignore_ascii_case(at);
                is_there.then(|| &place[at.len()..])
            });
            let names = names.into_iter().flat_map(|names| names.split(','));
            for name in names.map(str::trim).filter(|name| !name.is_empty()) {
                self.add_box(name);
            }
        }
    }
}

/// Who sends a message and who gets it.
fn ends_of(message: &str) -> Option<(&str, &str)> {
    let ends = message.split(':').next().unwrap_or_default();
    // A name can have a line in it: `Web-Server`.
    let first = ["<<-", "->", "--"]
        .iter()
        .filter_map(|arrow| ends.find(arrow));
    let first = first.min().or_else(|| {
        let others = ["-x", "-)"].iter().filter_map(|arrow| ends.find(arrow));
        others.min()
    })?;
    let (from, rest) = ends.split_at(first);
    let arrow = ARROWS.iter().find(|arrow| rest.starts_with(**arrow))?;
    let to = rest[arrow.len()..].trim_start_matches(['+', '-']).trim();
    let from = from.trim();
    (!from.is_empty() && !to.is_empty()).then_some((from, to))
}

fn is_statement(text: &str) -> bool {
    let word = name_of(text);
    let is_line = !text[word.len()..].starts_with('-');
    is_line && LINES.iter().any(|line| line.eq_ignore_ascii_case(word))
        || text.contains(':') && ends_of(text).is_some()
}

/// The title of a group in a sequence.
fn without_colour(title: &str) -> &str {
    let word = title.split_whitespace().next().unwrap_or_default();
    let name = name_of(title);
    let has_numbers = ["rgb", "rgba", "hsl", "hsla"]
        .iter()
        .any(|one| one.eq_ignore_ascii_case(name));
    if has_numbers && title[name.len()..].starts_with('(') {
        return title.split_once(')').map_or("", |(_, rest)| rest.trim());
    }
    let mut colours = COLOURS.split_whitespace();
    if colours.any(|colour| colour.eq_ignore_ascii_case(word)) {
        return title[word.len()..].trim();
    }
    title
}

/// A label as it is said: in one line, and with the signs that are written with their name.
pub fn spoken(label: &str) -> String {
    let label = label.trim();
    let inner = label
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    let mut rest = inner.unwrap_or(label);
    let mut out = String::new();
    while let Some(at) = rest.find(['<', '&', '#']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let first = rest.chars().next().unwrap_or(' ');
        let (said, len) = line_break(rest)
            .or_else(|| sign(rest))
            .unwrap_or((first, 1));
        out.push(said);
        rest = &rest[len..];
    }
    out.push_str(rest);
    let words: Vec<_> = out.split_whitespace().collect();
    words.join(" ")
}

/// The end of a line that a text begins with, and how long it is. Other tags are drawn with their signs.
fn line_break(text: &str) -> Option<(char, usize)> {
    let inside = text.strip_prefix('<')?;
    let end = inside.find(['<', '>'])?;
    let name = inside[..end].trim_end_matches('/').trim();
    let is_one = name.eq_ignore_ascii_case("br") && inside[end..].starts_with('>');
    is_one.then_some((' ', end + 2))
}

/// The same for a sign that is written with its name or number.
fn sign(text: &str) -> Option<(char, usize)> {
    let name = text.strip_prefix(['&', '#'])?;
    let digits = name.strip_prefix('#').unwrap_or(name);
    let end = digits.find(|sign: char| !sign.is_ascii_alphanumeric())?;
    if !digits[end..].starts_with(';') {
        return None;
    }
    let sign = match &digits[..end] {
        "quot" => '"',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "apos" => '\'',
        "nbsp" => ' ',
        number => char::from_u32(number.parse().ok()?)?,
    };
    Some((sign, text.len() - digits.len() + end + 1))
}

/// The names that colours have on the web.
const COLOURS: &str = "aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond \
    blue blueviolet brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson \
    cyan darkblue darkcyan darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen \
    darkorange darkorchid darkred darksalmon darkseagreen darkslateblue darkslategray darkslategrey \
    darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue firebrick floralwhite \
    forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew hotpink \
    indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral \
    lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen \
    lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta \
    maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue \
    mediumspringgreen mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin \
    navajowhite navy oldlace olive olivedrab orange orangered orchid palegoldenrod palegreen \
    paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple rebeccapurple red \
    rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue slateblue \
    slategray slategrey snow springgreen steelblue tan teal thistle tomato transparent turquoise violet \
    wheat white whitesmoke yellow yellowgreen";
