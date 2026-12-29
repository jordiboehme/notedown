//! The first lines of a note's Markdown as plain text, for a card. It knows the Markdown the OCR
//! writes, not all of it: a sign it does not know stays in the text.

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
        // A code block ends with its text block at the latest.
        let mut fence: Option<Fence> = None;
        for line in text.lines() {
            if found.len() >= lines {
                break;
            }
            let line: String = line.trim().chars().take(LINE_CHARS).collect();
            let plain = match &fence {
                Some(open) if open.ends_at(&line) => {
                    fence = None;
                    continue;
                }
                Some(open) if open.diagram => continue,
                Some(_) => line,
                None => {
                    fence = Fence::start(&line);
                    if fence.is_some() {
                        continue;
                    }
                    plain_line(&line)
                }
            };
            if !plain.is_empty() {
                found.push(plain);
            }
        }
    }
    let text: String = found.join("\n").chars().take(MAX_CHARS).collect();
    let text = text.trim_end();
    (!text.is_empty()).then(|| text.to_owned())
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
        for unit in ["a", "*a ", "[", "`` ` ", "_a"] {
            let text = plain(std::iter::once(unit.repeat(400_000).as_str()), 1).unwrap();
            assert!(text.chars().count() <= MAX_CHARS, "{unit}");
        }
    }
}
