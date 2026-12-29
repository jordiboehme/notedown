//! The first lines of a note's Markdown as plain text, for a card. It knows the Markdown the OCR
//! writes, with its HTML tags and formulas, not all of it: a sign it does not know stays in the
//! text.

/// The most characters of [`plain`].
pub(super) const MAX_CHARS: usize = 200;
/// The characters of one line that are looked at: enough for [`MAX_CHARS`] with their signs, and a
/// bound for a line of any length.
const LINE_CHARS: usize = 2_000;

/// The first `lines` lines with text of the blocks `texts`, without Markdown signs: at most
/// [`MAX_CHARS`] characters, joined by line breaks. `None` without text.
pub(super) fn plain<'a>(texts: impl Iterator<Item = &'a str>, lines: usize) -> Option<String> {
    let mut found: Vec<String> = Vec::new();
    for text in texts {
        // A code block or a formula ends with its text block at the latest.
        let mut fence: Option<Fence> = None;
        let mut formula: Option<&str> = None;
        // The formula signs that have no end in the rest of the block.
        let mut endless: Vec<&str> = Vec::new();
        let mut rest = text.lines();
        while found.len() < lines {
            let Some(line) = rest.next() else {
                break;
            };
            let line: String = line.trim().chars().take(LINE_CHARS).collect();
            if let Some(end) = formula {
                let inside = line.strip_suffix(end);
                if inside.is_some() {
                    formula = None;
                }
                add(&mut found, &formula_text(inside.unwrap_or(&line)));
                continue;
            }
            if let Some(open) = &fence {
                if open.ends_at(&line) {
                    fence = None;
                } else if !open.diagram {
                    add(&mut found, &line);
                }
                continue;
            }
            fence = Fence::start(&line);
            if fence.is_some() {
                continue;
            }
            // A formula over several lines.
            if let Some((start, end)) = FORMULAS.iter().find(|(start, _)| line.starts_with(start))
                && !line[start.len()..].contains(end)
                && !endless.contains(end)
            {
                if rest.clone().any(|line| line.trim_end().ends_with(end)) {
                    formula = Some(end);
                    add(&mut found, &formula_text(&line[start.len()..]));
                    continue;
                }
                endless.push(end);
            }
            for line in without_tags_and_formulas(&line).lines() {
                add(&mut found, &plain_line(line.trim()));
            }
        }
    }
    found.truncate(lines);
    let text: String = found.join("\n").chars().take(MAX_CHARS).collect();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Keeps `line` when it has text.
fn add(found: &mut Vec<String>, line: &str) {
    if !line.is_empty() {
        found.push(line.to_owned());
    }
}

/// The signs around a formula that can go over several lines.
const FORMULAS: [(&str, &str); 2] = [("$$", "$$"), (r"\[", r"\]")];

/// HTML tags inside a line: nothing stays of them, so that a word stays whole. The tags are those
/// that the handwriting (`notedown-hand`) knows; anything else in angle brackets is text.
const INLINE_TAGS: [&str; 17] = [
    "a", "b", "br", "code", "del", "em", "i", "img", "input", "mark", "s", "span", "strike",
    "strong", "sub", "sup", "u",
];

/// HTML tags of blocks. They leave a space, so that words stay apart.
const BLOCK_TAGS: [&str; 22] = [
    "blockquote",
    "caption",
    "div",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "li",
    "ol",
    "p",
    "pre",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
];

/// `line` as Markdown without HTML tags and with each formula as escaped text. `<br>` and `</li>`
/// become a line break, but not in the row of a table. Code and escaped signs stay as they are.
fn without_tags_and_formulas(line: &str) -> String {
    let row = line.starts_with('|');
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < chars.len() {
        if let Some((inside, end, after)) = formula(&chars, at) {
            let text: String = chars[inside..end].iter().collect();
            for c in formula_text(&text).chars() {
                if c.is_ascii_punctuation() {
                    out.push('\\');
                }
                out.push(c);
            }
            at = after;
            continue;
        }
        let mut after = at + 1;
        match chars[at] {
            '\\' => after = (at + 2).min(chars.len()),
            '`' => {
                let len = chars[at..].iter().take_while(|c| **c == '`').count();
                after = run_after(&chars, at + len, chars.len(), len)
                    .map_or(at + len, |close| close + len);
            }
            '<' => {
                if let Some((name, closing, end)) = tag(&chars, at) {
                    let ends_line = name == "br" || (name == "li" && closing);
                    if ends_line && !row {
                        out.push('\n');
                    } else if (ends_line || BLOCK_TAGS.contains(&name)) && !out.ends_with(' ') {
                        out.push(' ');
                    }
                    at = end;
                    continue;
                }
            }
            _ => {}
        }
        out.extend(&chars[at..after]);
        at = after;
    }
    out
}

/// The known tag that starts at `at`: its name, whether it closes, and where the text goes on.
fn tag(chars: &[char], at: usize) -> Option<(&'static str, bool, usize)> {
    let closing = chars.get(at + 1) == Some(&'/');
    let start = at + 1 + usize::from(closing);
    let name: String = chars[start..]
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let name = INLINE_TAGS
        .into_iter()
        .chain(BLOCK_TAGS)
        .find(|tag| tag.eq_ignore_ascii_case(&name))?;
    let after = start + name.len();
    if !chars
        .get(after)
        .is_some_and(|c| matches!(c, '>' | '/') || c.is_whitespace())
    {
        return None;
    }
    let end = after + chars[after..].iter().position(|c| "<>".contains(*c))?;
    (chars[end] == '>').then_some((name, closing, end + 1))
}

/// The formula whose sign is at `at`: where its text starts and ends, and where the line goes on.
fn formula(chars: &[char], at: usize) -> Option<(usize, usize, usize)> {
    let next = chars.get(at + 1);
    let (len, close): (usize, &[char]) = match chars[at] {
        '$' if next == Some(&'$') => (2, &['$', '$']),
        '$' => (1, &['$']),
        '\\' if next == Some(&'(') => (2, &['\\', ')']),
        '\\' if next == Some(&'[') => (2, &['\\', ']']),
        _ => return None,
    };
    let start = at + len;
    let mut end = start;
    while end < chars.len() {
        if chars[end..].starts_with(close) {
            break;
        }
        end += if chars[end] == '\\' { 2 } else { 1 };
    }
    let after = end + len;
    let text = chars.get(start..end).filter(|_| after <= chars.len())?;
    // One `$` can be money: a formula has no space at its ends and no digit after it.
    let money = len == 1
        && (text.first().is_some_and(|c| c.is_whitespace())
            || text.last().is_some_and(|c| c.is_whitespace())
            || chars.get(after).is_some_and(char::is_ascii_digit));
    (!text.is_empty() && !money).then_some((start, end, after))
}

/// The LaTeX of a formula as text that can be read: no braces and no backslashes, `a/b` for a
/// fraction and the usual signs. A command without a sign of its own keeps its name.
fn formula_text(latex: &str) -> String {
    let mut out = String::with_capacity(latex.len());
    let mut chars = latex.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {}
            '}' => {
                if chars.peek() == Some(&'{') {
                    out.push('/');
                }
            }
            '&' => out.push(' '),
            '\\' => {
                let mut name = String::new();
                while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
                    name.push(c);
                }
                if name.is_empty() {
                    match chars.next() {
                        Some('\\' | ',' | ';' | ':' | '!') | None => out.push(' '),
                        Some(c) => out.push(c),
                    }
                    continue;
                }
                out.push_str(match name.as_str() {
                    "frac" | "dfrac" | "tfrac" | "left" | "right" | "text" | "mathrm"
                    | "mathbf" | "mathit" | "operatorname" | "displaystyle" => "",
                    "quad" | "qquad" => " ",
                    "cdot" => "·",
                    "times" => "×",
                    "div" => "÷",
                    "pm" => "±",
                    "le" | "leq" => "≤",
                    "ge" | "geq" => "≥",
                    "ne" | "neq" => "≠",
                    "approx" => "≈",
                    "to" | "rightarrow" => "→",
                    "Rightarrow" => "⇒",
                    "infty" => "∞",
                    "sqrt" => "√",
                    "sum" => "∑",
                    "int" => "∫",
                    name => name,
                });
            }
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An open code block. The source of a diagram is no text of the note.
struct Fence {
    sign: char,
    len: usize,
    diagram: bool,
}

impl Fence {
    fn start(line: &str) -> Option<Self> {
        let sign = line.chars().next().filter(|c| ['`', '~'].contains(c))?;
        let info = line.trim_start_matches(sign);
        let len = line.len() - info.len();
        (len >= 3 && !info.contains('`')).then(|| Self {
            sign,
            len,
            diagram: info.trim() == "mermaid",
        })
    }

    fn ends_at(&self, line: &str) -> bool {
        line.len() >= self.len && line.chars().all(|c| c == self.sign)
    }
}

/// One line outside of a code block; empty when it has only signs.
fn plain_line(line: &str) -> String {
    let mut line = line;
    loop {
        if is_rule(line) {
            return String::new();
        }
        let rest = after_sign(line);
        if rest.len() == line.len() {
            break;
        }
        line = rest;
    }
    if !line.starts_with('|') {
        return inline(line).trim().to_owned();
    }
    // A table row, and the row of dashes below its head.
    if line.chars().all(|c| "|-: ".contains(c)) {
        return String::new();
    }
    cells(line)
        .iter()
        .map(|cell| inline(cell).trim().to_owned())
        .filter(|cell| !cell.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A horizontal rule (`---`, `* * *`, `___`) or the line below a heading (`===`).
fn is_rule(line: &str) -> bool {
    let mut signs = line.chars().filter(|c| *c != ' ');
    let Some(first) = signs.next().filter(|c| "-*_=".contains(*c)) else {
        return false;
    };
    let mut len = 1;
    signs.all(|c| {
        len += 1;
        c == first
    }) && len >= 3
}

/// `line` without the quote, heading, list or checkbox sign at its start. The number of a
/// numbered list is text.
fn after_sign(line: &str) -> &str {
    if let Some(rest) = line.strip_prefix('>') {
        return rest.trim_start();
    }
    let rest = line.trim_start_matches('#');
    let heading = (1..=6).contains(&(line.len() - rest.len()));
    if heading && (rest.is_empty() || rest.starts_with(' ')) {
        // Its end can have signs too, after a space.
        let text = rest.trim_end_matches('#');
        let rest = if text.is_empty() || text.ends_with(' ') {
            text
        } else {
            rest
        };
        return rest.trim();
    }
    for sign in ["-", "*", "+", "[ ]", "[x]", "[X]"] {
        if let Some(rest) = line.strip_prefix(sign)
            && (rest.is_empty() || rest.starts_with(' '))
        {
            return rest.trim_start();
        }
    }
    line
}

/// The cells of a table row; `\|` does not divide.
fn cells(row: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in row.chars() {
        if c == '|' && !escaped {
            cells.push(String::new());
            continue;
        }
        escaped = c == '\\' && !escaped;
        if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
    }
    cells
}

/// `text` without the signs of emphasis, code, links and images, and without the backslash of an
/// escaped sign. A sign without its partner stays, such as in `3 * 4` and `snake_case`.
fn inline(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut gone = vec![false; chars.len()];
    strip(&chars, 0, chars.len(), &mut gone);
    chars
        .iter()
        .zip(&gone)
        .filter(|(_, gone)| !**gone)
        .map(|(c, _)| c)
        .collect()
}

/// Marks the signs of `chars[start..end]` as gone.
fn strip(chars: &[char], start: usize, end: usize, gone: &mut [bool]) {
    let mut at = start;
    // The runs of `*`, `_` and `~` that can still find their partner.
    let mut open: Vec<(usize, usize)> = Vec::new();
    while at < end {
        let c = chars[at];
        let len = chars[at..end].iter().take_while(|o| **o == c).count();
        match c {
            '\\' if at + 1 < end && chars[at + 1].is_ascii_punctuation() => {
                gone[at] = true;
                at += 2;
            }
            '`' => {
                let inside = at + len;
                at = match run_after(chars, inside, end, len) {
                    Some(close) => {
                        gone[at..inside].fill(true);
                        gone[close..close + len].fill(true);
                        close + len
                    }
                    None => inside,
                };
            }
            '[' => {
                if let Some((close, after)) = link(chars, at, end) {
                    gone[at] = true;
                    if at > start && chars[at - 1] == '!' {
                        gone[at - 1] = true;
                    }
                    strip(chars, at + 1, close, gone);
                    gone[close..after].fill(true);
                    at = after;
                } else {
                    at += 1;
                }
            }
            '*' | '_' | '~' => {
                let next = at + len;
                let space = |i: Option<usize>| {
                    i.filter(|i| (start..end).contains(i))
                        .is_none_or(|i| chars[i].is_whitespace())
                };
                let word = |i: Option<usize>| {
                    i.filter(|i| (start..end).contains(i))
                        .is_some_and(|i| chars[i].is_alphanumeric())
                };
                let before = at.checked_sub(1);
                let partner = open.iter().rposition(|(o, l)| chars[*o] == c && *l == len);
                let closes = !space(before) && !(c == '_' && word(Some(next)));
                if let Some(partner) = partner.filter(|_| closes) {
                    let (o, _) = open[partner];
                    gone[o..o + len].fill(true);
                    gone[at..next].fill(true);
                    open.truncate(partner);
                } else if !space(Some(next))
                    && !(c == '_' && word(before))
                    && (c != '~' || len == 2)
                {
                    open.push((at, len));
                }
                at = next;
            }
            _ => at += 1,
        }
    }
}

/// Where the next run of exactly `len` backticks starts.
fn run_after(chars: &[char], from: usize, end: usize, len: usize) -> Option<usize> {
    let mut at = from;
    while at < end {
        let run = chars[at..end].iter().take_while(|c| **c == '`').count();
        if run == len {
            return Some(at);
        }
        at += run.max(1);
    }
    None
}

/// The link or image whose `[` is at `open`: where its `]` is, and where the text goes on.
fn link(chars: &[char], open: usize, end: usize) -> Option<(usize, usize)> {
    let close = partner(chars, open, end, '[', ']')?;
    let address = close + 1;
    if address >= end || chars[address] != '(' {
        return None;
    }
    Some((close, partner(chars, address, end, '(', ')')? + 1))
}

/// Where the bracket that `open` opens is closed.
fn partner(chars: &[char], open: usize, end: usize, start: char, stop: char) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = open;
    while at < end {
        match chars[at] {
            '\\' => at += 1,
            c if c == start => depth += 1,
            c if c == stop => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(text: &str) -> String {
        plain(std::iter::once(text), usize::MAX).unwrap_or_default()
    }

    #[test]
    fn the_signs_of_markdown_go() {
        for (markdown, want) in [
            ("# Plan", "Plan"),
            ("###### Plan C# ##", "Plan C#"),
            ("#tag and C#", "#tag and C#"),
            ("- milk\n* bread\n+ eggs", "milk\nbread\neggs"),
            ("- [ ] milk\n- [x] **bread**", "milk\nbread"),
            ("  - deep", "deep"),
            ("1. first\n2) second", "1. first\n2) second"),
            ("> a word\n> > # deep", "a word\ndeep"),
            (
                "**bold** *it* _it_ __b__ ~~old~~ ***both***",
                "bold it it b old both",
            ),
            ("**a *b* c**", "a b c"),
            (
                "3 * 4 * 5, 2*3, a~b, -5, a - b",
                "3 * 4 * 5, 2*3, a~b, -5, a - b",
            ),
            (
                "snake_case_name and _snake_case_",
                "snake_case_name and snake_case",
            ),
            ("run `ls *a*` now", "run ls *a* now"),
            ("a ` b", "a ` b"),
            (
                "see [the *plan*](https://example.org/a_(b)) here",
                "see the plan here",
            ),
            ("![a sketch](x.png) and [no link]", "a sketch and [no link]"),
            (r"\*not bold\* 1\. C:\dir", r"*not bold* 1. C:\dir"),
            ("a\n\n---\n* * *\n___\nb\n===", "a\nb"),
            (
                "| Who | **What** |\n|:---|---:|\n| Ann | a \\| b |\n| | |",
                "Who What\nAnn a | b",
            ),
            (
                "```rust\nlet a = *b;\n# no heading\n```\nafter",
                "let a = *b;\n# no heading\nafter",
            ),
            (
                "```mermaid\ngraph TD\nA --> B\n```\n\n> A goes to B.",
                "A goes to B.",
            ),
        ] {
            assert_eq!(all(markdown), want, "{markdown}");
        }
    }

    #[test]
    fn html_tags_go_and_other_angle_brackets_stay() {
        for (markdown, want) in [
            ("H<sub>2</sub>O and <b>M</b>ilk", "H2O and Milk"),
            ("one<br>two<BR />three", "one\ntwo\nthree"),
            ("<ul><li>One</li><li>- Two</li></ul>", "One\nTwo"),
            (
                "<table><tr><td>Milk</td><td colspan=\"2\">2</td></tr></table>",
                "Milk 2",
            ),
            ("<h2>Plan</h2>\n<!-- a note -->", "Plan\n<!-- a note -->"),
            ("| a<br>b | <u>c</u> |", "a b c"),
            ("**<u>both</u>**", "both"),
            ("<div>\n\n</div>", ""),
            (
                "a < b, a <b and c, <x@y> <3, <later>",
                "a < b, a <b and c, <x@y> <3, <later>",
            ),
            (r"\<b>a and `<b>`", "<b>a and <b>"),
            ("```\n<b>\n```", "<b>"),
        ] {
            assert_eq!(all(markdown), want, "{markdown}");
        }
    }

    #[test]
    fn the_signs_of_formulas_go() {
        for (markdown, want) in [
            ("so $x_1^2 * y*z$ holds", "so x_1^2 * y*z holds"),
            (r"\(a_{1} \leq b\) and \[c \cdot d\]", "a_1 ≤ b and c · d"),
            (r"$$\frac{a + b}{2} \times \sin x$$", "a + b/2 × sin x"),
            (r"$\left\{ a \right\} \text{for } b$", "{ a } for b"),
            ("$$\nx = 1\n$$\nafter", "x = 1\nafter"),
            ("\\[\nx \\\\\n\\]\n**after**", "x\nafter"),
            ("$$ a_1\n+ b_1 $$\nafter", "a_1\n+ b_1\nafter"),
            (r"| $\lvert a|b$ | c |", "lvert a|b c"),
            // Money, an escaped sign and code are no formula.
            ("$5 and $6, $5/$6 or 4 $", "$5 and $6, $5/$6 or 4 $"),
            (r"\$a$ and `$a$`", "$a$ and $a$"),
            // Without an end it is text.
            ("$$ *a*\nb", "$$ a\nb"),
            (r"\[x] y", "[x] y"),
            ("$$", "$$"),
        ] {
            assert_eq!(all(markdown), want, "{markdown}");
        }
    }

    #[test]
    fn only_signs_are_no_text() {
        for markdown in [
            "",
            " \n\n",
            "---",
            "# ",
            "- [ ]",
            "**",
            "![](x.png)",
            "```\n```",
            ">",
        ] {
            let want = if markdown == "**" { "**" } else { "" };
            assert_eq!(all(markdown), want, "{markdown}");
        }
        assert_eq!(plain(std::iter::empty(), 3), None);
        assert_eq!(plain(["---", " "].into_iter(), 3), None);
    }

    #[test]
    fn it_takes_as_many_lines_as_asked_over_all_blocks() {
        let blocks = ["# One\n\ntwo", "", "three\nfour"];
        let take = |lines| plain(blocks.into_iter(), lines);
        assert_eq!(take(0), None);
        assert_eq!(take(1).as_deref(), Some("One"));
        assert_eq!(take(3).as_deref(), Some("One\ntwo\nthree"));
        assert_eq!(take(9).as_deref(), Some("One\ntwo\nthree\nfour"));
        // A code block that is never closed ends with its block.
        let open = plain(["```mermaid\nA", "text"].into_iter(), 2);
        assert_eq!(open.as_deref(), Some("text"));
    }

    #[test]
    fn it_ends_at_200_characters_not_bytes() {
        let long = "ä".repeat(150);
        let text = plain([long.as_str(), long.as_str()].into_iter(), 2).unwrap();
        assert_eq!(text.chars().count(), MAX_CHARS);
        assert_eq!(text, format!("{long}\n{}", "ä".repeat(49)));
        // One line of any length, also of signs that never find a partner.
        for unit in ["a", "*a ", "[", "`` ` ", "_a", "<b", "$a ", "\\("] {
            let text = plain(std::iter::once(unit.repeat(400_000).as_str()), 1).unwrap();
            assert!(text.chars().count() <= MAX_CHARS, "{unit}");
        }
        // Many lines that open a formula which never ends.
        let text = plain(std::iter::once("\\[\n".repeat(200_000).as_str()), 1).unwrap();
        assert_eq!(text, "[");
    }
}
