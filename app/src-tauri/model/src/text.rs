//! Text that comes from outside: names, errors and handwriting. It can be of any length and hold
//! anything.

use notedown_app_core::notes::NOTES_NOT_READ;

/// The most characters of a name, which gets one line of a window.
pub(crate) const NAME: usize = 200;
/// The most characters of an error, which gets a few lines.
pub(crate) const ERROR: usize = 400;
/// How many lines of its text the card of a note shows.
pub const LINES: usize = 2;

/// `text` in one line of at most `most` characters, with "..." when there was more.
///
/// Line breaks and runs of spaces become one space. Characters that steer a terminal or turn the
/// direction of the text around are left out: with them a name could look like another one. Letters
/// that are written from right to left need none of them.
pub fn one_line(text: &str, most: usize) -> String {
    let mut line = String::new();
    let mut count = 0;
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() {
            space = count > 0;
            continue;
        }
        if c.is_control() || turns_direction(c) {
            continue;
        }
        let new = if space { 2 } else { 1 };
        if count + new > most {
            line.push_str("...");
            break;
        }
        if space {
            line.push(' ');
        }
        line.push(c);
        count += new;
        space = false;
    }
    line
}

/// The characters that open or close a part with a direction of its own.
fn turns_direction(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A count with "," every three digits: "1,204".
pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// A count with its word, which stay in one line: "1 note", "1,204 notes".
pub fn count(n: u64, one: &str, many: &str) -> String {
    let word = if n == 1 { one } else { many };
    format!("{}\u{a0}{word}", grouped(n))
}

/// Why notes could not be read, never without words.
pub(crate) fn notes_reason(reason: &str) -> String {
    let reason = one_line(reason, ERROR);
    if reason.is_empty() {
        NOTES_NOT_READ.to_owned()
    } else {
        reason
    }
}

/// Handwriting that was read. It never shows in a log: `Debug` says only that there is text.
#[derive(Clone, PartialEq, Eq)]
pub struct Handwriting(String);

impl Handwriting {
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    /// The lines of a card. Each is one line however the text came, and empty ones are left out.
    pub fn of_lines(text: &str) -> Self {
        let lines = text.lines().map(|line| one_line(line, NAME));
        let lines: Vec<_> = lines.filter(|line| !line.is_empty()).take(LINES).collect();
        Self(lines.join("\n"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Handwriting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Handwriting(..)")
    }
}

/// `Debug` for types that hold names, paths or typed text: only what they are.
macro_rules! silent {
    ($($one:ident),*) => {$(
        /// Without names and paths.
        impl std::fmt::Debug for $one {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($one), "(..)"))
            }
        }
    )*};
}
pub(crate) use silent;
