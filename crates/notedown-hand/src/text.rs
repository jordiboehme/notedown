//! The text of a block, as the lines that were written.

/// HTML tags inside a line. They are removed, so that a word stays whole. The Mac app has the
/// same two lists of tags in `app/src-tauri/core/src/notes/first_lines.rs`: change both.
const INLINE_TAGS: &[&str] = &[
    "a", "b", "br", "code", "del", "em", "i", "img", "input", "mark", "s", "span", "strike",
    "strong", "sub", "sup", "u",
];

/// HTML tags of blocks. They leave a space, so that words stay apart. Anything
/// in angle brackets that is in neither list is text.
const BLOCK_TAGS: &[&str] = &[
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

/// The named entities that are decoded.
const ENTITIES: &[(&str, char)] = &[
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("apos", '\''),
    ("nbsp", '\u{a0}'),
];

/// The characters that a backslash escapes in Markdown: the ASCII punctuation.
const PUNCTUATION: &[u8; 32] = b"!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";

/// The first of 32 noncharacters. They stand for the escaped punctuation, so
/// that it is neither a mark, a tag nor an entity.
const ESCAPED: u32 = 0xfdd0;

/// The lines of the OCR text of a block, without Markdown and HTML.
pub fn text_lines(block: &str) -> Vec<String> {
    without_tags(&escaped(block))
        .lines()
        .map(plain)
        .filter(|line| !line.is_empty())
        .collect()
}

/// Replaces each backslash escape by the stand-in of its character.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let stand_in = chars
            .peek()
            .filter(|_| c == '\\')
            .and_then(|next| PUNCTUATION.iter().position(|&p| char::from(p) == *next))
            .and_then(|i| char::from_u32(ESCAPED + i as u32));
        match stand_in {
            Some(stand_in) => {
                out.push(stand_in);
                chars.next();
            }
            None => out.push(c),
        }
    }
    out
}

/// The escaped character that `c` stands for, else `c`.
fn unescaped(c: char) -> char {
    u32::from(c)
        .checked_sub(ESCAPED)
        .and_then(|i| PUNCTUATION.get(i as usize))
        .map_or(c, |&p| char::from(p))
}

/// Removes the known tags. `<br>` and `</li>` become a line break, the other
/// block tags a space.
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
                } else if BLOCK_TAGS.contains(&name) {
                    out.push(' ');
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
    let name = INLINE_TAGS
        .iter()
        .chain(BLOCK_TAGS)
        .find(|t| t.eq_ignore_ascii_case(name))?;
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
    // A backslash at the end is a Markdown line break.
    let line = line.trim_end();
    let mut line = line.strip_suffix('\\').unwrap_or(line).trim_start();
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
            c => unescaped(c),
        })
        .collect();
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What follows the Markdown mark at the start of `line`: a heading, a bullet
/// or a task box. The number of a list item and `>` were most often written by
/// hand, so they are text.
fn after_mark(line: &str) -> Option<&str> {
    let (mark, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let heading = (1..=6).contains(&mark.len()) && mark.bytes().all(|b| b == b'#');
    // `[ ]` has a space inside.
    let task = ["[ ]", "[x]", "[X]"]
        .iter()
        .find_map(|task| line.strip_prefix(task))
        .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
    if heading || matches!(mark, "-" | "*" | "+" | "\u{2022}") {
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
    fn block_tags_keep_words_apart() {
        assert_eq!(text_lines("<tr><td>Milk</td><td>2</td></tr>"), ["Milk 2"]);
        assert_eq!(text_lines("<p>one</p><p>two</p>"), ["one two"]);
        for tag in [
            "td",
            "th",
            "tr",
            "table",
            "thead",
            "tbody",
            "tfoot",
            "caption",
            "p",
            "div",
            "h1",
            "h6",
            "blockquote",
            "pre",
            "hr",
            "ul",
            "ol",
            "li",
        ] {
            assert_eq!(text_lines(&format!("a<{tag}>b")), ["a b"], "{tag}");
        }
    }

    #[test]
    fn inline_tags_do_not_split_a_word() {
        assert_eq!(text_lines("<b>M</b>ilk"), ["Milk"]);
        assert_eq!(text_lines("H<sub>2</sub>O <em>n</em>ow"), ["H2O now"]);
    }

    #[test]
    fn marks_only_count_at_the_start_and_with_a_space() {
        assert_eq!(
            text_lines("- [ ] one\n# two\n###### three\n* four\n+ five\n\u{2022} six\n[x] seven"),
            ["one", "two", "three", "four", "five", "six", "seven"]
        );
        assert_eq!(text_lines("#1 -5 *a 3 - 4"), ["#1 -5 *a 3 - 4"]);
        assert_eq!(text_lines("__new__ [x] y"), ["new [x] y"]);
    }

    #[test]
    fn list_numbers_and_quote_signs_were_written_and_stay() {
        assert_eq!(
            text_lines("1. Milk\n2) Eggs\n> quoted\n&gt; too"),
            ["1. Milk", "2) Eggs", "> quoted", "> too"]
        );
        assert_eq!(text_lines("- 1. Milk"), ["1. Milk"]);
    }

    #[test]
    fn a_backslash_at_the_end_of_a_line_is_a_line_break() {
        assert_eq!(
            text_lines("first line\\\nsecond line"),
            ["first line", "second line"]
        );
        assert_eq!(
            text_lines("one\\  \r\ntwo \\\t<br>three\\"),
            ["one", "two", "three"]
        );
        assert!(text_lines("\\").is_empty());
        assert!(text_lines("a\n\\\n- \\\n-\\ ").len() == 1);
    }

    #[test]
    fn an_escaped_character_is_written_text() {
        assert_eq!(text_lines(r"\*a\* \#1 b\\c"), [r"*a* #1 b\c"]);
        assert_eq!(text_lines(r"a\\"), [r"a\"]);
        assert_eq!(text_lines(r"a\\\"), [r"a\"]);
        assert_eq!(
            text_lines("\\- milk\n\\# 5\n\\[x] y\n- milk"),
            ["- milk", "# 5", "[x] y", "milk"]
        );
        assert_eq!(text_lines(r"\<b>a \<br> b"), ["<b>a <br> b"]);
        assert_eq!(text_lines(r"\&amp; \`x\` \_\_y"), ["&amp; `x` __y"]);
        let all = "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~";
        let escaped: String = all.chars().flat_map(|c| ['\\', c]).collect();
        assert_eq!(text_lines(&escaped), [all]);
    }

    #[test]
    fn any_other_backslash_stays() {
        let text = "a\\b \\1 \\ c \\\u{e9}";
        assert_eq!(text_lines(text), [text]);
    }
}
