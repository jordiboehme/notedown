//! The source of a Mermaid diagram, made ready for the renderer.
//!
//! Whoever reads a page writes diagrams as people do, `B[OCR model (qwen)]`, and a strict reader of
//! Mermaid refuses that. So each label gets its quotes. What the source says about colours, links and
//! settings is dropped: a diagram has the look of the app, and nothing in it can lead out of it.
//! Everything else stays as it was written. What cannot be put right stays wrong, and then the renderer
//! refuses it.

use std::borrow::Cow;
use std::collections::HashMap;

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
    labels: Vec<String>,
}

silent!(Diagram);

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
    source.len() <= LONGEST && Kind::of(&without_settings(source)).is_some()
}

impl Diagram {
    /// `None` when [`can_be_drawn`] says no.
    pub fn read(source: &str) -> Option<Self> {
        if source.len() > LONGEST {
            return None;
        }
        let source = without_settings(source);
        let kind = Kind::of(&source)?;
        let mut writer = Writer {
            names_end: has_box_named_end(&source),
            ..Writer::default()
        };
        for line in source.lines().map(str::trim) {
            if line.starts_with("%%") {
                continue;
            }
            match kind {
                Kind::Flowchart => writer.flowchart(line),
                Kind::Sequence => writer.sequence(line),
            }
        }
        let boxes = writer.boxes.into_iter();
        Some(Self {
            kind,
            source: writer.out,
            labels: boxes.map(|(name, label)| label.unwrap_or(name)).collect(),
        })
    }

    /// As the renderer takes it.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Whether it can be laid out for less room. A sequence is always as wide as those who take part.
    pub fn can_be_narrower(&self) -> bool {
        self.kind == Kind::Flowchart
    }

    /// The words of the boxes, of the groups and of those who take part, each once and in the order of
    /// the source.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }
}

