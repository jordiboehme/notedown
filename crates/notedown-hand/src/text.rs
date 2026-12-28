//! The text of a block, as the lines that were written.

/// HTML tags that are removed. Anything else in angle brackets is text.
const TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "del",
    "div",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "input",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "s",
    "span",
    "strike",
    "strong",
    "sub",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
];

/// The named entities that are decoded.
const ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
];

/// The lines of the OCR text of a block, without Markdown and HTML.
pub fn text_lines(block: &str) -> Vec<String> {
    without_tags(block)
        .lines()
        .map(plain)
        .filter(|line| !line.is_empty())
        .collect()
}

/// Removes the known tags. `<br>` and `</li>` become a line break.
fn without_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match tag(rest) {
            Some((name, closing, length)) => {
                if name == "br" || (name == "li" && closing) {
                    out.push('\n');
                }
                rest = &rest[length..];
            }
            None => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The known tag at the start of `text`: its name, whether it closes and its
/// length in bytes.
fn tag(text: &str) -> Option<(&'static str, bool, usize)> {
    let inner = text.strip_prefix('<')?;
    let closing = inner.starts_with('/');
    let inner = &inner[usize::from(closing)..];
    let length = inner
        .find(|c: char| !c.is_ascii_alphanumeric())
        .unwrap_or(inner.len());
    let (name, after) = inner.split_at(length);
    let name = TAGS.iter().find(|t| t.eq_ignore_ascii_case(name))?;
    if !after.starts_with(|c: char| c == '>' || c == '/' || c.is_whitespace()) {
        return None;
    }
    // Up to the next `<` only, so that many open tags cost no more time.
    let end = after.find(['<', '>'])?;
    if !after[end..].starts_with('>') {
        return None;
    }
    let length = text.len() - after.len() + end + 1;
    Some((name, closing, length))
}

/// One line as it was written.
fn plain(line: &str) -> String {
    let mut line = line.trim_start();
    while let Some(rest) = after_mark(line) {
        line = rest;
    }
    // Before the entities, so that a decoded mark stays.
    let line = line.replace("**", "").replace("__", "").replace('`', "");
    let line: String = decode(&line)
        .chars()
        .map(|c| match c {
            '\u{2018}'..='\u{201b}' => '\'',
            '\u{201c}'..='\u{201f}' => '"',
            '\u{2012}'..='\u{2015}' => '-',
            c => c,
        })
        .collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What follows the Markdown mark at the start of `line`: a heading, a quote,
/// a list item or a task box.
fn after_mark(line: &str) -> Option<&str> {
    let (mark, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let heading = (1..=6).contains(&mark.len()) && mark.bytes().all(|b| b == b'#');
    // At most 3 digits: a year at the start of a line is text.
    let number = mark
        .strip_suffix(['.', ')'])
        .is_some_and(|n| (1..=3).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()));
    // `[ ]` has a space inside.
    let task = ["[ ]", "[x]", "[X]"]
        .iter()
        .find_map(|task| line.strip_prefix(task))
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
    if heading || number || matches!(mark, ">" | "-" | "*" | "+") {
        Some(rest.trim_start())
    } else {
        task.map(str::trim_start)
    }
}

/// Decodes the HTML entities, once.
fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        // The longest entity is short: look no further for its end.
        let found = rest
            .bytes()
            .take(10)
            .position(|b| b == b';')
            .and_then(|end| Some((entity(&rest[..end])?, end)));
        match found {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// The character of the entity `&name;`.
fn entity(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return ENTITIES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    };
    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    // `from_str_radix` would take a sign.
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let code = u32::from_str_radix(digits, radix).ok()?;
    char::from_u32(code).filter(|c| *c != '\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_tags_and_entities_become_plain_lines() {
        assert_eq!(
            text_lines("# Milk<br>- [x] **Eggs** &amp; `ham`\n\n2 \u{2013} 3"),
            ["Milk", "Eggs & ham", "2 - 3"]
        );
        assert_eq!(
            text_lines("<ul><li>One</li><li>Two</li></ul>"),
            ["One", "Two"]
        );
        assert_eq!(text_lines("\u{201c}Hi\u{201d}"), ["\"Hi\""]);
        assert_eq!(text_lines("\u{2018}a\u{2019} \u{2014} b"), ["'a' - b"]);
    }

    #[test]
    fn an_empty_block_has_no_lines() {
        assert!(text_lines("").is_empty());
        assert!(text_lines(" \n<br/>\n- \n## \n").is_empty());
    }

    #[test]
    fn only_known_tags_are_removed() {
        assert_eq!(text_lines("a < b"), ["a < b"]);
        assert_eq!(text_lines("a <b and c"), ["a <b and c"]);
        assert_eq!(text_lines("<x@y> <3"), ["<x@y> <3"]);
        assert_eq!(text_lines("<B>one</B><BR />two"), ["one", "two"]);
        assert_eq!(text_lines("<span class=\"k\">one</span>"), ["one"]);
    }

    #[test]
    fn entities_are_decoded_once() {
        assert_eq!(
            text_lines("&lt;b&gt; &quot;x&quot; &apos;y&apos;&nbsp;z"),
            ["<b> \"x\" 'y' z"]
        );
        assert_eq!(text_lines("&amp;lt; &#65;&#x42;&#X43;"), ["&lt; ABC"]);
        assert_eq!(text_lines("&#8211; &#x201C;"), ["- \""]);
        // What is no entity stays as it is.
        let odd = "& &; &# &#x; &#+5; &#0; &#xD800; &#99999999999; &copy; &amp";
        assert_eq!(text_lines(odd), [odd]);
        assert_eq!(
            text_lines("&\u{e9}\u{e9}\u{e9}\u{e9}\u{e9};"),
            ["&\u{e9}\u{e9}\u{e9}\u{e9}\u{e9};"]
        );
    }

    #[test]
    fn marks_only_count_at_the_start_and_with_a_space() {
        assert_eq!(
            text_lines("> - [ ] one\n12. two\n+ three"),
            ["one", "two", "three"]
        );
        assert_eq!(text_lines("#1 -5 >2 2026. 3 - 4"), ["#1 -5 >2 2026. 3 - 4"]);
        assert_eq!(text_lines("2026. A year"), ["2026. A year"]);
        assert_eq!(text_lines("__new__ [x] y"), ["new [x] y"]);
    }
}