/// Without `%%{init: ...}%%`, which can stand anywhere. One without an end goes on to the end.
fn without_settings(source: &str) -> Cow<'_, str> {
    if !source.contains("%%{") {
        return Cow::Borrowed(source);
    }
    let mut out = String::new();
    let mut rest = source;
    while let Some(start) = rest.find("%%{") {
        out.push_str(&rest[..start]);
        // So that what stands around it does not become another one.
        out.push(' ');
        let end = rest[start..].find("}%%").map(|end| start + end + 3);
        rest = &rest[end.unwrap_or(rest.len())..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Whether a box with the name `end` has a label somewhere.
fn has_box_named_end(source: &str) -> bool {
    source.match_indices("end").any(|(at, end)| {
        let is_whole = !source[..at].ends_with(is_name);
        is_whole && source[at + end.len()..].starts_with(['[', '(', '{', '>'])
    })
}

fn is_name(sign: char) -> bool {
    sign.is_alphanumeric() || sign == '_' || sign == '.'
}

/// The name at the start of a text. It can be empty.
fn name_of(text: &str) -> &str {
    let end = text.find(|sign| !is_name(sign));
    &text[..end.unwrap_or(text.len())]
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
    let label = inner.filter(|inner| !inner.contains('"')).unwrap_or(label);
    if label.trim().is_empty() {
        return "\" \"".to_owned();
    }
    format!("\"{}\"", label.replace('"', "#quot;"))
}

/// Where the label ends that begins with `text` and is closed by `close`.
fn label_end(text: &str, close: &str) -> Option<usize> {
    if text.trim_start().starts_with('"') {
        let first = text.find('"')?;
        let ends = text[first + 1..].match_indices('"');
        for (at, _) in ends {
            let at = first + 1 + at + 1;
            let spaces = text[at..].len() - text[at..].trim_start().len();
            if text[at + spaces..].starts_with(close) {
                return Some(at + spaces);
            }
        }
    }
    let closing = close.chars().next_back()?;
    let opening = match closing {
        ']' => '[',
        ')' => '(',
        _ => '{',
    };
    let is_end = |at: usize| {
        let rest = text[at..].strip_prefix(close);
        rest.is_some_and(|rest| {
            let next = rest.trim_start();
            next.is_empty()
                || rest.starts_with('@')
                || AFTER_A_BOX.iter().any(|after| next.starts_with(after))
        })
    };
    // Brackets in a label come in pairs, or else they do not.
    let mut open = 0_usize;
    for (at, sign) in text.char_indices() {
        if open == 0 && is_end(at) {
            return Some(at);
        }
        if sign == opening {
            open += 1;
        } else if sign == closing {
            open = open.saturating_sub(1);
        }
    }
    let mut ends = text.match_indices(closing);
    ends.find_map(|(at, _)| {
        let at = (at + closing.len_utf8()).checked_sub(close.len())?;
        (text.is_char_boundary(at) && is_end(at)).then_some(at)
    })
}

/// The box that a text begins with behind its name: how it opens, its label, and how it closes.
fn shape(text: &str) -> Option<(&'static str, &str, &'static str)> {
    let mut fitting = SHAPES.iter().filter(|(open, _)| text.starts_with(open));
    fitting.find_map(|(open, close)| {
        let inside = &text[open.len()..];
        let end = label_end(inside, close)?;
        Some((*open, &inside[..end], *close))
    })
}

/// Where the words on an arrow end, and how long the arrow behind them is.
fn words_end(text: &str, line: &str) -> Option<(usize, usize)> {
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
    let found = text[from..]
        .match_indices(['-', '=', '.'])
        .find_map(|(at, _)| closes(from + at))?;
    // What stands behind a `;` is another statement.
    (statement_end(&text[..found.0]) == found.0).then_some(found)
}

/// Writes a source again.
#[derive(Default)]
struct Writer {
    out: String,
    /// The names of the boxes, with the labels that were found.
    boxes: Vec<(String, Option<String>)>,
    known: HashMap<String, usize>,
    /// How many groups got a name.
    groups: usize,
    names_end: bool,
}

impl Writer {
    fn add_box(&mut self, name: &str, label: Option<&str>) {
        let label = label.map(spoken).filter(|label| !label.is_empty());
        if let Some(at) = self.known.get(name) {
            if label.is_some() {
                self.boxes[*at].1 = label;
            }
            return;
        }
        self.known.insert(name.to_owned(), self.boxes.len());
        self.boxes.push((name.to_owned(), label));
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
        let mut rest = line;
        loop {
            rest = rest.trim_start_matches(|sign: char| sign == ';' || sign.is_whitespace());
            if rest.is_empty() {
                return;
            }
            let word = name_of(rest);
            let after = &rest[word.len()..];
            let names_something =
                after.starts_with(char::is_whitespace) && after.trim_start().starts_with(is_name);
            let end = statement_end(rest);
            let one = rest[..end].trim_end();
            rest = match word {
                // An address can have a `;` in it.
                "click" if names_something => "",
                _ if LOOKS.contains(&word) && names_something => &rest[end..],
                // Only for VoiceOver on a web page.
                "accTitle" | "accDescr" => "",
                "subgraph" if one.len() == word.len() || after.starts_with(char::is_whitespace) => {
                    self.group(one[word.len()..].trim());
                    &rest[end..]
                }
                "graph" | "flowchart" | "direction" => {
                    self.out.push_str(one);
                    &rest[end..]
                }
                "end" if one == word => {
                    self.out.push_str(one);
                    &rest[end..]
                }
                _ => self.boxes_and_arrows(rest),
            };
            self.end_line();
        }
    }

    fn group(&mut self, title: &str) {
        self.out.push_str("subgraph ");
        let name = name_of(title);
        let after = title[name.len()..].trim_start();
        if after.is_empty() {
            self.out.push_str(title);
            if !name.is_empty() {
                self.add_box(name, None);
            }
            return;
        }
        let label = shape(after).filter(|(open, label, close)| {
            let len = open.len() + label.len() + close.len();
            !name.is_empty() && *open == "[" && len == after.len()
        });
        if let Some((_, label, _)) = label {
            self.out.push_str(&format!("{name}[{}]", quoted(label)));
            self.add_box(name, Some(label));
        } else {
            self.groups += 1;
            let name = format!("group_{}", self.groups);
            self.out.push_str(&format!("{name}[{}]", quoted(title)));
            self.add_box(&name, Some(title));
        }
    }

    /// Writes a statement. Gives what stands behind it.
    fn boxes_and_arrows<'a>(&mut self, statement: &'a str) -> &'a str {
        let mut rest = statement;
        // Whether a box is the last that was written, and whether an arrow can still have words.
        let mut is_box = false;
        let mut has_words = true;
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
                let Some(after) = self.one_box(name, after) else {
                    self.out.push_str(rest);
                    return "";
                };
                is_box = true;
                rest = after;
            } else if let Some(class) = rest.strip_prefix(":::") {
                let end = class.find(|sign| !is_name(sign) && sign != '-');
                rest = &class[end.unwrap_or(class.len())..];
                is_box = before;
            } else if sign == '|' {
                let words = &rest[1..];
                let from = words.trim_start().strip_prefix('"');
                let from =
                    from.and_then(|inside| Some(words.len() - inside.len() + inside.find('"')?));
                let from = from.unwrap_or_default();
                let Some(end) = words[from..].find('|') else {
                    self.out.push_str(rest);
                    return "";
                };
                let end = from + end;
                self.out.push_str(&format!("|{}|", quoted(&words[..end])));
                rest = &words[end + 1..];
            } else if matches!(sign, '-' | '=' | '<') {
                rest = self.arrow(rest, &mut has_words);
            } else if sign == '"' {
                let end = rest[1..].find('"').map_or(1, |end| end + 2);
                self.out.push_str(&rest[..end]);
                rest = &rest[end..];
            } else if sign == ';' && !ends_sign(&statement[..statement.len() - rest.len()]) {
                return rest;
            } else {
                self.out.push(sign);
                rest = &rest[sign.len_utf8()..];
            }
        }
        rest
    }

    /// Writes a box. Gives what stands behind it, or `None` when it has no end.
    fn one_box<'a>(&mut self, name: &str, after: &'a str) -> Option<&'a str> {
        // `end` ends a group.
        let written = if name == "end" { "end_" } else { name };
        if !after.starts_with(['[', '(', '{', '>']) {
            // The name of an arrow, not of a box.
            if !after.starts_with('@') || after.starts_with("@{") {
                self.add_box(name, None);
            }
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
        let (open, label, close) = shape(after)?;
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
        self.add_box(name, Some(label));
        let label = quoted(label);
        self.out
            .push_str(&format!("{open}{left}{label}{right}{close}"));
        Some(&after[len..])
    }

    /// Writes an arrow with its words. Gives what stands behind it.
    fn arrow<'a>(&mut self, text: &'a str, has_words: &mut bool) -> &'a str {
        let line = text.strip_prefix('<').unwrap_or(text);
        let end = line.find(|sign| !"-=.".contains(sign));
        let (line, rest) = line.split_at(end.unwrap_or(line.len()));
        self.out.push_str(&text[..text.len() - rest.len()]);
        let can_have_words =
            matches!(line, "--" | "==" | "-.") && rest.starts_with(char::is_whitespace);
        if *has_words && can_have_words {
            if let Some((end, len)) = words_end(rest, line) {
                let words = quoted(&rest[..end]);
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
        let after = &one[word.len()..];
        let is_line = after.is_empty() || after.starts_with(char::is_whitespace);
        let after = after.trim();
        match word {
            "link" | "links" | "properties" | "details" | "accTitle" | "accDescr"
                if is_line && after.contains(':') =>
            {
                return;
            }
            "rect" if is_line => self.out.push_str("rect transparent"),
            "box" if is_line && !after.is_empty() => {
                self.out.push_str("box transparent ");
                self.out.push_str(without_colour(after));
            }
            _ => {
                let one = if word == "create" { after } else { one };
                self.takes_part(one);
                if word == "create" {
                    self.out.push_str("create ");
                }
                self.out.push_str(one);
            }
        }
        self.end_line();
    }

    /// Finds those who take part.
    fn takes_part(&mut self, one: &str) {
        let word = name_of(one);
        if let "participant" | "actor" = word
            && one[word.len()..].starts_with(char::is_whitespace)
        {
            let who = one[word.len()..].trim();
            let (name, label) = match who.split_once(" as ") {
                Some((name, label)) => (name.trim(), Some(label)),
                None => (who, None),
            };
            self.add_box(name, label);
        } else if let Some((from, to)) = ends_of(one) {
            self.add_box(from, None);
            self.add_box(to, None);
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

/// A label as it is said: without tags, and with the signs that are written with their name.
fn spoken(label: &str) -> String {
    let label = label.trim();
    let inner = label
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'));
    let mut rest = inner.unwrap_or(label);
    let mut out = String::new();
    while let Some(at) = rest.find(['<', '&', '#']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (said, len) = tag(rest).or_else(|| sign(rest)).unwrap_or((None, 1));
        match said {
            Some(said) => out.push(said),
            None if len == 1 => out.push_str(&rest[..1]),
            None => {}
        }
        rest = &rest[len..];
    }
    out.push_str(rest);
    let words: Vec<_> = out.split_whitespace().collect();
    words.join(" ")
}

/// The tag that a text begins with: what it is in the words, and how long it is.
fn tag(text: &str) -> Option<(Option<char>, usize)> {
    let inside = text.strip_prefix('<')?;
    let name = inside.strip_prefix('/').unwrap_or(inside);
    if !name.starts_with(|sign: char| sign.is_ascii_alphabetic()) {
        return None;
    }
    let end = inside.find(['<', '>'])?;
    let is_break = name_of(name).eq_ignore_ascii_case("br");
    inside[end..]
        .starts_with('>')
        .then_some((is_break.then_some(' '), end + 2))
}

/// The same for a sign that is written with its name or number.
fn sign(text: &str) -> Option<(Option<char>, usize)> {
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
    Some((Some(sign), text.len() - digits.len() + end + 1))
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
